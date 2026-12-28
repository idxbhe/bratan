#![cfg(windows)]
//! Several grids and chrome drawn through one pipeline in one submit.
use std::rc::Rc;

use bratan_client::atlas::GlyphAtlas;
use bratan_client::font::FontStack;
use bratan_client::gpu::Gpu;
use bratan_client::grid::{Batch, DrawOpts, GridRenderer, Pipeline};
use bratan_client::paint::{Painter, text_width};
use bratan_proto::model::Rect;
use bratan_proto::{Colors, CursorShape, CursorState, FrameDelta, Scrollbar};

fn frame(bg: (u8, u8, u8)) -> FrameDelta {
    FrameDelta {
        seq: 1,
        full: true,
        cols: 4,
        rows: 2,
        dirty_rows: vec![],
        cursor: CursorState {
            x: 0,
            y: 0,
            visible: false,
            style: CursorShape::Block,
        },
        colors: Colors {
            fg: (255, 255, 255),
            bg,
            cursor: None,
            palette: vec![(0, 0, 0); 256],
        },
        scrollbar: Scrollbar {
            total: 2,
            offset: 0,
            len: 2,
        },
        title: None,
        images: vec![],
        search: None,
    }
}

fn opts() -> DrawOpts {
    DrawOpts {
        cursor: Default::default(),
        font: 0,
        selection: None,
        selection_color: (1, 1, 1),
        cursor_blink_on: true,
        focused: true,
        opacity: 1.0,
    }
}

const CLEAR: [f32; 4] = [50.0 / 255.0, 60.0 / 255.0, 70.0 / 255.0, 1.0];

#[test]
fn two_grids_render_into_disjoint_rects() {
    let gpu = Gpu::new().unwrap();
    let fonts = FontStack::new(&["Cascadia Mono".into()], 12.0, 96, &[]).unwrap();
    let mut atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let pipe = Rc::new(Pipeline::new(&gpu).unwrap());
    let (mut a, mut b) = (
        GridRenderer::with_pipeline(pipe.clone()),
        GridRenderer::with_pipeline(pipe.clone()),
    );
    a.apply(&frame((1, 2, 3)), &fonts);
    b.apply(&frame((9, 8, 7)), &fonts);
    let off = gpu.offscreen(200, 100).unwrap();
    let m = fonts.metrics();
    let (mut qa, mut qb) = (Vec::new(), Vec::new());
    a.push_quads(
        &mut qa,
        &gpu,
        &mut atlas,
        &fonts,
        (0.0, 0.0),
        &m,
        &opts(),
        Some(Rect {
            x: 0,
            y: 0,
            w: 90,
            h: 100,
        }),
    );
    b.push_quads(
        &mut qb,
        &gpu,
        &mut atlas,
        &fonts,
        (110.0, 0.0),
        &m,
        &opts(),
        Some(Rect {
            x: 110,
            y: 0,
            w: 90,
            h: 100,
        }),
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (200, 100),
        &atlas,
        &[
            Batch {
                quads: qa,
                texture: None,
            },
            Batch {
                quads: qb,
                texture: None,
            },
        ],
        CLEAR,
    );
    assert_eq!(off.read_pixel(&gpu, 45, 50), [1, 2, 3, 255]);
    assert_eq!(off.read_pixel(&gpu, 150, 50), [9, 8, 7, 255]);
    assert_eq!(
        off.read_pixel(&gpu, 100, 50),
        [50, 60, 70, 255],
        "the gap shows the chrome color"
    );
}

#[test]
fn painter_text_draws_glyph_pixels() {
    let gpu = Gpu::new().unwrap();
    let fonts = FontStack::new(&["Cascadia Mono".into()], 12.0, 96, &[]).unwrap();
    let mut atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(200, 100).unwrap();
    let mut q = Vec::new();
    let advance =
        Painter { q: &mut q }.text(&gpu, &mut atlas, &fonts, 10, 20, "WW", (255, 255, 255), 1.0);
    assert_eq!(advance, text_width(&fonts, "WW"));
    assert_eq!(advance, 2 * fonts.metrics().w as i32);
    pipe.submit(
        &gpu,
        off.rtv(),
        (200, 100),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0, 0.0, 0.0, 1.0],
    );
    let m = fonts.metrics();
    let mut lit = 0;
    for y in 20..20 + m.h {
        for x in 10..10 + advance as u32 {
            if off.read_pixel(&gpu, x, y) != [0, 0, 0, 255] {
                lit += 1;
            }
        }
    }
    assert!(lit > 20, "only {lit} lit pixels for two W glyphs");
    assert_eq!(
        off.read_pixel(&gpu, 150, 90),
        [0, 0, 0, 255],
        "nothing outside the text"
    );
}

#[test]
fn painter_rect_alpha_blends() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 256).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(40, 40).unwrap();
    let mut q = Vec::new();
    Painter { q: &mut q }.rect(
        Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 40,
        },
        (255, 0, 0),
        0.5,
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (40, 40),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0, 0.0, 1.0, 1.0],
    );
    let [r, g, b, a] = off.read_pixel(&gpu, 10, 10);
    assert!(
        (i32::from(r) - 128).abs() <= 2 && g == 0 && (i32::from(b) - 128).abs() <= 2 && a == 255,
        "{r} {g} {b} {a}"
    );
    assert_eq!(off.read_pixel(&gpu, 30, 10), [0, 0, 255, 255]);
}

#[test]
fn rounded_top_tab_cuts_only_its_top_corners() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(80, 40).unwrap();
    let mut q = Vec::new();
    Painter { q: &mut q }.rounded_top(
        Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 30,
        },
        (10, 20, 30),
        1.0,
        10.0,
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (80, 40),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0; 4],
    );
    assert_eq!(
        off.read_pixel(&gpu, 0, 0)[3],
        0,
        "the top-left corner is cut away"
    );
    assert_eq!(
        off.read_pixel(&gpu, 59, 0)[3],
        0,
        "so is the top-right corner"
    );
    assert_eq!(
        off.read_pixel(&gpu, 30, 15),
        [10, 20, 30, 255],
        "the body stays solid"
    );
    assert_eq!(
        off.read_pixel(&gpu, 0, 29)[3],
        255,
        "the bottom-left corner stays square"
    );
    assert_eq!(
        off.read_pixel(&gpu, 70, 10)[3],
        0,
        "outside the quad is untouched"
    );
}

#[test]
fn bar_with_hole_leaves_the_card_shape_clear_and_keeps_the_corners() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(100, 40).unwrap();
    let mut q = Vec::new();
    // A 100x32 bar with a card at (20, 4) 60x28, radius 8.
    Painter { q: &mut q }.bar_with_hole(
        Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 32,
        },
        Rect {
            x: 20,
            y: 4,
            w: 60,
            h: 28,
        },
        8.0,
        (30, 40, 50),
        1.0,
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (100, 40),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0; 4],
    );
    assert_eq!(
        off.read_pixel(&gpu, 5, 5),
        [30, 40, 50, 255],
        "the bar is painted outside the card"
    );
    assert_eq!(
        off.read_pixel(&gpu, 50, 20)[3],
        0,
        "the card's body is left clear"
    );
    assert_eq!(
        off.read_pixel(&gpu, 21, 6),
        [30, 40, 50, 255],
        "the rounded corner notch stays bar coloured"
    );
    assert_eq!(
        off.read_pixel(&gpu, 50, 1),
        [30, 40, 50, 255],
        "the bar above the card is painted"
    );
}

#[test]
fn rounded_top_border_paints_only_its_outline() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(80, 40).unwrap();
    let mut q = Vec::new();
    Painter { q: &mut q }.rounded_top_border(
        Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 30,
        },
        (200, 200, 200),
        1.0,
        8.0,
        1.0,
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (80, 40),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0; 4],
    );
    assert_eq!(
        off.read_pixel(&gpu, 30, 0),
        [200, 200, 200, 255],
        "a 1 px line on top"
    );
    assert_eq!(
        off.read_pixel(&gpu, 0, 15),
        [200, 200, 200, 255],
        "a 1 px line on the side"
    );
    assert_eq!(
        off.read_pixel(&gpu, 30, 15)[3],
        0,
        "the interior stays clear for the see-through fill"
    );
    assert_eq!(
        off.read_pixel(&gpu, 30, 29)[3],
        0,
        "no line along the bottom"
    );
    assert_eq!(
        off.read_pixel(&gpu, 59, 15),
        [200, 200, 200, 255],
        "the right side has its line"
    );
}

#[test]
fn arc_strokes_only_the_ring() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 1024).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(40, 40).unwrap();
    let mut q = Vec::new();
    // A quarter of a 10 px circle centred at the quad's top-left.
    Painter { q: &mut q }.arc(
        Rect {
            x: 0,
            y: 0,
            w: 12,
            h: 12,
        },
        (0.0, 0.0),
        10.0,
        1.0,
        (220, 210, 200),
        1.0,
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (40, 40),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0; 4],
    );
    // A pixel whose centre (7.5, 7.5) is 10.6 px from the centre is off the ring; (7.5, 6.5) is 9.9 px.
    let on = off.read_pixel(&gpu, 7, 6);
    assert!(on[3] > 100, "a pixel on the ring is painted: {on:?}");
    assert_eq!(off.read_pixel(&gpu, 2, 2)[3], 0, "the middle is empty");
    assert_eq!(
        off.read_pixel(&gpu, 11, 11)[3],
        0,
        "outside the ring is empty"
    );
}

#[test]
fn selected_tab_contour_has_symmetric_feet_without_vertical_tails() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 256).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    for scale in [1, 2, 3] {
        let w = 120 * scale;
        let h = 32 * scale;
        let off = gpu.offscreen(w, h).unwrap();
        let mut q = Vec::new();
        let bar = Rect {
            x: 0,
            y: 0,
            w: w as i32,
            h: h as i32,
        };
        let body = Rect {
            x: 30 * scale as i32,
            y: 4 * scale as i32,
            w: 60 * scale as i32,
            h: 28 * scale as i32,
        };
        Painter { q: &mut q }.tab_surface(
            bar,
            body,
            (6 * scale) as f32,
            (20, 20, 20),
            (40, 40, 40),
            1.0,
            (220, 220, 220),
        );
        pipe.submit(
            &gpu,
            off.rtv(),
            (w, h),
            &atlas,
            &[Batch {
                quads: q,
                texture: None,
            }],
            [0.0; 4],
        );
        for y in [4 * scale, 8 * scale, h - 6 * scale, h - 3 * scale, h - 1] {
            for x in 22 * scale..40 * scale {
                let left = off.read_pixel(&gpu, x, y);
                let right = off.read_pixel(&gpu, w - 1 - x, y);
                assert!(
                    left.iter()
                        .zip(right)
                        .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 2),
                    "asymmetric contour at {x},{y}, scale {scale}: {left:?} vs {right:?}"
                );
            }
        }
        assert_eq!(
            off.read_pixel(&gpu, 30 * scale, h - 1),
            [40, 40, 40, 255],
            "no vertical border tail at scale {scale}"
        );
        assert_eq!(
            off.read_pixel(&gpu, 10 * scale, h - 1),
            [220, 220, 220, 255],
            "content edge stays one pixel wide"
        );
        assert_eq!(
            off.read_pixel(&gpu, 60 * scale, h - 1),
            [40, 40, 40, 255],
            "the card opens into the content"
        );
    }
}

#[test]
fn selected_tab_surface_keeps_transparency_through_the_feet() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 256).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(100, 32).unwrap();
    let mut q = Vec::new();
    Painter { q: &mut q }.tab_surface(
        Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 32,
        },
        Rect {
            x: 4,
            y: 4,
            w: 60,
            h: 28,
        },
        6.0,
        (20, 20, 20),
        (40, 40, 40),
        0.5,
        (220, 220, 220),
    );
    pipe.submit(
        &gpu,
        off.rtv(),
        (100, 32),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0; 4],
    );
    for (x, y) in [(30, 20), (4, 31), (63, 31)] {
        let pixel = off.read_pixel(&gpu, x, y);
        assert!(
            (i32::from(pixel[3]) - 128).abs() <= 1,
            "card opacity at {x},{y}: {pixel:?}"
        );
    }
    // The first card has only a 4 px gap, yet its corner still uses the full 6 px radius.
    assert_eq!(off.read_pixel(&gpu, 4, 4), [20, 20, 20, 255]);
}

#[test]
fn close_highlight_preserves_tab_outline_and_rounded_corner() {
    let gpu = Gpu::new().unwrap();
    let atlas = GlyphAtlas::new(&gpu, 256).unwrap();
    let pipe = Pipeline::new(&gpu).unwrap();
    let off = gpu.offscreen(100, 32).unwrap();
    let mut q = Vec::new();
    let body = Rect {
        x: 10,
        y: 4,
        w: 60,
        h: 28,
    };
    let button = Rect {
        x: 46,
        y: 4,
        w: 24,
        h: 28,
    };
    {
        let mut painter = Painter { q: &mut q };
        painter.tab_surface(
            Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 32,
            },
            body,
            6.0,
            (20, 20, 20),
            (40, 40, 40),
            1.0,
            (220, 220, 220),
        );
    }
    pipe.submit(
        &gpu,
        off.rtv(),
        (100, 32),
        &atlas,
        &[Batch {
            quads: q.clone(),
            texture: None,
        }],
        [0.0; 4],
    );
    let outside_circle = off.read_pixel(&gpu, 49, 9);
    let corner = off.read_pixel(&gpu, 69, 4);
    let edge = off.read_pixel(&gpu, 69, 16);
    let top = off.read_pixel(&gpu, 55, 4);
    Painter { q: &mut q }.button_highlight(button, (100, 100, 100));
    pipe.submit(
        &gpu,
        off.rtv(),
        (100, 32),
        &atlas,
        &[Batch {
            quads: q,
            texture: None,
        }],
        [0.0; 4],
    );
    assert_eq!(off.read_pixel(&gpu, 49, 9), outside_circle);
    assert_eq!(
        off.read_pixel(&gpu, 69, 4),
        corner,
        "highlight must leave the rounded corner clear"
    );
    assert_eq!(
        off.read_pixel(&gpu, 69, 16),
        edge,
        "highlight must preserve the side border"
    );
    assert_eq!(
        off.read_pixel(&gpu, 55, 4),
        top,
        "highlight must preserve the top border"
    );
    assert_eq!(off.read_pixel(&gpu, 55, 16), [100, 100, 100, 255]);
}
