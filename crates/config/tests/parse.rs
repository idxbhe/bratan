use std::path::{Path, PathBuf};

use bratan_config::{CursorStyle, Rgb, load, parse_str};

fn p() -> &'static Path {
    Path::new("C:/cfg/config")
}
fn themes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes")
}

#[test]
fn parses_basic_keys() {
    let (c, d) = parse_str(
        "font-size = 14\nfont-family = Iosevka\nfont-family = Segoe UI Emoji\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.font_size, 14.0);
    assert_eq!(c.font_family, vec!["Iosevka", "Segoe UI Emoji"]);
}

#[test]
fn defaults() {
    let (c, _) = parse_str("", p(), &themes());
    assert_eq!(c.font_family, vec!["Cascadia Mono"]);
    assert_eq!(c.font_size, 12.0);
    assert_eq!(c.scrollback_limit, 10_000_000);
    assert_eq!(c.cursor_style, CursorStyle::Block);
    assert_eq!(c.palette[1], Rgb(0xcd, 0, 0)); // xterm default red
    assert_eq!(c.palette[255], Rgb(0xee, 0xee, 0xee));
}

#[test]
fn unknown_key_keeps_default_and_reports_line() {
    let (c, d) = parse_str("font-size = 14\nfont-sise = 99\n", p(), &themes());
    assert_eq!(c.font_size, 14.0);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].line, 2);
}

#[test]
fn invalid_value_keeps_default() {
    let (c, d) = parse_str("font-size = huge\n", p(), &themes());
    assert_eq!(c.font_size, 12.0);
    assert_eq!(d[0].line, 1);
}

#[test]
fn bom_and_crlf_are_ignored() {
    let (c, d) = parse_str(
        "\u{feff}font-size = 15\r\ncopy-on-select = true\r\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.font_size, 15.0);
    assert!(c.copy_on_select);
}

#[test]
fn comments_quotes_and_empty_value_reset() {
    let (c, _) = parse_str(
        "# x\nfont-family = \"Cascadia Code\"\nfont-family =\nfont-family = Iosevka\n",
        p(),
        &themes(),
    );
    assert_eq!(c.font_family, vec!["Iosevka"]);
}

#[test]
fn theme_then_override() {
    let (c, d) = parse_str("background = #000001\ntheme = Dracula\n", p(), &themes());
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.background, Rgb(0, 0, 1)); // explicit beats theme regardless of order
    assert_eq!(c.foreground, Rgb(0xf8, 0xf8, 0xf2));
    assert_eq!(c.palette[1], Rgb(0xff, 0x55, 0x55));
}

#[test]
fn unknown_theme_is_reported() {
    let (_, d) = parse_str("theme = NoSuchTheme\n", p(), &themes());
    assert_eq!(d.len(), 1);
}

#[test]
fn palette_and_enums() {
    let (c, d) = parse_str(
        "palette = 4=#0000ff\ncursor-style = bar\nright-click-action = menu\nbackground-opacity = 0.9\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.palette[4], Rgb(0, 0, 255));
    assert_eq!(c.cursor_style, CursorStyle::Bar);
    assert_eq!(c.background_opacity, 0.9);
}

#[test]
fn background_opacity_is_marked_set_only_when_the_config_sets_it() {
    assert!(!parse_str("", p(), &themes()).0.background_opacity_set);
    assert!(
        parse_str("background-opacity = 1.0\n", p(), &themes())
            .0
            .background_opacity_set
    );
    let reset = parse_str(
        "background-opacity = 0.8\nbackground-opacity =\n",
        p(),
        &themes(),
    );
    assert!(reset.1.is_empty(), "{reset:?}");
    assert_eq!(
        (reset.0.background_opacity, reset.0.background_opacity_set),
        (1.0, false),
        "an empty value resets the key"
    );
}

#[test]
fn close_on_exit_defaults_to_clean_and_keeps_boolean_spellings() {
    use bratan_config::CloseOnExit;
    let at = |v: &str| {
        parse_str(&format!("close-on-exit = {v}\n"), p(), &themes())
            .0
            .close_on_exit
    };
    assert_eq!(
        parse_str("", p(), &themes()).0.close_on_exit,
        CloseOnExit::Clean
    );
    assert_eq!(at("clean"), CloseOnExit::Clean);
    assert_eq!(
        (at("true"), at("always")),
        (CloseOnExit::Always, CloseOnExit::Always)
    );
    assert_eq!(
        (at("false"), at("never")),
        (CloseOnExit::Never, CloseOnExit::Never)
    );
    let (_, d) = parse_str("close-on-exit = sometimes\n", p(), &themes());
    assert_eq!(d.len(), 1, "a bad value is reported");
}

#[test]
fn agent_detect_entries_accumulate_and_reset() {
    let (c, d) = parse_str(
        "agent-detect = mybot:(?i)mybot\\.exe\nagent-detect = other:x:y\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(
        c.agent_detect,
        vec![
            ("mybot".to_string(), "(?i)mybot\\.exe".to_string()),
            ("other".to_string(), "x:y".to_string())
        ]
    );
    let (c, _) = parse_str("agent-detect = a:b\nagent-detect =\n", p(), &themes());
    assert!(c.agent_detect.is_empty(), "an empty value clears the list");
    let (_, d) = parse_str("agent-detect = nocolon\n", p(), &themes());
    assert_eq!(d.len(), 1);
}

#[test]
fn include_cycle_is_reported_not_infinite() {
    let dir = std::env::temp_dir().join(format!("bratan-cfg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a"), "font-size = 13\nconfig-file = b\n").unwrap();
    std::fs::write(dir.join("b"), "config-file = a\n").unwrap();
    let (c, d) = load(&dir.join("a"), &themes());
    assert_eq!(c.font_size, 13.0);
    assert_eq!(d.len(), 1, "{d:?}");
}

#[test]
fn optional_missing_include_is_silent() {
    let (_, d) = parse_str("config-file = ?C:/nope/missing\n", p(), &themes());
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn every_bundled_theme_parses() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        if name == "LICENSE" || name == "README.md" {
            continue;
        }
        let (c, d) = parse_str(&format!("theme = {name}\n"), p(), &dir);
        assert!(d.is_empty(), "{name}: {d:?}");
        assert_eq!(c.theme.as_deref(), Some(name.as_str()));
        n += 1;
    }
    assert!(n > 800, "only {n} themes");
}

#[test]
fn scrollback_limit_is_bytes_like_ghostty() {
    let (c, d) = parse_str(
        "scrollback-limit = 10000000
",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.scrollback_limit, 10_000_000);
    // ~12 bytes per cell: 80 columns -> ~10k lines; never zero for tiny limits.
    assert_eq!(c.scrollback_lines(80), 10_416);
    let (c, _) = parse_str(
        "scrollback-limit = 0
",
        p(),
        &themes(),
    );
    assert_eq!(c.scrollback_lines(80), 0);
}

#[test]
fn scrollback_limit_is_capped() {
    let (c, d) = parse_str(
        "scrollback-limit = 1000000000000
",
        p(),
        &themes(),
    );
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(c.scrollback_limit, 1 << 30);
}

fn tmp(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bratan-enc-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("config");
    std::fs::write(&f, bytes).unwrap();
    f
}

#[test]
fn resets_inside_an_include_restore_defaults_before_later_overrides() {
    let path = tmp(
        "defaults",
        b"font-size =\nbackground-opacity =\nscrollback-limit =\n\
        cursor-style =\npalette =\nkeybind =\n",
    );
    let config = path.with_file_name("parent");
    let source = "font-size = 16\nbackground-opacity = 0.5\nscrollback-limit = 42\n\
        cursor-style = bar\npalette = 1=#112233\nkeybind = clear\nconfig-file = config\n";
    let defaults = bratan_config::Config::default();
    let (c, d) = parse_str(source, &config, &themes());
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.font_size, defaults.font_size);
    assert_eq!(c.background_opacity, defaults.background_opacity);
    assert_eq!(c.scrollback_limit, defaults.scrollback_limit);
    assert_eq!(c.cursor_style, defaults.cursor_style);
    assert_eq!(c.palette, defaults.palette);
    assert_eq!(c.keybinds, defaults.keybinds);
    assert_eq!(c.quick_terminal_hotkey, defaults.quick_terminal_hotkey);
    let (c, d) = parse_str(
        &format!("{source}font-size = 19\nkeybind = clear\n"),
        &config,
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.font_size, 19.0);
    assert!(c.keybinds.is_empty());
    assert!(c.quick_terminal_hotkey.is_none());
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(path.parent().unwrap()).unwrap();
}

#[test]
fn included_files_use_the_same_decoding_and_override_order_as_main_files() {
    let text = "font-size = 19\n";
    for bytes in [
        text.as_bytes().to_vec(),
        format!("\u{feff}{text}").into_bytes(),
        format!("\u{feff}{text}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect(),
        format!("\u{feff}{text}")
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect(),
    ] {
        let included = tmp("included", &bytes);
        let parent = included.with_file_name("parent");
        std::fs::write(&parent, "font-size = 12\nconfig-file = config\n").unwrap();
        for path in [&included, &parent] {
            let (cfg, d) = load(path, &themes());
            assert!(d.is_empty(), "{d:?}");
            assert_eq!(cfg.font_size, 19.0);
        }
        std::fs::write(&parent, "config-file = config\nfont-size = 14\n").unwrap();
        assert_eq!(load(&parent, &themes()).0.font_size, 14.0);
    }
}

#[test]
fn optional_includes_report_read_and_encoding_errors_at_the_source() {
    let included = tmp("bad-include", b"font-size = 19\nfont-family = Caf\xe9\n");
    let parent = included.with_file_name("parent");
    std::fs::write(&parent, "config-file = ?config\nconfig-file = ?.\n").unwrap();
    let (cfg, d) = load(&parent, &themes());
    assert_eq!(cfg.font_size, 19.0);
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!((&d[0].file, d[0].line), (&included, 2));
    assert!(d[0].message.contains("UTF-8"));
    assert_eq!((&d[1].file, d[1].line), (&parent, 2));
    assert!(d[1].message.contains("config-file"));
}

#[test]
fn utf16_config_from_notepad_parses() {
    let mut bytes = vec![0xFF, 0xFE];
    for u in "font-size = 15
"
    .encode_utf16()
    {
        bytes.extend(u.to_le_bytes());
    }
    let (c, d) = load(&tmp("utf16", &bytes), &themes());
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.font_size, 15.0);
}

#[test]
fn non_utf8_config_keeps_valid_lines_and_reports() {
    // cp1252 "Cafe" with e-acute (0xE9) in a font name: not UTF-8.
    let (c, d) = load(
        &tmp("cp1252", b"font-size = 15\nfont-family = Caf\xe9\n"),
        &themes(),
    );
    assert_eq!(c.font_size, 15.0);
    assert!(d.iter().any(|d| d.message.contains("UTF-8")), "{d:?}");
}

#[test]
fn unreadable_config_is_an_error_not_defaults() {
    let dir = std::env::temp_dir().join(format!("bratan-dir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(
        bratan_config::load_checked(&dir, &themes()).is_err(),
        "a directory is not readable as a file"
    );
    assert!(
        bratan_config::load_checked(&dir.join("missing"), &themes()).is_ok(),
        "missing file = defaults"
    );
}

#[test]
fn workspace_key_parses_name_dir_layout() {
    let (c, d) = parse_str(
        "workspace = api:C:/src/api:cols\nworkspace = web\nworkspace = lin:/home/x/app\nworkspace = g::grid\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    let w = &c.workspaces;
    assert_eq!(
        (
            w[0].name.as_str(),
            w[0].dir.as_deref(),
            w[0].layout.as_str()
        ),
        ("api", Some("C:/src/api"), "cols")
    );
    assert_eq!(
        (
            w[1].name.as_str(),
            w[1].dir.as_deref(),
            w[1].layout.as_str()
        ),
        ("web", None, "single")
    );
    assert_eq!(
        (
            w[2].name.as_str(),
            w[2].dir.as_deref(),
            w[2].layout.as_str()
        ),
        ("lin", Some("/home/x/app"), "single")
    );
    assert_eq!(
        (
            w[3].name.as_str(),
            w[3].dir.as_deref(),
            w[3].layout.as_str()
        ),
        ("g", None, "grid")
    );
    let (c, _) = parse_str("workspace = a\nworkspace =\n", p(), &themes());
    assert!(c.workspaces.is_empty(), "empty value clears");
}

#[test]
fn unknown_layout_is_diagnostic() {
    let (c, d) = parse_str("workspace = api:C:/src:diagonal\n", p(), &themes());
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(c.workspaces.is_empty());
}

#[test]
fn profile_and_default_profile() {
    let (c, d) = parse_str(
        "profile = dev:C:/tools/sh.exe -l\ndefault-profile = dev\nshell-integration = none\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(
        c.profiles,
        vec![("dev".to_string(), "C:/tools/sh.exe -l".to_string())]
    );
    assert_eq!(c.default_profile.as_deref(), Some("dev"));
    assert!(!c.shell_integration);
    let (c, _) = parse_str("", p(), &themes());
    assert!(c.shell_integration && c.default_profile.is_none() && c.profiles.is_empty());
}

#[test]
fn sidebar_and_split_opacity_clamp() {
    let (c, d) = parse_str(
        "sidebar-visible = false\nsidebar-width = 200\nunfocused-split-opacity = 0.01\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert!(!c.sidebar_visible);
    assert_eq!(c.sidebar_width, 60);
    assert_eq!(c.unfocused_split_opacity, 0.15);
    let (c, _) = parse_str(
        "sidebar-width = 2\nunfocused-split-opacity = 7\n",
        p(),
        &themes(),
    );
    assert_eq!((c.sidebar_width, c.unfocused_split_opacity), (10, 1.0));
    let (c, _) = parse_str("", p(), &themes());
    assert_eq!(
        (
            c.sidebar_visible,
            c.sidebar_width,
            c.unfocused_split_opacity
        ),
        (true, 24, 0.85)
    );
}

#[test]
fn image_storage_limit_parses_bytes() {
    let (c, d) = parse_str("image-storage-limit = 1048576\n", p(), &themes());
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(c.image_storage_limit, 1_048_576);
    let (c, _) = parse_str("", p(), &themes());
    assert_eq!(c.image_storage_limit, 320 * 1024 * 1024);
}

#[test]
fn agent_notify_keys() {
    use bratan_config::AgentNotify;
    let d = parse_str("", p(), &themes()).0.agent_notify;
    assert_eq!(
        d,
        AgentNotify {
            toast: true,
            flash: true,
            badge: true,
            sound: false,
            when_always: false,
            quiet: None
        }
    );
    let (c, diags) = parse_str(
        "agent-notify = toast,sound\nagent-notify-when = always\nagent-notify-quiet = 22:00-08:30\n",
        p(),
        &themes(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(
        c.agent_notify,
        AgentNotify {
            toast: true,
            flash: false,
            badge: false,
            sound: true,
            when_always: true,
            quiet: Some((22 * 60, 8 * 60 + 30))
        }
    );
    for bad in [
        "agent-notify = toast,beep",
        "agent-notify-when = sometimes",
        "agent-notify-quiet = 25:00-08:00",
        "agent-notify-quiet = 22:00",
    ] {
        assert_eq!(
            parse_str(&format!("{bad}\n"), p(), &themes()).1.len(),
            1,
            "{bad}"
        );
    }
}

#[test]
fn agent_tab_pulse_parses() {
    let (d, _) = parse_str("", p(), &themes());
    assert!(!d.agent_tab_pulse);
    let (c, diags) = parse_str("agent-tab-pulse = true\n", p(), &themes());
    assert!(diags.is_empty(), "{diags:?}");
    assert!(c.agent_tab_pulse);
}

#[test]
fn agent_notify_none_turns_all_off() {
    let (c, d) = parse_str("agent-notify = none\n", p(), &themes());
    assert!(d.is_empty(), "{d:?}");
    let n = c.agent_notify;
    assert!(!n.toast && !n.flash && !n.badge && !n.sound);
    let (_, d) = parse_str("agent-notify = none,toast\n", p(), &themes());
    assert_eq!(d.len(), 1, "none mixes with nothing");
}

#[test]
fn windows_terminal_profiles_key() {
    assert!(parse_str("", p(), &themes()).0.windows_terminal_profiles);
    let (c, d) = parse_str("windows-terminal-profiles = false\n", p(), &themes());
    assert!(d.is_empty() && !c.windows_terminal_profiles, "{d:?}");
    assert_eq!(
        parse_str("windows-terminal-profiles = maybe\n", p(), &themes())
            .1
            .len(),
        1
    );
}

#[test]
fn theme_or_colour_keys_mark_colours_set() {
    assert!(!parse_str("font-size = 13\n", p(), &themes()).0.colors_set);
    let (t, d) = parse_str("theme = Dracula\n", p(), &themes());
    assert!(d.is_empty(), "{d:?}");
    assert!(t.colors_set, "a theme chooses the colours");
    assert_eq!(
        t.background,
        Rgb(0x28, 0x2a, 0x36),
        "the theme's background"
    );
    assert!(
        parse_str("background = #112233\n", p(), &themes())
            .0
            .colors_set
    );
    assert!(
        parse_str("palette = 1=#112233\n", p(), &themes())
            .0
            .colors_set
    );
}

#[test]
fn resetting_one_colour_preserves_other_explicit_colours_and_the_theme() {
    for theme in ["", "theme = Dracula\n"] {
        for lines in [
            "foreground = #112233\nbackground =\n",
            "background =\nforeground = #112233\n",
        ] {
            let (c, d) = parse_str(&format!("{theme}{lines}"), p(), &themes());
            assert!(d.is_empty(), "{d:?}");
            assert_eq!(c.foreground, Rgb(0x11, 0x22, 0x33));
            assert!(c.colors_set);
        }
    }
    for lines in [
        "theme = Dracula\nforeground =\nbackground =\npalette =\n",
        "background = #112233\nforeground =\n",
        "palette = 2=#112233\nforeground =\nbackground =\n",
        "foreground = #ffffff\nforeground = bad\n",
    ] {
        assert!(parse_str(lines, p(), &themes()).0.colors_set, "{lines}");
    }
    let all_reset = "theme = Dracula\nforeground = #112233\nbackground = #112233\npalette = 2=#112233\ntheme =\nforeground =\nbackground =\npalette =\n";
    assert!(!parse_str(all_reset, p(), &themes()).0.colors_set);
}

#[test]
fn font_size_is_marked_set_and_ui_font_size_parses() {
    let plain = parse_str("", p(), &themes()).0;
    assert_eq!(
        (plain.font_size, plain.font_size_set, plain.ui_font_size),
        (12.0, false, 12.0)
    );
    let (c, d) = parse_str("font-size = 15\nui-font-size = 10\n", p(), &themes());
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(
        (c.font_size, c.font_size_set, c.ui_font_size),
        (15.0, true, 10.0)
    );
    let reset = parse_str("font-size = 15\nfont-size =\n", p(), &themes());
    assert!(reset.1.is_empty(), "{reset:?}");
    assert_eq!(
        (reset.0.font_size, reset.0.font_size_set),
        (12.0, false),
        "an empty value resets the key"
    );
    assert_eq!(parse_str("ui-font-size = big\n", p(), &themes()).1.len(), 1);
}

#[test]
fn background_blur_key() {
    assert_eq!(parse_str("", p(), &themes()).0.background_blur, 0);
    for (value, mode) in [("false", 0), ("true", 1), ("0", 0), ("1", 1), ("2", 2)] {
        let (config, diagnostics) =
            parse_str(&format!("background-blur = {value}"), p(), &themes());
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(config.background_blur, mode);
    }
    assert_eq!(parse_str("background-blur = 3", p(), &themes()).1.len(), 1);
    assert_eq!(
        parse_str("background-blur = maybe\n", p(), &themes())
            .1
            .len(),
        1
    );
}

#[test]
fn server_exit_on_last_window_key() {
    assert!(!parse_str("", p(), &themes()).0.server_exit_on_last_window);
    let (c, d) = parse_str("server-exit-on-last-window = true\n", p(), &themes());
    assert!(d.is_empty() && c.server_exit_on_last_window, "{d:?}");
    assert_eq!(
        parse_str("server-exit-on-last-window = maybe\n", p(), &themes())
            .1
            .len(),
        1
    );
}

#[test]
fn profile_extras_parse() {
    use bratan_config::ProfileExtra;
    let (c, d) = parse_str(
        "profile-dir = Ubuntu:~/src\nprofile-theme = My Shell:Campbell\nprofile-icon = Ubuntu:🐧\nprofile-dir = Ubuntu:~/other\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    assert_eq!(
        c.profile_extras,
        vec![
            (
                "My Shell".to_string(),
                ProfileExtra::Theme,
                "Campbell".to_string()
            ),
            ("Ubuntu".to_string(), ProfileExtra::Icon, "🐧".to_string()),
            (
                "Ubuntu".to_string(),
                ProfileExtra::Dir,
                "~/other".to_string()
            ),
        ]
    );
    assert_eq!(
        parse_str("profile-dir = nocolon\n", p(), &themes()).1.len(),
        1
    );
    assert!(
        parse_str("profile-dir = Ubuntu:~\nprofile-dir =\n", p(), &themes())
            .0
            .profile_extras
            .is_empty()
    );
}

#[test]
fn profile_detect_key() {
    assert!(parse_str("", p(), &themes()).0.profile_detect);
    assert!(
        !parse_str("profile-detect = false\n", p(), &themes())
            .0
            .profile_detect
    );
}

#[test]
fn profile_appearance_keys_round_trip() {
    use bratan_config::ProfileExtra as E;
    let (c, d) = parse_str(
        "profile-font = U:JetBrainsMono NF, Cascadia Mono\nprofile-font-size = U:14\nprofile-padding = U:8,4\nprofile-opacity = U:0.85\nprofile-font-size = U:13\n",
        p(),
        &themes(),
    );
    assert!(d.is_empty(), "{d:?}");
    let u = |k, v: &str| ("U".to_string(), k, v.to_string());
    assert_eq!(
        c.profile_extras,
        vec![
            u(E::Font, "JetBrainsMono NF, Cascadia Mono"),
            u(E::Padding, "8,4"),
            u(E::Opacity, "0.85"),
            u(E::FontSize, "13")
        ]
    );
}

#[test]
fn profile_appearance_bad_values_are_diagnostics() {
    let (c, d) = parse_str(
        "profile-font-size = U:200\nprofile-opacity = U:1.5\nprofile-padding = U:40\nprofile-font = U: , \n",
        p(),
        &themes(),
    );
    assert_eq!(d.len(), 4, "{d:?}");
    assert!(c.profile_extras.is_empty());
}

// Quick terminal (quick-terminal spec §2).
use bratan_config::{Dim, QuickPosition, QuickScreen, QuickSize, Trigger, TriggerKey};
use bratan_proto::Mods;

fn load_with_diags(src: &str) -> (bratan_config::Config, Vec<bratan_config::Diagnostic>) {
    parse_str(&format!("{src}\n"), p(), &themes())
}
fn load_str(src: &str) -> bratan_config::Config {
    let (c, d) = load_with_diags(src);
    assert!(d.is_empty(), "{src}: {d:?}");
    c
}

#[test]
fn quick_terminal_defaults() {
    let c = bratan_config::Config::default();
    assert_eq!(
        c.quick_terminal_hotkey,
        Some(Trigger {
            mods: Mods(Mods::SUPER),
            key: TriggerKey::Named("backquote".into())
        })
    );
    assert_eq!(c.quick_terminal_position, QuickPosition::Top);
    assert_eq!(
        c.quick_terminal_size,
        QuickSize {
            primary: Dim::Percent(40.0),
            secondary: None
        }
    );
    assert_eq!(c.quick_terminal_screen, QuickScreen::Main);
    assert!(c.quick_terminal_autohide);
    assert_eq!(c.quick_terminal_animation_duration, 0.2);
}

#[test]
fn quick_terminal_keys_parse() {
    let c = load_str(
        "quick-terminal-position = bottom\nquick-terminal-size = 50%,800px\nquick-terminal-screen = mouse\nquick-terminal-autohide = false\nquick-terminal-animation-duration = 0\n",
    );
    assert_eq!(c.quick_terminal_position, QuickPosition::Bottom);
    assert_eq!(
        c.quick_terminal_size,
        QuickSize {
            primary: Dim::Percent(50.0),
            secondary: Some(Dim::Px(800))
        }
    );
    assert_eq!(c.quick_terminal_screen, QuickScreen::Mouse);
    assert!(!c.quick_terminal_autohide);
    assert_eq!(c.quick_terminal_animation_duration, 0.0);
    assert_eq!(
        load_str("quick-terminal-size = 300px\n")
            .quick_terminal_size
            .primary,
        Dim::Px(300)
    );
    assert_eq!(
        load_str("quick-terminal-screen = macos-menu-bar\n").quick_terminal_screen,
        QuickScreen::Main
    );
}

#[test]
fn quick_terminal_bad_values_are_diagnostics() {
    for (line, want) in [
        (
            "quick-terminal-position = left",
            "not supported yet; using top",
        ),
        ("quick-terminal-size = 40", "quick-terminal-size"),
        ("quick-terminal-size = 0%", "quick-terminal-size"),
        (
            "quick-terminal-animation-duration = 2",
            "quick-terminal-animation-duration",
        ),
    ] {
        let (c, d) = load_with_diags(line);
        assert!(d.iter().any(|d| d.message.contains(want)), "{line}: {d:?}");
        assert_eq!(c.quick_terminal_position, QuickPosition::Top);
    }
}

#[test]
fn global_keybind_sets_the_hotkey() {
    let c = load_str("keybind = global:ctrl+shift+f12=toggle_quick_terminal\n");
    assert_eq!(
        c.quick_terminal_hotkey,
        Some(Trigger {
            mods: Mods(Mods::CTRL | Mods::SHIFT),
            key: TriggerKey::Named("f12".into())
        })
    );
    assert_eq!(
        load_str("keybind = global:super+backquote=unbind\n").quick_terminal_hotkey,
        None
    );
    assert_eq!(load_str("keybind = clear\n").quick_terminal_hotkey, None);
    assert_eq!(
        load_str("quick-terminal = false\nkeybind = global:ctrl+shift+f12=toggle_quick_terminal\n")
            .quick_terminal_hotkey,
        None,
        "the switch wins over any line order"
    );
    assert!(
        load_str("quick-terminal = true\n")
            .quick_terminal_hotkey
            .is_some()
    );
    assert!(
        load_str("keybind = clear\nkeybind =\n")
            .quick_terminal_hotkey
            .is_some(),
        "an empty keybind restores the defaults"
    );
    let (_, d) = load_with_diags("keybind = global:ctrl+a=new_tab");
    assert!(
        d.iter()
            .any(|d| d.message.contains("toggle_quick_terminal")),
        "{d:?}"
    );
    let (_, d) = load_with_diags("keybind = ctrl+a=toggle_quick_terminal");
    assert!(d.iter().any(|d| d.message.contains("global:")), "{d:?}");
}

#[test]
fn unbinding_another_global_key_keeps_the_quick_hotkey() {
    let moved = "keybind = global:ctrl+shift+f12=toggle_quick_terminal\n";
    let c = load_str(&format!("{moved}keybind = global:super+backquote=unbind\n"));
    assert!(c.quick_terminal_hotkey.is_some());
    assert_eq!(
        c.quick_terminal_hotkey,
        load_str(moved).quick_terminal_hotkey
    );
    // Unbinding the hotkey itself still turns it off.
    assert_eq!(
        load_str(&format!("{moved}keybind = global:ctrl+shift+f12=unbind\n")).quick_terminal_hotkey,
        None
    );
}
