//! Workspace tree and agent list. All row positions come from WindowView's hit-test layout.
use super::{
    FontStack, Gpu, Hit, Icon, IconQuad, Instant, Motion, Painter, ProfileIcons, Rect, SlideSlot,
    WindowView, chrome, embedded_icon_texture, tinted_icon_quad, truncate_cells,
};
use crate::atlas::GlyphAtlas;
use crate::motion::Dot;
use crate::view::TabDrop;
use bratan_proto::model::AgentState;

type Rgb = (u8, u8, u8);

pub(super) struct Icons {
    layers: Option<Icon>,
    folder: Option<Icon>,
    bot: Option<Icon>,
}

impl Icons {
    pub(super) fn new(gpu: &Gpu) -> Self {
        macro_rules! icon {
            ($name:literal) => {
                embedded_icon_texture(
                    gpu,
                    include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".png")),
                )
            };
        }
        Self {
            layers: icon!("layers"),
            folder: icon!("folder"),
            bot: icon!("bot"),
        }
    }
}

struct Row {
    body: Rect,
    icon: Option<Rect>,
    label: Rect,
    end: Option<Rect>,
}

// Reserve the trailing badge before fitting text. Drop decorative icons first on narrow panels.
fn row_parts(r: Rect, pad: i32, cell: i32, icon: bool, end_width: i32) -> Row {
    let compact = r.w < 14 * cell + 3 * pad;
    let inset = (if compact { pad / 2 } else { pad * 3 / 4 }).min(r.w / 2);
    let gap = (pad / 4).min(r.h / 2);
    let body = Rect {
        x: r.x + inset,
        y: r.y + gap,
        w: r.w - 2 * inset,
        h: r.h - 2 * gap,
    };
    let margin = (if compact { pad / 2 } else { pad }).min(body.w / 2);
    let mut label = Rect {
        x: body.x + margin,
        w: body.w - 2 * margin,
        ..body
    };
    let min_label = if end_width <= 2 * pad {
        2 * cell
    } else {
        3 * cell
    };
    let end = (end_width > 0 && label.w >= end_width + pad + min_label).then(|| {
        label.w -= end_width + pad;
        Rect {
            x: label.x + label.w + pad,
            w: end_width,
            ..label
        }
    });
    let side = (2 * pad).min(body.h);
    let icon = (icon && label.w >= side + pad + 3 * cell).then(|| {
        let slot = Rect { w: side, ..label };
        label.x += side + pad;
        label.w -= side + pad;
        slot
    });
    Row {
        body,
        icon,
        label,
        end,
    }
}

fn centered(r: Rect, w: i32, h: i32) -> Rect {
    let (w, h) = (w.min(r.w), h.min(r.h));
    Rect {
        x: r.x + (r.w - w) / 2,
        y: r.y + (r.h - h) / 2,
        w,
        h,
    }
}

pub(super) struct Sidebar<'a, 'q> {
    pub p: &'a mut Painter<'q>,
    pub images: &'a mut Vec<IconQuad>,
    pub gpu: &'a Gpu,
    pub atlas: &'a mut GlyphAtlas,
    pub font: &'a FontStack,
    pub profiles: Option<&'a mut ProfileIcons>,
    pub icons: &'a Icons,
    pub plus: &'a Option<Icon>,
    pub bell: &'a Option<Icon>,
    pub colors: chrome::ChromeColors,
    pub accent: Rgb,
    pub foreground: bool,
}

impl Sidebar<'_, '_> {
    fn text(&mut self, r: Rect, s: &str, color: Rgb) {
        let m = self.font.metrics();
        let cells = r.w as usize / m.w as usize;
        if cells == 0 {
            return;
        }
        self.p.text(
            self.gpu,
            self.atlas,
            self.font,
            r.x,
            r.y + (r.h - m.h as i32) / 2,
            &truncate_cells(s, cells),
            color,
            1.0,
        );
    }

    fn icon(&mut self, r: Rect, texture: &Option<Icon>, color: Rgb) {
        if let Some((srv, _)) = texture {
            self.images
                .push((srv.clone(), tinted_icon_quad(r, r.w, color)));
        }
    }

    fn dot(&mut self, slot: Rect, size: i32, pulse: f32) {
        let r = centered(slot, size, size);
        if pulse > 0.0 {
            let halo = centered(slot, 2 * size, 2 * size);
            self.p.rounded_box(
                halo,
                chrome::mix(self.colors.bar_bg, self.accent, 0.35 * pulse),
                halo.w as f32 / 2.0,
                0.0,
            );
        }
        self.p.rounded_box(r, self.accent, size as f32 / 2.0, 0.0);
    }

    fn heading(&mut self, row: Row, title: &str, icon: &Option<Icon>) {
        let fg = self.colors.bar_fg_dim;
        if let Some(slot) = row.icon {
            self.icon(slot, icon, fg);
        }
        self.text(row.label, title, fg);
    }

    pub(super) fn draw(
        mut self,
        view: &WindowView,
        motion: &mut Motion,
        now: Instant,
        lit: impl Fn(&Hit) -> f32,
        wash: impl Fn(&Hit) -> Option<Rgb>,
    ) {
        let Some(s) = view.sidebar_rect().filter(|s| s.w > 0) else {
            return;
        };
        let sc = view.geometry().chrome;
        let pad = sc.pad;
        let cw = self.font.metrics().w as i32;
        let radius = sc.tab_radius as f32;
        let parts = |r, icon, end| row_parts(r, pad, cw, icon, end);
        let col = self.colors;
        let (fg, dim, bg) = (col.bar_fg, col.bar_fg_dim, col.bar_bg);
        let rule = chrome::mix(bg, fg, 0.13);
        let muted = chrome::mix(dim, fg, 0.42);
        let emphasis = chrome::mix(self.accent, fg, 0.35);
        let (workspaces, tabs, new_ws) = view.sidebar_layout();
        let shown = view.active_tab().map(|t| t.id);
        let target = view.tab_drop().filter(|&(_, ok)| ok).map(|(d, _)| d);
        let snap = view.snapshot();
        self.p.rect(s, bg, 1.0);
        self.p.rect(
            Rect {
                x: s.x + s.w - 1,
                w: 1,
                ..s
            },
            col.divider,
            1.0,
        );
        let header = Rect { h: new_ws.h, ..s };
        self.heading(parts(header, true, 0), "Workspaces", &self.icons.layers);
        self.p.rect(
            Rect {
                y: header.y + header.h - 1,
                h: 1,
                ..header
            },
            rule,
            1.0,
        );

        let mut guide = None;
        for ((_, r), ws) in workspaces.iter().zip(view.sidebar_rows()) {
            if r.y >= s.y + s.h {
                break;
            }
            let count = snap
                .workspace(ws.id)
                .map_or(0, |w| w.tabs.len())
                .to_string();
            let end = if ws.attention {
                2 * pad
            } else if r.w < 16 * cw {
                0
            } else {
                cw * count.len() as i32 + pad + pad / 2
            };
            let row = parts(*r, true, end);
            let hit = Hit::Workspace(ws.id);
            let color = (
                (ws.color >> 16) as u8,
                (ws.color >> 8) as u8,
                ws.color as u8,
            );
            if target == Some(TabDrop::Workspace(ws.id)) {
                self.p
                    .rounded_box(row.body, chrome::mix(bg, emphasis, 0.2), radius, 0.0);
                self.p.rounded_box(row.body, emphasis, radius, 1.0);
            } else if let Some(fill) = wash(&hit) {
                self.p.rounded_box(row.body, fill, radius, 0.0);
            }
            if let Some(slot) = row.icon {
                self.icon(slot, &self.icons.folder, color);
            }
            let name = if ws.current {
                fg
            } else if ws.elsewhere {
                dim
            } else {
                muted
            };
            self.text(row.label, &ws.name, chrome::mix(name, fg, lit(&hit)));
            if let Some(slot) = row.end {
                if ws.attention {
                    self.dot(slot, pad, motion.dot(Dot::Workspace(ws.id), now));
                } else {
                    let badge = centered(slot, slot.w, (self.font.metrics().h as i32).max(2 * pad));
                    self.p
                        .rounded_box(badge, chrome::mix(bg, fg, 0.08), badge.h as f32 / 2.0, 0.0);
                    self.text(
                        centered(badge, cw * count.len() as i32, badge.h),
                        &count,
                        muted,
                    );
                }
            }
            if ws.current {
                guide = Some(chrome::mix(color, fg, 0.18));
            }
        }

        // The active marker travels along the tree guide, leaving the workspace name distinct.
        let mut marker = None;
        for (id, r) in tabs {
            if r.y >= s.y + s.h {
                break;
            }
            if r.w == 0 {
                continue;
            }
            let hit = Hit::SidebarTab(id);
            let active = shown == Some(id);
            let agent = view.tab_agent(id);
            let attention = agent.is_some_and(|a| a.attention);
            let unread = !(active && self.foreground) && view.tab_unread(id);
            let profile = self.profiles.as_ref().and_then(|_| view.tab_profile(id));
            let row = parts(
                r,
                profile.is_some(),
                if attention || unread { 2 * pad } else { 0 },
            );
            let line = Rect {
                x: r.x - pad / 4,
                w: 1,
                ..r
            };
            self.p.rect(line, rule, 1.0);
            let color = if active {
                let tint = guide.unwrap_or(emphasis);
                let fill = chrome::mix(chrome::mix(bg, fg, 0.07), tint, 0.12 + 0.05 * lit(&hit));
                self.p.rounded_box(row.body, fill, radius, 0.0);
                marker = Some(Rect {
                    x: line.x - 1,
                    y: r.y + pad / 2,
                    w: 3,
                    h: r.h - pad,
                });
                fg
            } else {
                if let Some(fill) = wash(&hit) {
                    self.p.rounded_box(row.body, fill, radius, 0.0);
                }
                chrome::mix(if unread { fg } else { muted }, fg, lit(&hit))
            };
            if target == Some(TabDrop::Before(id)) {
                self.p.rounded_box(
                    Rect {
                        y: r.y - 1,
                        h: 2,
                        ..row.body
                    },
                    emphasis,
                    1.0,
                    0.0,
                );
            }
            if let (Some(cache), Some(name), Some(slot)) =
                (self.profiles.as_deref_mut(), profile, row.icon)
            {
                cache.paint(
                    self.p,
                    self.images,
                    self.gpu,
                    self.atlas,
                    self.font,
                    name,
                    slot,
                    color,
                );
            }
            let mut title = snap.tab_title(id);
            if let Some(a) = agent {
                title = format!("{} {title}", a.icon);
            }
            self.text(row.label, &title, color);
            if let Some(slot) = row.end {
                if unread && self.bell.is_some() {
                    self.icon(slot, self.bell, emphasis);
                } else {
                    self.dot(slot, pad, motion.dot(Dot::Tab(id), now));
                }
            }
        }
        if let Some(r) = motion.slide(SlideSlot::WsBar, marker, None, now) {
            self.p.rounded_box(r, guide.unwrap_or(emphasis), 1.5, 0.0);
        }

        let add = parts(new_ws, true, 0);
        let add_hit = Hit::NewWorkspace;
        let add_fg = chrome::mix(muted, fg, lit(&add_hit));
        if let Some(fill) = wash(&add_hit) {
            self.p.rounded_box(add.body, fill, radius, 0.0);
        }
        self.p.rounded_box(add.body, rule, radius, 1.0);
        if let Some(slot) = add.icon {
            self.icon(slot, self.plus, add_fg);
        }
        self.text(add.label, "New workspace", add_fg);

        let agents = view.agent_rows();
        let rects = view.agent_rects_below(new_ws, &agents);
        if let Some((_, first)) = rects.first() {
            let header = Rect {
                y: first.y - new_ws.h,
                ..new_ws
            };
            self.heading(parts(header, true, 0), "Agents", &self.icons.bot);
        }
        for ((_, r), agent) in rects.iter().zip(agents) {
            if r.y >= s.y + s.h {
                break;
            }
            let a = agent.agent;
            let hit = Hit::Agent(agent.pane);
            let state = match a.state {
                AgentState::Asking => "Input",
                AgentState::Done => "Done",
                AgentState::Working => "Working",
                AgentState::Idle => "Idle",
            };
            let row = parts(*r, true, state.len() as i32 * cw + pad);
            if let Some(fill) = wash(&hit) {
                self.p.rounded_box(row.body, fill, radius, 0.0);
            }
            if let Some(slot) = row.icon {
                if a.attention {
                    self.dot(slot, pad, motion.dot(Dot::Agent(agent.pane), now));
                } else {
                    self.p.icon(
                        self.gpu,
                        self.atlas,
                        self.font,
                        slot,
                        &a.icon.to_string(),
                        muted,
                        1.0,
                    );
                }
            }
            let ws = snap
                .workspace(agent.workspace)
                .map_or("", |w| w.name.as_str());
            let name = if row.end.is_none() {
                format!("{state} · {}", a.name)
            } else if !ws.is_empty()
                && row.label.w >= super::text_width(self.font, &a.name) + 6 * cw
            {
                format!("{} · {ws}", a.name)
            } else {
                a.name
            };
            self.text(row.label, &name, chrome::mix(muted, fg, lit(&hit)));
            if let Some(slot) = row.end {
                let color = if a.attention { emphasis } else { muted };
                let badge = centered(slot, slot.w, self.font.metrics().h as i32);
                self.p
                    .rounded_box(badge, chrome::mix(bg, color, 0.12), radius * 0.7, 0.0);
                self.text(centered(slot, slot.w - pad, slot.h), state, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_slots_stay_inside_the_row_at_every_width() {
        for (pad, cell) in [(8, 9), (12, 14), (16, 18)] {
            for w in 0..=480 {
                let r = Rect {
                    x: 3 * pad,
                    y: 60,
                    w,
                    h: 4 * pad,
                };
                for badge in [0, 2 * pad, 7 * cell + pad] {
                    let row = row_parts(r, pad, cell, true, badge);
                    let mut right = row.body.x;
                    assert!(right >= r.x && right + row.body.w <= r.x + r.w);
                    for slot in [row.icon, Some(row.label), row.end].into_iter().flatten() {
                        assert!(slot.x >= right && slot.w >= 0);
                        right = slot.x + slot.w;
                        assert!(right <= row.body.x + row.body.w);
                        assert!(slot.y >= r.y && slot.y + slot.h <= r.y + r.h);
                    }
                }
            }
        }
    }

    #[test]
    fn narrow_sidebar_prioritizes_the_badge_and_title_over_profile_art() {
        let row = Rect {
            x: 24,
            y: 36,
            w: 90,
            h: 32,
        };
        let narrow = row_parts(row, 8, 9, true, 16);
        assert!(narrow.icon.is_none());
        assert_eq!(narrow.end.unwrap().w, 16);
        assert!(narrow.label.w >= 3 * 9);
        let wide = row_parts(Rect { w: 192, ..row }, 8, 9, true, 16);
        assert!(wide.icon.is_some() && wide.end.is_some());
        let plain = row_parts(Rect { w: 192, ..row }, 8, 9, false, 0);
        assert!(plain.icon.is_none() && plain.end.is_none());
        assert!(plain.label.w > wide.label.w);
    }
}
