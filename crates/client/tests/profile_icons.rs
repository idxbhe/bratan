//! Profile selection and offscreen rendering with the same cache used by the UI.
use std::fs;

use bratan_client::atlas::GlyphAtlas;
use bratan_client::font::FontStack;
use bratan_client::gpu::Gpu;
use bratan_client::grid::{FrameBatches, Pipeline};
use bratan_client::new_tab_menu::{MenuHit, MenuOutcome, NewTabMenu};
use bratan_client::paint::Painter;
use bratan_client::profile_icons::{ProfileIcons, decode_icon};
use bratan_client::profiles::{BuiltinIcon::*, builtin_icon, merge};
use bratan_config::{Config, parse_str, wt};
use bratan_proto::model::Rect;
use bratan_server::profile::from_config;

#[test]
fn launch_target_then_name_selects_a_readable_transparent_icon() {
    for (name, command, expected) in [
        ("custom", r#""C:\Windows\System32\CMD.EXE" /k"#, Cmd),
        ("legacy", "PowerShell.exe -NoLogo", WindowsPowerShell),
        (
            "powershell",
            r#""C:\Program Files\PowerShell\7\pwsh.exe""#,
            PowerShell7,
        ),
        ("dev", r#""C:\Program Files\Git\bin\bash.exe" -i"#, GitBash),
        ("git", "git-bash.exe", GitBash),
        ("Git Bash", "bash -i", GitBash),
        (
            "remote",
            r#""C:\Windows\System32\OpenSSH\ssh.EXE" host"#,
            Ssh,
        ),
        ("SSH: lab", "wrapper.exe", Ssh),
        ("dev", r"C:\cygwin64\bin\bash.exe", Cygwin),
        ("container", "docker.exe exec -it dev bash", Docker),
        ("Ubuntu", "wsl.exe -d Debian", Debian),
        ("work", r#"wsl --distribution "Ubuntu 24.04""#, Ubuntu),
        ("work", "ubuntu2404.exe", Ubuntu),
        ("WSL: Alpine", "wsl", Alpine),
        ("work", "wsl -d ArchLinux", Arch),
        ("work", "wsl -d AlmaLinux-9", AlmaLinux),
        ("work", "wsl --distribution=CentOS-Stream", CentOs),
        ("work", "wsl -d kali-linux", Kali),
        ("work", "wsl -d Kubuntu", Kubuntu),
        ("work", "wsl -d LinuxMint", LinuxMint),
        ("work", "wsl -d NixOS", NixOs),
        ("work", "wsl -d openSUSE-Leap-15.6", OpenSuse),
        ("work", "wsl -d Raspbian", RaspberryPi),
        ("work", "wsl -d RHEL9", RedHat),
        ("work", "wsl -d MyDistro", Linux),
    ] {
        let icon = builtin_icon(&from_config(name, command));
        assert_eq!(icon, Some(expected), "{name} / {command}");
        let (w, h, pixels) = decode_icon(expected.png()).unwrap();
        assert_eq!(w.max(h), 48);
        let mut alpha = pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]);
        assert!(alpha.clone().any(|a| a == 0));
        assert!(alpha.any(|a| a == 255));
    }
    for command in ["myssh.exe", "wrapper.exe ssh host", "archive.exe"] {
        assert_eq!(builtin_icon(&from_config("work", command)), None);
    }
}

fn wide_png() -> Vec<u8> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 8, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[220, 40, 10, 255].repeat(32))
        .unwrap();
    png
}

#[test]
fn detected_imported_and_custom_icons_share_textures_at_three_dpis() {
    let gpu = Gpu::new().unwrap();
    let pipeline = Pipeline::new(&gpu).unwrap();
    let target = gpu.offscreen(256, 80).unwrap();
    let dir = std::env::temp_dir().join(format!("bratan-icons-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let wide = dir.join("wide.png");
    let bad = dir.join("bad.png");
    let missing = dir.join("missing.png");
    fs::write(&wide, wide_png()).unwrap();
    fs::write(&bad, b"broken").unwrap();
    let wt = wt::parse(
        r#"{"profiles":{"list":[
            {"name":"Ubuntu 24.04","source":"Windows.Terminal.Wsl"},
            {"name":"Remote","commandline":"ssh.exe host","icon":"X"},
            {"name":"Shell","commandline":"pwsh.exe","icon":"Q"}
        ]}}"#,
        &[],
        &|_| None,
    );
    let (imported, report, _) =
        wt::plan_import("", &dir.join("config"), &wt.unwrap(), &dir).unwrap();
    assert_eq!(report.imported(), 3);
    let source = format!(
        "{imported}
profile = Wide:local.exe
profile = Missing:cmd.exe
profile = Broken:cmd.exe
profile = Unknown:local.exe
profile-icon = remote:{0}
profile-icon = Wide:{0}
profile-icon = Missing:{1}
profile-icon = Broken:{2}
",
        wide.display(),
        missing.display(),
        bad.display()
    );
    let (cfg, warnings) = parse_str(&source, &dir.join("config"), &dir);
    assert!(warnings.is_empty());
    let mut profiles = merge(None, Vec::new, &cfg).profiles;
    let detected = || vec![from_config("cmd", "cmd.exe")];
    profiles.extend(merge(None, detected, &Config::default()).profiles);
    let mut icons = ProfileIcons::new(&profiles);
    let mut previous = None;
    for dpi in [96, 144, 192] {
        let fonts = FontStack::new(&["Consolas".into()], 12.0, dpi, &[]).unwrap();
        let mut atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
        let mut q = Vec::new();
        let mut images = Vec::new();
        let mut draw = |name: &str, x| {
            icons.paint(
                &mut Painter { q: &mut q },
                &mut images,
                &gpu,
                &mut atlas,
                &fonts,
                name,
                Rect {
                    x,
                    y: 4,
                    w: 2 * fonts.metrics().w as i32,
                    h: fonts.metrics().h as i32,
                },
                (255, 255, 255),
            );
        };
        for (i, name) in ["cmd", "Missing", "Broken", "Ubuntu 24.04", "Remote", "Wide"]
            .iter()
            .enumerate()
        {
            draw(name, i as i32 * 42);
        }
        assert!(q.is_empty());
        assert_eq!(images.len(), 6);
        assert_eq!(images[0].0, images[1].0, "missing PNG falls back to CMD");
        assert_eq!(images[0].0, images[2].0, "invalid PNG falls back to CMD");
        assert_ne!(images[0].0, images[3].0);
        assert_eq!(images[4].0, images[5].0, "custom PNG overrides WT glyph");
        if let Some(srv) = previous.replace(images[0].0.clone()) {
            assert_eq!(images[0].0, srv, "DPI changes don't upload again");
        }
        let mut batches = FrameBatches::default();
        for (i, (srv, quad)) in images.into_iter().enumerate() {
            let [w, h] = quad.size;
            let [x, y] = quad.pos;
            let m = fonts.metrics();
            assert!((w / h - if i >= 4 { 2.0 } else { 1.0 }).abs() < 0.001);
            assert!((x + w / 2.0 - (i as f32 * 42.0 + m.w as f32)).abs() < 0.001);
            assert!((y + h / 2.0 - (4.0 + m.h as f32 / 2.0)).abs() < 0.001);
            assert!(w <= (2 * m.w) as f32 + 0.001 && h <= m.h as f32 + 0.001);
            batches.textured(quad, srv);
        }
        pipeline.submit(
            &gpu,
            target.rtv(),
            (256, 80),
            &atlas,
            batches.as_slice(),
            [0.0; 4],
        );
        let x = 4 * 42 + fonts.metrics().w;
        assert_eq!(
            target.read_pixel(&gpu, x, 4 + fonts.metrics().h / 2),
            [220, 40, 10, 255]
        );
        assert_eq!(target.read_pixel(&gpu, x, 4), [0; 4], "letterbox");
    }
    // A repaired file becomes visible on reload, while broken images never disable selection.
    let mut menu = NewTabMenu::new(&profiles, "cmd", &[]);
    for name in ["Broken", "Missing", "Unknown"] {
        let i = profiles.iter().position(|p| p.name == name).unwrap();
        assert_eq!(
            menu.click(&MenuHit::Row(i), false),
            Some(MenuOutcome::Open(i))
        );
    }
    fs::write(&bad, wide_png()).unwrap();
    icons.reload(&profiles);
    let fonts = FontStack::new(&["Consolas".into()], 12.0, 96, &[]).unwrap();
    let mut atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let mut images = Vec::new();
    for (name, kinds) in [
        ("Broken", vec![]),
        ("Shell", vec![1]),
        ("Unknown", vec![0, 1]),
    ] {
        let mut q = Vec::new();
        icons.paint(
            &mut Painter { q: &mut q },
            &mut images,
            &gpu,
            &mut atlas,
            &fonts,
            name,
            Rect {
                x: 0,
                y: 0,
                w: 16,
                h: 16,
            },
            (255, 255, 255),
        );
        assert_eq!(q.iter().map(|quad| quad.kind).collect::<Vec<_>>(), kinds);
    }
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].1.size, [16.0, 8.0]);
    fs::remove_file(wide).unwrap();
    fs::remove_file(bad).unwrap();
    fs::remove_dir(dir).unwrap();
}
