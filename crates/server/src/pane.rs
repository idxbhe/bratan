//! One pane: ConPTY + libghostty Terminal on a dedicated thread (libghostty types are !Send).
//! Input is always written before more output is parsed (spec §6.3).
use std::cell::RefCell;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub use bratan_proto::pane::{AgentSignal, PaneCmd, PaneEvent, ScrollTo, SearchCmd};
use bratan_proto::{
    KeyAction, KeyCode, KeyEvent, Mods, MouseAction, MouseButton, MouseEvent, SelRange,
};
use crossbeam_channel::{Receiver, Sender, bounded, select_biased, unbounded};
use libghostty_vt::key;
use libghostty_vt::mouse;
use libghostty_vt::paste;
use libghostty_vt::render::RenderState;
use libghostty_vt::screen::{Screen, TrackedGridRef};
use libghostty_vt::selection::{FormatOptions, SelectLineOptions, SelectWordOptions, Selection};
use libghostty_vt::style::{Palette, RgbColor};
use libghostty_vt::terminal::{
    ConformanceLevel, DeviceAttributeFeature, DeviceAttributes, DeviceType, Mode, Point,
    PointCoordinate, PointSpace, PrimaryDeviceAttributes, ProgramStatusState, ProgressState,
    ScrollViewport, SecondaryDeviceAttributes, SemanticPromptKind, Terminal,
};

use crate::frame_build::build_frame;
use crate::keymap;
use crate::pty::{Pty, clamp_size};

#[derive(Clone)]
pub struct PaneOptions {
    pub cmdline: String,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    pub cell_w_px: u32,
    pub cell_h_px: u32,
    pub scrollback_lines: usize,
    pub default_fg: (u8, u8, u8),
    pub default_bg: (u8, u8, u8),
    pub palette: Vec<(u8, u8, u8)>,
    /// Kitty graphics storage per screen, in bytes (0 turns the protocol off).
    pub image_storage_limit: u64,
    /// `agent-detect` entries: extra (name, regex) process matchers.
    pub agent_detect: Vec<(String, String)>,
    /// History saved at the last server stop: restored above the new shell, then deleted.
    pub restore: Option<PathBuf>,
}

pub struct PaneHandle {
    cmd: Sender<(Instant, PaneCmd)>,
    pub events: Receiver<PaneEvent>,
    activity: Arc<Mutex<PaneActivity>>,
}

struct PaneActivity {
    job: Option<Arc<std::os::windows::io::OwnedHandle>>,
    pid: u32,
    shell: bool,
    at_prompt: Option<bool>,
}

impl PaneActivity {
    fn new(pty: &Pty, command: &str) -> Self {
        Self {
            job: pty.job.clone(),
            pid: pty.pid(),
            shell: crate::profile::interactive_shell(command),
            at_prompt: None,
        }
    }
}

impl PaneHandle {
    pub fn pid(&self) -> u32 {
        self.activity.lock().unwrap().pid
    }

    pub(crate) fn busy(&self) -> bool {
        let Ok(state) = self.activity.lock() else {
            return true;
        };
        let Some(job) = &state.job else {
            return crate::pty::is_alive(state.pid);
        };
        let Ok(pids) = Pty::query_job(job) else {
            return true;
        };
        pids.iter()
            .any(|pid| *pid != state.pid || !state.shell || state.at_prompt == Some(false))
    }

    pub fn send(&self, cmd: PaneCmd) -> Result<(), PaneCmd> {
        self.cmd
            .send((Instant::now(), cmd))
            .map_err(|e| e.into_inner().1)
    }
}

impl Drop for PaneHandle {
    fn drop(&mut self) {
        let _ = self.cmd.send((Instant::now(), PaneCmd::Shutdown));
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum WheelAction {
    /// Scroll the viewport by this many rows (negative = up).
    Scroll(isize),
    /// Alternate screen without mouse tracking: send cursor keys.
    Arrows { up: bool, count: u8 },
    /// The program tracks the mouse: encode a wheel report.
    Report,
}

pub const WHEEL_LINES: u8 = 3;

pub fn wheel_action(alt_screen: bool, mouse_tracking: bool, up: bool) -> WheelAction {
    if mouse_tracking {
        WheelAction::Report
    } else if alt_screen {
        WheelAction::Arrows {
            up,
            count: WHEEL_LINES,
        }
    } else {
        WheelAction::Scroll(if up {
            -(WHEEL_LINES as isize)
        } else {
            WHEEL_LINES as isize
        })
    }
}

/// At most this much output is parsed before queued input is serviced again.
const CHUNK: usize = 64 * 1024;

/// Keep the first frame and the tail of a split TUI redraw responsive. Once
/// output is continuous, the reader can briefly fall behind between any two
/// chunks, so an empty queue alone is no longer a reason to build a frame.
#[derive(Default)]
struct FramePacer {
    last: Option<Instant>,
    in_burst: bool,
}

impl FramePacer {
    const MERGE: Duration = Duration::from_micros(450);

    fn continues(&self, since: Option<Instant>) -> bool {
        self.last
            .zip(since)
            .is_some_and(|(last, start)| start.duration_since(last) < Duration::from_millis(2))
    }

    fn sent(&mut self, since: Option<Instant>, now: Instant) {
        self.in_burst = self.continues(since);
        self.last = Some(now);
    }

    fn delay(
        &self,
        since: Option<Instant>,
        now: Instant,
        searching: bool,
        queued: bool,
    ) -> Duration {
        let Some(last) = self.last else {
            return Duration::ZERO;
        };
        if !self.continues(since) || (!self.in_burst && !searching && !queued) {
            return Duration::ZERO;
        }
        // Search snapshots rescan live pages. Give them a lower refresh rate.
        let interval = Duration::from_secs(1) / if searching { 30 } else { 60 };
        interval.saturating_sub(now.duration_since(last))
    }
}

pub fn spawn_pane(opts: PaneOptions) -> io::Result<PaneHandle> {
    start_pane(Arc::new(opts), None)
}

pub(crate) fn start_pane(opts: Arc<PaneOptions>, adopted: Option<Pty>) -> io::Result<PaneHandle> {
    let (cmd_tx, cmd_rx) = unbounded();
    let (ev_tx, ev_rx) = unbounded();
    let (init_tx, init_rx) = bounded(1);
    thread::Builder::new()
        .name("bratan-pane".into())
        .spawn(move || {
            let mut pane = match Pane::new(opts, ev_tx, adopted) {
                Ok(p) => p,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };
            let _ = init_tx.send(Ok(pane.activity.clone()));
            pane.run(&cmd_rx);
        })?;
    let activity = init_rx
        .recv()
        .map_err(|_| io::Error::other("pane thread died during init"))??;
    Ok(PaneHandle {
        cmd: cmd_tx,
        events: ev_rx,
        activity,
    })
}

/// Side effects raised inside libghostty callbacks, drained after each `vt_write`.
#[derive(Default)]
struct Outbox {
    pty: Vec<u8>,
    title: bool,
    bell: bool,
    clipboard: Option<String>,
    /// Agent signals seen in the output (spec §5.2).
    agent: Vec<AgentSignal>,
    /// Synchronized output (mode 2026): when the program's hold began, and whether the render state
    /// holds a captured frame not yet sent.
    hold: Option<Instant>,
    captured: bool,
}

/// A program that never ends its synchronized-output hold must not freeze the pane (Ghostty's limit).
const HOLD_MAX: Duration = Duration::from_secs(1);

// A press clears the selection before the client knows whether it will be a drag.
// Remember that viewport until the first range supplies the actual start cell.
enum SelectionAnchor {
    Pressed(Screen, TrackedGridRef),
    Dragging((u16, u16)),
}

struct Pane {
    opts: Arc<PaneOptions>,
    activity: Arc<Mutex<PaneActivity>>,
    pty: Pty,
    chunks: Receiver<PtyChunk>,
    term: Terminal<'static, 'static>,
    rs: Rc<RefCell<RenderState<'static>>>,
    input_mode: keymap::InputMode,
    keys: key::Encoder<'static>,
    key_ev: key::Event<'static>,
    mice: mouse::Encoder<'static>,
    mouse_ev: mouse::Event<'static>,
    outbox: Rc<RefCell<Outbox>>,
    events: Sender<PaneEvent>,
    seq: u64,
    outstanding: bool,
    changed: bool,
    /// When output first changed the screen since the last frame (debug timing).
    output_since: Option<Instant>,
    force_full: bool,
    exited: bool,
    mouse_tracking: bool,
    selection_anchor: Option<SelectionAnchor>,
    size: (u16, u16, u32, u32),
    /// The last working directory reported to the session (OSC 7).
    pwd: String,
    images: crate::images::ImageSync,
    /// Process scan: next run, the agent it last reported, and the user's extra matchers.
    next_scan: Instant,
    agent_proc: Option<String>,
    detect: Vec<(String, regex::Regex)>,
    /// The open scrollback search (M5).
    search: Option<crate::search::PaneSearch>,
}

fn io_err(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

fn rgb((r, g, b): (u8, u8, u8)) -> RgbColor {
    RgbColor { r, g, b }
}

impl Pane {
    fn new(
        opts: Arc<PaneOptions>,
        events: Sender<PaneEvent>,
        adopted: Option<Pty>,
    ) -> io::Result<Pane> {
        let (cols, rows) = clamp_size(opts.cols, opts.rows);
        let (pty, chunks) = match adopted {
            Some(pty) => {
                // A short-lived client can leave buffered output and an exit
                // code even when the host has already closed the signal pipe.
                if let Err(error) = pty.resize(cols, rows)
                    && pty.try_wait().is_none()
                {
                    return Err(io_err(error));
                }
                start_reader(pty)?
            }
            None => start_pty(&opts, cols, rows)?,
        };
        // Before this thread's first libghostty call: the decoder hook is process-global.
        crate::images::install_png_decoder();
        let restored = opts.restore.as_deref().and_then(restore_terminal);
        let was_restored = restored.is_some();
        let mut term = match restored {
            Some(t) => t,
            None => Terminal::new(cols, rows).map_err(io_err)?,
        };
        // Bratan's scrollback limit is in lines (from `scrollback-limit`); libghostty's default ~10 KB
        // byte cap would cut history to about a page, so it is removed.
        term.set_scrollback_max_bytes(None).map_err(io_err)?;
        term.set_scrollback_max_lines(Some(opts.scrollback_lines))
            .map_err(io_err)?;
        term.resize(cols, rows, opts.cell_w_px, opts.cell_h_px)
            .map_err(io_err)?;
        if was_restored {
            // Undo what the old program may have left on (alternate screen, mouse reporting, bracketed
            // paste, hidden cursor, application cursor keys) without moving the cursor (a soft reset
            // would home it and the marker would overwrite old output), write a marker right after the
            // old output, then scroll it all into history so the fresh shell starts on a clean screen.
            // Leave the alternate screen only if in it: 1049l also restores the saved cursor.
            // The final home keeps the cursor off the bottom row: there, a taller window pulls history
            // back down and the first resize flashes the old screen and the marker.
            let leave_alt = if matches!(term.active_screen(), Ok(Screen::Alternate)) {
                "\x1b[?1049l"
            } else {
                ""
            };
            let restored = format!(
                "{leave_alt}\x1b[0m\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b[?25h\r\n\x1b[2m── restored {} ──\x1b[0m{}\x1b[H",
                local_time(),
                "\r\n".repeat(usize::from(rows))
            );
            term.vt_write(restored.as_bytes());
        }
        term.set_kitty_image_storage_limit(opts.image_storage_limit)
            .map_err(io_err)?;
        let outbox = Rc::new(RefCell::new(Outbox::default()));
        let rs = Rc::new(RefCell::new(RenderState::new().map_err(io_err)?));
        let activity = Arc::new(Mutex::new(PaneActivity::new(&pty, &opts.cmdline)));
        install_callbacks(&mut term, &outbox, &rs, activity.clone()).map_err(io_err)?;
        let mut pane = Pane {
            activity,
            size: (cols, rows, opts.cell_w_px, opts.cell_h_px),
            opts,
            pty,
            chunks,
            term,
            rs,
            input_mode: keymap::InputMode::default(),
            keys: key::Encoder::new().map_err(io_err)?,
            key_ev: key::Event::new().map_err(io_err)?,
            mice: mouse::Encoder::new().map_err(io_err)?,
            mouse_ev: mouse::Event::new().map_err(io_err)?,
            outbox,
            events,
            seq: 0,
            outstanding: false,
            changed: true,
            output_since: None,
            force_full: true,
            exited: false,
            mouse_tracking: false,
            selection_anchor: None,
            pwd: String::new(),
            images: crate::images::ImageSync::default(),
            next_scan: Instant::now(),
            agent_proc: None,
            detect: Vec::new(),
            search: None,
        };
        pane.detect = crate::agentscan::compile(&pane.opts.agent_detect);
        let (fg, bg, pal) = (
            pane.opts.default_fg,
            pane.opts.default_bg,
            pane.opts.palette.clone(),
        );
        pane.set_colors(fg, bg, &pal);
        Ok(pane)
    }

    fn run(&mut self, cmds: &Receiver<(Instant, PaneCmd)>) {
        const IDLE: Duration = Duration::from_millis(16);
        let mut pacer = FramePacer::default();
        let mut timeout = IDLE;
        let mut merging = false;
        'pane: loop {
            let first = select_biased! {
                recv(cmds) -> m => match m {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
                recv(self.chunks) -> c => {
                    if let Ok((c, mode)) = c {
                        tracing::trace!(bytes = c.len(), text = %String::from_utf8_lossy(&c[..c.len().min(200)]), "chunk");
                        self.input_mode = mode;
                        self.term.vt_write(&c);
                        self.changed = true;
                        if self.output_since.is_none() {
                            self.output_since = Some(Instant::now());
                            merging = c.len() > usize::from(self.size.0)
                                && !self.outstanding && !pacer.continues(self.output_since);
                        }
                    } else {
                        // EOF stays ready forever. An exited console may remain
                        // open for inspection until the user closes the pane.
                        self.chunks = crossbeam_channel::never();
                    }
                    None
                },
                default(timeout) => None,
            };
            self.flush_outbox();
            // ConPTY splits a multi-row write across reads. Give the reader a
            // chance to finish it before sending a partial screen. A Windows
            // channel timeout can round this short window up to a whole tick.
            // A queued command interrupts the merge immediately.
            if merging
                && first.is_none()
                && let Some(start) = self.output_since
            {
                while start.elapsed() < FramePacer::MERGE && cmds.is_empty() {
                    if !self.chunks.is_empty() {
                        continue 'pane;
                    }
                    thread::yield_now();
                }
            }
            merging = false;
            // Include input queued during vt_write or behind a frame acknowledgement.
            for (t, cmd) in first.into_iter().chain(cmds.try_iter()) {
                if !matches!(cmd, PaneCmd::Ready(_)) {
                    pacer = FramePacer::default();
                }
                if !self.handle(t, cmd) {
                    return;
                }
            }
            let exit = if self.exited {
                None
            } else {
                self.pty.try_wait().filter(|_| self.chunks.is_empty())
            };
            let since = self.output_since;
            let delay = pacer.delay(
                since,
                Instant::now(),
                self.search.is_some(),
                !self.chunks.is_empty(),
            );
            if delay.is_zero() || exit.is_some() {
                let seq = self.seq;
                self.maybe_send_frame();
                if self.seq != seq {
                    pacer.sent(since, Instant::now());
                }
                timeout = IDLE;
            } else {
                timeout = IDLE.min(delay);
            }
            if let Some(code) = exit {
                self.exited = true;
                self.agent_proc = None;
                let _ = self.events.send(PaneEvent::Exited(code));
            } else if !self.exited {
                self.scan_agents();
            }
        }
    }

    /// Returns false on shutdown.
    fn handle(&mut self, sent: Instant, cmd: PaneCmd) -> bool {
        match cmd {
            PaneCmd::Key(e) => {
                let bytes = self.input_mode.encode(&self.term, &e).or_else(|| {
                    self.keys.set_options_from_terminal(&self.term);
                    keymap::encode_vt_key(&mut self.keys, &mut self.key_ev, &e)
                });
                if let Some(bytes) = bytes.filter(|b| !b.is_empty()) {
                    // Win32 and Kitty may need the Shift events around local paging.
                    if e.action == KeyAction::Release || e.code.is_modifier() {
                        self.write_input(sent, &bytes);
                    } else {
                        self.write_typing(sent, &bytes);
                    }
                }
            }
            PaneCmd::Text(t) => {
                self.write_typing(sent, t.as_bytes());
            }
            PaneCmd::Paste(t) => {
                if paste::is_safe(&t) {
                    self.write_paste(sent, t);
                } else {
                    let _ = self.events.send(PaneEvent::PasteNeedsConfirm(t));
                }
            }
            PaneCmd::PasteConfirmed(t) => self.write_paste(sent, t),
            PaneCmd::Mouse(m) => self.mouse(sent, m),
            PaneCmd::Resize {
                cols,
                rows,
                cell_w_px,
                cell_h_px,
            } => {
                let (cols, rows) = clamp_size(cols, rows);
                if (cols, rows, cell_w_px, cell_h_px) != self.size {
                    self.size = (cols, rows, cell_w_px, cell_h_px);
                    let _ = self.pty.resize(cols, rows);
                    let _ = self.term.resize(cols, rows, cell_w_px, cell_h_px);
                    self.force_full = true;
                    self.changed = true;
                }
            }
            PaneCmd::Scroll(s) => {
                let page = self.size.1 as isize;
                self.scroll(match s {
                    ScrollTo::Delta(d) => ScrollViewport::Delta(d as isize),
                    ScrollTo::PageUp => ScrollViewport::Delta(-page),
                    ScrollTo::PageDown => ScrollViewport::Delta(page),
                    ScrollTo::Top => ScrollViewport::Top,
                    ScrollTo::Bottom => ScrollViewport::Bottom,
                });
            }
            PaneCmd::Ready(seq) => {
                if seq == self.seq {
                    self.outstanding = false;
                }
            }
            PaneCmd::SetSelection(range) => {
                self.set_selection(range);
                self.selection_changed();
            }
            PaneCmd::SelectWord { x, y } => {
                // A failed selection must not leave stale text for CopySelection.
                self.selection_anchor = None;
                let _ = self.term.set_selection(None);
                if let Ok(g) = self.term.grid_ref(viewport(x, y))
                    && let Ok(Some(sel)) = self.term.select_word(SelectWordOptions::new(g))
                {
                    let _ = self.term.set_selection(Some(&sel));
                }
                self.selection_changed();
            }
            PaneCmd::SelectLine { y } => {
                self.selection_anchor = None;
                let _ = self.term.set_selection(None);
                if let Ok(g) = self.term.grid_ref(viewport(0, y))
                    && let Ok(Some(sel)) = self.term.select_line(SelectLineOptions::new(g))
                {
                    let _ = self.term.set_selection(Some(&sel));
                }
                self.selection_changed();
            }
            PaneCmd::CopySelection => {
                if let Ok(Some(bytes)) =
                    self.term.format_selection_alloc(None, FormatOptions::new())
                    && !bytes.is_empty()
                {
                    let _ = self.events.send(PaneEvent::Copied(
                        String::from_utf8_lossy(&bytes).into_owned(),
                    ));
                }
            }
            PaneCmd::SetColors { fg, bg, palette } => {
                self.set_colors(fg, bg, &palette);
                self.force_full = true;
                self.changed = true;
            }
            PaneCmd::Redraw => {
                self.force_full = true;
                self.changed = true;
            }
            PaneCmd::Reattach => {
                self.selection_anchor = None;
                self.images.reset();
                self.outstanding = false;
                self.force_full = true;
                self.changed = true;
                // A new view starts with mouse tracking off; tell it what is true now.
                let _ = self
                    .events
                    .send(PaneEvent::MouseTracking(self.mouse_tracking));
            }
            PaneCmd::Search(c) => {
                match c {
                    SearchCmd::Set(needle) => {
                        if self.search.is_none() {
                            self.search = crate::search::PaneSearch::new(&mut self.term);
                        }
                        if let Some(s) = &mut self.search {
                            s.set_needle(&mut self.term, &needle);
                        }
                    }
                    SearchCmd::Next | SearchCmd::Prev => {
                        if let Some(s) = &mut self.search {
                            s.select(&mut self.term, c == SearchCmd::Next);
                        }
                    }
                    SearchCmd::Close => self.search = None,
                }
                self.changed = true;
            }
            PaneCmd::SaveScrollback(path) => {
                if let Err(e) = save_terminal(&mut self.term, Path::new(&path)) {
                    tracing::warn!("saving history to {path}: {e}");
                }
                let _ = self.events.send(PaneEvent::ScrollbackSaved);
            }
            PaneCmd::Restart => self.restart(),
            PaneCmd::Shutdown => return false,
        }
        true
    }

    fn write_typing(&mut self, sent: Instant, bytes: &[u8]) -> bool {
        // Send a frame even if the application doesn't echo the input.
        if self
            .term
            .scrollbar()
            .is_ok_and(|s| s.offset + s.len < s.total)
        {
            self.scroll(ScrollViewport::Bottom);
        }
        self.write_input(sent, bytes)
    }

    fn write_input(&mut self, sent: Instant, bytes: &[u8]) -> bool {
        let written = self.pty.write(bytes).is_ok();
        if written && bytes.contains(&b'\r') {
            let mut state = self.activity.lock().unwrap();
            if state.at_prompt.is_some() {
                state.at_prompt = Some(false);
            }
        }
        let _ = self.events.send(PaneEvent::InputWritten {
            waited: sent.elapsed(),
        });
        written
    }

    fn write_paste(&mut self, sent: Instant, text: String) {
        if text.is_empty() {
            return;
        }
        let bracketed = self.term.mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let mut data = text.into_bytes();
        let mut buf = vec![0u8; data.len() + 16];
        if let Ok(n) = paste::encode(&mut data, bracketed, &mut buf)
            && n > 0
            && self.write_typing(sent, &buf[..n])
        {
            let _ = self.events.send(PaneEvent::PasteWritten);
        }
    }

    fn mouse(&mut self, sent: Instant, m: MouseEvent) {
        let wheel_up = match m.button {
            Some(MouseButton::WheelUp) => Some(true),
            Some(MouseButton::WheelDown) => Some(false),
            _ => None,
        };
        let alt = matches!(self.term.active_screen(), Ok(Screen::Alternate));
        if let Some(up) = wheel_up {
            match wheel_action(alt, self.mouse_tracking, up) {
                WheelAction::Scroll(n) => return self.scroll(ScrollViewport::Delta(n)),
                WheelAction::Arrows { up, count } => {
                    let code = if up {
                        KeyCode::ArrowUp
                    } else {
                        KeyCode::ArrowDown
                    };
                    for _ in 0..count {
                        let ev = KeyEvent {
                            code,
                            mods: Mods(0),
                            text: None,
                            action: KeyAction::Press,
                            composing: false,
                            unshifted: None,
                            win32: None,
                        };
                        self.handle(sent, PaneCmd::Key(ev));
                    }
                    return;
                }
                WheelAction::Report => {}
            }
        }
        if !self.mouse_tracking {
            return;
        }
        let out = encode_mouse(&self.term, self.size, &mut self.mice, &mut self.mouse_ev, m);
        if !out.is_empty() {
            let _ = self.pty.write(&out);
            let _ = self.events.send(PaneEvent::InputWritten {
                waited: sent.elapsed(),
            });
        }
    }

    /// Selection doesn't mark rows dirty in libghostty; resend the screen so SELECTED flags update.
    fn selection_changed(&mut self) {
        self.force_full = true;
        self.changed = true;
    }

    fn scroll(&mut self, s: ScrollViewport) {
        self.term.scroll_viewport(s);
        self.changed = true;
    }

    fn set_selection(&mut self, range: Option<SelRange>) {
        let Some(r) = range else {
            let _ = self.term.set_selection(None);
            self.selection_anchor = self
                .term
                .active_screen()
                .ok()
                .zip(self.term.track_grid_ref(viewport(0, 0)).ok())
                .map(|(screen, top)| SelectionAnchor::Pressed(screen, top));
            return;
        };
        // A wheel notch against the scroll limit can leave the pointer on
        // the original cell. Keep this a plain click until the text moves.
        if r.start == r.end
            && let Some(SelectionAnchor::Pressed(_, top)) = &self.selection_anchor
            && matches!(top.point(PointSpace::Viewport), Ok(Some(p)) if p.y == 0)
        {
            return;
        }
        let selection = self.drag_selection(r);
        let _ = self.term.set_selection(selection.as_ref());
        self.selection_anchor = selection.map(|_| SelectionAnchor::Dragging(r.start));
    }

    fn drag_selection(&self, r: SelRange) -> Option<Selection<'_>> {
        let a = match &self.selection_anchor {
            Some(SelectionAnchor::Pressed(screen, top)) => {
                if self.term.active_screen().ok()? != *screen || r.start.1 >= self.size.1 {
                    return None;
                }
                let origin = top.point(PointSpace::Screen).ok()??;
                self.term
                    .grid_ref(Point::Screen(PointCoordinate {
                        x: r.start.0,
                        y: origin.y.checked_add(u32::from(r.start.1))?,
                    }))
                    .ok()?
            }
            // libghostty tracks the selection in history, including its direction.
            // Fetch a fresh snapshot after each scroll or terminal update.
            Some(SelectionAnchor::Dragging(start)) if *start == r.start => {
                self.term.selection().ok()??.start()
            }
            _ => self.term.grid_ref(viewport(r.start.0, r.start.1)).ok()?,
        };
        let b = self.term.grid_ref(viewport(r.end.0, r.end.1)).ok()?;
        Some(Selection::new(a, b, r.rectangle))
    }

    fn set_colors(&mut self, fg: (u8, u8, u8), bg: (u8, u8, u8), palette: &[(u8, u8, u8)]) {
        let _ = self.term.set_default_fg_color(Some(rgb(fg)));
        let _ = self.term.set_default_bg_color(Some(rgb(bg)));
        if palette.len() == 256 {
            let mut p = [RgbColor { r: 0, g: 0, b: 0 }; 256];
            for (dst, &src) in p.iter_mut().zip(palette) {
                *dst = rgb(src);
            }
            let _ = self.term.set_default_color_palette(Some(Palette(p)));
        }
    }

    fn restart(&mut self) {
        // Enter can repeat before the window sees the successful restart.
        if !self.exited {
            return;
        }
        let (cols, rows, _, _) = self.size;
        match start_pty(&self.opts, cols, rows) {
            Ok((pty, chunks)) => {
                *self.activity.lock().unwrap() = PaneActivity::new(&pty, &self.opts.cmdline);
                self.pty = pty;
                self.chunks = chunks;
                self.input_mode = keymap::InputMode::default();
                self.selection_anchor = None;
                self.term.reset();
                self.exited = false;
                self.agent_proc = None;
                self.next_scan = Instant::now();
                self.force_full = true;
                self.changed = true;
                let _ = self.events.send(PaneEvent::Restarted);
            }
            Err(e) => tracing::warn!("pane restart failed: {e}"),
        }
    }

    /// Once a second: is a known agent running in this pane's job? Reports changes only.
    fn scan_agents(&mut self) {
        const EVERY: Duration = Duration::from_secs(1);
        let now = Instant::now();
        if now < self.next_scan {
            return;
        }
        self.next_scan = now + EVERY;
        let found = crate::agentscan::scan(&self.pty.job_pids(), &self.detect);
        if found != self.agent_proc {
            self.agent_proc.clone_from(&found);
            let _ = self.events.send(PaneEvent::AgentProcess(found));
        }
    }

    fn flush_outbox(&mut self) {
        let mut ob = self.outbox.borrow_mut();
        for sig in ob.agent.drain(..) {
            let _ = self.events.send(PaneEvent::Agent(sig));
        }
        if !ob.pty.is_empty() {
            let _ = self.pty.write(&ob.pty);
            ob.pty.clear();
        }
        if std::mem::take(&mut ob.title)
            && let Ok(t) = self.term.title()
        {
            let _ = self
                .events
                .send(PaneEvent::Title(String::from_utf8_lossy(t).into_owned()));
        }
        if std::mem::take(&mut ob.bell) {
            let _ = self.events.send(PaneEvent::Bell);
        }
        if let Some(c) = ob.clipboard.take() {
            let _ = self.events.send(PaneEvent::Clipboard(c));
        }
        drop(ob);
        if let Ok(p) = self.term.pwd().map(String::from_utf8_lossy)
            && p != self.pwd
        {
            self.pwd = p.into_owned();
            if let Some(dir) = cwd_from_uri(&self.pwd) {
                let _ = self.events.send(PaneEvent::Cwd(dir));
            }
        }
        let tracking = self.term.is_mouse_tracking().unwrap_or(false);
        if tracking != self.mouse_tracking {
            self.mouse_tracking = tracking;
            let _ = self.events.send(PaneEvent::MouseTracking(tracking));
        }
    }

    fn maybe_send_frame(&mut self) {
        let mut ob = self.outbox.borrow_mut();
        if ob.hold.is_some_and(|t| t.elapsed() >= HOLD_MAX) {
            ob.hold = None;
            let _ = self.term.set_mode(Mode::SYNC_OUTPUT, false);
            self.changed = true;
        }
        if self.outstanding || !self.changed {
            return;
        }
        // During a hold the screen is mid-redraw: send only the frame captured when it began.
        let held = ob.hold.is_some();
        if !std::mem::take(&mut ob.captured) && held {
            return;
        }
        drop(ob);
        self.changed = false;
        // Measure backpressure up to the point we can build the next frame.
        // Snapshot and frame construction on this thread are a separate cost.
        let build_start = Instant::now();
        // Sent even with no dirty rows: the cursor or colors may have changed.
        let mut rs = self.rs.borrow_mut();
        let frame = if held {
            build_frame(&rs.snapshot(), self.seq + 1, self.force_full)
        } else {
            rs.update(&self.term)
                .and_then(|snap| build_frame(&snap, self.seq + 1, self.force_full))
        };
        drop(rs);
        let Ok(mut frame) = frame else { return };
        if let Ok(sb) = self.term.scrollbar() {
            frame.scrollbar = bratan_proto::Scrollbar {
                total: sb.total,
                offset: sb.offset,
                len: sb.len,
            };
        }
        self.seq += 1;
        self.force_full = false;
        self.outstanding = true;
        // Pixels go ahead of the frame that places them; 1 MiB of the frame cap is left for the rest.
        let max_image = (bratan_proto::wire::MAX_FRAME as usize).saturating_sub(1 << 20);
        let (uploads, images) = self.images.sync(&self.term, max_image);
        for ev in uploads {
            let _ = self.events.send(ev);
        }
        frame.images = images;
        if let Some(s) = &mut self.search {
            // More to search: keep frames coming until it has caught up.
            let changed = self.output_since.is_some() || frame.full || !frame.dirty_rows.is_empty();
            let (view, more) = s.frame(&mut self.term, changed);
            self.changed |= more;
            frame.search = Some(view);
        }
        let held_us = self
            .output_since
            .take()
            .map_or(0, |t| build_start.duration_since(t).as_micros() as u64);
        tracing::debug!(
            seq = self.seq,
            rows = frame.dirty_rows.len(),
            held_us,
            build_us = build_start.elapsed().as_micros() as u64,
            "frame sent"
        );
        let _ = self.events.send(PaneEvent::Frame(frame));
    }
}

/// The directory in an OSC 7 `file://host/path` URI, as a path for the shell's OS: a Windows drive path
/// becomes `C:\x`, anything else stays POSIX (a WSL or Git Bash shell). Percent escapes are decoded.
pub fn cwd_from_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let raw = path.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let escaped = (raw[i] == b'%')
            .then(|| raw.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match escaped {
            Some(v) => {
                bytes.push(v);
                i += 3;
            }
            None => {
                bytes.push(raw[i]);
                i += 1;
            }
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    let b = path.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        return Some(path[1..].replace('/', "\\"));
    }
    Some(path)
}

fn viewport(x: u16, y: u16) -> Point {
    Point::Viewport(PointCoordinate { x, y: u32::from(y) })
}

// Apply the reader's mode snapshot only when the pane consumes the
// matching output, keeping the transport and Kitty flags in sync.
type PtyChunk = (Vec<u8>, keymap::InputMode);

fn start_pty(opts: &PaneOptions, cols: u16, rows: u16) -> io::Result<(Pty, Receiver<PtyChunk>)> {
    let pty =
        Pty::spawn(&opts.cmdline, opts.cwd.as_deref(), &opts.env, cols, rows).map_err(io_err)?;
    start_reader(pty)
}

fn start_reader(mut pty: Pty) -> io::Result<(Pty, Receiver<PtyChunk>)> {
    let mut reader = pty.take_reader();
    // Bounded: when the pane falls behind, ConPTY backpressures the child instead of buffering here.
    let (tx, rx) = bounded::<PtyChunk>(4);
    thread::Builder::new()
        .name("bratan-pty-read".into())
        .spawn(move || {
            let mut parser: vte::Parser = Default::default();
            let mut mode = keymap::InputMode::default();
            let mut buf = vec![0u8; CHUNK];
            while let Ok(n) = reader.read(&mut buf) {
                parser.advance(&mut mode, &buf[..n]);
                if n == 0 || tx.send((buf[..n].to_vec(), mode)).is_err() {
                    break;
                }
            }
        })?;
    Ok((pty, rx))
}

fn install_callbacks(
    term: &mut Terminal<'static, 'static>,
    outbox: &Rc<RefCell<Outbox>>,
    rs: &Rc<RefCell<RenderState<'static>>>,
    activity: Arc<Mutex<PaneActivity>>,
) -> libghostty_vt::error::Result<()> {
    let (ob, rs) = (outbox.clone(), rs.clone());
    term.on_render_hold(move |t, held| {
        let mut ob = ob.borrow_mut();
        if held {
            // The screen now holds the program's finished frame; capture it before the next is drawn.
            ob.captured |= rs.try_borrow_mut().is_ok_and(|mut s| s.update(t).is_ok());
            ob.hold = Some(Instant::now());
        } else {
            ob.hold = None;
        }
    })?;
    let ob = outbox.clone();
    term.on_pty_write(move |_t, data| ob.borrow_mut().pty.extend_from_slice(data))?;
    let ob = outbox.clone();
    term.on_title_changed(move |_t| ob.borrow_mut().title = true)?;
    let ob = outbox.clone();
    term.on_bell(move |_t| {
        let mut ob = ob.borrow_mut();
        ob.bell = true;
        ob.agent.push(AgentSignal::Ask {
            message: String::new(),
        });
    })?;
    // Agent signals (spec §5.2): notifications, progress, program status (OSC 7501), command end.
    let ob = outbox.clone();
    term.on_desktop_notification(move |_t, n| {
        let mut ob = ob.borrow_mut();
        ob.bell = true;
        ob.agent.push(AgentSignal::DesktopNotification {
            title: String::from_utf8_lossy(n.title()).into_owned(),
            body: String::from_utf8_lossy(n.body()).into_owned(),
        });
    })?;
    let ob = outbox.clone();
    term.on_progress_report(move |_t, p| {
        if matches!(
            p.state(),
            Ok(ProgressState::Set | ProgressState::Indeterminate)
        ) {
            ob.borrow_mut().agent.push(AgentSignal::Working);
        }
    })?;
    let ob = outbox.clone();
    term.on_program_status(move |_t, s| {
        let message = String::from_utf8_lossy(s.message()).into_owned();
        let sig = match s.state() {
            Ok(ProgramStatusState::Working) => AgentSignal::Working,
            Ok(ProgramStatusState::Blocked) => AgentSignal::Ask { message },
            Ok(ProgramStatusState::Done) => AgentSignal::TurnEnd { message },
            _ => AgentSignal::Idle,
        };
        ob.borrow_mut().agent.push(sig);
    })?;
    let ob = outbox.clone();
    term.on_semantic_prompt(move |_t, e| {
        if let Ok(kind) = e.kind() {
            activity.lock().unwrap().at_prompt =
                Some(!matches!(kind, SemanticPromptKind::OutputStart));
        }
        // The shell's command ended (OSC 133;D): an agent run as that command is gone.
        if matches!(e.kind(), Ok(SemanticPromptKind::CommandEnd)) {
            ob.borrow_mut().agent.push(AgentSignal::Detached);
        }
    })?;
    let ob = outbox.clone();
    term.on_clipboard_write(move |_t, w| {
        if let Some(c) = w.contents().find(|c| c.mime.starts_with(b"text/plain")) {
            ob.borrow_mut().clipboard = Some(String::from_utf8_lossy(c.data).into_owned());
        }
    })?;
    // The bundled OpenConsole sends DA1 at startup and waits for an answer.
    term.on_device_attributes(|_t| {
        Some(DeviceAttributes {
            primary: PrimaryDeviceAttributes::new(
                ConformanceLevel::VT220,
                &[
                    DeviceAttributeFeature::COLUMNS_132,
                    DeviceAttributeFeature::SELECTIVE_ERASE,
                    DeviceAttributeFeature::ANSI_COLOR,
                ],
            ),
            secondary: SecondaryDeviceAttributes {
                device_type: DeviceType::VT220,
                firmware_version: 1,
                rom_cartridge: 0,
            },
            tertiary: Default::default(),
        })
    })?;
    Ok(())
}

/// Write the terminal's complete state (screen, history, modes) atomically: temp file, then rename.
fn save_terminal(term: &mut Terminal<'static, 'static>, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
    term.encode_snapshot(&mut f).map_err(io_err)?;
    f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// The terminal saved in `path`, which is deleted either way. `None` (logged) for an unreadable or
/// undecodable snapshot, e.g. one from another libghostty version.
fn restore_terminal(path: &Path) -> Option<Terminal<'static, 'static>> {
    let bytes = std::fs::read(path).ok();
    let _ = std::fs::remove_file(path);
    let bytes = bytes?;
    match libghostty_vt::snapshot::Decoder::new_buf(&bytes).and_then(|d| d.decode()) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!(
                "history in {} could not be restored ({e}); starting fresh",
                path.display()
            );
            None
        }
    }
}

fn local_time() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bursts_wait_and_new_chunks_cannot_push_back_the_deadline() {
        let last = Instant::now();
        let ms = Duration::from_millis;
        let mut pacer = FramePacer::default();
        assert!(pacer.delay(Some(last), last, true, true).is_zero());
        pacer.sent(None, last);
        assert!(pacer.delay(None, last, true, true).is_zero(), "idle search");
        assert!(
            pacer.delay(Some(last), last, false, false).is_zero(),
            "split redraw"
        );
        assert!(
            !pacer.delay(Some(last), last, false, true).is_zero(),
            "backlog"
        );
        pacer.sent(Some(last), last + ms(1));
        let last = last + ms(1);
        let delay = |since, now, searching| {
            pacer.delay(Some(last + ms(since)), last + ms(now), searching, false)
        };
        assert!(delay(5, 5, true).is_zero(), "isolated output");
        for searching in [false, true] {
            let deadline = delay(0, 0, searching);
            assert!(!deadline.is_zero());
            assert_eq!(delay(1, 2, searching) + ms(2), deadline);
            assert!(delay(1, 40, searching).is_zero());
        }
    }
}

fn encode_mouse(
    term: &Terminal<'_, '_>,
    size: (u16, u16, u32, u32),
    mice: &mut mouse::Encoder<'_>,
    mouse_ev: &mut mouse::Event<'_>,
    m: MouseEvent,
) -> Vec<u8> {
    let (cols, rows, cw, ch) = size;
    mice.set_options_from_terminal(term)
        .set_any_button_pressed(
            m.action != MouseAction::Release
                && matches!(
                    m.button,
                    Some(
                        MouseButton::Left
                            | MouseButton::Middle
                            | MouseButton::Right
                            | MouseButton::X1
                            | MouseButton::X2
                    )
                ),
        )
        .set_size(mouse::EncoderSize {
            screen_width: u32::from(cols) * cw,
            screen_height: u32::from(rows) * ch,
            cell_width: cw,
            cell_height: ch,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        });
    mouse_ev
        .set_action(match m.action {
            MouseAction::Press => mouse::Action::Press,
            MouseAction::Release => mouse::Action::Release,
            MouseAction::Motion => mouse::Action::Motion,
        })
        .set_button(m.button.map(|b| match b {
            MouseButton::Left => mouse::Button::Left,
            MouseButton::Middle => mouse::Button::Middle,
            MouseButton::Right => mouse::Button::Right,
            MouseButton::WheelUp => mouse::Button::Four,
            MouseButton::WheelDown => mouse::Button::Five,
            MouseButton::WheelLeft => mouse::Button::Six,
            MouseButton::WheelRight => mouse::Button::Seven,
            MouseButton::X1 => mouse::Button::Eight,
            MouseButton::X2 => mouse::Button::Nine,
        }))
        .set_mods(keymap::mods(m.mods))
        .set_position(mouse::Position {
            x: m.x_px,
            y: m.y_px,
        });
    let mut out = Vec::new();
    if mice.encode_to_vec(mouse_ev, &mut out).is_err() {
        out.clear();
    }
    out
}

#[test]
fn sgr_mouse_reports_follow_tracking_mode_and_held_button() {
    use MouseAction::{Motion, Press, Release};
    use MouseButton::{Left, WheelUp};
    for mode in [1000, 1002, 1003] {
        let mut term = Terminal::new(80, 24).unwrap();
        term.vt_write(format!("\x1b[?{mode}h\x1b[?1006h").as_bytes());
        let mut enc = mouse::Encoder::new().unwrap();
        let mut ev = mouse::Event::new().unwrap();
        let mut report = |action, button, x, mods| {
            let m = MouseEvent {
                action,
                button,
                x_px: x,
                y_px: 17.,
                mods: Mods(mods),
            };
            let bytes = encode_mouse(&term, (80, 24, 8, 16), &mut enc, &mut ev, m);
            String::from_utf8(bytes).unwrap()
        };
        assert_eq!(report(Press, Some(Left), 1., Mods::CTRL), "\x1b[<16;1;2M");
        assert_eq!(
            report(Motion, Some(Left), 9., Mods::ALT),
            if mode == 1000 { "" } else { "\x1b[<40;2;2M" },
            "mode {mode}"
        );
        assert_eq!(report(Release, Some(Left), 9., 0), "\x1b[<0;2;2m");
        assert_eq!(
            report(Press, Some(WheelUp), 9., Mods::CTRL | Mods::ALT),
            "\x1b[<88;2;2M"
        );
        assert_eq!(
            report(Motion, None, 17., 0),
            if mode == 1003 { "\x1b[<35;3;2M" } else { "" },
            "mode {mode}"
        );
    }
}
