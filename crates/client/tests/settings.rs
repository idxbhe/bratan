use std::time::Instant;

use bratan_client::settings::{Edit, RowState, SettingsHit, SettingsView, Sources};
use bratan_config::Config;
use bratan_config::edit::{Origin, Which};
use bratan_config::settings::{Page, all};
use bratan_proto::model::Rect;
use bratan_proto::{KeyAction, KeyCode, KeyEvent, Mods};

/// The content area under a 26 px tab bar, as `WindowView::settings_layout` passes it.
fn content(w: i32, h: i32) -> Rect {
    Rect {
        x: 0,
        y: 26,
        w,
        h: h - 26,
    }
}

fn rows() -> Vec<RowState> {
    all()
        .iter()
        .map(|_| RowState {
            origin: Origin::Default,
            warning: None,
        })
        .collect()
}

fn sources() -> Sources {
    Sources {
        themes: vec!["Dracula".into(), "Nord".into()],
        fonts: vec!["Cascadia Mono".into(), "Consolas".into()],
        profiles: vec!["pwsh".into()],
    }
}

fn view() -> SettingsView {
    SettingsView::new(sources(), rows())
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        mods: Mods(0),
        text: None,
        action: KeyAction::Press,
        composing: false,
        unshifted: None,
        win32: None,
    }
}

fn shift(code: KeyCode) -> KeyEvent {
    KeyEvent {
        mods: Mods(Mods::SHIFT),
        ..key(code)
    }
}

fn idx(k: &str) -> usize {
    all().iter().position(|s| s.key == k).unwrap()
}

/// Move the focus to `k` with Tab and ↓, as a user would.
fn focus(v: &mut SettingsView, k: &str) {
    let c = Config::default();
    let target = &all()[idx(k)];
    while v.page != target.page {
        v.key(&key(KeyCode::Tab), &c);
    }
    while v.focus != idx(k) {
        v.key(&key(KeyCode::ArrowDown), &c);
    }
}

fn set(key: &'static str, value: &str) -> Option<Edit> {
    Some(Edit::Set {
        key,
        value: value.into(),
        which: Which::Last,
    })
}

#[test]
fn tab_changes_page_and_wraps() {
    let mut v = view();
    let c = Config::default();
    assert_eq!(v.page, Page::Appearance);
    assert_eq!(v.focus, idx("theme"));
    v.key(&key(KeyCode::Tab), &c);
    assert_eq!(v.page, Page::Behaviour);
    assert_eq!(
        v.focus,
        idx("copy-on-select"),
        "a new page focuses its first row"
    );
    for _ in 1..bratan_config::settings::PAGES.len() {
        v.key(&key(KeyCode::Tab), &c);
    }
    assert_eq!(v.page, Page::Appearance);
    v.key(&shift(KeyCode::Tab), &c);
    assert_eq!(v.page, Page::Agents);
}

#[test]
fn repeated_values_append_without_resetting_other_entries() {
    let mut view = view();
    let config = Config::default();
    focus(&mut view, "palette");
    assert_eq!(view.key(&key(KeyCode::Delete), &config), None);
    view.key(&key(KeyCode::Enter), &config);
    view.text("2=#112233");
    assert_eq!(
        view.key(&key(KeyCode::Enter), &config),
        Some(Edit::Append {
            key: "palette",
            value: "2=#112233".into()
        })
    );
}

#[test]
fn arrows_move_rows_and_stop_at_ends() {
    let mut v = view();
    let c = Config::default();
    v.key(&key(KeyCode::ArrowUp), &c);
    assert_eq!(v.focus, idx("theme"));
    for _ in 0..20 {
        v.key(&key(KeyCode::ArrowDown), &c);
    }
    assert_eq!(v.focus, idx("font-feature"), "the last Appearance row");
}

#[test]
fn stepper_clamps() {
    let mut v = view();
    focus(&mut v, "font-size");
    let mut c = Config::default();
    assert_eq!(v.key(&key(KeyCode::ArrowRight), &c), set("font-size", "13"));
    c.font_size = 36.0;
    assert_eq!(v.key(&key(KeyCode::ArrowRight), &c), set("font-size", "36"));
    c.font_size = 50.0; // from the file, out of range
    assert_eq!(v.key(&key(KeyCode::ArrowLeft), &c), set("font-size", "36"));
}

#[test]
fn slider_steps_by_005() {
    let mut v = view();
    focus(&mut v, "background-opacity");
    let mut c = Config::default();
    assert_eq!(
        v.key(&key(KeyCode::ArrowLeft), &c),
        set("background-opacity", "0.95")
    );
    c.background_opacity = 0.30;
    assert_eq!(
        v.key(&key(KeyCode::ArrowLeft), &c),
        set("background-opacity", "0.30")
    );
}

#[test]
fn choice_wraps() {
    let mut v = view();
    focus(&mut v, "cursor-style");
    let mut c = Config {
        cursor_style: bratan_config::CursorStyle::BlockHollow,
        ..Config::default()
    };
    assert_eq!(
        v.key(&key(KeyCode::ArrowRight), &c),
        set("cursor-style", "block")
    );
    c.cursor_style = bratan_config::CursorStyle::Block;
    assert_eq!(
        v.key(&key(KeyCode::ArrowLeft), &c),
        set("cursor-style", "block_hollow")
    );
}

#[test]
fn space_toggles() {
    let mut v = view();
    focus(&mut v, "copy-on-select");
    assert_eq!(
        v.key(&key(KeyCode::Space), &Config::default()),
        set("copy-on-select", "true")
    );
}

#[test]
fn delete_resets() {
    let mut v = view();
    focus(&mut v, "font-size");
    assert_eq!(
        v.key(&key(KeyCode::Delete), &Config::default()),
        Some(Edit::Unset { key: "font-size" })
    );
    assert_eq!(
        v.click(&SettingsHit::Reset(idx("font-size")), &Config::default()),
        Some(Edit::Unset { key: "font-size" })
    );
}

#[test]
fn esc_closes_the_panel() {
    let mut v = view();
    assert_eq!(
        v.key(&key(KeyCode::Escape), &Config::default()),
        Some(Edit::Close)
    );
}

#[test]
fn list_filters_previews_and_commits() {
    let mut v = view();
    let c = Config::default();
    assert_eq!(v.key(&key(KeyCode::Enter), &c), None);
    assert_eq!(v.list().unwrap().items(), vec!["Dracula", "Nord"]);
    v.text("no");
    assert_eq!(v.list().unwrap().items(), vec!["Nord"]);
    v.text("\u{8}"); // control characters are not typed
    assert_eq!(v.list().unwrap().query, "no");
    v.key(&key(KeyCode::Backspace), &c);
    v.key(&key(KeyCode::Backspace), &c);
    assert_eq!(
        v.key(&key(KeyCode::ArrowDown), &c),
        Some(Edit::Preview {
            key: "theme",
            value: "Nord".into(),
            which: Which::Last
        })
    );
    assert_eq!(
        v.key(&key(KeyCode::ArrowUp), &c),
        Some(Edit::Preview {
            key: "theme",
            value: "Dracula".into(),
            which: Which::Last
        })
    );
    assert_eq!(v.key(&key(KeyCode::Enter), &c), set("theme", "Dracula"));
    assert!(v.list().is_none());
}

#[test]
fn list_opens_on_the_current_value() {
    let mut v = view();
    focus(&mut v, "font-family");
    let c = Config {
        font_family: vec!["Consolas".into()],
        ..Config::default()
    };
    v.key(&key(KeyCode::Enter), &c);
    assert_eq!(v.list().unwrap().selected, 1);
    assert_eq!(
        v.key(&key(KeyCode::Enter), &c),
        Some(Edit::Set {
            key: "font-family",
            value: "Consolas".into(),
            which: Which::First
        })
    );
}

#[test]
fn filtered_profile_list_follows_reload_and_keeps_the_highlighted_name() {
    let mut v = view();
    let c = Config::default();
    focus(&mut v, "default-profile");
    v.key(&key(KeyCode::Enter), &c);
    v.text("p");
    v.set_profiles(vec!["ps".into(), "cmd".into(), "pwsh".into()]);
    let list = v.list().unwrap();
    assert_eq!(list.items(), ["ps", "pwsh"]);
    assert_eq!(list.selected, 1);
    v.set_profiles(vec!["ps".into(), "cmd".into()]);
    assert_eq!(v.list().unwrap().selected, 0);
    assert_eq!(
        v.key(&key(KeyCode::Enter), &c),
        set("default-profile", "ps")
    );
}

#[test]
fn profiles_do_not_preview() {
    let mut v = view();
    focus(&mut v, "default-profile");
    let c = Config::default();
    v.key(&key(KeyCode::Enter), &c);
    assert_eq!(v.key(&key(KeyCode::ArrowDown), &c), None);
}

#[test]
fn list_esc_reverts() {
    let mut v = view();
    let c = Config::default();
    v.key(&key(KeyCode::Enter), &c);
    v.key(&key(KeyCode::ArrowDown), &c);
    assert_eq!(v.key(&key(KeyCode::Escape), &c), Some(Edit::Revert));
    assert!(v.list().is_none());
    assert_eq!(v.key(&key(KeyCode::Escape), &c), Some(Edit::Close));
    let mut v = view();
    v.key(&key(KeyCode::Enter), &c);
    assert_eq!(
        v.key(&key(KeyCode::Escape), &c),
        None,
        "nothing was previewed"
    );
    assert!(v.list().is_none());
}

#[test]
fn notify_all_off_writes_none() {
    let mut v = view();
    let mut c = Config::default();
    c.agent_notify.flash = false;
    c.agent_notify.badge = false;
    assert_eq!(
        v.click(&SettingsHit::Way(idx("agent-notify"), 0), &c),
        set("agent-notify", "none")
    );
    assert_eq!(
        v.click(&SettingsHit::Way(idx("agent-notify"), 3), &c),
        set("agent-notify", "toast,sound")
    );
}

#[test]
fn quiet_hours_rejects_equal_times() {
    let mut v = view();
    focus(&mut v, "agent-notify-quiet");
    let c = Config::default();
    v.key(&key(KeyCode::Enter), &c);
    let clear = |v: &mut SettingsView| {
        for _ in 0..5 {
            v.key(&key(KeyCode::Backspace), &c);
        }
    };
    clear(&mut v);
    v.text("22:00");
    assert_eq!(v.key(&key(KeyCode::Enter), &c), None);
    clear(&mut v);
    v.text("22:00x99"); // only digits and `:`, at most 5
    assert_eq!(v.time().unwrap().end, "22:00");
    assert_eq!(v.key(&key(KeyCode::Enter), &c), None);
    assert!(v.time().unwrap().invalid);
    clear(&mut v);
    v.text("07:00");
    assert_eq!(
        v.key(&key(KeyCode::Enter), &c),
        set("agent-notify-quiet", "22:00-07:00")
    );
    assert!(v.time().is_none());
}

#[test]
fn quiet_hours_space_switches_off() {
    let mut v = view();
    focus(&mut v, "agent-notify-quiet");
    let mut c = Config::default();
    c.agent_notify.quiet = Some((22 * 60, 7 * 60));
    assert_eq!(
        v.key(&key(KeyCode::Space), &c),
        Some(Edit::Unset {
            key: "agent-notify-quiet"
        })
    );
    c.agent_notify.quiet = None;
    assert_eq!(v.key(&key(KeyCode::Space), &c), None);
    assert_eq!(
        v.time().map(|t| (t.start.as_str(), t.end.as_str())),
        Some(("22:00", "07:00"))
    );
}

#[test]
fn read_only_row_gives_no_edit() {
    let mut rows = rows();
    rows[idx("font-size")].origin = Origin::Included {
        file: "inc".into(),
        line: 1,
    };
    let mut v = SettingsView::new(sources(), rows);
    focus(&mut v, "font-size");
    let c = Config::default();
    for k in [
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::Space,
        KeyCode::Delete,
        KeyCode::Enter,
    ] {
        assert_eq!(v.key(&key(k), &c), None, "{k:?}");
    }
    assert_eq!(v.click(&SettingsHit::Inc(idx("font-size")), &c), None);
    assert_eq!(v.click(&SettingsHit::Reset(idx("font-size")), &c), None);
    assert_eq!(
        v.click(&SettingsHit::Row(idx("font-size")), &c),
        Some(Edit::OpenFile(Some("inc".into()))),
        "Open shows the file it is set in"
    );
}

#[test]
fn layout_fits_small_window() {
    let mut v = view();
    for client in [(1600, 900), (500, 300), (200, 120)] {
        let area = content(client.0, client.1);
        let l = v.layout(area, (8, 16));
        assert_eq!(l.panel, area, "the page fills the content area");
        for r in l.targets.iter().map(|(_, r)| r).chain([&l.panel]) {
            assert!(
                r.w >= 0
                    && r.h >= 0
                    && r.x >= area.x
                    && r.y >= area.y
                    && r.x + r.w <= area.x + area.w
                    && r.y + r.h <= area.y + area.h,
                "{client:?} {r:?}"
            );
        }
        assert!(!l.rows.is_empty(), "{client:?}");
    }
    // The focused row stays on screen.
    focus(&mut v, "unfocused-split-opacity");
    let l = v.layout(content(200, 120), (8, 16));
    assert!(
        l.rows
            .iter()
            .any(|(i, _)| *i == idx("unfocused-split-opacity"))
    );
}

#[test]
fn category_labels_and_focused_rows_keep_their_inset_across_scales() {
    use bratan_client::settings::{INDICATOR_WIDTH, label_rect};
    use bratan_config::settings::PAGES;

    let cfg = Config::default();
    for cw in [8, 10, 12, 16] {
        let mut v = view();
        for width in [120 * cw, 42 * cw] {
            let (panel, cell) = (content(width, 70 * cw), (cw, 2 * cw));
            let initial = v.layout(panel, cell);
            assert_eq!(initial.pages.len(), PAGES.len());
            assert!(initial.divider.x < width * 2 / 5);
            if width == 120 * cw {
                assert!(initial.divider.x > 21 * cw);
            }
            for &(page, rect) in &initial.pages {
                let label = label_rect(rect, cw);
                assert_eq!(label.x, rect.x + INDICATOR_WIDTH + cw);
                assert!(label.w >= page.label().len() as i32 * cw, "{page:?}");
                let hit = SettingsView::hit(&initial, label.x, label.y + label.h / 2).unwrap();
                assert_eq!(hit, SettingsHit::Page(page));
                assert_eq!(v.click(&hit, &cfg), None);
                assert_eq!(v.page, page);
                let selected = v.layout(panel, cell);
                assert_eq!(selected.pages, initial.pages);
                let (i, r) = selected.rows[0];
                let before = v.row_parts(i, r, cw);
                assert_eq!(before.label.x, r.x + INDICATOR_WIDTH + cw);
                assert!(before.label.w > 0 && before.value.w > 0);
                v.key(&key(KeyCode::ArrowDown), &cfg);
                assert_eq!(v.row_parts(i, r, cw).label, before.label);
                v.key(&key(KeyCode::Tab), &cfg);
                v.key(&shift(KeyCode::Tab), &cfg);
                assert_eq!(v.page, page);
            }
        }
    }
}

#[test]
fn divider_padding_and_row_parts_stay_aligned() {
    let mut states = rows();
    let i = idx("font-size");
    states[i].warning = Some("Invalid size".into());
    let v = SettingsView::new(sources(), states);
    for (width, cw) in [(1200, 8), (500, 12), (200, 8), (160, 16)] {
        let area = Rect {
            x: 95,
            ..content(width, 500)
        };
        let l = v.layout(area, (cw, cw * 2));
        let r = l.rows.iter().find(|(j, _)| *j == i).unwrap().1;
        let parts = v.row_parts(i, r, cw);
        let mark = parts.warning.unwrap();
        assert!(
            l.pages
                .iter()
                .all(|(_, page)| page.x + page.w <= l.divider.x)
        );
        assert!(l.divider.x + l.divider.w < r.x);
        assert_eq!(l.open_file.x, r.x);
        assert!(l.rows.iter().all(|(_, row)| row.x == r.x));
        assert_eq!(
            SettingsView::hit(&l, r.x - 1, r.y),
            Some(SettingsHit::Panel)
        );
        assert_eq!(SettingsView::hit(&l, r.x, r.y), Some(SettingsHit::Row(i)));
        assert!(r.x <= parts.label.x && parts.label.x + parts.label.w <= mark.x);
        assert!(mark.x + mark.w <= parts.control.x);
        assert_eq!(parts.control.x + parts.control.w, parts.reset.x);
        assert_eq!(parts.reset.x + parts.reset.w, r.x + r.w);
        for (x, hit) in [
            (mark.x, SettingsHit::Row(i)),
            (parts.control.x, SettingsHit::Dec(i)),
            (parts.reset.x - 1, SettingsHit::Inc(i)),
            (parts.reset.x, SettingsHit::Reset(i)),
        ] {
            assert_eq!(SettingsView::hit(&l, x, r.y), Some(hit), "{width}");
        }
    }
}

#[test]
fn all_visible_row_targets_provide_help() {
    let mut v = view();
    for page in bratan_config::settings::PAGES {
        v.click(&SettingsHit::Page(page), &Config::default());
        for (hit, _) in v.layout(content(1200, 900), (8, 16)).targets {
            if hit == SettingsHit::DefaultTerminal {
                assert_eq!(page, Page::Behaviour);
                assert_eq!(v.tooltip(hit).as_deref(), Some(v.default_terminal.help()));
                continue;
            }
            assert_eq!(
                v.tooltip(hit).as_deref(),
                hit.row().map(|i| all()[i].description),
                "{hit:?}"
            );
        }
    }
}

#[test]
fn default_terminal_is_a_windows_action_outside_the_config_rows() {
    let mut v = view();
    let cfg = Config::default();
    assert!(
        v.layout(content(900, 640), (8, 16))
            .default_terminal
            .is_none()
    );
    v.click(&SettingsHit::Page(Page::Behaviour), &cfg);
    for width in [450, 1200] {
        let l = v.layout(content(width, 300), (8, 16));
        let r = l.default_terminal.unwrap();
        assert!(l.rows.iter().all(|(_, row)| row.y + row.h <= r.y));
        assert!(r.y + r.h <= l.open_file.y);
        let hit = SettingsView::hit(&l, r.x + 1, r.y + 1).unwrap();
        assert_eq!(v.click(&hit, &cfg), Some(Edit::DefaultTerminal));
    }
}

#[test]
fn tooltip_toggle_uses_the_normal_settings_edit_path() {
    let mut v = view();
    focus(&mut v, "tooltips");
    let mut config = Config::default();
    assert_eq!(v.page, Page::Behaviour);
    assert_eq!(
        v.click(&SettingsHit::Row(v.focus), &config),
        set("tooltips", "false")
    );
    config.tooltips = false;
    assert_eq!(
        v.key(&key(KeyCode::Space), &config),
        set("tooltips", "true")
    );
}

#[test]
fn target_capacity_matches_visible_controls() {
    let mut row_states = rows();
    row_states[idx("font-size")].origin = Origin::Included {
        file: "inc".into(),
        line: 1,
    };
    let mut v = SettingsView::new(sources(), row_states);
    let cfg = Config::default();
    for page in bratan_config::settings::PAGES {
        v.click(&SettingsHit::Page(page), &cfg);
        for height in [120, 600] {
            let layout = v.layout(content(900, height), (9, 18));
            assert_eq!(layout.targets.capacity(), layout.targets.len(), "{page:?}");
        }
    }
}

#[test]
fn last_dropdown_item_can_be_clicked_in_both_directions() {
    let choices: Vec<_> = (0..10).map(|i| format!("Choice {i}")).collect();
    let mut v = SettingsView::new(
        Sources {
            themes: choices.clone(),
            fonts: choices,
            ..Sources::default()
        },
        rows(),
    );
    let cfg = Config::default();
    let closed = v.layout(content(900, 600), (9, 18));
    assert_eq!(closed.targets.capacity(), closed.targets.len());

    for (setting, height, upward) in [("theme", 600, false), ("ui-font-family", 186, true)] {
        focus(&mut v, setting);
        v.key(&key(KeyCode::Enter), &cfg);
        for _ in 0..9 {
            v.key(&key(KeyCode::ArrowDown), &cfg);
        }
        let layout = v.layout(content(900, height), (9, 18));
        assert_eq!(layout.targets.capacity(), layout.targets.len());
        let popup = layout.list.as_ref().unwrap();
        let (dropdown, items) = (popup.bounds, &popup.items);
        assert_eq!(popup.upward, upward);
        let row = layout.rows.iter().find(|(i, _)| *i == v.focus).unwrap().1;
        if upward {
            assert_eq!(dropdown.y + dropdown.h, row.y);
        } else {
            assert_eq!(dropdown.y, row.y + row.h);
            assert_eq!(items.len(), 10);
            assert_eq!(layout.targets.len(), closed.targets.len() + items.len() + 1);
        }

        let &(last, rect) = items.last().unwrap();
        assert_eq!(last, 9);
        let hit = SettingsView::hit(&layout, rect.x + rect.w / 2, rect.y + rect.h / 2).unwrap();
        assert_eq!(hit, SettingsHit::ListItem(9));
        assert_eq!(
            v.click(&hit, &cfg),
            Some(Edit::Set {
                key: setting,
                value: "Choice 9".into(),
                which: all()[idx(setting)].which,
            })
        );
    }
}

#[test]
fn arrow_buttons_share_keyboard_steps_and_leave_read_only_rows_alone() {
    let cfg = Config {
        cursor_style: bratan_config::CursorStyle::Block,
        font_size: 36.0,
        background_opacity: 0.30,
        ..Config::default()
    };
    for name in [
        "cursor-style",
        "font-size",
        "background-opacity",
        "copy-on-select",
    ] {
        let i = idx(name);
        let mut v = view();
        focus(&mut v, name);
        for (cw, width) in [(8, 900), (12, 500), (16, 200)] {
            let l = v.layout(content(width, 900), (cw, cw * 2));
            let row = l.rows.iter().find(|(index, _)| *index == i).unwrap().1;
            let parts = v.row_parts(i, row, cw);
            let (left, right) = parts.arrows.unwrap();
            assert_eq!(left.x + left.w, parts.value.x);
            assert_eq!(parts.value.x + parts.value.w, right.x);
            assert_eq!(right.x + right.w, parts.reset.x);
            for (r, expected, keycode) in [
                (left, SettingsHit::Dec(i), KeyCode::ArrowLeft),
                (right, SettingsHit::Inc(i), KeyCode::ArrowRight),
            ] {
                let hit = SettingsView::hit(&l, r.x + r.w / 2, r.y + r.h / 2).unwrap();
                assert_eq!(hit, expected);
                let edit = v.key(&key(keycode), &cfg);
                assert!(edit.is_some());
                assert_eq!(v.click(&hit, &cfg), edit, "{name}");
            }
        }
        let mut states = rows();
        states[i].origin = Origin::Included {
            file: "other".into(),
            line: 1,
        };
        v.set_rows(states);
        let l = v.layout(content(900, 900), (8, 16));
        let r = l.rows.iter().find(|(index, _)| *index == i).unwrap().1;
        assert!(v.row_parts(i, r, 8).arrows.is_none());
        for hit in [SettingsHit::Dec(i), SettingsHit::Inc(i)] {
            assert!(!l.targets.iter().any(|(h, _)| *h == hit));
            assert_eq!(v.click(&hit, &cfg), None);
        }
        assert_eq!(v.key(&key(KeyCode::ArrowLeft), &cfg), None);
        assert_eq!(v.key(&key(KeyCode::ArrowRight), &cfg), None);
    }
}

#[test]
fn paste_warning_mouse_and_keyboard_edits_survive_reopening_the_config() {
    use bratan_config::edit;

    let dir = std::env::temp_dir().join(format!("bratan-warning-{}", std::process::id()));
    let path = dir.join("config");
    let mut cfg = Config::default();
    assert!(cfg.paste_warning);
    for expected in [false, true] {
        let mut v = view();
        focus(&mut v, "paste-warning");
        let change = if expected {
            v.key(&key(KeyCode::ArrowRight), &cfg)
        } else {
            let layout = v.layout(content(800, 600), (8, 16));
            let (_, r) = layout.rows.iter().find(|(i, _)| *i == v.focus).unwrap();
            let value = v.row_parts(v.focus, *r, 8).value;
            let hit = SettingsView::hit(&layout, value.x + value.w / 2, value.y + value.h / 2);
            v.click(&hit.unwrap(), &cfg)
        };
        let Some(Edit::Set { key, value, which }) = change else {
            panic!("expected a config edit");
        };
        assert_eq!(key, "paste-warning");
        edit::write(&path, |src| edit::set(src, key, &value, which)).unwrap();
        let (loaded, diagnostics) = bratan_config::load(&path, &dir);
        assert!(diagnostics.is_empty());
        assert_eq!(loaded.paste_warning, expected);
        cfg = loaded;
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(dir.join("config.bratan.lock")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn both_toggle_arrows_flip_either_value_and_the_center_still_toggles() {
    let mut v = view();
    focus(&mut v, "copy-on-select");
    let i = v.focus;
    for cw in [8, 10, 12, 16] {
        let l = v.layout(content(32 * cw, 60 * cw), (cw, cw * 2));
        let (_, r) = l.rows[0];
        let parts = v.row_parts(i, r, cw);
        let (left, right) = parts.arrows.unwrap();
        assert!(left.w >= cw && right.w >= cw && parts.value.w >= 5 * cw);
        for (rect, hit, code) in [
            (left, SettingsHit::Dec(i), KeyCode::ArrowLeft),
            (parts.value, SettingsHit::Row(i), KeyCode::Space),
            (right, SettingsHit::Inc(i), KeyCode::ArrowRight),
        ] {
            let actual = SettingsView::hit(&l, rect.x + rect.w / 2, rect.y + rect.h / 2);
            assert_eq!(actual, Some(hit));
            for current in [true, false] {
                let cfg = Config {
                    copy_on_select: current,
                    ..Config::default()
                };
                let expected = set("copy-on-select", if current { "false" } else { "true" });
                assert_eq!(v.click(&hit, &cfg), expected);
                assert_eq!(v.key(&key(code), &cfg), expected);
            }
        }
    }
}

fn long_lists() -> SettingsView {
    let choices: Vec<_> = (0..32).map(|i| format!("Choice {i:02}")).collect();
    SettingsView::new(
        Sources {
            themes: choices.clone(),
            fonts: choices,
            ..Sources::default()
        },
        rows(),
    )
}

#[test]
fn precision_wheel_only_scrolls_the_list_and_click_commits_the_last_visible_name() {
    let mut v = long_lists();
    let cfg = Config {
        theme: Some("Choice 00".into()),
        ..Config::default()
    };
    let now = Instant::now();
    for (name, height, upward) in [("theme", 600, false), ("ui-font-family", 186, true)] {
        focus(&mut v, name);
        let area = content(900, height);
        let layout = |v: &SettingsView| v.layout(area, (9, 18));
        let before = layout(&v);
        let current = (all()[idx(name)].get)(&cfg);
        v.key(&key(KeyCode::Enter), &cfg);
        let popup = layout(&v).list.unwrap();
        assert_eq!(popup.upward, upward);
        let top = popup.thumb.unwrap();
        assert_eq!(top.y, popup.bounds.y + 4);
        assert!(v.list().unwrap().scrollbar_until().is_none());
        v.list_wheel(120, now);
        for _ in 0..3 {
            v.list_wheel(-30, now);
            assert_eq!(layout(&v).list.unwrap().items[0].0, 0);
        }
        v.list_wheel(-30, now);
        assert_eq!(layout(&v).list.unwrap().items[0].0, 1);
        v.list_wheel(-12000, now);
        v.list_wheel(-120, now);
        let l = layout(&v);
        assert_eq!(v.focus, idx(name));
        assert_eq!(l.rows, before.rows);
        assert_eq!(l.scrollbar, before.scrollbar);
        assert_eq!(v.list().unwrap().current, current);
        let popup = l.list.as_ref().unwrap();
        let thumb = popup.thumb.unwrap();
        assert!(thumb.y > top.y);
        assert_eq!(thumb.y + thumb.h, popup.bounds.y + popup.bounds.h - 4);
        assert_eq!(
            SettingsView::hit(&l, thumb.x, thumb.y),
            Some(SettingsHit::List)
        );
        let &(last, r) = popup.items.last().unwrap();
        assert_eq!(last, 31);
        let hit = SettingsView::hit(&l, r.x + 5, r.y + r.h / 2).unwrap();
        assert_eq!(v.click(&hit, &cfg), set(name, "Choice 31"));
        assert!(v.list().is_none());
        assert!(layout(&v).list.is_none());
        assert_eq!(v.click(&hit, &cfg), None, "closing items are inert");
    }
}

#[test]
fn keyboard_tracks_filtered_results_and_keeps_the_saved_marker_during_previews() {
    let mut v = long_lists();
    let cfg = Config {
        theme: Some("Choice 12".into()),
        ..Config::default()
    };
    for (name, height) in [("theme", 215), ("ui-font-family", 186)] {
        let popup = |v: &SettingsView| v.layout(content(900, height), (9, 18)).list.unwrap();
        focus(&mut v, name);
        v.key(&key(KeyCode::Enter), &cfg);
        let saved = (all()[idx(name)].get)(&cfg);
        assert!(
            popup(&v)
                .items
                .iter()
                .any(|(i, _)| *i == v.list().unwrap().selected)
        );
        v.list_wheel(-12000, Instant::now());
        v.text("choice 1");
        let filtered = popup(&v);
        assert_eq!(filtered.items[0].0, 0);
        assert_eq!(v.list().unwrap().item(0), Some("Choice 10"));
        let top = filtered.thumb.unwrap();
        let count = v.list().unwrap().items().len();
        for index in 1..count {
            let change = v.key(&key(KeyCode::ArrowDown), &cfg);
            assert!(matches!(change, Some(Edit::Preview { .. })));
            assert!(popup(&v).items.iter().any(|(i, _)| *i == index));
            assert_eq!(v.list().unwrap().current, saved);
        }
        assert!(popup(&v).thumb.unwrap().y > top.y);
        assert!(v.list().unwrap().scrollbar_until().is_some());
        assert_eq!(v.key(&key(KeyCode::ArrowDown), &cfg), None);
        v.key(&key(KeyCode::Home), &cfg);
        assert_eq!(popup(&v).thumb.unwrap(), top);
        v.key(&key(KeyCode::End), &cfg);
        // Fuzzy matches include 01, 21 and 31 after the contiguous 10–19.
        assert_eq!(v.key(&key(KeyCode::Enter), &cfg), set(name, "Choice 31"));
    }
}

#[test]
fn animated_list_tracks_the_control_and_filtered_wheel_hits_the_visible_result() {
    let cfg = Config::default();
    for (name, height, direction) in [("theme", 215, -1), ("ui-font-family", 186, 1)] {
        let mut v = long_lists();
        focus(&mut v, name);
        let layout = |v: &SettingsView| v.layout(content(900, height), (9, 18));
        v.key(&key(KeyCode::Enter), &cfg);
        v.text("choice 2");
        let drop = layout(&v).list.unwrap();
        v.list_offset = 6;
        let l = layout(&v);
        let animated = l.list.unwrap();
        assert_eq!(animated.bounds.y, drop.bounds.y + 6 * direction);
        v.list_wheel(-12000, Instant::now());
        let l = layout(&v);
        let &(last, item) = l.list.as_ref().unwrap().items.last().unwrap();
        assert_eq!(last + 1, v.list().unwrap().items().len());
        let hit = SettingsView::hit(&l, item.x + 5, item.y + 2).unwrap();
        assert_eq!(hit, SettingsHit::ListItem(last));
        assert_eq!(v.click(&hit, &cfg), set(name, "Choice 12"));
    }
}

#[test]
fn empty_dropdown_blocks_the_page_and_search_resets_the_wheel_remainder() {
    let cfg = Config::default();
    let mut v = long_lists();
    let layout = |v: &SettingsView| v.layout(content(900, 400), (9, 18));
    v.key(&key(KeyCode::Enter), &cfg);
    assert!(layout(&v).list.is_some());
    v.list_wheel(-90, Instant::now());
    v.text("z");
    let l = layout(&v);
    let empty = l.list.as_ref().unwrap();
    assert!(empty.items.is_empty() && empty.thumb.is_none());
    let hit = SettingsView::hit(&l, empty.bounds.x + 5, empty.bounds.y + 5).unwrap();
    assert_eq!(hit, SettingsHit::List);
    assert_eq!(v.click(&hit, &cfg), None);
    v.list_wheel(-120, Instant::now());
    assert_eq!(v.key(&key(KeyCode::ArrowDown), &cfg), None);
    assert!(v.list().unwrap().scrollbar_until().is_none());
    v.key(&key(KeyCode::Backspace), &cfg);
    assert_eq!(layout(&v).list.unwrap().items[0].0, 0);
    v.list_wheel(-30, Instant::now());
    assert_eq!(layout(&v).list.unwrap().items[0].0, 0);
    assert_eq!(v.click(&SettingsHit::Panel, &cfg), None);
    assert!(v.list().is_none());
    v.key(&key(KeyCode::Enter), &cfg);
    assert!(v.closing_list().is_none());
    v.key(&key(KeyCode::ArrowDown), &cfg);
    assert_eq!(v.click(&SettingsHit::Panel, &cfg), Some(Edit::Revert));
    let mut empty = SettingsView::new(Sources::default(), rows());
    empty.key(&key(KeyCode::Enter), &cfg);
    assert!(layout(&empty).list.unwrap().items.is_empty());
    assert!(empty.layout(content(500, 65), (9, 18)).list.is_none());
    assert_eq!(empty.key(&key(KeyCode::Enter), &cfg), None);
    assert!(empty.list().is_none());
}

#[test]
fn hit_finds_controls() {
    let v = view();
    let l = v.layout(content(1600, 900), (8, 16));
    let (h, r) = &l.targets[0];
    assert_eq!(SettingsView::hit(&l, r.x + 1, r.y + 1).as_ref(), Some(h));
    assert_eq!(
        SettingsView::hit(&l, l.panel.x + l.panel.w - 1, l.panel.y + 1),
        Some(SettingsHit::Panel)
    );
    assert_eq!(SettingsView::hit(&l, 0, 0), None);
    assert!(l.targets.iter().any(|(h, _)| *h == SettingsHit::OpenFile));
    assert!(
        l.targets
            .iter()
            .any(|(h, _)| *h == SettingsHit::Inc(idx("font-size")))
    );
}

#[test]
fn page_click_switches_and_wheel_moves_focus() {
    let mut v = view();
    let c = Config::default();
    assert_eq!(v.click(&SettingsHit::Page(Page::Agents), &c), None);
    assert_eq!((v.page, v.focus), (Page::Agents, idx("agent-notify")));
    v.scroll(2);
    assert_eq!(v.focus, idx("agent-notify-quiet"));
    v.scroll(-9);
    assert_eq!(v.focus, idx("agent-notify"));
}

#[test]
fn control_text_shows_values() {
    use bratan_client::settings::control_text;
    let s = |k: &str| &all()[idx(k)];
    assert_eq!(control_text(s("font-size"), "12", None), "12");
    assert_eq!(control_text(s("close-on-exit"), "never", None), "keep open");
    assert_eq!(control_text(s("copy-on-select"), "true", None), "● on");
    assert_eq!(control_text(s("theme"), "", None), "(default)");
    assert_eq!(
        control_text(s("agent-notify"), "toast,sound", None),
        "■toast□flash□badge■sound"
    );
    assert_eq!(
        control_text(s("agent-notify-quiet"), "22:00-07:00", None),
        "22:00 – 07:00"
    );
    assert_eq!(control_text(s("agent-notify-quiet"), "", None), "○ off");
}

#[test]
fn leaving_a_previewed_list_reverts() {
    let c = Config::default();
    // Enter with a query that matches nothing.
    let mut v = view();
    v.key(&key(KeyCode::Enter), &c);
    v.key(&key(KeyCode::ArrowDown), &c);
    v.text("zzz");
    assert_eq!(v.key(&key(KeyCode::Enter), &c), Some(Edit::Revert));
    assert!(v.list().is_none());
    // A click elsewhere: a page tab, or another row.
    for hit in [
        SettingsHit::Page(Page::Agents),
        SettingsHit::Row(idx("font-size")),
    ] {
        let mut v = view();
        v.key(&key(KeyCode::Enter), &c);
        v.key(&key(KeyCode::ArrowDown), &c);
        assert_eq!(v.click(&hit, &c), Some(Edit::Revert), "{hit:?}");
        assert!(v.list().is_none());
    }
}

#[test]
fn text_rows_are_typed_inline() {
    let mut v = view();
    let c = Config::default();
    focus(&mut v, "background");
    assert_eq!(
        v.key(&key(KeyCode::Enter), &c),
        None,
        "Enter opens the field"
    );
    let t = v.text_edit().expect("a text field is open");
    assert_eq!(
        t.value,
        (all()[t.row].get)(&c),
        "it starts with the value in effect"
    );
    for _ in 0..12 {
        v.key(&key(KeyCode::Backspace), &c);
    }
    v.text("#112233");
    assert_eq!(
        v.key(&key(KeyCode::Enter), &c),
        set("background", "#112233")
    );
    assert!(v.text_edit().is_none(), "Enter closes the field");

    focus(&mut v, "command");
    v.key(&key(KeyCode::Enter), &c);
    v.text("pwsh.exe");
    assert_eq!(
        v.key(&key(KeyCode::Escape), &c),
        None,
        "Esc cancels without writing"
    );
    assert!(v.text_edit().is_none());
}
