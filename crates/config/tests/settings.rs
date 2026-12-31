use std::path::{Path, PathBuf};

use bratan_config::edit::set;
use bratan_config::settings::{Kind, Page, all, on_page};
use bratan_config::{Config, parse_str};

fn themes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes")
}

/// Values each control can write.
fn samples(kind: &Kind) -> Vec<String> {
    match kind {
        Kind::Toggle => vec!["true".into(), "false".into()],
        Kind::Choice(cs) => cs.iter().map(|(v, _)| v.to_string()).collect(),
        Kind::Stepper { min, max } => vec![min.to_string(), max.to_string()],
        Kind::Slider { min, max, .. } => vec![format!("{min:.2}"), format!("{max:.2}")],
        Kind::NotifySet => vec![
            "toast,sound".into(),
            "none".into(),
            "toast,flash,badge,sound".into(),
        ],
        Kind::QuietHours => vec!["22:00-07:30".into()],
        Kind::List(_) | Kind::Text | Kind::Add(_) => vec![],
    }
}

#[test]
fn every_value_round_trips_through_the_parser() {
    for s in all() {
        for v in samples(&s.kind) {
            let (c, d) = parse_str(&set("", s.key, &v, s.which), Path::new("config"), &themes());
            assert!(d.is_empty(), "{} = {v}: {d:?}", s.key);
            assert_eq!((s.get)(&c), v, "{}", s.key);
        }
    }
}

#[test]
fn list_values_round_trip() {
    let theme = std::fs::read_dir(themes())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name()
        .into_string()
        .unwrap();
    for (key, v) in [
        ("theme", theme.as_str()),
        ("font-family", "Consolas"),
        ("ui-font-family", "Consolas"),
        ("default-profile", "pwsh"),
    ] {
        let s = all().iter().find(|s| s.key == key).unwrap();
        let (c, d) = parse_str(&set("", key, v, s.which), Path::new("config"), &themes());
        assert!(d.is_empty(), "{key}: {d:?}");
        assert_eq!((s.get)(&c), v, "{key}");
    }
}

#[test]
fn defaults_get_what_the_parser_defaults_to() {
    let c = Config::default();
    for s in all() {
        let v = (s.get)(&c);
        let (c2, d) = parse_str(&set("", s.key, &v, s.which), Path::new("config"), &themes());
        assert!(d.is_empty(), "{} = {v}: {d:?}", s.key);
        assert_eq!((s.get)(&c2), v, "{}", s.key);
    }
}

#[test]
fn every_setting_has_help() {
    for s in all() {
        assert!(!s.description.trim().is_empty(), "{}", s.key);
        assert_ne!(s.label, s.description, "{}", s.key);
    }
}

#[test]
fn pages_hold_the_spec_rows() {
    assert_eq!(all().len(), 62);
    for page in bratan_config::settings::PAGES {
        assert!(!on_page(page).is_empty());
    }
    assert_eq!(on_page(Page::Animations).len(), 5);
    let smooth = all().iter().find(|s| s.key == "smooth-scroll").unwrap();
    assert_eq!(smooth.page, Page::Animations);
    assert_eq!(smooth.kind, Kind::Toggle);
    assert!(Config::default().smooth_scroll);
    assert_eq!(all()[on_page(Page::Agents)[0]].key, "agent-notify");
}

#[test]
fn paste_warning_defaults_on_and_survives_settings_edits() {
    let setting = all().iter().find(|s| s.key == "paste-warning").unwrap();
    assert_eq!(setting.page, Page::Behaviour);
    assert_eq!(setting.kind, Kind::Toggle);
    let parse = |s: &str| parse_str(s, Path::new("config"), &themes());
    let mut saved = String::from("copy-on-select = true\n");
    assert!(parse(&saved).0.paste_warning);
    for value in [false, true, false] {
        saved = set(&saved, setting.key, &value.to_string(), setting.which);
        let (cfg, diagnostics) = parse(&saved);
        assert!(diagnostics.is_empty());
        assert!(cfg.copy_on_select);
        assert_eq!(cfg.paste_warning, value);
    }
    assert!(
        parse("paste-warning = false\npaste-warning =\n")
            .0
            .paste_warning
    );
    let (cfg, diagnostics) = parse("paste-warning = invalid\n");
    assert_eq!(diagnostics.len(), 1);
    assert!(cfg.paste_warning);
}

#[test]
fn tab_settings_validate_clamp_and_reset() {
    let parse = |s: &str| parse_str(s, Path::new("config"), &themes());
    for (width, expected) in [(0, 80), (80, 80), (251, 251), (400, 400), (600, 400)] {
        let (c, d) = parse(&format!("tab-width = {width}\ntab-profile-icons = false\n"));
        assert!(d.is_empty());
        assert_eq!((c.tab_width, c.tab_profile_icons), (expected, false));
    }
    let (c, d) =
        parse("tab-width = 80\ntab-width =\ntab-profile-icons = false\ntab-profile-icons =\n");
    assert!(d.is_empty());
    assert_eq!((c.tab_width, c.tab_profile_icons), (200, true));
    let (c, d) = parse("tab-width = 9.5\ntab-profile-icons = invalid\n");
    assert_eq!(d.len(), 2);
    assert_eq!((c.tab_width, c.tab_profile_icons), (200, true));
}

#[test]
fn quick_terminal_rows() {
    let row = |k: &str| {
        all()
            .iter()
            .find(|s| s.key == k)
            .unwrap_or_else(|| panic!("no row {k}"))
    };
    assert_eq!(
        row("quick-terminal-position").kind,
        Kind::Choice(&[("top", "Top"), ("bottom", "Bottom")])
    );
    assert_eq!(row("quick-terminal-autohide").kind, Kind::Toggle);
    assert_eq!(row("quick-terminal").kind, Kind::Toggle);
}

#[test]
fn ui_family_keeps_terminal_fallbacks() {
    let (c, d) = parse_str(
        "font-family = Consolas\nui-font-family = Cascadia Mono",
        Path::new("config"),
        &themes(),
    );
    assert!(d.is_empty());
    assert_eq!(c.ui_families(), ["Cascadia Mono", "Consolas"]);
    assert_eq!(c.font_family, ["Consolas"]);
}
