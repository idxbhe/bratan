//! Chrome drawing: solid rectangles and text appended to the same quad list the pane grids use,
//! so a whole window is one submit (spec §4.2, §6.1). Text uses the terminal font and cell metrics.
use bratan_proto::StyleFlags;
use bratan_proto::model::Rect;
use unicode_width::UnicodeWidthStr;

use crate::atlas::{GlyphAtlas, GlyphKey};
use crate::font::FontStack;
use crate::font_table::FontId;
use crate::gpu::Gpu;
use crate::grid::Quad;

type Rgb = (u8, u8, u8);

fn color(c: Rgb, a: f32) -> [f32; 4] {
    [
        f32::from(c.0) / 255.0,
        f32::from(c.1) / 255.0,
        f32::from(c.2) / 255.0,
        a,
    ]
}

/// Width of `s` in pixels: its cells times the cell width.
pub fn text_width(fonts: &FontStack, s: &str) -> i32 {
    (s.width() as u32 * fonts.metrics().w) as i32
}

pub struct Painter<'a> {
    pub q: &'a mut Vec<Quad>,
}

impl Painter<'_> {
    pub fn rounded_box(&mut self, r: Rect, rgb: Rgb, radius: f32, stroke: f32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.q.push(Quad {
            pos: [r.x as f32, r.y as f32],
            size: [r.w as f32, r.h as f32],
            uv: [radius, stroke, 0.0, 0.0],
            color: color(rgb, 1.0),
            kind: 11,
        });
    }

    pub fn tab_highlight(&mut self, body: Rect, radius: f32, rgb: Rgb, alpha: f32) {
        if body.w <= 0 || body.h <= 0 {
            return;
        }
        let radius = radius
            .min(body.w as f32 / 2.0)
            .min(body.h as f32 / 2.0)
            .max(1.0);
        self.q.push(Quad {
            pos: [body.x as f32, body.y as f32],
            size: [body.w as f32, body.h as f32],
            uv: [radius, 0.0, 0.0, body.w as f32],
            color: color(rgb, alpha),
            kind: 8,
        });
    }

    /// Center a circular wash on the glyph, inset from the button border.
    pub fn button_highlight(&mut self, button: Rect, rgb: Rgb) {
        let radius = button.w.min(button.h) * 5 / 12;
        let circle = Rect {
            x: button.x + button.w / 2 - radius,
            y: button.y + button.h / 2 - radius,
            w: 2 * radius,
            h: 2 * radius,
        };
        self.rounded_box(circle, rgb, radius as f32, 0.0);
    }

    /// Paint the bar, selected card and continuous content border from the same contour.
    #[allow(
        clippy::too_many_arguments,
        reason = "geometry and colors for one tab surface"
    )]
    pub fn tab_surface(
        &mut self,
        bar: Rect,
        body: Rect,
        radius: f32,
        bar_bg: Rgb,
        bg: Rgb,
        opacity: f32,
        border: Rgb,
    ) {
        if bar.w <= 0 || bar.h <= 0 || body.w <= 0 || body.h <= 0 {
            self.rect(bar, bar_bg, 1.0);
            return;
        }
        let radius = radius
            .min(body.w as f32 / 2.0)
            .min(body.h as f32 / 2.0)
            .max(1.0);
        for (kind, rgb, alpha) in [(7, bar_bg, 1.0), (8, bg, opacity), (9, border, 1.0)] {
            self.q.push(Quad {
                pos: [bar.x as f32, bar.y as f32],
                size: [bar.w as f32, bar.h as f32],
                uv: [
                    radius,
                    (body.x - bar.x) as f32,
                    (body.y - bar.y) as f32,
                    body.w as f32,
                ],
                color: color(rgb, alpha),
                kind,
            });
        }
    }

    pub fn rect(&mut self, r: Rect, rgb: Rgb, alpha: f32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.q.push(Quad {
            pos: [r.x as f32, r.y as f32],
            size: [r.w as f32, r.h as f32],
            uv: [0.0; 4],
            color: color(rgb, alpha),
            kind: 0,
        });
    }

    /// A circular arc stroke (radius `radius`, `stroke` pixels wide) inside `r`, centred at `centre`
    /// in pixels relative to `r`'s top-left corner. Used for the rounded joins between a tab and the
    /// terminal's top border.
    pub fn arc(
        &mut self,
        r: Rect,
        centre: (f32, f32),
        radius: f32,
        stroke: f32,
        rgb: Rgb,
        alpha: f32,
    ) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.q.push(Quad {
            pos: [r.x as f32, r.y as f32],
            size: [r.w as f32, r.h as f32],
            uv: [radius, stroke, centre.0, centre.1],
            color: color(rgb, alpha),
            kind: 6,
        });
    }

    /// A filled rectangle (`bar`) with a hole shaped like a tab card (`hole`, rounded at its top
    /// corners, flush with the bar's bottom). Outside the card the bar's colour is painted; inside it
    /// the pixels stay untouched, so the card drawn next is as see-through as the pane below.
    pub fn bar_with_hole(&mut self, bar: Rect, hole: Rect, radius: f32, rgb: Rgb, alpha: f32) {
        if bar.w <= 0 || bar.h <= 0 {
            return;
        }
        let cx = (hole.x - bar.x) as f32;
        let cy = (hole.y - bar.y) as f32;
        let radius = radius.min(hole.h as f32).min(hole.w as f32 / 2.0);
        self.q.push(Quad {
            pos: [bar.x as f32, bar.y as f32],
            size: [bar.w as f32, bar.h as f32],
            uv: [radius, cx, cy, hole.w as f32],
            color: color(rgb, alpha),
            kind: 5,
        });
    }

    /// A rectangle rounded on its two top corners (a tab); the radius is in pixels.
    pub fn rounded_top(&mut self, r: Rect, rgb: Rgb, alpha: f32, radius: f32) {
        self.rounded_top_with(r, rgb, alpha, radius, 0.0);
    }

    /// Just the outline of such a rectangle: `stroke` pixels wide on the top and sides, never the
    /// bottom. The interior is left alone, so a see-through fill drawn inside stays see-through.
    pub fn rounded_top_border(&mut self, r: Rect, rgb: Rgb, alpha: f32, radius: f32, stroke: f32) {
        self.rounded_top_with(r, rgb, alpha, radius, stroke);
    }

    fn rounded_top_with(&mut self, r: Rect, rgb: Rgb, alpha: f32, radius: f32, stroke: f32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let radius = radius.min(r.w as f32 / 2.0).min(r.h as f32);
        self.q.push(Quad {
            pos: [r.x as f32, r.y as f32],
            size: [r.w as f32, r.h as f32],
            uv: [radius, stroke, 0.0, 0.0],
            color: color(rgb, alpha),
            kind: 4,
        });
    }

    /// Draw `s` in the window font (table entry 0) with its top-left at (`x`, `y`); returns the advance in pixels.
    #[allow(clippy::too_many_arguments, reason = "one text run's full input")]
    pub fn text(
        &mut self,
        gpu: &Gpu,
        atlas: &mut GlyphAtlas,
        fonts: &FontStack,
        x: i32,
        y: i32,
        s: &str,
        rgb: Rgb,
        alpha: f32,
    ) -> i32 {
        self.text_in(gpu, atlas, fonts, 0, x, y, s, rgb, alpha)
    }

    /// Draw the first glyph of `s` with its ink centered in `r`; for icons whose fallback face doesn't fill a cell.
    #[allow(clippy::too_many_arguments, reason = "one glyph's full input")]
    pub fn icon(
        &mut self,
        gpu: &Gpu,
        atlas: &mut GlyphAtlas,
        fonts: &FontStack,
        r: Rect,
        s: &str,
        rgb: Rgb,
        alpha: f32,
    ) {
        let Some(g) = fonts.shape(s, StyleFlags(0)).into_iter().next() else {
            return;
        };
        let e = atlas.get(
            gpu,
            fonts,
            GlyphKey {
                font: 0,
                face: g.face,
                glyph: g.glyph,
                subpx: 0,
            },
        );
        if e.w == 0 {
            return;
        }
        self.q.push(Quad {
            pos: [
                (r.x + (r.w - i32::from(e.w)) / 2) as f32,
                (r.y + (r.h - i32::from(e.h)) / 2) as f32,
            ],
            size: [f32::from(e.w), f32::from(e.h)],
            uv: e.uv,
            color: color(rgb, alpha),
            kind: if e.color { 2 } else { 1 },
        });
    }

    /// `text` in `fonts`, which is table entry `font` (a pane's font, for IME preedit).
    #[allow(clippy::too_many_arguments, reason = "one text run's full input")]
    pub fn text_in(
        &mut self,
        gpu: &Gpu,
        atlas: &mut GlyphAtlas,
        fonts: &FontStack,
        font: FontId,
        x: i32,
        y: i32,
        s: &str,
        rgb: Rgb,
        alpha: f32,
    ) -> i32 {
        let m = fonts.metrics();
        if s.chars().any(|c| c != ' ') {
            for g in fonts.shape(s, StyleFlags(0)) {
                let e = atlas.get(
                    gpu,
                    fonts,
                    GlyphKey {
                        font,
                        face: g.face,
                        glyph: g.glyph,
                        subpx: 0,
                    },
                );
                if e.w == 0 {
                    continue;
                }
                let gx = x + (u32::from(g.cell) * m.w) as i32;
                self.q.push(Quad {
                    pos: [
                        (gx + i32::from(e.bearing.0)) as f32,
                        (y + m.baseline as i32 + i32::from(e.bearing.1)) as f32,
                    ],
                    size: [f32::from(e.w), f32::from(e.h)],
                    uv: e.uv,
                    color: color(rgb, alpha),
                    kind: if e.color { 2 } else { 1 },
                });
            }
        }
        text_width(fonts, s)
    }
}

/// Move quads already pushed by (`dx`, `dy`) and scale their opacity: how an overlay slides or fades
/// as one piece without each drawing call knowing about it.
pub fn shift(q: &mut [Quad], dx: f32, dy: f32, alpha: f32) {
    for quad in q {
        quad.pos[0] += dx;
        quad.pos[1] += dy;
        quad.color[3] *= alpha;
    }
}
