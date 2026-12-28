use std::time::{Duration, SystemTime};

use bratan_client::paste::{PasteButton, PasteDialog, dib_to_png, paths_text, save_png};
use bratan_proto::pane::PaneCmd;
use bratan_proto::wire::ClientMsg;
use bratan_proto::{KeyCode, Mods};

#[test]
fn preview_is_bounded_but_paste_keeps_all_text_and_the_original_target() {
    let text = format!(
        "a\r\nb\rc\n\x1b[31m\t\u{202e}\n{}\nlast\n",
        "界".repeat(100_000)
    );
    let dialog = PasteDialog::new(42, text.clone());
    assert_eq!(dialog.lines, 6);
    assert_eq!(dialog.preview.len(), 5);
    assert_eq!(&dialog.preview[..4], ["a", "b", "c", "␛[31m→�"]);
    assert_eq!(dialog.preview[4], "界".repeat(64) + "…");
    assert_eq!(
        dialog.respond(PasteButton::Paste),
        Some(ClientMsg::Cmd {
            pane: 42,
            cmd: PaneCmd::PasteConfirmed(text)
        })
    );
}

#[test]
fn cancel_is_the_default_and_dismissals_never_paste() {
    for (key, mods) in [
        (KeyCode::Enter, 0),
        (KeyCode::Escape, 0),
        (KeyCode::F4, Mods::ALT),
    ] {
        let mut dialog = PasteDialog::new(1, "a\n\nb".into());
        assert_eq!(dialog.lines, 3);
        if key != KeyCode::Enter {
            dialog.key(KeyCode::ArrowLeft, Mods(0));
        }
        let button = dialog.key(key, Mods(mods)).unwrap();
        assert_eq!(dialog.respond(button), None);
    }
}

#[test]
fn keyboard_can_select_and_confirm_paste() {
    let mut dialog = PasteDialog::new(1, "single\r".into());
    assert_eq!(dialog.lines, 1);
    for key in [
        KeyCode::KeyV,
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::Tab,
    ] {
        assert_eq!(dialog.key(key, Mods(0)), None);
    }
    assert_eq!(dialog.key(KeyCode::Space, Mods(Mods::ALT)), None);
    assert_eq!(dialog.key(KeyCode::Enter, Mods(Mods::CTRL)), None);
    assert_eq!(
        dialog.key(KeyCode::Enter, Mods(0)),
        Some(PasteButton::Paste)
    );
}

#[test]
fn dialog_buttons_fit_and_hit_at_multiple_scales() {
    let dialog = PasteDialog::new(1, "x\n".repeat(100));
    for cw in [8, 10, 12, 16] {
        for size in [(1000, 640), (320, 180), (200, 100)] {
            let l = dialog.layout(size, (cw, cw * 2));
            assert!(l.panel.x >= 0 && l.panel.y >= 0);
            assert!(l.panel.x + l.panel.w <= size.0 && l.panel.y + l.panel.h <= size.1);
            assert!(l.paste.x + l.paste.w <= l.cancel.x);
            assert!(l.close.y + l.close.h <= l.preview.y);
            assert!(l.preview.y + l.preview.h <= l.paste.y);
            assert_eq!(l.hit(l.panel.x, l.panel.y), None);
            for (r, button) in [
                (l.paste, PasteButton::Paste),
                (l.cancel, PasteButton::Cancel),
                (l.close, PasteButton::Close),
            ] {
                assert_eq!(l.hit(r.x + r.w / 2, r.y + r.h / 2), Some(button));
            }
        }
    }
}

/// A BITMAPINFOHEADER DIB, `w`x`h` (negative `h` = top-down), followed by `pixels`.
fn dib(w: i32, h: i32, bpp: u16, compression: u32, pixels: &[u8]) -> Vec<u8> {
    let mut d = Vec::new();
    for v in [40u32, w as u32, h as u32] {
        d.extend(v.to_le_bytes());
    }
    d.extend(1u16.to_le_bytes());
    d.extend(bpp.to_le_bytes());
    d.extend(compression.to_le_bytes());
    d.extend([0u8; 20]); // size, resolution, colours used (0), important
    if compression == 3 {
        for m in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF] {
            d.extend(m.to_le_bytes());
        }
    }
    d.extend(pixels);
    d
}

fn decode(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

#[test]
fn bottom_up_24_bit_dib_becomes_opaque_rgba() {
    // 1x2, bottom row first, each row padded to 4 bytes: blue below, red on top.
    let d = dib(1, 2, 24, 0, &[255, 0, 0, 0, 0, 0, 255, 0]);
    assert_eq!(
        decode(&dib_to_png(&d).unwrap()),
        (1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255])
    );
}

#[test]
fn top_down_32_bit_bitfields_keeps_alpha_unless_all_zero() {
    let d = dib(2, -1, 32, 3, &[0, 0, 255, 128, 0, 255, 0, 0]);
    assert_eq!(
        decode(&dib_to_png(&d).unwrap()).2,
        vec![255, 0, 0, 128, 0, 255, 0, 0]
    );
    let d = dib(1, -1, 32, 0, &[1, 2, 3, 0]);
    assert_eq!(decode(&dib_to_png(&d).unwrap()).2, vec![3, 2, 1, 255]);
}

/// The same bitmap as a CF_DIBV5: the masks sit inside a 124-byte header, and Windows repeats them after it.
#[test]
fn v5_dib_with_or_without_repeated_masks() {
    let v4 = dib(1, -1, 32, 3, &[]);
    let mut d = 124u32.to_le_bytes().to_vec();
    d.extend(&v4[4..52]);
    d.resize(124, 0);
    let px = [9, 8, 7, 255];
    let plain = [&d[..], &px].concat();
    let repeated = [&d[..], &d[40..52], &px].concat();
    assert_eq!(decode(&dib_to_png(&plain).unwrap()).2, vec![7, 8, 9, 255]);
    assert_eq!(
        decode(&dib_to_png(&repeated).unwrap()).2,
        vec![7, 8, 9, 255]
    );
}

#[test]
fn unreadable_dibs_are_none() {
    assert!(
        dib_to_png(&dib(1, 1, 8, 0, &[0; 8])).is_none(),
        "palette bitmaps are not read"
    );
    assert!(
        dib_to_png(&dib(4, 4, 24, 0, &[0; 4])).is_none(),
        "truncated pixels"
    );
    assert!(
        dib_to_png(&dib(i32::MAX, i32::MAX, 32, 0, &[])).is_none(),
        "huge sizes don't overflow"
    );
    assert!(dib_to_png(&[1, 2]).is_none());
}

#[test]
fn paths_quote_when_needed_and_map_to_wsl() {
    let p = [r"C:\a.png".to_string(), r"D:\My Files\b.png".to_string()];
    assert_eq!(paths_text(&p, false), r#"C:\a.png "D:\My Files\b.png""#);
    assert_eq!(paths_text(&p, true), "/mnt/c/a.png '/mnt/d/My Files/b.png'");
    assert_eq!(
        paths_text(&[r"C:\it's.png".to_string()], true),
        r"'/mnt/c/it'\''s.png'"
    );
}

#[test]
fn save_png_sweeps_old_pastes_only() {
    let dir = std::env::temp_dir().join(format!("bratan-paste-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let first = save_png(&dir, b"one", SystemTime::now()).unwrap();
    std::fs::write(dir.join("keep.txt"), b"x").unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), b"one");
    // Two days on, the first paste is old enough to go; other files stay.
    let later = SystemTime::now() + Duration::from_secs(2 * 24 * 60 * 60);
    let second = save_png(&dir, b"two", later).unwrap();
    assert!(!first.exists() && second.exists() && dir.join("keep.txt").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
