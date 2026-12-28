//! Per-frame work must scale with the viewport, not the history (spec §6.3).
use std::time::{Duration, Instant};

use libghostty_vt::{RenderState, Terminal};
use wraith_server::frame_build::build_frame;

fn time_full_frames(scrollback_lines: usize) -> Duration {
    let mut t = Terminal::new(200, 60).unwrap();
    t.set_scrollback_max_lines(Some(20_000)).unwrap();
    for i in 0..(60 + scrollback_lines) {
        t.vt_write(format!("\x1b[3{}mline {i} {}\r\n", i % 8, "x".repeat(150)).as_bytes());
    }
    let mut rs = RenderState::new().unwrap();
    let start = Instant::now();
    for seq in 0..50 {
        let snap = rs.update(&t).unwrap();
        let f = build_frame(&snap, seq, true).unwrap();
        assert_eq!(f.dirty_rows.len(), 60);
    }
    start.elapsed()
}

#[test]
fn frame_cost_independent_of_scrollback() {
    let empty = time_full_frames(0);
    let full = time_full_frames(10_000);
    let ratio = full.as_secs_f64() / empty.as_secs_f64();
    assert!(ratio < 1.5, "empty {empty:?} vs 10k scrollback {full:?} (ratio {ratio:.2})");
}

#[test]
fn style_runs_respect_selection_and_inline_backgrounds() {
    use wraith_proto::{Color, StyleFlags};
    use libghostty_vt::selection::Selection;
    use libghostty_vt::terminal::{Point, PointCoordinate};

    let mut term = Terminal::new(10, 2).unwrap();
    let mut state = RenderState::new().unwrap();
    term.vt_write("a界bcd\x1b[1mef\x1b[0m\x1b[48;2;12;34;56m\x1b[K".as_bytes());
    let at = |x| {
        term.grid_ref(Point::Viewport(PointCoordinate { x, y: 0 }))
            .unwrap()
    };
    let sel = Selection::new(at(3), at(4), false);
    term.set_selection(Some(&sel)).unwrap();
    let frame = build_frame(&state.update(&term).unwrap(), 1, true).unwrap();
    let runs = &frame.dirty_rows[0].runs;
    let text: Vec<_> = runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(text, ["a界", "bc", "d", "ef", "  "]);
    assert!(runs[1].flags.has(StyleFlags::SELECTED));
    assert!(!runs[2].flags.has(StyleFlags::SELECTED));
    assert!(runs[3].flags.has(StyleFlags::BOLD));
    assert_eq!(runs[4].bg, Color::Rgb(12, 34, 56));
    assert_eq!(frame.dirty_rows[1].runs[0].bg, Color::Default);
}
