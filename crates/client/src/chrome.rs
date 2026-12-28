//! Window chrome geometry and hit testing (spec §4.2): sidebar, tab bar and content regions. Pure
//! rectangle math, so every rule is tested without a window.
use bratan_proto::model::{Divider, Rect};
use bratan_proto::model::{TabId, WorkspaceId};
use bratan_proto::wire::PaneId;

/// How far from a divider line a press still grabs it.
const DIVIDER_SLOP: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Regions {
    pub sidebar: Option<Rect>,
    pub tabbar: Rect,
    pub content: Rect,
}

/// Sidebar on the left (full height), then the tab bar over the content.
pub fn regions(
    client: (i32, i32),
    cell: (i32, i32),
    sidebar_cols: Option<u16>,
    bar_h: i32,
) -> Regions {
    let (w, h) = (client.0.max(0), client.1.max(0));
    let sw = sidebar_cols.map_or(0, |c| (i32::from(c) * cell.0).clamp(0, w / 2));
    let bar = bar_h.clamp(0, h);
    Regions {
        sidebar: sidebar_cols.map(|_| Rect {
            x: 0,
            y: 0,
            w: sw,
            h,
        }),
        tabbar: Rect {
            x: sw,
            y: 0,
            w: w - sw,
            h: bar,
        },
        content: Rect {
            x: sw,
            y: bar,
            w: w - sw,
            h: h - bar,
        },
    }
}

/// Chrome sizes in pixels for a window at `dpi`: fixed 96-dpi values scaled, never the font's cell, so
/// the tab bar, its tabs and buttons keep their size while the font grows or shrinks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    pub bar_h: i32,
    /// Widest a tab grows; narrower as tabs crowd.
    pub tab_max: i32,
    /// Smallest full tab before the bar scrolls.
    pub tab_min: i32,
    pub button: i32,
    pub gear: i32,
    /// The close button at the right end of a tab.
    pub close: i32,
    /// Padding inside a tab and the bar's buttons.
    pub pad: i32,
    /// Rounding of a tab's two top corners.
    pub tab_radius: i32,
    /// Gap around a selected tab's body (the tab card floats inside its slot).
    pub tab_gap: i32,
}

pub fn sizes(dpi: u32) -> Chrome {
    sizes_with_tab_width(dpi, bratan_config::DEFAULT_TAB_WIDTH)
}

pub fn sizes_with_tab_width(dpi: u32, tab_width: u16) -> Chrome {
    let s = |px: i32| (px * dpi as i32 + 48) / 96;
    Chrome {
        bar_h: s(32),
        tab_max: s(i32::from(tab_width)),
        tab_min: s(i32::from(tab_width.min(120))),
        button: s(32),
        gear: s(36),
        close: s(24),
        pad: s(8),
        tab_radius: s(6),
        tab_gap: s(4),
    }
}

/// Only return slots for whole visible tabs. If even one cannot fit at minimum
/// width, let it use the remaining space without covering the fixed buttons.
pub fn tab_rects(count: usize, bar: Rect, c: &Chrome, reserved_right: i32) -> (Vec<Rect>, Rect) {
    let space = (bar.w - reserved_right).max(0);
    let avail = (space - c.button).max(0);
    let capacity = (avail / c.tab_min.max(1)).max(i32::from(avail > 0));
    let count = count.min(capacity as usize);
    let w = if count == 0 {
        0
    } else {
        (avail / count as i32).min(c.tab_max)
    };
    let tabs: Vec<Rect> = (0..count as i32)
        .map(|i| Rect {
            x: bar.x + i * w,
            y: bar.y,
            w,
            h: bar.h,
        })
        .collect();
    (
        tabs,
        Rect {
            x: bar.x + avail,
            y: bar.y,
            w: space - avail,
            h: bar.h,
        },
    )
}

pub fn title_rect(tab: Rect, c: &Chrome, badge: i32) -> Rect {
    let inset = c.pad + c.tab_gap;
    let x = tab.x + inset;
    let right = close_rect(tab, c).x - badge - inset;
    Rect {
        x,
        w: (right - x).max(0),
        ..tab
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBadge {
    Bell,
    Agent(&'static str),
}

pub struct TabParts {
    pub profile: Option<Rect>,
    pub title: Rect,
    pub badge: Option<(TabBadge, Rect)>,
    pub close: Rect,
}

/// Reserve one status slot. Crowded tabs drop the profile before the last title cells.
pub fn tab_parts(
    tab: Rect,
    c: &Chrome,
    (cw, ch): (i32, i32),
    profile: bool,
    unread: bool,
    agent: Option<&'static str>,
) -> TabParts {
    let close = close_rect(tab, c);
    let left = tab_body(tab, c).x;
    let available = (close.x - left).max(0);
    let badge = if unread && available > 0 {
        Some((TabBadge::Bell, (2 * c.pad).min(available)))
    } else {
        agent
            .filter(|_| cw <= available && ch <= tab.h)
            .map(|s| (TabBadge::Agent(s), cw))
    };
    let width = badge.map_or(0, |(_, w)| w);
    let mut title = title_rect(tab, c, width);
    if title.w < cw {
        title.w = 0;
    }
    let badge = badge.map(|(kind, w)| {
        let x = if title.w == 0 {
            left + (available - w) / 2
        } else {
            close.x - w
        };
        (kind, Rect { x, w, ..tab })
    });
    let w = (2 * cw).max(ch);
    let profile = (profile && ch <= tab.h && title.w >= w + c.tab_gap + 2 * cw).then(|| {
        let slot = Rect {
            y: tab.y + (tab.h - ch) / 2,
            w,
            h: ch,
            ..title
        };
        title.x += w + c.tab_gap;
        title.w -= w + c.tab_gap;
        slot
    });
    TabParts {
        profile,
        title,
        badge,
        close,
    }
}

/// The settings button, against the caption buttons' left edge.
pub fn gear_rect(bar: Rect, caption_w: i32, c: &Chrome) -> Rect {
    let w = c.gear.min((bar.w - caption_w).max(0));
    Rect {
        x: bar.x + bar.w - caption_w - w,
        y: bar.y,
        w,
        h: bar.h,
    }
}

/// The card of a selected tab: its slot inset by the gap on the top and sides, flush with the bottom so
/// it joins the content below.
pub fn tab_body(slot: Rect, c: &Chrome) -> Rect {
    let g = c.tab_gap.min(slot.w / 6).min(slot.h / 2);
    Rect {
        x: slot.x + g,
        y: slot.y + g,
        w: (slot.w - 2 * g).max(0),
        h: (slot.h - g).max(0),
    }
}

/// The close button at the right end of a tab.
pub fn close_rect(tab: Rect, c: &Chrome) -> Rect {
    let b = tab_body(tab, c);
    // Keep very narrow tabs selectable. A close target covering the whole slot
    // would turn an attempt to switch tabs into an accidental close.
    let w = if b.w >= c.close + 2 * c.pad {
        c.close
    } else {
        0
    };
    Rect {
        x: b.x + b.w - w,
        y: b.y,
        w,
        h: b.h,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Tab(TabId),
    TabClose(TabId),
    /// The settings page's own tab at the end of the tab bar.
    SettingsTab,
    /// Its close button.
    SettingsTabClose,
    NewTab,
    /// A part of the open new-tab menu.
    Menu(crate::new_tab_menu::MenuHit),
    /// The settings button left of the caption buttons.
    Gear,
    Workspace(WorkspaceId),
    NewWorkspace,
    /// A row of the sidebar's Agents list.
    Agent(PaneId),
    /// A tab listed under its workspace in the sidebar.
    SidebarTab(TabId),
    /// An index into `HitCtx::dividers`.
    Divider(usize),
    Pane(PaneId),
    /// Empty sidebar area.
    Sidebar,
    /// A row of the open command palette: an index into `Palette::visible()`.
    PaletteRow(usize),
    /// Inside the open palette, but not on a row.
    Palette,
    /// A part of the open settings panel.
    Settings(crate::settings::SettingsHit),
    /// Empty tab bar area (drags the window).
    Bar,
    None,
}

pub struct HitCtx<'a> {
    pub regions: &'a Regions,
    pub tabs: &'a [(TabId, Rect)],
    pub new_tab: Rect,
    pub workspaces: &'a [(WorkspaceId, Rect)],
    pub new_workspace: Rect,
    pub agents: &'a [(PaneId, Rect)],
    pub sidebar_tabs: &'a [(TabId, Rect)],
    pub panes: &'a [(PaneId, Rect)],
    pub dividers: &'a [Divider],
    /// The settings page's tab while it is open.
    pub settings_tab: Option<Rect>,
    pub gear: Rect,
    pub chrome: &'a Chrome,
}

pub fn hit(c: &HitCtx, x: i32, y: i32) -> Hit {
    if c.regions.sidebar.is_some_and(|s| s.contains(x, y)) {
        if let Some((id, _)) = c.workspaces.iter().find(|(_, r)| r.contains(x, y)) {
            return Hit::Workspace(*id);
        }
        if let Some((tab, _)) = c.sidebar_tabs.iter().find(|(_, r)| r.contains(x, y)) {
            return Hit::SidebarTab(*tab);
        }
        if let Some((pane, _)) = c.agents.iter().find(|(_, r)| r.contains(x, y)) {
            return Hit::Agent(*pane);
        }
        return if c.new_workspace.contains(x, y) {
            Hit::NewWorkspace
        } else {
            Hit::Sidebar
        };
    }
    if c.regions.tabbar.contains(x, y) {
        if c.gear.contains(x, y) {
            return Hit::Gear;
        }
        if let Some(r) = c.settings_tab
            && r.contains(x, y)
        {
            return if close_rect(r, c.chrome).contains(x, y) {
                Hit::SettingsTabClose
            } else {
                Hit::SettingsTab
            };
        }
        if let Some((id, r)) = c.tabs.iter().find(|(_, r)| r.contains(x, y)) {
            return if close_rect(*r, c.chrome).contains(x, y) {
                Hit::TabClose(*id)
            } else {
                Hit::Tab(*id)
            };
        }
        return if c.new_tab.contains(x, y) {
            Hit::NewTab
        } else {
            Hit::Bar
        };
    }
    if c.regions.content.contains(x, y) {
        if let Some(i) = c.dividers.iter().position(|d| {
            let l = d.line;
            Rect {
                x: l.x - DIVIDER_SLOP,
                y: l.y - DIVIDER_SLOP,
                w: l.w + 2 * DIVIDER_SLOP,
                h: l.h + 2 * DIVIDER_SLOP,
            }
            .contains(x, y)
        }) {
            return Hit::Divider(i);
        }
        if let Some((id, _)) = c.panes.iter().find(|(_, r)| r.contains(x, y)) {
            return Hit::Pane(*id);
        }
    }
    Hit::None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Arrow,
    IBeam,
    SizeWE,
    SizeNS,
}

/// The pointer shape over `hit`: what a press there would do. `tracking`: the pane's program owns the mouse.
pub fn cursor_for(hit: &Hit, dividers: &[Divider], tracking: bool) -> Cursor {
    match hit {
        Hit::Divider(i) => match dividers.get(*i).map(|d| d.axis) {
            Some(bratan_proto::model::Axis::Horizontal) => Cursor::SizeWE,
            Some(bratan_proto::model::Axis::Vertical) => Cursor::SizeNS,
            None => Cursor::Arrow,
        },
        Hit::Pane(_) if !tracking => Cursor::IBeam,
        _ => Cursor::Arrow,
    }
}

pub(crate) fn tooltip_action(hit: &Hit) -> Option<(&'static str, bratan_config::Action)> {
    use bratan_config::Action;
    Some(match hit {
        Hit::NewTab => ("New tab", Action::NewTab),
        Hit::TabClose(_) => ("Close tab", Action::CloseTab),
        Hit::NewWorkspace => ("New workspace", Action::NewWorkspace),
        Hit::Gear => ("Settings", Action::OpenSettings),
        _ => return None,
    })
}

/// What an icon-only button does, with its current binding: `New tab  Ctrl+Shift+T`.
pub fn tooltip_for(hit: &Hit, keybinds: &[bratan_config::Keybind]) -> Option<String> {
    let (name, action) = tooltip_action(hit)?;
    Some(match keybinds.iter().find(|k| k.action == action) {
        Some(k) => format!("{name}  {}", crate::palette::trigger_text(k)),
        None => name.to_string(),
    })
}

/// One row of the right-click menu; `action: None` is a separator.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub action: Option<bratan_config::Action>,
    pub label: String,
    pub enabled: bool,
}

/// The pane's right-click menu (`right-click-action = menu`). A bound action's key follows a tab,
/// which Win32 menus right-align.
pub fn context_menu(has_selection: bool, keybinds: &[bratan_config::Keybind]) -> Vec<MenuItem> {
    use bratan_config::Action::*;
    use bratan_proto::model::Dir;
    let rows = [
        Some((Copy, "Copy")),
        Some((Paste, "Paste")),
        None,
        Some((NewSplit(Dir::Right), "Split right")),
        Some((NewSplit(Dir::Down), "Split down")),
        None,
        Some((NewTab, "New tab")),
        Some((CommandPalette, "Command palette")),
        None,
        Some((CloseSurface, "Close pane")),
    ];
    rows.into_iter()
        .map(|row| match row {
            None => MenuItem {
                action: None,
                label: String::new(),
                enabled: false,
            },
            Some((a, name)) => MenuItem {
                action: Some(a),
                label: match keybinds.iter().find(|k| k.action == a) {
                    Some(k) => format!("{name}\t{}", crate::palette::trigger_text(k)),
                    None => name.to_string(),
                },
                enabled: a != Copy || has_selection,
            },
        })
        .collect()
}

type Rgb = (u8, u8, u8);

/// `a` blended `t` of the way toward `b`.
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| {
        (f32::from(x) + (f32::from(y) - f32::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromeColors {
    pub bar_bg: Rgb,
    pub bar_fg: Rgb,
    pub bar_fg_dim: Rgb,
    pub tab_active_bg: Rgb,
    pub divider: Rgb,
}

/// Chrome colors derived from the active theme (spec §4.2: all chrome uses the theme's colors).
pub fn chrome_colors(bg: Rgb, fg: Rgb, _accent: Rgb) -> ChromeColors {
    let luma = (u32::from(bg.0) * 299 + u32::from(bg.1) * 587 + u32::from(bg.2) * 114) / 1000;
    let bar_bg = mix(bg, (0, 0, 0), if luma < 128 { 0.3 } else { 0.06 });
    ChromeColors {
        bar_bg,
        bar_fg: fg,
        bar_fg_dim: mix(fg, bar_bg, 0.45),
        tab_active_bg: bg,
        divider: mix(bg, fg, 0.25),
    }
}
