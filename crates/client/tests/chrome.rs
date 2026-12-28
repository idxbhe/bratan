use bratan_client::chrome::{
    Chrome, Hit, HitCtx, close_rect, gear_rect, hit, regions, sizes, tab_rects, title_rect,
    tooltip_for,
};
use bratan_proto::model::{Axis, Divider, Rect};

const CELL: (i32, i32) = (8, 16);

/// The chrome sizes the tests were written against: a 26 px bar, 8 px cell-like buttons.
const C: Chrome = Chrome {
    bar_h: 26,
    tab_max: 192,
    tab_min: 120,
    button: 16,
    gear: 24,
    close: 16,
    pad: 4,
    tab_radius: 6,
    tab_gap: 4,
};

fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn regions_reserve_titlebar_tabbar_sidebar() {
    let g = regions((1000, 600), CELL, Some(24), 26);
    assert_eq!(g.sidebar, Some(r(0, 0, 192, 600)));
    assert_eq!(g.tabbar, r(192, 0, 808, 26));
    assert_eq!(g.content, r(192, 26, 808, 574));
}

#[test]
fn no_sidebar_when_hidden() {
    let g = regions((1000, 600), CELL, None, 26);
    assert_eq!(g.sidebar, None);
    assert_eq!(g.tabbar, r(0, 0, 1000, 26));
    assert_eq!(g.content, r(0, 26, 1000, 574));
}

#[test]
fn content_never_negative_in_tiny_window() {
    for (w, h) in [(0, 0), (10, 10), (50, 20), (300, 5)] {
        let g = regions((w, h), CELL, Some(24), 26);
        for rect in [g.tabbar, g.content].into_iter().chain(g.sidebar) {
            assert!(
                rect.w >= 0 && rect.h >= 0 && rect.x >= 0 && rect.y >= 0,
                "{w}x{h}: {rect:?}"
            );
            assert!(
                rect.x + rect.w <= w.max(0) && rect.y + rect.h <= h.max(0),
                "{w}x{h}: {rect:?} outside"
            );
        }
    }
}

#[test]
fn tab_rects_fit_bar_with_new_tab_button() {
    let bar = r(0, 0, 800, 26);
    let (tabs, plus) = tab_rects(3, bar, &C, 0);
    assert_eq!(tabs.len(), 3);
    assert!(
        tabs.iter().all(|t| t.w == 24 * 8),
        "wide bars cap tabs at 24 cells"
    );
    assert_eq!(plus.x, 800 - C.button);
    let (tabs, plus) = tab_rects(40, bar, &C, 0);
    assert_eq!(tabs.len(), 6);
    assert!(tabs.iter().all(|t| t.w >= C.tab_min && t.w <= C.tab_max));
    assert!(plus.x + plus.w <= 800 && tabs.last().unwrap().x + tabs.last().unwrap().w <= plus.x);
    let (tabs, plus) = tab_rects(2, bar, &C, 140);
    assert!(
        plus.x + plus.w <= 800 - 140,
        "caption buttons keep their space: {tabs:?} {plus:?}"
    );
    let (none, plus) = tab_rects(0, bar, &C, 0);
    assert!(none.is_empty() && plus.x == 800 - C.button);
}

#[test]
fn crowded_tabs_keep_title_and_close_at_each_scale_and_width_limit() {
    use bratan_client::chrome::{sizes_with_tab_width, tab_parts};
    for dpi in [96, 120, 144, 192] {
        for width in [80, 120, 200, 400] {
            let c = sizes_with_tab_width(dpi, width);
            assert_eq!(c.tab_min, i32::from(width.min(120)) * dpi as i32 / 96);
            let bar = r(30, 0, 3 * c.tab_min + c.button + c.gear, c.bar_h);
            let (tabs, plus) = tab_rects(20, bar, &c, c.gear);
            assert_eq!(tabs.len(), 3);
            for t in tabs {
                assert_eq!(t.w, c.tab_min);
                let parts = tab_parts(t, &c, (c.pad, 2 * c.pad), true, false, None);
                assert!(parts.title.w >= 2 * c.pad);
                assert_eq!(parts.close.w, c.close);
                assert!(t.x + t.w <= plus.x);
            }
            let tiny = r(0, 0, c.button + 12, c.bar_h);
            let (tabs, plus) = tab_rects(10, tiny, &c, 0);
            assert_eq!(tabs, [r(0, 0, 12, c.bar_h)]);
            assert_eq!(plus.x, 12);
            assert!(tab_rects(10, tiny, &c, 12).0.is_empty());
        }
    }
}

static WS: [(u64, Rect); 1] = [(
    7,
    Rect {
        x: 0,
        y: 40,
        w: 192,
        h: 20,
    },
)];

fn ctx<'a>(
    g: &'a bratan_client::chrome::Regions,
    tabs: &'a [(u64, Rect)],
    panes: &'a [(u64, Rect)],
    divs: &'a [Divider],
) -> HitCtx<'a> {
    HitCtx {
        regions: g,
        tabs,
        new_tab: r(392, 0, 16, 26),
        workspaces: &WS,
        new_workspace: r(0, 560, 192, 20),
        agents: &[],
        sidebar_tabs: &[],
        panes,
        dividers: divs,
        settings_tab: None,
        gear: r(950, 0, 24, 26),
        chrome: &C,
    }
}

#[test]
fn hit_prefers_tab_close_over_tab() {
    let g = regions((1000, 600), CELL, Some(24), 26);
    let tabs = [(1, r(192, 0, 100, 26)), (2, r(292, 0, 100, 26))];
    let c = ctx(&g, &tabs, &[], &[]);
    assert_eq!(hit(&c, 200, 10), Hit::Tab(1));
    let close = close_rect(tabs[1].1, &C);
    assert_eq!(hit(&c, close.x + 2, 10), Hit::TabClose(2));
    assert_eq!(hit(&c, 310, 10), Hit::Tab(2));
    assert_eq!(hit(&c, 395, 10), Hit::NewTab, "new-tab button");
    assert_eq!(hit(&c, 900, 10), Hit::Bar);
}

#[test]
fn hit_divider_has_slop_of_three_px() {
    let g = regions((1000, 600), CELL, None, 26);
    let panes = [(1, r(0, 26, 499, 574)), (2, r(500, 26, 500, 574))];
    let divs = [Divider {
        path: vec![],
        axis: Axis::Horizontal,
        parent: r(0, 26, 1000, 574),
        line: r(499, 26, 1, 574),
    }];
    let c = ctx(&g, &[], &panes, &divs);
    assert_eq!(hit(&c, 499, 300), Hit::Divider(0));
    assert_eq!(hit(&c, 497, 300), Hit::Divider(0));
    assert_eq!(hit(&c, 502, 300), Hit::Divider(0));
    assert_eq!(hit(&c, 480, 300), Hit::Pane(1));
    assert_eq!(hit(&c, 520, 300), Hit::Pane(2));
}

#[test]
fn hit_pane_inside_content_and_sidebar_rows() {
    let g = regions((1000, 600), CELL, Some(24), 26);
    let panes = [(1, g.content)];
    let c = ctx(&g, &[], &panes, &[]);
    assert_eq!(hit(&c, 500, 300), Hit::Pane(1));
    assert_eq!(hit(&c, 10, 45), Hit::Workspace(7));
    assert_eq!(hit(&c, 10, 565), Hit::NewWorkspace);
    assert_eq!(hit(&c, 10, 300), Hit::Sidebar);
    assert_eq!(hit(&c, -5, 300), Hit::None);
}

#[test]
fn chrome_colors_follow_the_theme() {
    use bratan_client::chrome::{chrome_colors, mix};
    assert_eq!(mix((0, 0, 0), (200, 100, 50), 0.0), (0, 0, 0));
    assert_eq!(mix((0, 0, 0), (200, 100, 50), 1.0), (200, 100, 50));
    assert_eq!(mix((0, 0, 0), (200, 100, 50), 0.5), (100, 50, 25));
    let dark = chrome_colors((40, 44, 52), (255, 255, 255), (97, 175, 239));
    assert_eq!(
        dark.tab_active_bg,
        (40, 44, 52),
        "the active tab joins the content"
    );
    assert!(
        dark.bar_bg.0 < 40 && dark.bar_bg.1 < 44,
        "dark themes get a darker bar: {:?}",
        dark.bar_bg
    );
    assert_eq!(dark.bar_fg, (255, 255, 255));
    assert!(
        dark.bar_fg_dim.0 < 255 && dark.bar_fg_dim.0 > dark.bar_bg.0,
        "dim text sits between text and bar"
    );
    let light = chrome_colors((250, 250, 250), (20, 20, 20), (0, 90, 200));
    assert!(light.bar_bg.0 < 250, "{:?}", light.bar_bg);
}

#[test]
fn cursor_for_divider_is_resize() {
    use bratan_client::chrome::{Cursor, cursor_for};
    let vline = Divider {
        path: vec![],
        axis: Axis::Horizontal,
        parent: r(0, 26, 1000, 574),
        line: r(499, 26, 1, 574),
    };
    let hline = Divider {
        path: vec![],
        axis: Axis::Vertical,
        parent: r(0, 26, 1000, 574),
        line: r(0, 300, 1000, 1),
    };
    let divs = [vline, hline];
    assert_eq!(
        cursor_for(&Hit::Divider(0), &divs, false),
        Cursor::SizeWE,
        "side-by-side panes: drag left/right"
    );
    assert_eq!(
        cursor_for(&Hit::Divider(1), &divs, false),
        Cursor::SizeNS,
        "stacked panes: drag up/down"
    );
}

#[test]
fn cursor_over_tracking_pane_is_arrow() {
    use bratan_client::chrome::{Cursor, cursor_for};
    assert_eq!(cursor_for(&Hit::Pane(1), &[], false), Cursor::IBeam);
    assert_eq!(
        cursor_for(&Hit::Pane(1), &[], true),
        Cursor::Arrow,
        "the program owns the mouse"
    );
    assert_eq!(cursor_for(&Hit::Tab(10), &[], false), Cursor::Arrow);
    assert_eq!(cursor_for(&Hit::None, &[], false), Cursor::Arrow);
}

#[test]
fn tooltip_names_action_and_binding() {
    use bratan_client::chrome::tooltip_for;
    let binds = bratan_config::Config::default().keybinds;
    assert_eq!(
        tooltip_for(&Hit::NewTab, &binds).as_deref(),
        Some("New tab  Ctrl+Shift+T")
    );
    assert!(
        tooltip_for(&Hit::TabClose(3), &binds)
            .unwrap()
            .starts_with("Close tab")
    );
    assert!(
        tooltip_for(&Hit::NewWorkspace, &binds)
            .unwrap()
            .starts_with("New workspace")
    );
    assert_eq!(
        tooltip_for(&Hit::NewTab, &[]).as_deref(),
        Some("New tab"),
        "unbound: the name alone"
    );
}

#[test]
fn tooltip_follows_rebinding() {
    use bratan_client::chrome::tooltip_for;
    let mut binds = bratan_config::Config::default().keybinds;
    binds.retain(|k| k.action != bratan_config::Action::NewTab);
    binds.push(bratan_config::parse_keybind("ctrl+t=new_tab").unwrap());
    assert_eq!(
        tooltip_for(&Hit::NewTab, &binds).as_deref(),
        Some("New tab  Ctrl+T")
    );
}

#[test]
fn no_tooltip_for_panes_or_rows() {
    use bratan_client::chrome::tooltip_for;
    let binds = bratan_config::Config::default().keybinds;
    for h in [
        Hit::Pane(1),
        Hit::Tab(1),
        Hit::Workspace(1),
        Hit::Agent(1),
        Hit::SidebarTab(1),
        Hit::Divider(0),
        Hit::Bar,
        Hit::None,
    ] {
        assert_eq!(tooltip_for(&h, &binds), None, "{h:?}");
    }
}

#[test]
fn context_menu_copy_needs_selection() {
    use bratan_client::chrome::context_menu;
    use bratan_config::Action;
    let binds = bratan_config::Config::default().keybinds;
    let find = |m: &[bratan_client::chrome::MenuItem], a: Action| {
        m.iter().find(|i| i.action == Some(a)).unwrap().enabled
    };
    assert!(!find(&context_menu(false, &binds), Action::Copy));
    assert!(find(&context_menu(true, &binds), Action::Copy));
    assert!(find(&context_menu(false, &binds), Action::Paste));
}

#[test]
fn context_menu_labels_carry_keys() {
    use bratan_client::chrome::context_menu;
    let binds = bratan_config::Config::default().keybinds;
    let m = context_menu(true, &binds);
    assert!(m[0].label.ends_with("\tCtrl+Shift+C"), "{:?}", m[0].label);
    let unbound = context_menu(true, &[]);
    assert_eq!(unbound[0].label, "Copy", "no binding: no tab");
}

#[test]
fn context_menu_order_and_separators() {
    use bratan_client::chrome::context_menu;
    use bratan_config::Action::*;
    use bratan_proto::model::Dir;
    let actions: Vec<_> = context_menu(false, &[]).iter().map(|i| i.action).collect();
    assert_eq!(
        actions,
        vec![
            Some(Copy),
            Some(Paste),
            None,
            Some(NewSplit(Dir::Right)),
            Some(NewSplit(Dir::Down)),
            None,
            Some(NewTab),
            Some(CommandPalette),
            None,
            Some(CloseSurface),
        ]
    );
}

#[test]
fn gear_sits_left_of_the_captions_and_is_hit() {
    let bar = r(200, 0, 1000, 26);
    assert_eq!(gear_rect(bar, 138, &C), r(200 + 1000 - 138 - 24, 0, 24, 26));
    let g = regions((1000, 600), CELL, Some(24), 26);
    let c = ctx(&g, &[], &[], &[]);
    assert_eq!(hit(&c, 960, 10), Hit::Gear);
}

#[test]
fn gear_tooltip_names_the_binding() {
    let binds = bratan_config::Config::default().keybinds;
    assert_eq!(
        tooltip_for(&Hit::Gear, &binds).as_deref(),
        Some("Settings  Ctrl+,")
    );
}

#[test]
fn tab_contents_fit_at_every_width_and_dpi() {
    use bratan_client::chrome::{TabBadge, sizes_with_tab_width, tab_parts};
    for dpi in [96, 144, 192] {
        let c = sizes_with_tab_width(dpi, 256);
        assert_eq!(c.tab_max, 256 * dpi as i32 / 96);
        let cell = (c.pad, 2 * c.pad);
        for width in 0..=c.tab_max {
            let tab = r(37, 0, width, c.bar_h);
            for profile in [true, false] {
                for unread in [true, false] {
                    let parts = tab_parts(tab, &c, cell, profile, unread, Some("●"));
                    let mut edge = tab.x;
                    for rect in [
                        parts.profile,
                        Some(parts.title),
                        parts.badge.map(|(_, r)| r),
                        Some(parts.close),
                    ]
                    .into_iter()
                    .flatten()
                    .filter(|r| r.w > 0)
                    {
                        assert!(
                            rect.x >= edge && rect.x + rect.w <= tab.x + tab.w,
                            "{rect:?} in {tab:?} after {edge}"
                        );
                        edge = rect.x + rect.w;
                    }
                    if unread && width > 0 {
                        assert_eq!(parts.badge.unwrap().0, TabBadge::Bell);
                    }
                    if width == c.tab_max {
                        assert_eq!(parts.profile.is_some(), profile);
                        assert!(parts.title.w >= 2 * cell.0);
                        assert_eq!(parts.close.w, c.close);
                        if !unread {
                            assert_eq!(parts.badge.unwrap().0, TabBadge::Agent("●"));
                        }
                    }
                    if width <= c.close {
                        assert_eq!(parts.close.w, 0);
                    }
                }
            }
        }
    }
}

#[test]
fn title_stops_before_badge_and_close() {
    for width in 0..=200 {
        let tab = r(37, 0, width, 32);
        for badge in [0, 12] {
            let room = title_rect(tab, &C, badge);
            assert_eq!(room.x, tab.x + C.pad + C.tab_gap);
            assert!(
                room.w == 0 || room.x + room.w + badge + C.pad + C.tab_gap <= close_rect(tab, &C).x
            );
        }
    }
}

#[test]
fn plus_stays_against_reserved_controls() {
    for count in [0, 1, 40] {
        let (_, plus) = tab_rects(count, r(20, 0, 800, 26), &C, 140);
        assert_eq!(plus.x + plus.w, 680);
    }
}

#[test]
fn chrome_sizes_are_dpi_scaled_not_font_scaled() {
    let one = sizes(96);
    let two = sizes(192);
    assert_eq!(
        (one.bar_h, two.bar_h),
        (32, 64),
        "the tab bar follows the DPI only"
    );
    assert_eq!(
        (one.tab_max, two.tab_max),
        (200, 400),
        "so does the widest tab"
    );
    assert_eq!((one.gear, one.button, one.close), (36, 32, 24));
}

#[test]
fn settings_tab_hits_its_body_and_its_close_button() {
    let g = regions((1000, 600), CELL, None, 26);
    let tab = r(0, 0, 200, 26);
    let mut c = ctx(&g, &[], &[], &[]);
    c.settings_tab = Some(tab);
    assert_eq!(hit(&c, 60, 10), Hit::SettingsTab);
    assert_eq!(hit(&c, 200 - C.close + 2, 10), Hit::SettingsTabClose);
}
