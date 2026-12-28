//! Clipboard conversions and the pending terminal paste confirmation.
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bratan_proto::model::Rect;
use bratan_proto::pane::PaneCmd;
use bratan_proto::wire::{ClientMsg, PaneId};
use bratan_proto::{KeyCode, Mods};
use bratan_server::profile::to_wsl_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteButton {
    Paste,
    Cancel,
    Close,
}

/// Keep the server's original request intact even if focus or the clipboard changes.
pub struct PasteDialog {
    pub(crate) pane: PaneId,
    text: String,
    pub lines: usize,
    pub preview: Vec<String>,
    pub(crate) selected: PasteButton,
    pub(crate) hovered: Option<PasteButton>,
    pub(crate) pressed: Option<PasteButton>,
}

impl PasteDialog {
    pub fn new(pane: PaneId, text: String) -> Self {
        // Count CR, LF and CRLF as line endings. Bound even a single very long line
        // before converting control characters for display.
        let mut lines = text.split_inclusive('\n').flat_map(|s| {
            let s = s.strip_suffix('\n').unwrap_or(s);
            s.strip_suffix('\r').unwrap_or(s).split('\r')
        });
        let preview: Vec<String> = lines
            .by_ref()
            .take(5)
            .map(|line| {
                let mut chars = line.chars();
                let mut label: String = chars
                    .by_ref()
                    .take(64)
                    .map(|c| match c {
                        '\t' => '→',
                        '\x1b' => '␛',
                        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
                        c if c.is_control() => '�',
                        c => c,
                    })
                    .collect();
                if chars.next().is_some() {
                    label.push('…');
                }
                label
            })
            .collect();
        let lines = (preview.len() + lines.count()).max(1);
        Self {
            pane,
            text,
            lines,
            preview,
            selected: PasteButton::Cancel,
            hovered: None,
            pressed: None,
        }
    }

    pub fn key(&mut self, code: KeyCode, mods: Mods) -> Option<PasteButton> {
        use PasteButton::*;
        match code {
            KeyCode::Escape => return Some(Cancel),
            KeyCode::F4 if mods.has(Mods::ALT) => return Some(Close),
            // A window shortcut such as Alt+Space must not activate Paste.
            _ if mods.has(Mods::CTRL | Mods::ALT | Mods::SUPER) => return None,
            KeyCode::Tab => {
                self.selected = if self.selected == Paste {
                    Cancel
                } else {
                    Paste
                }
            }
            KeyCode::ArrowLeft => self.selected = Paste,
            KeyCode::ArrowRight => self.selected = Cancel,
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => return Some(self.selected),
            _ => {}
        }
        None
    }

    pub fn respond(self, button: PasteButton) -> Option<ClientMsg> {
        (button == PasteButton::Paste).then_some(ClientMsg::Cmd {
            pane: self.pane,
            cmd: PaneCmd::PasteConfirmed(self.text),
        })
    }

    /// Shared by the painter and mouse hit testing, in UI font cells.
    pub fn layout(&self, client: (i32, i32), cell: (u32, u32)) -> PasteLayout {
        let (cw, ch) = (cell.0.max(1) as i32, cell.1.max(1) as i32);
        let (width, height) = client;
        let row = ch + 6;
        let pad = cw.min(width / 12).min(height / 12).max(0);
        let rows = ((height - 6 * pad - 2 * row) / ch).clamp(0, self.preview.len() as i32);
        let w = (60 * cw).min(width - 2 * pad).max(0);
        let h = (4 * pad + 2 * row + rows * ch).min(height).max(0);
        let x = (width - w) / 2;
        let y = (height - h) / 2;
        let panel = Rect { x, y, w, h };
        let button_w = (11 * cw).min((w - 3 * pad) / 2).max(0);
        let button_h = row.min((h - 4 * pad) / 2).max(0);
        let cancel = Rect {
            x: x + w - pad - button_w,
            y: y + h - pad - button_h,
            w: button_w,
            h: button_h,
        };
        let paste = Rect {
            x: cancel.x - pad - button_w,
            ..cancel
        };
        let close_w = button_h.min(button_w);
        let close = Rect {
            x: x + w - pad - close_w,
            y: y + pad,
            w: close_w,
            h: button_h,
        };
        let preview = Rect {
            x: x + pad,
            y: close.y + button_h + pad,
            w: w - 2 * pad,
            h: rows * ch,
        };
        PasteLayout {
            panel,
            close,
            preview,
            paste,
            cancel,
        }
    }
}

pub struct PasteLayout {
    pub panel: Rect,
    pub close: Rect,
    pub preview: Rect,
    pub paste: Rect,
    pub cancel: Rect,
}

impl PasteLayout {
    pub fn hit(&self, x: i32, y: i32) -> Option<PasteButton> {
        [
            (self.paste, PasteButton::Paste),
            (self.cancel, PasteButton::Cancel),
            (self.close, PasteButton::Close),
        ]
        .into_iter()
        .find_map(|(r, b)| r.contains(x, y).then_some(b))
    }
}

/// Saved images older than this are deleted when the next one is saved; the agent reads the file
/// some time after the paste, so it can't be deleted at once.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// `paths` as one line of text for the pane: WSL paths for a WSL pane, each quoted when it needs it.
/// shortcut: assumes WSL's default `/mnt` automount root; run `wslpath` if someone changes it.
pub fn paths_text(paths: &[String], wsl: bool) -> String {
    let one = |p: &String| {
        if wsl {
            // Windows names may hold a `'`, which would end the quotes in a POSIX shell.
            quote(&to_wsl_path(p), '\'', r"'\''")
        } else {
            quote(p, '"', "") // `"` can't be in a Windows name.
        }
    };
    paths.iter().map(one).collect::<Vec<_>>().join(" ")
}

fn quote(p: &str, q: char, escaped: &str) -> String {
    if p.chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-/\\:~+@=".contains(c))
    {
        p.to_string()
    } else {
        format!("{q}{}{q}", p.replace(q, escaped))
    }
}

/// Write `png` to `dir` as `paste-<ms>.png`, first deleting saved pastes older than a day.
pub fn save_png(dir: &Path, png: &[u8], now: SystemTime) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for e in std::fs::read_dir(dir)?.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > KEEP));
        if old && e.file_name().to_string_lossy().starts_with("paste-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let ms = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = dir.join(format!("paste-{ms}.png"));
    std::fs::write(&path, png)?;
    Ok(path)
}

/// A clipboard `CF_DIB` or `CF_DIBV5` (header + pixels) as a PNG. `None` for layouts it doesn't read.
/// shortcut: 24/32-bit only, with BI_BITFIELDS taken as the usual BGRA masks; add palette and
/// mask handling if a program puts only such bitmaps on the clipboard.
pub fn dib_to_png(d: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |o: usize| {
        d.get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let header = u32_at(0)? as usize;
    let (w, h) = (u32_at(4)? as i32, u32_at(8)? as i32);
    let bpp = usize::from(u16::from_le_bytes(d.get(14..16)?.try_into().unwrap()));
    let (compression, colors) = (u32_at(16)?, u32_at(32)? as usize);
    if !matches!(bpp, 24 | 32) || !matches!(compression, 0 | 3) || w <= 0 || h == 0 {
        return None;
    }
    // BI_BITFIELDS masks follow a plain BITMAPINFOHEADER. A V5 header holds them itself, but Windows
    // repeats them after it when it converts a bitmap.
    let masks = if compression == 3 && (header == 40 || d.get(header..header + 12) == d.get(40..52))
    {
        12
    } else {
        0
    };
    let start = header
        .checked_add(masks)?
        .checked_add(colors.checked_mul(4)?)?;
    let (w, rows) = (w as usize, h.unsigned_abs() as usize);
    let stride = w.checked_mul(bpp / 8)?.checked_add(3)? & !3;
    let px = d.get(start..start.checked_add(stride.checked_mul(rows)?)?)?;
    let mut rgba = Vec::with_capacity(w * rows * 4);
    for y in 0..rows {
        // A positive height means the rows are stored bottom-up.
        let row = &px[if h > 0 { rows - 1 - y } else { y } * stride..];
        for p in row.chunks(bpp / 8).take(w) {
            rgba.extend([p[2], p[1], p[0], if bpp == 32 { p[3] } else { 255 }]);
        }
    }
    // Most 32-bit bitmaps leave alpha at 0 and mean opaque.
    if bpp == 32 && rgba.chunks(4).all(|p| p[3] == 0) {
        rgba.chunks_mut(4).for_each(|p| p[3] = 255);
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w as u32, rows as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(&rgba).ok()?;
    Some(out)
}
