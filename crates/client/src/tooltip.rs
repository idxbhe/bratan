//! Tooltip geometry in the same character cells as the window's UI font.
use bratan_proto::model::Rect;
use unicode_width::UnicodeWidthChar;

// FontStack::shape advances a cell offset per character, including for emoji sequences.
fn cells(text: &str) -> usize {
    text.chars().filter_map(UnicodeWidthChar::width).sum()
}

pub struct Tooltip {
    /// Background, excluding the one-pixel border.
    pub rect: Rect,
    pub padding: (i32, i32),
    pub lines: Vec<String>,
}

/// Prefer word boundaries, but allow a long path or unbroken diagnostic to span lines.
fn wrap(text: &str, cols: usize, limit: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for mut rest in text.lines().map(str::trim) {
        while !rest.is_empty() {
            if lines.len() == limit {
                let last = &mut lines[limit - 1];
                let mut used = cells(last);
                while used >= cols {
                    used -= last.pop().unwrap().width().unwrap_or(0);
                }
                last.push('…');
                return lines;
            }
            let mut width = 0;
            let mut space = None;
            let mut end = rest.len();
            for (i, ch) in rest.char_indices() {
                if ch.is_whitespace() {
                    space = Some(i);
                }
                width += ch.width().unwrap_or(0);
                if width > cols {
                    end = space.unwrap_or(i);
                    break;
                }
            }
            lines.push(rest[..end].trim_end().to_owned());
            rest = rest[end..].trim_start();
        }
    }
    lines
}

/// Prefer the space below the control. Flip above the last rows and keep the border onscreen.
pub fn layout(
    text: &str,
    anchor: Rect,
    (width, height): (i32, i32),
    (cw, ch): (i32, i32),
) -> Option<Tooltip> {
    if cw <= 0 || ch <= 0 {
        return None;
    }
    let (px, py) = (cw, (ch / 4).max(2));
    let cols = ((width - 2 * (px + 1)) / cw).min(56);
    let rows = (height - 2 * (py + 1)) / ch;
    if cols < 2 || rows < 1 {
        return None;
    }
    let lines = wrap(text, cols as usize, rows as usize);
    let w = lines.iter().map(|line| cells(line)).max()? as i32 * cw + 2 * px;
    let h = lines.len() as i32 * ch + 2 * py;
    let x = (anchor.x + (anchor.w - w) / 2).clamp(1, width - w - 1);
    let below = anchor.y + anchor.h + 4;
    let above = anchor.y - h - 4;
    let y = if below + h < height || (above < 1 && height - below > anchor.y) {
        below
    } else {
        above
    };
    Some(Tooltip {
        rect: Rect {
            x,
            y: y.clamp(1, height - h - 1),
            w,
            h,
        },
        padding: (px, py),
        lines,
    })
}
