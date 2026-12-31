//! Ease confirmed wheel movement without changing the server's viewport or input timing.
use std::time::{Duration, Instant};

use bratan_proto::Scrollbar;

use super::{CachedRow, GridRenderer, Quad};

const DURATION: Duration = Duration::from_millis(115);

#[derive(Default)]
pub(super) struct Scroll {
    viewport: Option<Scrollbar>,
    wheel: Option<(bool, Instant)>,
    slide: Option<Slide>,
    offset: f32,
}

struct Slide {
    start: Instant,
    // Positive offsets reveal rows above the new viewport, negative ones below it.
    from: f32,
    edge: Vec<CachedRow>,
}

impl Slide {
    fn remaining(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / DURATION.as_secs_f32();
        self.from * (1.0 - t).max(0.0).powi(3)
    }
}

impl GridRenderer {
    pub(crate) fn note_wheel(&mut self, up: bool, now: Instant) {
        self.scroll.wheel = Some((up, now));
    }

    pub(crate) fn stop_scroll(&mut self) -> bool {
        self.scroll.wheel = None;
        self.scroll.offset = 0.0;
        self.scroll.slide.take().is_some()
    }

    /// Keep requesting compositor-paced frames until the exact final position is drawn.
    pub(crate) fn tick_scroll(&mut self, now: Instant, enabled: bool) -> bool {
        if !enabled {
            self.stop_scroll();
            return false;
        }
        self.scroll.offset = self.scroll.remaining(now);
        if self.scroll.offset == 0.0 {
            self.scroll.slide = None;
        }
        self.scroll.slide.is_some()
    }
}

impl Scroll {
    fn remaining(&self, now: Instant) -> f32 {
        self.slide.as_ref().map_or(0.0, |s| s.remaining(now))
    }

    pub(super) fn update(
        &mut self,
        rows: &[CachedRow],
        next: Scrollbar,
        compatible: bool,
        now: Instant,
    ) {
        let Some(old) = self.viewport.replace(next) else {
            return;
        };
        if !compatible || old.len != next.len || old.total != next.total {
            self.wheel = None;
            self.slide = None;
            return;
        }
        if old.offset == next.offset {
            return;
        }
        let distance = next.offset.abs_diff(old.offset);
        let up = next.offset < old.offset;
        // A wheel gesture can produce several replies, or one coalesced frame.
        // Exclude typing, search jumps and ordinary output without a recent wheel event.
        if distance >= rows.len() as u64
            || !self.wheel.is_some_and(|(dir, at)| {
                dir == up && now.saturating_duration_since(at) < Duration::from_millis(200)
            })
        {
            self.slide = None;
            return;
        }
        let delta = if up {
            -(distance as i32)
        } else {
            distance as i32
        };
        self.retarget(rows, delta, now);
    }

    fn retarget(&mut self, rows: &[CachedRow], delta: i32, now: Instant) {
        // Carry the unfinished distance into the next step, even on reversal.
        // Bound both visual lag and the number of shaped rows retained during fast scrolling.
        let len = rows.len() as i32;
        let limit = len.min(12) as f32;
        let from = (self.remaining(now) + delta as f32).clamp(-limit, limit);
        let count = from.abs().ceil() as i32;
        let first = if from > 0.0 {
            delta - count
        } else {
            delta + len
        };
        let edge = self
            .rows(rows)
            .filter(|(y, _)| (first..first + count).contains(y))
            .map(|(_, row)| row.clone())
            .collect();
        self.slide = Some(Slide {
            start: now,
            from,
            edge,
        });
    }

    pub(super) fn rows<'a>(
        &'a self,
        rows: &'a [CachedRow],
    ) -> impl Iterator<Item = (i32, &'a CachedRow)> {
        let (before, after): (&[CachedRow], &[CachedRow]) = match &self.slide {
            Some(s) if s.from > 0.0 => (&s.edge, &[]),
            Some(s) => (&[], &s.edge),
            None => (&[], &[]),
        };
        let first = -(before.len() as i32);
        (first..).zip(before.iter().chain(rows).chain(after))
    }

    // Only shift grid content. Pane backgrounds, padding and overlays stay fixed.
    pub(super) fn shift_and_clip(&self, quads: &mut [Quad], top: f32, height: f32, rows: usize) {
        if self.slide.is_none() {
            return;
        }
        let dy = (self.offset * height).round();
        let bottom = top + rows as f32 * height;
        for q in quads {
            let y = q.pos[1] + dy;
            let end = y + q.size[1];
            let a = y.max(top);
            let b = end.min(bottom);
            if b <= a {
                q.size[1] = 0.0;
                continue;
            }
            if a != y || b != end {
                let scale = (q.uv[3] - q.uv[1]) / q.size[1];
                q.uv[1] += (a - y) * scale;
                q.uv[3] -= (end - b) * scale;
                q.size[1] = b - a;
            }
            q.pos[1] = a;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(first: usize) -> Vec<CachedRow> {
        (first..first + 10)
            .map(|n| CachedRow {
                text: n.to_string(),
                ..Default::default()
            })
            .collect()
    }

    fn bar(offset: u64) -> Scrollbar {
        Scrollbar {
            total: 100,
            offset,
            len: 10,
        }
    }

    #[test]
    fn only_confirmed_wheel_motion_animates() {
        let now = Instant::now();
        let mut s = Scroll::default();
        s.update(&rows(0), bar(0), true, now);
        s.update(&rows(0), bar(3), true, now);
        assert!(s.slide.is_none());
        s.wheel = Some((true, now));
        s.update(&rows(3), bar(3), true, now);
        assert!(s.slide.is_none());
        s.update(&rows(3), bar(2), true, now);
        assert_eq!(s.remaining(now), -1.0);
        assert_eq!(s.remaining(now + DURATION), 0.0);
        assert_eq!(s.rows(&rows(2)).last().unwrap().1.text, "12");
        s.update(&rows(2), bar(1), false, now);
        assert!(s.slide.is_none());
        s.wheel = Some((true, now));
        s.update(&rows(1), bar(0), true, now + Duration::from_secs(1));
        assert!(s.slide.is_none());
    }

    #[test]
    fn successive_steps_and_reversal_keep_outgoing_rows_in_order() {
        let now = Instant::now();
        let mut s = Scroll::default();
        s.retarget(&rows(0), 3, now);
        s.retarget(&rows(3), 3, now);
        assert_eq!(s.remaining(now), 6.0);
        s.retarget(&rows(6), -3, now);
        assert_eq!(s.remaining(now), 3.0);
        let text: Vec<_> = s
            .rows(&rows(3))
            .map(|(_, r)| r.text.parse::<usize>().unwrap())
            .collect();
        assert_eq!(text, (0..13).collect::<Vec<_>>());
        let mid = now + DURATION / 2;
        assert!((s.remaining(mid) - 0.375).abs() < 0.001);
        s.retarget(&rows(3), -3, mid);
        assert_eq!(s.remaining(mid), -2.625);
        assert_eq!(s.rows(&rows(0)).last().unwrap().1.text, "12");
    }

    #[test]
    fn pixel_motion_clips_glyphs_at_both_edges_of_the_pane() {
        let mut s = Scroll::default();
        s.retarget(&rows(0), 1, Instant::now());
        s.offset = 0.25;
        let mut quads = [0.0, 10.0, 30.0, 50.0].map(|y| Quad {
            pos: [0.0, y],
            size: [10.0, 20.0],
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [1.0; 4],
            kind: 1,
        });
        s.shift_and_clip(&mut quads, 10.0, 20.0, 2);
        assert_eq!(quads[0].pos[1], 10.0);
        assert_eq!(quads[0].uv[1], 0.25);
        assert_eq!(quads[1].pos[1], 15.0);
        assert_eq!(quads[2].size[1], 15.0);
        assert_eq!(quads[2].uv[3], 0.75);
        assert_eq!(quads[3].size[1], 0.0);
    }
}
