use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bratan_client::app::clamp_font_size;
use bratan_client::reload::{Toasts, fonts_changed, format_diagnostics, reload_file};
use bratan_config::Diagnostic;

fn themes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes")
}

fn diag(line: usize, message: &str) -> Diagnostic {
    Diagnostic {
        file: PathBuf::from("C:/cfg/config"),
        line,
        message: message.into(),
    }
}

#[test]
fn reload_with_bad_key_keeps_previous_good_values() {
    let dir = std::env::temp_dir().join(format!("bratan-reload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config");
    std::fs::write(&path, "font-size = 14\n").unwrap();
    let (c, toast) = reload_file(&path, &themes());
    assert_eq!((c.font_size, toast), (14.0, None));
    std::fs::write(&path, "font-size = 14\nbogus = 1\n").unwrap();
    let (c, toast) = reload_file(&path, &themes());
    assert_eq!(c.font_size, 14.0);
    let toast = toast.unwrap();
    assert!(toast.contains(":2:") && toast.contains("bogus"), "{toast}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn format_diagnostics_shows_first_and_count() {
    assert_eq!(format_diagnostics(&[]), None);
    let one = format_diagnostics(&[diag(3, "unknown key `x`")]).unwrap();
    assert_eq!(one, "config: C:/cfg/config:3: unknown key `x`");
    let three = format_diagnostics(&[diag(3, "a"), diag(4, "b"), diag(9, "c")]).unwrap();
    assert!(three.ends_with("(and 2 more)"), "{three}");
}

#[test]
fn toasts_throttle_per_kind() {
    let mut t = Toasts::default();
    let now = Instant::now();
    assert!(t.allow("config", now));
    assert!(!t.allow("config", now + Duration::from_secs(2)));
    assert!(t.allow("other", now + Duration::from_secs(2)));
    assert!(t.allow("config", now + Duration::from_secs(4)));
}

#[test]
fn font_size_actions_clamp() {
    assert_eq!(clamp_font_size(3.0), 4.0);
    assert_eq!(clamp_font_size(100.0), 72.0);
    assert_eq!(clamp_font_size(12.5), 12.5);
}

#[test]
fn row_states_match_diagnostics_by_line() {
    use bratan_config::edit::Origin;
    use bratan_config::settings::all;
    let dir = std::env::temp_dir().join(format!("bratan-rows-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("config");
    std::fs::write(&p, "font-size = abc\ntheme = \n").unwrap();
    let d = vec![bratan_config::Diagnostic {
        file: p.clone(),
        line: 1,
        message: "invalid value `abc`".into(),
    }];
    let rows = bratan_client::reload::row_states(&p, &d);
    let i = all().iter().position(|s| s.key == "font-size").unwrap();
    assert_eq!(rows.len(), all().len());
    assert_eq!(rows[i].origin, Origin::Here { line: 1 });
    assert_eq!(rows[i].warning.as_deref(), Some("invalid value `abc`"));
    assert!(
        rows.iter()
            .enumerate()
            .all(|(j, r)| j == i || r.warning.is_none())
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn included_warnings_keep_source_and_description_after_reload() {
    use bratan_client::settings::{SettingsHit, SettingsView, Sources};
    use bratan_config::settings::all;
    let dir = std::env::temp_dir().join(format!("bratan-tip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config");
    let inc = dir.join("shared.conf");
    std::fs::write(&path, "config-file = shared.conf\nfont-size = 12\n").unwrap();
    std::fs::write(&inc, "# shared\nui-font-size = bad\n").unwrap();
    let load_rows = || {
        let (_, diagnostics) = bratan_config::load(&path, &themes());
        bratan_client::reload::row_states(&path, &diagnostics)
    };
    let mut settings = SettingsView::new(Sources::default(), load_rows());
    let i = all().iter().position(|s| s.key == "ui-font-size").unwrap();
    let hit = SettingsHit::Row(i);
    assert!(settings.read_only(i));
    let tip = settings.tooltip(hit).unwrap();
    assert!(
        tip.contains("bad") && tip.contains("shared.conf") && tip.contains("line 2"),
        "{tip}"
    );
    assert!(tip.contains(all()[i].description));
    assert_eq!(
        settings
            .rows()
            .iter()
            .filter(|row| row.warning.is_some())
            .count(),
        1
    );
    std::fs::write(&inc, "ui-font-size = 14\n").unwrap();
    settings.set_rows(load_rows());
    assert!(settings.rows()[i].warning.is_none());
    let tip = settings.tooltip(hit).unwrap();
    assert!(tip.contains("line 1") && !tip.contains("bad") && tip.contains(all()[i].description));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn profile_font_change_rebuilds() {
    use bratan_client::profiles::merge;
    use bratan_server::profile::{Profile, ShellKind};
    let dir = std::env::temp_dir().join(format!("bratan-reload-pf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config");
    let detected = || {
        vec![Profile {
            name: "pwsh".into(),
            kind: ShellKind::Pwsh,
            command: "pwsh.exe".into(),
            ..Profile::default()
        }]
    };
    std::fs::write(&path, "profile-detect = true\n").unwrap();
    let (old, _) = reload_file(&path, &themes());
    std::fs::write(
        &path,
        "profile-detect = true\nprofile-font-size = pwsh:20\n",
    )
    .unwrap();
    let (new, toast) = reload_file(&path, &themes());
    assert_eq!(toast, None);
    let (old_p, new_p) = (
        merge(None, detected, &old).profiles,
        merge(None, detected, &new).profiles,
    );
    assert!(!fonts_changed(&old, &old, &old_p, &old_p));
    assert!(fonts_changed(&old, &new, &old_p, &new_p));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn opacity_only_change_rebuilds_looks_not_fonts() {
    use bratan_client::profiles::merge;
    use bratan_client::reload::opacity_changed;
    use bratan_server::profile::{Profile, ShellKind};
    let dir = std::env::temp_dir().join(format!("bratan-reload-op-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config");
    let detected = || {
        vec![Profile {
            name: "pwsh".into(),
            kind: ShellKind::Pwsh,
            command: "pwsh.exe".into(),
            ..Profile::default()
        }]
    };
    std::fs::write(
        &path,
        "profile-detect = true
",
    )
    .unwrap();
    let (old, _) = reload_file(&path, &themes());
    for line in ["profile-opacity = pwsh:0.8", "background-opacity = 0.9"] {
        std::fs::write(
            &path,
            format!(
                "profile-detect = true
{line}
"
            ),
        )
        .unwrap();
        let (new, toast) = reload_file(&path, &themes());
        assert_eq!(toast, None, "{line}");
        let (old_p, new_p) = (
            merge(None, detected, &old).profiles,
            merge(None, detected, &new).profiles,
        );
        assert!(!fonts_changed(&old, &new, &old_p, &new_p), "{line}");
        assert!(opacity_changed(&old, &new, &old_p, &new_p), "{line}");
        assert!(!opacity_changed(&new, &new, &new_p, &new_p), "{line}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sidebar_keys_apply_on_reload_only_when_changed() {
    use bratan_client::reload::sidebar_change;
    let old = bratan_config::Config::default();
    let mut new = old.clone();
    assert_eq!(
        sidebar_change(&old, &new),
        None,
        "an unrelated reload keeps a toggled sidebar as it is"
    );
    new.sidebar_visible = !old.sidebar_visible;
    assert_eq!(
        sidebar_change(&old, &new),
        Some((new.sidebar_visible, old.sidebar_width))
    );
    let mut wider = old.clone();
    wider.sidebar_width = 40;
    assert_eq!(
        sidebar_change(&old, &wider),
        Some((old.sidebar_visible, 40))
    );
}

#[test]
fn echo_latency_runs_from_key_to_the_present_after_the_next_frame() {
    use bratan_client::reload::Echo;
    let t0 = Instant::now();
    let mut e = Echo::default();
    assert_eq!(e.presented(t0), None, "no key yet");
    e.key(t0);
    assert_eq!(
        e.presented(t0 + Duration::from_millis(1)),
        None,
        "a local repaint before the echo arrived"
    );
    e.frame();
    assert_eq!(
        e.presented(t0 + Duration::from_millis(7)),
        Some(Duration::from_millis(7))
    );
    assert_eq!(
        e.presented(t0 + Duration::from_millis(9)),
        None,
        "counted once"
    );
    e.frame();
    assert_eq!(
        e.presented(t0 + Duration::from_millis(12)),
        None,
        "output with no key is not latency"
    );
}
