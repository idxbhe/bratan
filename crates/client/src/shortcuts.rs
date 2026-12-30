//! Match shortcuts on presses, keeping the original event stream for terminal fallback.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use bratan_config::{Action, Keybind, Trigger, TriggerKey};
use bratan_proto::model::{TabId, WorkspaceId};
use bratan_proto::wire::PaneId;
use bratan_proto::{KeyAction, KeyCode, KeyEvent, Mods};

use crate::app::{key_char, named_key};
use crate::view::WindowView;

#[derive(Debug, PartialEq)]
pub enum Match {
    Action(Action),
    /// Finish keys the terminal already saw (e.g. Ctrl up) before changing tabs.
    ForwardThenAction(Vec<KeyEvent>, Action),
    /// A sequence prefix matched. Hold its events through the next trigger or timeout.
    Pending,
    /// Forward these events in order. An empty list means the key was consumed locally.
    None(Vec<KeyEvent>),
}

const SEQUENCE_TIMEOUT: Duration = Duration::from_secs(1);
const MOD_MASK: u8 = Mods::SHIFT | Mods::CTRL | Mods::ALT | Mods::SUPER;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target(WorkspaceId, TabId, PaneId);

impl Target {
    fn current(view: &WindowView) -> Option<Self> {
        if view.has_key_overlay() || view.settings().is_some() {
            return None;
        }
        let tab = view.active_tab()?;
        let pane = view.snapshot().pane(tab.focused)?;
        (pane.exit.is_none() && tab.root.contains(pane.id)).then_some(Self(
            view.workspace()?,
            tab.id,
            pane.id,
        ))
    }
}

pub struct KeybindMatcher {
    binds: Vec<Keybind>,
    pending: Vec<KeyEvent>,
    since: Option<Instant>,
    origin: Option<Target>,
    /// A consumed press owns its repeats and release, even after a modifier or focus change.
    held: HashMap<KeyCode, Option<(u8, Action)>>,
}

impl KeybindMatcher {
    pub fn new(binds: &[Keybind]) -> Self {
        Self {
            binds: binds.to_vec(),
            pending: Vec::new(),
            since: None,
            origin: None,
            held: HashMap::new(),
        }
    }

    pub(crate) fn rebind(&mut self, binds: &[Keybind]) {
        self.reset();
        self.binds = binds.to_vec();
        for repeat in self.held.values_mut() {
            *repeat = None;
        }
    }

    /// Bind a new prefix to its pane, then check every transition, including a
    /// switch away and back between two keyboard events or timer ticks.
    pub fn sync_target(&mut self, view: &WindowView) {
        if self.since.is_none() {
            return;
        }
        match Target::current(view) {
            Some(target) if self.origin.is_none_or(|origin| target == origin) => {
                self.origin = Some(target);
            }
            _ => self.reset(),
        }
    }

    /// A key owned by a shortcut must not start typing in the UI it just opened.
    pub(crate) fn filter_held(&mut self, ev: &KeyEvent) -> Option<Match> {
        match ev.action {
            KeyAction::Press => {
                // A fresh press also recovers from a key-up lost outside this window.
                self.held.remove(&ev.code);
                None
            }
            KeyAction::Release => self.held.remove(&ev.code).map(|_| Match::None(vec![])),
            KeyAction::Repeat => self.held.get(&ev.code).map(|repeat| match *repeat {
                Some((mods, action)) if mods == ev.mods.0 & MOD_MASK => Match::Action(action),
                _ => Match::None(vec![]),
            }),
        }
    }

    pub fn feed(&mut self, ev: &KeyEvent, now: Instant) -> Match {
        if let Some(result) = self.filter_held(ev) {
            return result;
        }
        if !is_trigger(ev) {
            if self.pending.is_empty() {
                return Match::None(vec![ev.clone()]);
            }
            self.pending.push(ev.clone());
            return Match::Pending;
        }

        self.pending.push(ev.clone());
        let presses = self.pending.iter().filter(|e| is_trigger(e));
        let n = presses.clone().count();
        let mut prefix = false;
        for b in &self.binds {
            if b.trigger.len() >= n
                && b.trigger
                    .iter()
                    .zip(presses.clone())
                    .all(|(t, e)| trigger_matches(t, e))
            {
                if b.trigger.len() == n {
                    let action = b.action;
                    let keys = self.consume_pending();
                    if repeatable(action) {
                        self.held
                            .insert(ev.code, Some((ev.mods.0 & MOD_MASK, action)));
                    }
                    return if keys.is_empty() {
                        Match::Action(action)
                    } else {
                        Match::ForwardThenAction(keys, action)
                    };
                }
                prefix = true;
            }
        }
        if prefix {
            self.since = Some(now);
            Match::Pending
        } else {
            Match::None(self.take_pending())
        }
    }

    fn take_pending(&mut self) -> Vec<KeyEvent> {
        self.since = None;
        self.origin = None;
        std::mem::take(&mut self.pending)
    }

    /// Only consume the tails of presses we have actually withheld. An earlier
    /// modifier press may already have reached a Kitty or Win32 application.
    fn consume_pending(&mut self) -> Vec<KeyEvent> {
        let mut events = self.take_pending();
        events.retain(|ev| match ev.action {
            KeyAction::Press => {
                self.held.insert(ev.code, None);
                false
            }
            KeyAction::Repeat => !self.held.contains_key(&ev.code),
            KeyAction::Release => self.held.remove(&ev.code).is_none(),
        });
        events
    }

    /// Cancel without forwarding any part of the prefix to a different target.
    pub fn reset(&mut self) {
        self.consume_pending();
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.since.map(|t| t + SEQUENCE_TIMEOUT)
    }

    pub fn tick(&mut self, now: Instant) -> Vec<KeyEvent> {
        if self.deadline().is_some_and(|t| now >= t) {
            self.take_pending()
        } else {
            Vec::new()
        }
    }
}

fn repeatable(action: Action) -> bool {
    matches!(
        action,
        Action::IncreaseFontSize(_)
            | Action::DecreaseFontSize(_)
            | Action::ResetFontSize
            | Action::ScrollPageUp
            | Action::ScrollPageDown
            | Action::ScrollToTop
            | Action::ScrollToBottom
            | Action::NextTab
            | Action::PreviousTab
            | Action::GotoTab(_)
            | Action::GotoSplit(_)
            | Action::ResizeSplit(..)
            | Action::NextWorkspace
            | Action::PreviousWorkspace
    )
}

fn is_trigger(ev: &KeyEvent) -> bool {
    ev.action == KeyAction::Press && !is_modifier(ev.code)
}

fn is_modifier(c: KeyCode) -> bool {
    use KeyCode as K;
    matches!(
        c,
        K::ShiftLeft
            | K::ShiftRight
            | K::ControlLeft
            | K::ControlRight
            | K::AltLeft
            | K::AltRight
            | K::MetaLeft
            | K::MetaRight
    )
}

fn trigger_matches(t: &Trigger, e: &KeyEvent) -> bool {
    if t.mods.0 != e.mods.0 & MOD_MASK {
        return false;
    }
    match &t.key {
        TriggerKey::Physical(code) => format!("{:?}", e.code) == *code,
        TriggerKey::Char(c) => key_char(e.code) == Some(*c),
        TriggerKey::Named(n) => named_key(n) == Some(e.code),
    }
}
