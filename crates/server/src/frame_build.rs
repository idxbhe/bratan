//! RenderState snapshot → `FrameDelta`. Touches only viewport rows (spec §6.3).
use bratan_proto::{
    Color, Colors, CursorShape, CursorState, FrameDelta, Row, Scrollbar, StyleFlags, StyleRun,
};
use libghostty_vt::error::Result;
use libghostty_vt::render::{CellIterator, CursorVisualStyle, Dirty, RowIterator, Snapshot};
use libghostty_vt::screen::{CellContentTag, CellWide};
use libghostty_vt::style::{RgbColor, Underline};

fn rgb(c: RgbColor) -> (u8, u8, u8) {
    (c.r, c.g, c.b)
}

/// Build a frame from `snap`, consuming its dirty state. `force_full` sends every row.
/// `scrollbar` and `title` are left for the caller (they live on the Terminal, not the snapshot).
pub fn build_frame(snap: &Snapshot<'_, '_>, seq: u64, force_full: bool) -> Result<FrameDelta> {
    let full = force_full || matches!(snap.dirty()?, Dirty::Full);
    let cols = snap.cols()?;
    let rows = snap.rows()?;
    let mut rows_it = RowIterator::new()?;
    let mut cells_it = CellIterator::new()?;
    // A full frame normally carries one entry per viewport row. Reserving only the
    // viewport-sized working set avoids repeated growth while keeping delta frames cheap.
    let mut dirty_rows = Vec::with_capacity(if full { rows as usize } else { 0 });
    let mut text = String::with_capacity(4);
    let initial_runs = usize::from(cols).min(4);
    let mut run_capacity = initial_runs;

    let mut it = rows_it.update(snap)?;
    let mut y: u16 = 0;
    while let Some(row) = it.next() {
        if full || row.dirty()? {
            let mut runs: Vec<StyleRun> = Vec::with_capacity(run_capacity);
            let mut cells = cells_it.update(row)?;
            let selection = row.selection()?;
            // Style ids are page-local. Reuse the previous run only within this row,
            // and never for a cell whose background is stored in the cell itself.
            let mut previous = None;
            for (x, raw) in row.cells_raw()?.enumerate() {
                if matches!(raw.wide()?, CellWide::SpacerTail | CellWide::SpacerHead) {
                    continue;
                }
                let x = x as u16;
                let selected = selection.is_some_and(|s| s.start_x <= x && x <= s.end_x);
                let tag = raw.content_tag()?;
                let style = match tag {
                    CellContentTag::Codepoint | CellContentTag::CodepointGrapheme => {
                        Some((raw.style_id()?, selected))
                    }
                    _ => None,
                };
                // Most output is a string of single codepoints in the same style.
                // Only visit the render iterator for a style change or a cluster.
                if tag == CellContentTag::Codepoint
                    && style == previous
                    && let Some(run) = runs.last_mut()
                {
                    run.text.push(match raw.codepoint()? {
                        0 => ' ',
                        cp => char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER),
                    });
                    continue;
                }
                previous = style;
                cells.select(x)?;
                let fg = cells
                    .fg_color()?
                    .map_or(Color::Default, |c| Color::Rgb(c.r, c.g, c.b));
                let bg = cells
                    .bg_color()?
                    .map_or(Color::Default, |c| Color::Rgb(c.r, c.g, c.b));
                let mut flags = if cells.has_styling()? {
                    flags(&cells.style()?)
                } else {
                    StyleFlags(0)
                };
                if selected {
                    flags.0 |= StyleFlags::SELECTED;
                }
                cells.graphemes_utf8(&mut text)?;
                if text.is_empty() {
                    text.push(' ');
                }
                match runs.last_mut() {
                    Some(r) if r.fg == fg && r.bg == bg && r.flags == flags => {
                        r.text.push_str(&text)
                    }
                    _ => runs.push(StyleRun {
                        fg,
                        bg,
                        flags,
                        hyperlink_id: 0,
                        text: text.clone(),
                    }),
                }
            }
            // Seed the next dirty row from the observed run count to limit growth on styled output.
            run_capacity = runs.len().max(initial_runs);
            // shortcut: hyperlink ids not reported yet; needed for OSC 8 (M3).
            dirty_rows.push(Row {
                y,
                runs,
                wrapped: row.raw_row()?.is_wrapped()?,
            });
        }
        row.set_dirty(false)?;
        y += 1;
    }
    snap.set_dirty(Dirty::Clean)?;

    let colors = snap.colors()?;
    let cursor = snap.cursor_viewport()?;
    Ok(FrameDelta {
        seq,
        full,
        cols,
        rows,
        dirty_rows,
        cursor: CursorState {
            x: cursor.map_or(0, |c| c.x),
            y: cursor.map_or(0, |c| c.y),
            visible: cursor.is_some() && snap.cursor_visible()?,
            style: match snap.cursor_visual_style()? {
                CursorVisualStyle::Bar => CursorShape::Bar,
                CursorVisualStyle::Underline => CursorShape::Underline,
                CursorVisualStyle::BlockHollow => CursorShape::BlockHollow,
                _ => CursorShape::Block,
            },
        },
        colors: Colors {
            fg: rgb(colors.foreground),
            bg: rgb(colors.background),
            cursor: colors.cursor.map(rgb),
            palette: if full {
                colors.palette.iter().copied().map(rgb).collect()
            } else {
                Vec::new()
            },
        },
        scrollbar: Scrollbar {
            total: 0,
            offset: 0,
            len: 0,
        },
        title: None,
        images: Vec::new(),
        search: None,
    })
}

fn flags(s: &libghostty_vt::style::Style) -> StyleFlags {
    let mut f = 0;
    for (on, bit) in [
        (s.bold, StyleFlags::BOLD),
        (s.italic, StyleFlags::ITALIC),
        (s.faint, StyleFlags::FAINT),
        (s.inverse, StyleFlags::INVERSE),
        (s.invisible, StyleFlags::INVISIBLE),
        (s.strikethrough, StyleFlags::STRIKE),
        (s.blink, StyleFlags::BLINK),
        (
            matches!(
                s.underline,
                Underline::Single | Underline::Dotted | Underline::Dashed
            ),
            StyleFlags::UNDERLINE,
        ),
        (
            matches!(s.underline, Underline::Double),
            StyleFlags::DOUBLE_UNDERLINE,
        ),
        (
            matches!(s.underline, Underline::Curly),
            StyleFlags::CURLY_UNDERLINE,
        ),
    ] {
        if on {
            f |= bit;
        }
    }
    StyleFlags(f)
}
