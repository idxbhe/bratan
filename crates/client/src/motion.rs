//! Chrome motion (spec §10 polish): values that are pure functions of time, evaluated when a frame is
//! drawn. Nothing runs between frames, so motion never delays input (spec §6.3).
use std::time::{Duration, Instant};

use bratan_proto::model::Rect;

/// Hover and press washes.
pub const FADE: Duration = Duration::from_millis(80);
/// Slides and overlay entrances.
pub const SLIDE: Duration = Duration::from_millis(120);
/// Overlay entrances stay visible longer than small chrome movements.
pub const OVERLAY_ENTER: Duration = Duration::from_millis(240);
pub const TAB_FADE: Duration = Duration::from_millis(360);
/// The once-only attention pulse.
pub const PULSE: Duration = Duration::from_millis(600);
/// One slow breath of `agent-tab-pulse`.
pub const BREATHE: Duration = Duration::from_millis(1600);
/// Frame pacing: running motion, and breathing alone (20 Hz is smooth for a 1.6 s wave).
const FRAME: Duration = Duration::from_millis(16);
const BREATHE_FRAME: Duration = Duration::from_millis(50);

/// Cubic ease-out over `t` in 0..=1 (clamped).
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// `base`, or nothing when Windows' "Show animations" is off.
pub fn duration(base: Duration, animations_on: bool) -> Duration {
    if animations_on { base } else { Duration::ZERO }
}

/// Fraction of `dur` elapsed since `start`; 1 for a zero duration.
fn progress(start: Instant, dur: Duration, now: Instant) -> f32 {
    if dur.is_zero() {
        1.0
    } else {
        now.saturating_duration_since(start).as_secs_f32() / dur.as_secs_f32()
    }
}

fn lerp(a: i32, b: i32, t: f32) -> i32 {
    a + ((b - a) as f32 * t).round() as i32
}

/// A rectangle that glides to each new target.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    from: Rect,
    to: Rect,
    start: Instant,
    dur: Duration,
}

impl Slide {
    pub fn new(r: Rect) -> Slide {
        Slide {
            from: r,
            to: r,
            start: Instant::now(),
            dur: Duration::ZERO,
        }
    }

    /// Head for `to`, starting from wherever the slide is now.
    pub fn retarget(&mut self, to: Rect, now: Instant, dur: Duration) {
        if to != self.to {
            *self = Slide {
                from: self.value(now),
                to,
                start: now,
                dur,
            };
        }
    }

    /// Jump to `to` (after a resize or DPI change: the old coordinates mean nothing now).
    pub fn snap(&mut self, to: Rect) {
        *self = Slide::new(to);
    }

    pub fn value(&self, now: Instant) -> Rect {
        let t = ease_out(progress(self.start, self.dur, now));
        let (a, b) = (self.from, self.to);
        Rect {
            x: lerp(a.x, b.x, t),
            y: lerp(a.y, b.y, t),
            w: lerp(a.w, b.w, t),
            h: lerp(a.h, b.h, t),
        }
    }

    pub fn active(&self, now: Instant) -> bool {
        self.from != self.to && progress(self.start, self.dur, now) < 1.0
    }
}

/// An opacity between 0 and 1 that eases toward on or off.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    from: f32,
    on: bool,
    start: Instant,
    dur: Duration,
}

impl Default for Fade {
    fn default() -> Fade {
        Fade {
            from: 0.0,
            on: false,
            start: Instant::now(),
            dur: Duration::ZERO,
        }
    }
}

impl Fade {
    pub fn set(&mut self, on: bool, now: Instant, dur: Duration) {
        if on != self.on {
            *self = Fade {
                from: self.value(now),
                on,
                start: now,
                dur,
            };
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    pub fn value(&self, now: Instant) -> f32 {
        let to = if self.on { 1.0 } else { 0.0 };
        self.from + (to - self.from) * ease_out(progress(self.start, self.dur, now))
    }

    pub fn active(&self, now: Instant) -> bool {
        progress(self.start, self.dur, now) < 1.0
    }
}

/// Rises 0 → 1 → 0 once over its duration, then stays 0.
#[derive(Clone, Copy, Debug)]
pub struct Pulse {
    start: Instant,
    dur: Duration,
}

impl Pulse {
    pub fn new(start: Instant, dur: Duration) -> Pulse {
        Pulse { start, dur }
    }

    pub fn value(&self, now: Instant) -> f32 {
        let t = progress(self.start, self.dur, now);
        if t >= 1.0 {
            0.0
        } else {
            (t * std::f32::consts::PI).sin()
        }
    }

    pub fn active(&self, now: Instant) -> bool {
        progress(self.start, self.dur, now) < 1.0
    }
}

/// Which attention dot: on a tab (its bar badge and sidebar row), a workspace row, or an agent row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dot {
    Tab(u64),
    Workspace(u64),
    Agent(u64),
}

/// What chrome positions depend on: the window size, the docked sidebar's width, the cell size and
/// the workspace shown. When any changes, slides jump instead of gliding from stale coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub client: (i32, i32),
    pub sidebar_w: i32,
    pub cell: (u32, u32),
    pub workspace: Option<u64>,
}

/// The chrome pieces that slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideSlot {
    /// The active tab's underline.
    Underline,
    /// The current workspace's accent bar in the sidebar.
    WsBar,
    /// The hover-revealed (floating) sidebar.
    Sidebar,
}

/// Everything in the chrome that moves, keyed by what it belongs to. Asked for values while a frame
/// is drawn; `active` says whether another frame is wanted.
#[derive(Default)]
pub struct Motion {
    /// Windows' "Show animations" setting.
    pub on: bool,
    slides: [Option<Slide>; 3],
    tab_positions: std::collections::HashMap<Option<u64>, Slide>,
    raised: Option<Option<u64>>,
    /// Slots that jump to their next target this frame (the layout changed under them).
    snap: [bool; 3],
    pub palette: Fade,
    popup: Fade,
    popup_mode: Option<crate::palette::Mode>,
    dropdown: Fade,
    dropdown_row: Option<usize>,
    pub find: Fade,
    pub toast: Fade,
    pub menu: Fade,
    /// The focused-window accent cue: eases between the inactive and the active colour.
    pub focus: Fade,
    terminal_tab: Option<crate::chrome::Hit>,
    terminal_fade: Fade,
    hover: Option<crate::chrome::Hit>,
    hover_fade: Fade,
    tabs: std::collections::HashMap<crate::chrome::Hit, Fade>,
    pulses: std::collections::HashMap<Dot, Pulse>,
    /// Dots lit in the model; `None` until the first model arrives (those dots light without a pulse).
    lit: Option<std::collections::HashSet<Dot>>,
    layout: Option<Layout>,
    /// `agent-tab-pulse`: when the breathing started, while some tab needs attention.
    breathing: Option<Instant>,
    /// Some other motion not kept here (a pane's content fading in) runs until this instant.
    hold_until: Option<Instant>,
}

impl Motion {
    pub fn new(on: bool) -> Motion {
        Motion {
            on,
            ..Motion::default()
        }
    }

    fn dur(&self, base: Duration) -> Duration {
        duration(base, self.on)
    }

    pub fn terminal_dim(
        &mut self,
        tab: Option<crate::chrome::Hit>,
        now: Instant,
        seconds: f32,
    ) -> f32 {
        if tab != self.terminal_tab || seconds == 0.0 {
            let switching = self.terminal_tab.is_some() && tab.is_some();
            self.terminal_tab = tab;
            self.terminal_fade = Fade {
                from: 0.55,
                on: false,
                start: now,
                dur: if switching {
                    self.dur(Duration::from_secs_f32(seconds))
                } else {
                    Duration::ZERO
                },
            };
        }
        self.terminal_fade.value(now)
    }

    pub fn content_dim(
        &mut self,
        tab: Option<crate::chrome::Hit>,
        now: Instant,
        seconds: f32,
    ) -> f32 {
        if matches!(tab, Some(crate::chrome::Hit::SettingsTab)) {
            return 0.0;
        }
        self.terminal_dim(tab, now, seconds)
    }

    /// Discard in-flight transitions when the effective preference changes.
    pub fn set_enabled(&mut self, on: bool) {
        if self.on != on {
            *self = Self::new(on);
        }
    }

    /// Start of a frame. Window size, dock or font changes snap every slide; another workspace has
    /// other tabs, so it snaps the underline only (the workspace bar slides between rows).
    pub fn begin(&mut self, layout: Layout) {
        if self.layout != Some(layout) {
            self.tab_positions.clear();
            self.raised = None;
        }
        if let Some(old) = self.layout {
            if (Layout {
                workspace: old.workspace,
                ..layout
            }) != old
            {
                self.snap = [true; 3];
            } else if layout.workspace != old.workspace {
                self.snap[SlideSlot::Underline as usize] = true;
            }
        }
        self.layout = Some(layout);
    }

    /// Ask for frames until `until`, for motion the caller evaluates itself (a pane fading in).
    pub fn hold(&mut self, until: Instant) {
        self.hold_until = self.hold_until.max(Some(until));
    }

    /// End of a frame.
    pub fn end(&mut self, now: Instant) {
        self.snap = [false; 3];
        if self.hold_until.is_some_and(|u| u <= now) {
            self.hold_until = None;
        }
        self.pulses.retain(|_, p| p.active(now));
    }

    /// Where `slot` is drawn this frame, heading for `to`. A new slot appears in place unless `enter`
    /// says where it comes from; `None` removes it.
    pub fn slide(
        &mut self,
        slot: SlideSlot,
        to: Option<Rect>,
        enter: Option<Rect>,
        now: Instant,
    ) -> Option<Rect> {
        let dur = self.dur(SLIDE);
        let snap = self.snap[slot as usize];
        let s = &mut self.slides[slot as usize];
        let Some(to) = to else {
            *s = None;
            return None;
        };
        match s {
            Some(sl) if snap => sl.snap(to),
            Some(sl) => sl.retarget(to, now, dur),
            None => {
                let mut sl = Slide::new(enter.unwrap_or(to));
                sl.retarget(to, now, dur);
                *s = Some(sl);
            }
        }
        s.map(|sl| sl.value(now))
    }

    /// Opacity of an overlay: it fades in from 40% when it opens (so the key press shows on the very
    /// first frame) and is gone at once when it closes.
    pub fn overlay(&mut self, slot: fn(&mut Motion) -> &mut Fade, open: bool, now: Instant) -> f32 {
        let dur = self.dur(OVERLAY_ENTER);
        let f = slot(self);
        if !open {
            *f = Fade::default();
            return 0.0;
        }
        f.set(true, now, dur);
        0.4 + 0.6 * f.value(now)
    }

    /// Restart the entrance when one tab popup replaces another.
    pub fn tab_popup(&mut self, mode: Option<crate::palette::Mode>, now: Instant) -> f32 {
        if self.popup_mode != mode {
            self.popup_mode = mode;
            self.popup = Fade::default();
        }
        self.overlay(|m| &mut m.popup, mode.is_some(), now)
    }

    /// Reverse in place when the same dropdown reopens. A different anchor starts fresh.
    pub fn dropdown(&mut self, row: Option<usize>, now: Instant) -> f32 {
        if row.is_some() && row != self.dropdown_row {
            self.dropdown = Fade::default();
            self.dropdown_row = row;
        }
        let dur = self.dur(SLIDE);
        self.dropdown.set(row.is_some(), now, dur);
        if row.is_none() && !self.dropdown.active(now) {
            self.dropdown_row = None;
        }
        self.dropdown.value(now)
    }

    /// Crossfade the selected tab and keep the first selection steady.
    pub fn select_tab(&mut self, selected: Option<crate::chrome::Hit>, now: Instant) {
        let dur = if self.tabs.is_empty() {
            Duration::ZERO
        } else {
            self.dur(TAB_FADE)
        };
        self.tabs.retain(|hit, fade| {
            fade.set(Some(hit) == selected.as_ref(), now, dur);
            fade.on() || fade.active(now)
        });
        if let Some(hit) = selected {
            self.tabs.entry(hit).or_default().set(true, now, dur);
        }
    }

    pub fn tab_level(&self, hit: &crate::chrome::Hit, now: Instant) -> f32 {
        self.tabs.get(hit).map_or(0.0, |fade| fade.value(now))
    }

    pub fn hover(&mut self, hovered: Option<&crate::chrome::Hit>, now: Instant) {
        use crate::chrome::Hit;
        use crate::settings::SettingsHit;
        let target = hovered.map(|hit| match hit {
            Hit::Settings(control) => {
                Hit::Settings(control.row().map_or(*control, SettingsHit::Row))
            }
            _ => hit.clone(),
        });
        if self.hover != target {
            self.hover = target;
            self.hover_fade = Fade {
                from: 0.4,
                on: true,
                start: now,
                dur: self.dur(FADE),
            };
        }
    }

    pub fn hover_level(&self, now: Instant) -> Option<(crate::chrome::Hit, f32)> {
        self.hover
            .clone()
            .map(|hit| (hit, self.hover_fade.value(now)))
    }

    /// The dots the model lights now, drawn or not: those that just lit up start their pulse.
    pub fn set_lit(&mut self, lit: std::collections::HashSet<Dot>, now: Instant) {
        if let Some(prev) = &self.lit {
            let dur = duration(PULSE, self.on);
            for d in lit.difference(prev) {
                self.pulses.insert(*d, Pulse::new(now, dur));
            }
        }
        self.pulses.retain(|d, _| lit.contains(d));
        self.lit = Some(lit);
    }

    /// A lit dot's pulse, 0..=1: it plays once when its attention starts.
    pub fn dot(&self, d: Dot, now: Instant) -> f32 {
        self.pulses.get(&d).map_or(0.0, |p| p.value(now))
    }

    /// Tabs needing attention breathe while `on`; the wave starts over when breathing restarts.
    pub fn set_breathing(&mut self, on: bool, now: Instant) {
        self.breathing = if on {
            self.breathing.or(Some(now))
        } else {
            None
        };
    }

    /// The breathing level, 0..=1: a slow wave, or a steady half when animations are off.
    pub fn breathe(&self, now: Instant) -> f32 {
        match self.breathing {
            None => 0.0,
            Some(_) if !self.on => 0.5,
            Some(start) => {
                let t = now.saturating_duration_since(start).as_secs_f32() / BREATHE.as_secs_f32();
                0.5 - 0.5 * (t * std::f32::consts::TAU).cos()
            }
        }
    }

    /// How soon the next frame is wanted: a frame for running motion, a slower one for breathing alone.
    pub fn frame_interval(&self, now: Instant) -> Option<Duration> {
        if self.active(now) {
            Some(FRAME)
        } else if self.breathing.is_some() && self.on {
            Some(BREATHE_FRAME)
        } else {
            None
        }
    }

    /// Draw now? Running motion always; breathing alone once its deadline `next_frame` has come.
    pub fn due(&self, now: Instant, next_frame: Instant) -> bool {
        self.active(now) || (self.breathing.is_some() && self.on && now >= next_frame)
    }

    /// After a frame: whether to mark the window dirty at once (running motion redraws at vsync,
    /// paced by the swap chain), and how soon to wake for the next frame.
    pub fn after_frame(&self, now: Instant, next_frame: Instant) -> (bool, Option<Duration>) {
        if self.active(now) {
            (true, Some(FRAME))
        } else if self.breathing.is_some() && self.on {
            (
                false,
                Some(next_frame.saturating_duration_since(now) + Duration::from_millis(1)),
            )
        } else {
            (false, None)
        }
    }

    pub fn position_tabs(
        &mut self,
        slots: &mut [(Option<u64>, Rect)],
        floating: Option<(Option<u64>, i32)>,
        now: Instant,
    ) -> Option<Option<u64>> {
        // Scrolling can replace visible tabs without changing the number of slots.
        if self.tab_positions.len() != slots.len()
            || slots
                .iter()
                .any(|(id, _)| !self.tab_positions.contains_key(id))
        {
            self.tab_positions.clear();
            self.raised = None;
        }
        if let Some((id, _)) = floating {
            self.raised = Some(id);
        }
        let duration = self.dur(SLIDE);
        let mut moving = false;
        for (id, rect) in slots.iter_mut() {
            let slide = self
                .tab_positions
                .entry(*id)
                .or_insert_with(|| Slide::new(*rect));
            if let Some((_, left)) = floating.filter(|(tab, _)| tab == id) {
                rect.x = left;
                slide.snap(*rect);
            } else if self.raised.is_some() && self.on {
                slide.retarget(*rect, now, duration);
                *rect = slide.value(now);
                moving |= slide.active(now);
            } else {
                slide.snap(*rect);
            }
        }
        if floating.is_none() && !moving {
            self.raised = None;
        }
        let raised = self.raised?;
        let index = slots.iter().position(|(id, _)| *id == raised)?;
        slots[index..].rotate_left(1);
        Some(raised)
    }

    pub fn active(&self, now: Instant) -> bool {
        self.slides.iter().flatten().any(|s| s.active(now))
            || self.tab_positions.values().any(|slide| slide.active(now))
            || self.terminal_fade.active(now)
            || [
                self.palette,
                self.popup,
                self.dropdown,
                self.find,
                self.toast,
                self.menu,
                self.focus,
            ]
            .iter()
            .any(|f| f.active(now))
            || (self.hover.is_some() && self.hover_fade.active(now))
            || self.tabs.values().any(|f| f.active(now))
            || self.pulses.values().any(|p| p.active(now))
            || self.hold_until.is_some_and(|u| now < u)
    }
}
