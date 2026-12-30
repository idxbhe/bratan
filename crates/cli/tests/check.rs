//! `bratan-cli config check [path]` (spec §7): every error printed as `file:line:`, exit 1 on any.
use std::path::PathBuf;
use std::process::Output;
use std::sync::atomic::{AtomicU32, Ordering};

fn temp() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "bratan-check-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(appdata: &std::path::Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_bratan-cli"))
        .args(args)
        .env("APPDATA", appdata)
        .output()
        .unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn config_check_clean_file_exits_0() {
    let d = temp();
    let f = d.join("config");
    std::fs::write(&f, "font-size = 13\n").unwrap();
    let o = cli(&d, &["config", "check", f.to_str().unwrap()]);
    assert!(o.status.success(), "{o:?}");
    // Success is not an error: PowerShell shows a program's stderr in red.
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("config ok"),
        "{o:?}"
    );
    assert!(o.stderr.is_empty(), "{}", stderr(&o));
}

#[test]
fn config_check_bad_key_exits_1() {
    let d = temp();
    let f = d.join("config");
    std::fs::write(&f, "font-size = huge\n").unwrap();
    let o = cli(&d, &["config", "check", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{o:?}");
    assert!(
        stderr(&o).contains(&format!("{}:1:", f.display())),
        "{}",
        stderr(&o)
    );
}

#[test]
fn config_check_missing_file_is_ok() {
    let d = temp();
    let o = cli(&d, &["config", "check", d.join("nope").to_str().unwrap()]);
    assert!(o.status.success(), "{o:?}");
}

#[test]
fn config_check_reports_include_errors() {
    let d = temp();
    let f = d.join("config");
    std::fs::write(&f, "config-file = inc\n").unwrap();
    std::fs::write(d.join("inc"), "cursor-style = triangle\n").unwrap();
    let o = cli(&d, &["config", "check", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{o:?}");
    assert!(stderr(&o).contains("inc:1:"), "{}", stderr(&o));
}

#[test]
fn config_check_default_path() {
    let d = temp();
    std::fs::create_dir_all(d.join("bratan")).unwrap();
    std::fs::write(d.join("bratan").join("config"), "font-size = huge\n").unwrap();
    let o = cli(&d, &["config", "check"]);
    assert_eq!(o.status.code(), Some(1), "{o:?}");
}

#[test]
fn migration_keeps_includes_profiles_and_themes_without_importing_local_state() {
    let d = temp();
    let old = d.join("wraith");
    let new = d.join("bratan");
    for dir in ["themes", "profiles", "scrollback", "admin", "logs"] {
        std::fs::create_dir_all(old.join(dir)).unwrap();
    }
    let config = "config-file = profiles/dev\ntheme = Custom\n";
    let profile = "profile = Dev:cmd.exe\ndefault-profile = Dev\n";
    std::fs::write(old.join("config"), config).unwrap();
    std::fs::write(old.join("profiles/dev"), profile).unwrap();
    std::fs::write(old.join("themes/Custom"), "background = #102030\n").unwrap();
    for file in [
        "layout.json",
        "admin/layout.json",
        "logs/server",
        "scrollback/1.snap",
    ] {
        std::fs::write(old.join(file), b"local").unwrap();
    }
    // Checking another path never initiates migration.
    let out = cli(&d, &["config", "check", "absent"]);
    assert!(out.status.success() && !new.exists());
    let out = cli(&d, &["config", "check"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(std::fs::read_to_string(new.join("config")).unwrap(), config);
    assert_eq!(
        std::fs::read_to_string(new.join("profiles/dev")).unwrap(),
        profile
    );
    assert_eq!(std::fs::read_to_string(old.join("config")).unwrap(), config);
    for file in ["layout.json", "admin", "logs", "scrollback"] {
        assert!(!new.join(file).exists());
    }
    std::fs::remove_file(new.join("config")).unwrap();
    assert!(cli(&d, &["config", "check"]).status.success());
    assert!(!new.join("config").exists(), "a deletion must persist");
}

#[test]
fn migration_never_overwrites_bratan_files() {
    let d = temp();
    for (name, color) in [("wraith", "#ffffff"), ("bratan", "#000000")] {
        let root = d.join(name);
        std::fs::create_dir_all(root.join("themes")).unwrap();
        std::fs::write(root.join("config"), format!("background = {color}")).unwrap();
        std::fs::write(root.join("themes/Common"), color).unwrap();
    }
    std::fs::write(d.join("wraith/themes/Extra"), b"extra").unwrap();
    let out = cli(&d, &["config", "check"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        std::fs::read(d.join("bratan/config")).unwrap(),
        b"background = #000000"
    );
    assert_eq!(
        std::fs::read(d.join("bratan/themes/Common")).unwrap(),
        b"#000000"
    );
    assert_eq!(
        std::fs::read(d.join("bratan/themes/Extra")).unwrap(),
        b"extra"
    );
}
