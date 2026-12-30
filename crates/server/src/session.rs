//! The Bratan server: owns the layout model and every pane, and routes panes to the window that has
//! their workspace attached (spec §3.3, §3.4, §4.1). One main loop owns all state; clients and panes
//! talk to it through a channel, so a slow or dead client can never stall it.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bratan_agent::{Agent, Ctx, Source, State, Wait, became_visible, sanitize, step, typed};
use bratan_ipc::PipeListener;
use bratan_proto::model::{ModelCmd, TabId, WorkspaceId};
use bratan_proto::pane::{AgentSignal, PaneCmd, PaneEvent, SearchCmd, SpawnOpts};
use bratan_proto::wire::{
    ClientKind, ClientMsg, PROTO_VERSION, PaneId, PaneInfo, ServerMsg, read_frame, write_frame,
};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded, unbounded};

use crate::model::{Effect, Model};
use crate::pane::{PaneHandle, PaneOptions};
use crate::pty::Pty;

mod receiver;
pub use receiver::SessionReceiver;

type ClientId = u64;

/// Messages queued per client before it counts as dead (it is detached, never waited on).
const CLIENT_QUEUE: usize = 256;

/// Layout writes are coalesced: one write this long after the first unsaved change (spec §4.4).
const SAVE_DELAY: Duration = Duration::from_secs(1);

/// Agent-driven snapshot pushes are coalesced to at most one per this interval (a chatty hook must
/// not flood the windows).
const AGENT_PUSH_GAP: Duration = Duration::from_millis(100);

/// How long a server stop waits for all panes to save their history.
const SNAPSHOT_BUDGET: Duration = Duration::from_secs(2);

/// `scrollback/` next to the layout file.
fn snapshot_dir(layout: &Path) -> PathBuf {
    layout.with_file_name("scrollback")
}

/// Delete saved histories of panes the layout no longer has.
fn remove_stale_snapshots(layout: &Path, model: &Model) {
    let Ok(entries) = fs::read_dir(snapshot_dir(layout)) else {
        return;
    };
    let live: HashSet<String> = model
        .snapshot()
        .panes
        .iter()
        .map(|p| format!("{}.snap", p.id))
        .collect();
    for e in entries.flatten() {
        if !live.contains(&e.file_name().to_string_lossy().to_string()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

enum Ev {
    Connected(ClientId, Sender<ServerMsg>),
    Msg(ClientId, ClientMsg),
    Gone(ClientId),
    Pane(PaneId, PaneEvent),
}

struct Client {
    tx: Sender<ServerMsg>,
    kind: Option<ClientKind>,
    /// The workspace this window shows.
    workspace: Option<WorkspaceId>,
    /// Panes whose frames and images this window wants.
    subs: HashSet<PaneId>,
    /// The window's Find highlight, cleared when giving up the workspace.
    search: Option<PaneId>,
    /// Settings covers all subscribed terminals without changing their grids.
    terminal_visible: bool,
    /// Refused (bad Hello): told why, then ignored until it closes its end. The server never closes
    /// first, because closing a pipe discards a reply the client has not read yet.
    refused: bool,
    /// When this window last came to the foreground, and whether it is there now.
    focused_at: Option<Instant>,
    foreground: bool,
    /// `bratan-cli events`: gets every snapshot, like a window.
    watch: bool,
    /// The quick terminal: it only ever shows a quick workspace (quick-terminal spec §4).
    quick: bool,
}

impl Client {
    fn showing_terminals(&self) -> bool {
        self.kind == Some(ClientKind::Gui) && self.foreground && self.terminal_visible
    }
}

/// `BRATAN_LAYOUT_PATH`, else `%LOCALAPPDATA%\bratan\layout.json` (`bratan\admin\` when elevated).
pub fn default_layout_path() -> PathBuf {
    if let Some(p) = std::env::var_os("BRATAN_LAYOUT_PATH") {
        return PathBuf::from(p);
    }
    let local = std::env::var_os("LOCALAPPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
    layout_path_in(&local, bratan_ipc::security::is_elevated())
}

/// An elevated server has its own pipe and so its own layout and history: both number panes from 1.
pub fn layout_path_in(local_app_data: &Path, elevated: bool) -> PathBuf {
    let dir = local_app_data.join("bratan");
    if elevated { dir.join("admin") } else { dir }.join("layout.json")
}

/// Serve `pipe` until a `ServerStop`, persisting the layout at `default_layout_path()`.
/// `AddrInUse` if another server already owns the pipe.
pub fn run_server(pipe: &str) -> io::Result<()> {
    let listener = PipeListener::bind(pipe)?;
    if std::env::var_os("BRATAN_LAYOUT_PATH").is_none()
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
        && let Err(e) = Model::import_wraith(Path::new(&local), bratan_ipc::security::is_elevated())
    {
        tracing::warn!("could not import Wraith session: {e}");
    }
    serve(pipe.to_string(), listener, Some(default_layout_path()), None)
}

/// Bind now (so clients can connect as soon as this returns), serve on a new thread without persistence.
pub fn spawn_server_thread(pipe: &str) -> io::Result<JoinHandle<io::Result<()>>> {
    spawn_server_thread_at(pipe, None)
}

/// Like `spawn_server_thread`, persisting the layout to `layout` when given.
pub fn spawn_server_thread_at(
    pipe: &str,
    layout: Option<PathBuf>,
) -> io::Result<JoinHandle<io::Result<()>>> {
    let listener = PipeListener::bind(pipe)?;
    let pipe = pipe.to_string();
    Ok(thread::spawn(move || serve(pipe, listener, layout, None)))
}

/// A delegated console lives in its own window process. Its OS handles
/// never travel on Bratan IPC and its command is never saved for replay.
pub fn spawn_handoff_server(
    pipe: &str,
    pty: Pty,
    title: String,
    spawn: SpawnOpts,
) -> io::Result<JoinHandle<io::Result<()>>> {
    let listener = PipeListener::bind(pipe)?;
    let pipe = pipe.to_owned();
    thread::Builder::new().name("bratan-handoff".into()).spawn(move || {
        serve(pipe, listener, None, Some((pty, title, spawn)))
    })
}

/// Keep the bad layout and its history together, away from IDs reused by a fresh model.
fn quarantine_layout(path: &Path) -> io::Result<PathBuf> {
    let history = snapshot_dir(path);
    let base = path.with_added_extension("bad");
    let mut bad = base.clone();
    let mut n = 0;
    while bad.try_exists()? || bad.with_added_extension("scrollback").try_exists()? {
        n += 1;
        bad = base.with_added_extension(n.to_string());
    }
    // Move history first so an interrupted quarantine never leaves a missing
    // layout next to snapshots that look safe to delete on the next startup.
    let archive = bad.with_added_extension("scrollback");
    let has_history = history.try_exists()?;
    if has_history {
        fs::rename(&history, &archive)?;
    }
    if let Err(e) = fs::rename(path, &bad) {
        if has_history && let Err(err) = fs::rename(&archive, &history) {
            tracing::warn!(
                "could not move history back from {}: {err}",
                archive.display()
            );
        }
        return Err(e);
    }
    Ok(bad)
}

fn layout_locked(error: &io::Error) -> bool {
    use windows::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};

    let code = error.raw_os_error().map(|n| n as u32);
    code == Some(ERROR_SHARING_VIOLATION.0) || code == Some(ERROR_LOCK_VIOLATION.0)
}

/// Only return a writable model once the previous layout is accounted for.
fn load_model(path: &Path) -> io::Result<Model> {
    // Give a transient Windows lock 250 ms. If a previously locked file
    // disappears during retries, don't assume this is a first launch.
    let mut retries = 0;
    let bytes = loop {
        match fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if retries == 0 && e.kind() == io::ErrorKind::NotFound => {
                return Ok(Model::new());
            }
            Err(e) if retries < 5 && layout_locked(&e) => {
                retries += 1;
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    };
    let parsed = String::from_utf8(bytes)
        .map_err(|e| e.to_string())
        .and_then(|s| Model::from_json(&s));
    match parsed {
        Ok(m) => Ok(m),
        Err(e) => {
            tracing::warn!("layout {} is unusable: {e}", path.display());
            let bad = quarantine_layout(path)?;
            tracing::warn!("quarantined layout at {}", bad.display());
            Ok(Model::new())
        }
    }
}

fn serve(
    pipe: String,
    mut listener: PipeListener,
    layout: Option<PathBuf>,
    handoff: Option<(Pty, String, SpawnOpts)>,
) -> io::Result<()> {
    let (tx, rx) = unbounded::<Ev>();
    let stopping = Arc::new(AtomicBool::new(false));
    let accept = {
        let tx = tx.clone();
        let stopping = stopping.clone();
        thread::Builder::new()
            .name("bratan-accept".into())
            .spawn(move || {
                let mut next: ClientId = 1;
                loop {
                    let conn = match listener.accept() {
                        Ok(c) => c,
                        Err(e) => {
                            // One bad connection must never stop the server from accepting the next.
                            tracing::warn!("accept: {e}");
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                    };
                    if stopping.load(Ordering::Acquire) {
                        return; // drops the listener: the pipe name is free again
                    }
                    let id = next;
                    next += 1;
                    let (mut r, mut w) = conn.split();
                    let (out_tx, out_rx) = bounded::<ServerMsg>(CLIENT_QUEUE);
                    if tx.send(Ev::Connected(id, out_tx)).is_err() {
                        return;
                    }
                    thread::spawn(move || {
                        for m in SessionReceiver::new(&out_rx) {
                            if write_frame(&mut w, &m).is_err() {
                                break;
                            }
                        }
                        // Dropped (or gone): close the pipe so the client sees EOF instead of a silent server.
                        w.disconnect();
                    });
                    let tx = tx.clone();
                    thread::spawn(move || {
                        while let Ok(m) = read_frame::<ClientMsg>(&mut r) {
                            if tx.send(Ev::Msg(id, m)).is_err() {
                                return;
                            }
                        }
                        let _ = tx.send(Ev::Gone(id));
                    });
                }
            })?
    };
    let (model, layout) = match layout {
        None => (Model::new(), None),
        Some(path) => match load_model(&path) {
            Ok(model) => {
                remove_stale_snapshots(&path, &model);
                (model, Some(path))
            }
            Err(e) => {
                // No path also disables pane restore, autosave and both shutdown saves.
                tracing::warn!(
                    "could not recover {}: {e}; session persistence disabled until restart",
                    path.display()
                );
                (Model::new(), None)
            }
        },
    };
    let mut server = Server::new(tx, pipe.clone(), model, layout);
    if let Some((pty, title, spawn)) = handoff {
        // Model::new already provides a workspace. Leaving it empty would
        // move the window there and start a new shell when the console exits.
        let workspace = server.model.most_recent_detached()
            .unwrap_or_else(|| server.model.new_empty_workspace());
        let effects = server.model.apply(ModelCmd::NewTab {
            workspace,
            profile: "Windows console".into(),
            spawn,
        }).map_err(io::Error::other)?;
        let Some(Effect::Spawn { pane, spawn }) = effects.into_iter().next() else {
            return Err(io::Error::other("missing console pane"));
        };
        server.model.note_title(pane, title);
        server.pending_handoff = Some(pane);
        server.start_pane(pane, spawn, Some(pty));
    } else {
        server.restore();
    }
    server.run(&rx);
    // Shells are gone (run dropped every pane). Wake the accept thread so it releases the pipe.
    stopping.store(true, Ordering::Release);
    let _ = bratan_ipc::connect(&pipe);
    let _ = accept.join();
    Ok(())
}

struct Server {
    tx: Sender<Ev>,
    pipe: String,
    clients: HashMap<ClientId, Client>,
    /// Running panes. A pane in the model without a handle failed to start.
    panes: HashMap<PaneId, PaneHandle>,
    /// Launch options for panes that never acquired a handle. Keep the environment in memory only.
    failed_starts: HashMap<PaneId, PaneOptions>,
    model: Model,
    layout: Option<PathBuf>,
    saved_layout_rev: u64,
    save_due: Option<Instant>,
    /// The coding agent in each pane that has one (spec §5.3).
    agents: HashMap<PaneId, Agent>,
    /// Coalesced snapshot push for agent changes.
    push_due: Option<Instant>,
    last_push: Instant,
    /// Zero of `AgentInfo::since`.
    epoch: Instant,
    /// `server-exit-on-last-window`, as the window last told us.
    exit_when_idle: bool,
    /// Set when the last normal window is gone and the server must stop.
    stop_due: bool,
    /// An external console can exit before its first window has attached.
    pending_handoff: Option<PaneId>,
}

impl Server {
    fn new(tx: Sender<Ev>, pipe: String, model: Model, layout: Option<PathBuf>) -> Self {
        let now = Instant::now();
        Self {
            tx,
            pipe,
            clients: HashMap::new(),
            panes: HashMap::new(),
            failed_starts: HashMap::new(),
            saved_layout_rev: model.layout_rev(),
            model,
            layout,
            save_due: None,
            agents: HashMap::new(),
            push_due: None,
            last_push: now,
            epoch: now,
            exit_when_idle: false,
            stop_due: false,
            pending_handoff: None,
        }
    }

    fn connected(&mut self, id: ClientId, tx: Sender<ServerMsg>) {
        self.clients.insert(
            id,
            Client {
                tx,
                kind: None,
                workspace: None,
                subs: HashSet::new(),
                search: None,
                terminal_visible: true,
                refused: false,
                focused_at: None,
                foreground: false,
                watch: false,
                quick: false,
            },
        );
    }

    fn restore(&mut self) {
        let fx = self.model.restore_effects();
        let attach = self.run_effects(fx);
        debug_assert!(attach.is_none());
    }

    fn run(&mut self, rx: &Receiver<Ev>) {
        let mut events = SessionReceiver::new(rx);
        loop {
            // A busy pane can keep the queue nonempty even after a deadline.
            // Service timers before accepting another event in that case.
            let now = Instant::now();
            if self.push_due.is_some_and(|t| t <= now) {
                self.push_snapshot();
            }
            if self.save_due.is_some_and(|t| t <= now) {
                self.save();
            }
            let deadline = self.save_due.into_iter().chain(self.push_due).min();
            let ev = match events.recv(deadline) {
                Ok(ev) => ev,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match ev {
                Ev::Connected(id, tx) => self.connected(id, tx),
                Ev::Gone(id) => self.drop_client(id, true),
                Ev::Pane(pane, ev) => self.pane_event(pane, ev),
                // A greeted GUI or CLI client; a hook may only send agent events (see `client_msg`).
                Ev::Msg(id, ClientMsg::ServerStop)
                    if self
                        .clients
                        .get(&id)
                        .is_some_and(|c| c.kind.is_some_and(|k| k != ClientKind::Hook)) =>
                {
                    tracing::info!("server stop requested by client {id}");
                    self.save();
                    self.save_scrollback(rx);
                    self.panes.clear();
                    return;
                }
                Ev::Msg(id, m) => self.client_msg(id, m),
            }
            if self.stop_due {
                tracing::info!(
                    "the last window closed; stopping the server (server-exit-on-last-window)"
                );
                self.save();
                self.save_scrollback(rx);
                self.panes.clear();
                return;
            }
            if self.layout.is_some()
                && self.model.layout_rev() != self.saved_layout_rev
                && self.save_due.is_none()
            {
                self.save_due = Some(Instant::now() + SAVE_DELAY);
            }
        }
    }

    /// Write the layout: temp file on disk, then replace (spec §4.4). A failed write is tried again
    /// `SAVE_DELAY` later.
    fn save(&mut self) {
        self.save_due = None;
        let Some(path) = &self.layout else { return };
        let tmp = PathBuf::from(format!("{}.tmp", path.display()));
        let write = || -> io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut f = std::fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut f, self.model.to_json().as_bytes())?;
            // Flushed before the rename: after a power cut the layout is old or new, never empty.
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, path)
        };
        match write() {
            Ok(()) => self.saved_layout_rev = self.model.layout_rev(),
            Err(e) => {
                tracing::warn!("saving layout {}: {e}", path.display());
                self.save_due = Some(Instant::now() + SAVE_DELAY);
            }
        }
    }

    fn send(&mut self, id: ClientId, m: ServerMsg) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        if c.kind == Some(ClientKind::Gui)
            && c.tx.len() >= CLIENT_QUEUE / 4
            && matches!(
                m,
                ServerMsg::Event {
                    ev: PaneEvent::InputWritten { .. }
                        | PaneEvent::Title(_)
                        | PaneEvent::Cwd(_)
                        | PaneEvent::Bell,
                    ..
                }
            )
        {
            return;
        }
        match c.tx.try_send(m) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                tracing::warn!("client {id} output queue full; detaching without stopping shells");
                self.drop_client(id, false);
            }
            Err(TrySendError::Disconnected(_)) => self.drop_client(id, true),
        }
    }

    fn push_snapshot(&mut self) {
        (self.push_due, self.last_push) = (None, Instant::now());
        let to: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.kind == Some(ClientKind::Gui) || c.watch)
            .map(|(&id, _)| id)
            .collect();
        let Some((&last, rest)) = to.split_last() else {
            return;
        };
        let snap = self.model.snapshot();
        for &id in rest {
            self.send(id, ServerMsg::Snapshot(snap.clone()));
        }
        self.send(last, ServerMsg::Snapshot(snap));
    }

    // Once a workspace is taken, the previous GUI no longer has permission
    // to send Search(Close). Finish its search while releasing the window.
    fn release_window(&mut self, id: ClientId) -> Option<WorkspaceId> {
        let c = self.clients.get_mut(&id)?;
        if let Some(pane) = c.search.take()
            && let Some(h) = self.panes.get(&pane)
        {
            let _ = h.send(PaneCmd::Search(SearchCmd::Close));
        }
        c.subs.clear();
        c.workspace.take()
    }

    fn drop_client(&mut self, id: ClientId, closed: bool) {
        let workspace = self.release_window(id);
        let Some(c) = self.clients.remove(&id) else {
            return;
        };
        if let Some(ws) = workspace {
            self.model.set_attached(ws, false);
            self.push_snapshot();
        }
        if closed && c.kind == Some(ClientKind::Gui) && !c.quick && workspace.is_some() {
            self.check_idle();
        }
    }

    /// `server-exit-on-last-window`: nobody shows a workspace any more, so the shells have no window
    /// to come back to. The quick terminal does not count as a window (it is hidden most of the time).
    fn check_idle(&mut self) {
        let showing = self
            .clients
            .values()
            .any(|c| c.kind == Some(ClientKind::Gui) && !c.quick && c.workspace.is_some());
        if self.exit_when_idle && !showing {
            self.stop_due = true;
        }
    }

    /// Give `id` workspace `ws`, taking it from whichever window had it.
    fn take_workspace(&mut self, id: ClientId, ws: WorkspaceId) {
        if let Some(old) = self.release_window(id) {
            self.model.set_attached(old, false);
        }
        let holders: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.workspace == Some(ws))
            .map(|(&h, _)| h)
            .collect();
        for h in holders {
            self.release_window(h);
            self.send(h, ServerMsg::WorkspaceTaken { workspace: ws });
        }
        if let Some(c) = self.clients.get_mut(&id) {
            c.workspace = Some(ws);
        }
        self.model.set_attached(ws, true);
        self.send(id, ServerMsg::WindowAttached { workspace: ws });
        self.push_snapshot();
        // Close-on-exit needs an event after the snapshot that identifies the
        // pane. Only catch up the first GUI, never replay exits on reattach.
        if let Some(pane) = self.pending_handoff
            && self.model.workspace_of(pane) == Some(ws)
            && self.clients.get(&id).is_some_and(|c| c.kind == Some(ClientKind::Gui))
        {
            self.pending_handoff = None;
            if let Some(code) = self.model.snapshot().pane(pane).and_then(|p| p.exit) {
                self.send(id, ServerMsg::Event { pane, ev: PaneEvent::Exited(code) });
            }
        }
    }

    /// `None`: the most recently detached workspace, else a new empty one.
    fn attach_window(&mut self, id: ClientId, requested: Option<WorkspaceId>) {
        // The quick terminal stays on its workspace; a normal window may not take it from it (spec §4).
        if self.clients.get(&id).is_some_and(|c| c.quick) {
            return;
        }
        if let Some(w) = requested
            && self.model.is_quick(w)
            && self
                .clients
                .iter()
                .any(|(&h, c)| h != id && c.quick && c.workspace == Some(w))
        {
            return self.send(
                id,
                ServerMsg::Error("the quick terminal is showing that workspace".into()),
            );
        }
        let ws = match requested {
            Some(w) if self.model.has_workspace(w) => w,
            Some(w) => return self.send(id, ServerMsg::Error(format!("no workspace {w}"))),
            None => {
                // Release first so a window asking again gets its own workspace back.
                if let Some(old) = self.release_window(id) {
                    self.model.set_attached(old, false);
                }
                match self.model.most_recent_detached() {
                    Some(w) => w,
                    None => self.model.new_empty_workspace(),
                }
            }
        };
        self.take_workspace(id, ws);
    }

    fn detach_window(&mut self, id: ClientId) {
        let Some(ws) = self.release_window(id) else {
            return;
        };
        self.model.set_attached(ws, false);
        self.push_snapshot();
        self.check_idle();
    }

    fn mine(&self, c: &Client, ws: Option<WorkspaceId>) -> bool {
        ws.is_some() && ws == c.workspace
    }

    /// A GUI client may only touch its own workspace's panes and tabs (a CLI client, anything).
    fn owns_pane(&self, id: ClientId, pane: PaneId) -> bool {
        self.clients.get(&id).is_some_and(|c| {
            c.kind == Some(ClientKind::Cli) || self.mine(c, self.model.workspace_of(pane))
        })
    }

    fn permitted(&self, id: ClientId, cmd: &ModelCmd) -> bool {
        let Some(c) = self.clients.get(&id) else {
            return false;
        };
        if c.kind == Some(ClientKind::Cli) {
            return true;
        }
        let held_by_other = |ws: WorkspaceId| {
            self.clients
                .iter()
                .any(|(&h, o)| h != id && o.workspace == Some(ws))
        };
        let tab = |t: TabId| self.mine(c, self.model.workspace_of_tab(t));
        let free_or_mine = |ws: WorkspaceId| c.workspace == Some(ws) || !held_by_other(ws);
        match cmd {
            ModelCmd::NewWorkspace { .. } => true,
            ModelCmd::CloseWorkspace(w) | ModelCmd::RenameWorkspace(w, _) => free_or_mine(*w),
            ModelCmd::NewTab { workspace, .. } => c.workspace == Some(*workspace),
            ModelCmd::CloseTab(t)
            | ModelCmd::SelectTab(t)
            | ModelCmd::RenameTab(t, _)
            | ModelCmd::SetRatio { tab: t, .. }
            | ModelCmd::Equalize(t)
            | ModelCmd::ToggleZoom(t) => tab(*t),
            ModelCmd::MoveTab { tab: t, to, .. } => tab(*t) && free_or_mine(*to),
            ModelCmd::Split { pane, .. }
            | ModelCmd::ClosePane(pane)
            | ModelCmd::FocusPane(pane)
            | ModelCmd::NudgeSplit { pane, .. } => self.mine(c, self.model.workspace_of(*pane)),
        }
    }

    fn refuse(&mut self, id: ClientId) {
        if let Some(c) = self.clients.get_mut(&id) {
            c.refused = true;
        }
    }

    fn client_msg(&mut self, id: ClientId, m: ClientMsg) {
        let Some((kind, refused)) = self.clients.get(&id).map(|c| (c.kind, c.refused)) else {
            return;
        };
        if refused {
            return;
        }
        let m = match (kind, m) {
            (
                None,
                ClientMsg::Hello {
                    proto_version,
                    kind,
                },
            ) => {
                if proto_version == PROTO_VERSION {
                    self.clients.get_mut(&id).unwrap().kind = Some(kind);
                    self.send(
                        id,
                        ServerMsg::Welcome {
                            server_version: env!("CARGO_PKG_VERSION").into(),
                        },
                    );
                } else {
                    self.send(
                        id,
                        ServerMsg::VersionMismatch {
                            server_version: env!("CARGO_PKG_VERSION").into(),
                        },
                    );
                    self.refuse(id);
                }
                return;
            }
            (None, _) => {
                self.send(id, ServerMsg::Error("expected Hello".into()));
                self.refuse(id);
                return;
            }
            // A hook connection is only ever trusted with agent events.
            (Some(ClientKind::Hook), m @ ClientMsg::AgentEvent { .. }) => m,
            (Some(ClientKind::Hook), _) => return,
            (Some(_), m) => m,
        };
        match m {
            ClientMsg::Hello { .. } | ClientMsg::ServerStop => {}
            ClientMsg::AgentEvent {
                pane,
                harness,
                signal,
            } => {
                if kind != Some(ClientKind::Gui)
                    && self.panes.contains_key(&pane)
                    && !self.model.exited(pane)
                {
                    self.agent_signal(pane, harness.as_deref(), signal, Source::Hook);
                }
            }
            ClientMsg::Foreground(_) | ClientMsg::TerminalVisible(_) => {
                let Some(c) = self.clients.get_mut(&id) else {
                    return;
                };
                if let ClientMsg::Foreground(fg) = m {
                    c.focused_at = fg.then(Instant::now).or(c.focused_at);
                    c.foreground = fg;
                } else if let ClientMsg::TerminalVisible(visible) = m {
                    c.terminal_visible = visible;
                }
                if c.showing_terminals() {
                    let shown: Vec<_> = c.subs.iter().copied().collect();
                    for pane in shown {
                        self.agent_edit(pane, became_visible);
                    }
                }
            }
            ClientMsg::AttachWindow { workspace } => self.attach_window(id, workspace),
            ClientMsg::TabSeen(tab) => {
                if kind == Some(ClientKind::Gui)
                    && self.clients.get(&id).is_some_and(|c| {
                        c.showing_terminals() && self.mine(c, self.model.workspace_of_tab(tab))
                    })
                    && self.model.tab_seen(tab)
                {
                    self.push_snapshot();
                }
            }
            ClientMsg::AttachQuick => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.quick = true;
                }
                let ws = self.model.quick_workspace();
                self.take_workspace(id, ws);
            }
            ClientMsg::DetachWindow => self.detach_window(id),
            ClientMsg::CloseTabIfIdle(tab) => {
                let close = ModelCmd::CloseTab(tab);
                if !self.permitted(id, &close) {
                    return self.send(id, ServerMsg::Error("not your workspace".into()));
                }
                let snapshot = self.model.snapshot();
                let Some(target) = snapshot.tab(tab) else {
                    return;
                };
                if target
                    .root
                    .leaves()
                    .iter()
                    .any(|pane| self.panes.get(pane).is_some_and(PaneHandle::busy))
                {
                    self.send(id, ServerMsg::ConfirmTabClose(tab));
                } else {
                    self.model_cmd(id, close);
                }
            }
            ClientMsg::Model(cmd) => {
                if !self.permitted(id, &cmd) {
                    return self.send(id, ServerMsg::Error("not your workspace".into()));
                }
                self.model_cmd(id, cmd);
            }
            ClientMsg::Subscribe { panes } => {
                let wanted: HashSet<PaneId> = panes
                    .into_iter()
                    .filter(|&p| self.owns_pane(id, p))
                    .collect();
                let Some(c) = self.clients.get_mut(&id) else {
                    return;
                };
                let added: Vec<PaneId> = wanted.difference(&c.subs).copied().collect();
                c.subs = wanted;
                let seen = c.showing_terminals();
                for p in added {
                    // Fresh view: forget the unacked frame of whoever looked before and resend everything.
                    if let Some(h) = self.panes.get(&p) {
                        let _ = h.send(PaneCmd::Reattach);
                    }
                    if seen {
                        self.agent_edit(p, became_visible);
                    }
                }
            }
            // Shutdown and Reattach are the server's own lifecycle commands, never a client's.
            ClientMsg::Cmd {
                cmd: PaneCmd::Shutdown | PaneCmd::Reattach | PaneCmd::SaveScrollback(_),
                ..
            } => {}
            ClientMsg::Cmd { pane, cmd } => {
                if !self.owns_pane(id, pane) {
                    return;
                }
                if let PaneCmd::Search(search) = &cmd
                    && let Some(c) = self.clients.get_mut(&id)
                    && c.kind == Some(ClientKind::Gui)
                {
                    c.search = match search {
                        SearchCmd::Close => None,
                        _ => Some(pane),
                    };
                }
                let typing = match &cmd {
                    PaneCmd::Key(k) => k.action != bratan_proto::KeyAction::Release,
                    PaneCmd::Text(_) => true,
                    _ => false,
                };
                if typing {
                    self.agent_edit(pane, typed);
                }
                if let Some(h) = self.panes.get(&pane) {
                    let _ = h.send(cmd);
                } else {
                    self.failed_pane_cmd(pane, cmd);
                }
            }
            ClientMsg::Kill { pane } => {
                if self.owns_pane(id, pane) {
                    self.model_cmd(id, ModelCmd::ClosePane(pane));
                }
            }
            ClientMsg::QuickTerminal => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.quick = true;
                }
            }
            ClientMsg::ExitOnLastWindow(on) => {
                if kind == Some(ClientKind::Gui) {
                    self.exit_when_idle = on;
                }
            }
            ClientMsg::Watch => {
                if kind == Some(ClientKind::Cli)
                    && let Some(c) = self.clients.get_mut(&id)
                {
                    c.watch = true;
                    self.send(id, ServerMsg::Snapshot(self.model.snapshot()));
                }
            }
            ClientMsg::List => {
                let snap = self.model.snapshot();
                let attached = |ws| snap.workspace(ws).is_some_and(|w| w.attached);
                let mut list: Vec<PaneInfo> = snap
                    .panes
                    .iter()
                    .map(|p| {
                        let workspace = self.model.workspace_of(p.id).unwrap_or(0);
                        PaneInfo {
                            id: p.id,
                            title: p.title.clone(),
                            attached: attached(workspace),
                            exited: p.exit,
                            shell_pid: self.panes.get(&p.id).map_or(0, PaneHandle::pid),
                            workspace,
                        }
                    })
                    .collect();
                list.sort_by_key(|p| p.id);
                self.send(id, ServerMsg::Panes(list));
            }
        }
    }

    fn model_cmd(&mut self, id: ClientId, cmd: ModelCmd) {
        let follow = if let ModelCmd::MoveTab { to, .. } = cmd {
            Some(to)
        } else {
            None
        };
        match self.model.apply(cmd) {
            Ok(fx) => {
                if let Some(ws) = self.run_effects(fx)
                    && self
                        .clients
                        .get(&id)
                        .is_some_and(|c| c.kind == Some(ClientKind::Gui) && !c.quick)
                {
                    // Reply with WindowAttached before broadcasting the new workspace.
                    self.take_workspace(id, ws);
                } else {
                    self.after_model_change(follow);
                }
            }
            Err(e) => self.send(id, ServerMsg::Error(e)),
        }
    }

    /// Windows whose workspace was deleted move to another one (`follow`, where the last tab went,
    /// if given); everyone gets the new snapshot.
    fn after_model_change(&mut self, follow: Option<WorkspaceId>) {
        let lost: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.kind == Some(ClientKind::Gui)
                    && c.workspace.is_some_and(|w| !self.model.has_workspace(w))
            })
            .map(|(&id, _)| id)
            .collect();
        for id in lost {
            let quick = self.clients.get_mut(&id).is_some_and(|c| {
                c.workspace = None;
                c.quick
            });
            if quick {
                let ws = self.model.quick_workspace();
                self.take_workspace(id, ws);
            } else {
                self.attach_window(id, follow.filter(|&w| self.model.has_workspace(w)));
            }
        }
        self.push_snapshot();
    }

    fn run_effects(&mut self, fx: Vec<Effect>) -> Option<WorkspaceId> {
        let mut attach = None;
        for e in fx {
            match e {
                Effect::AttachWorkspace(ws) => attach = Some(ws),
                Effect::Spawn { pane, spawn } => self.start_pane(pane, spawn, None),
                Effect::Kill(pane) => {
                    // Dropping the handle shuts the pane down; its Job Object kills the shell tree.
                    self.panes.remove(&pane);
                    self.failed_starts.remove(&pane);
                    self.agents.remove(&pane);
                    for c in self.clients.values_mut() {
                        c.subs.remove(&pane);
                    }
                }
            }
        }
        attach
    }

    fn start_pane(&mut self, pane: PaneId, spawn: SpawnOpts, adopted: Option<Pty>) {
        let mut env = spawn.env;
        if !env
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("COLORTERM"))
        {
            env.push(("COLORTERM".into(), "truecolor".into()));
        }
        let ours = [
            ("BRATAN_PANE_ID", pane.to_string()),
            ("BRATAN_PIPE", self.pipe.clone()),
            ("TERM_PROGRAM", "bratan".to_string()),
        ];
        let wslenv = crate::profile::wslenv_with(
            env.iter()
                .find(|(k, _)| k == "WSLENV")
                .map(|(_, v)| v.clone())
                .or_else(|| std::env::var("WSLENV").ok())
                .as_deref(),
        );
        env.retain(|(k, _)| k != "WSLENV" && !ours.iter().any(|(o, _)| o == k));
        env.extend(ours.into_iter().map(|(k, v)| (k.to_string(), v)));
        env.push(("WSLENV".into(), wslenv));
        let opts = PaneOptions {
            cmdline: spawn.cmdline,
            cwd: spawn.cwd.map(PathBuf::from),
            env,
            cols: spawn.cols,
            rows: spawn.rows,
            cell_w_px: spawn.cell_w_px,
            cell_h_px: spawn.cell_h_px,
            scrollback_lines: spawn.scrollback_lines,
            default_fg: spawn.default_fg,
            default_bg: spawn.default_bg,
            palette: spawn.palette,
            image_storage_limit: spawn.image_storage_limit,
            agent_detect: spawn.agent_detect,
            restore: self.snapshot_path(pane).filter(|p| p.exists()),
        };
        self.launch(pane, opts, adopted);
    }

    fn failed_pane_cmd(&mut self, pane: PaneId, cmd: PaneCmd) {
        let Some(opts) = self.failed_starts.get_mut(&pane) else {
            return;
        };
        match cmd {
            PaneCmd::Restart => {
                let opts = self.failed_starts.remove(&pane).unwrap();
                self.launch(pane, opts, None);
                self.push_snapshot();
            }
            // The window already considers these settings sent when it retries.
            PaneCmd::Resize {
                cols,
                rows,
                cell_w_px,
                cell_h_px,
            } => {
                (opts.cols, opts.rows, opts.cell_w_px, opts.cell_h_px) =
                    (cols, rows, cell_w_px, cell_h_px);
            }
            PaneCmd::SetColors { fg, bg, palette } => {
                (opts.default_fg, opts.default_bg, opts.palette) = (fg, bg, palette);
            }
            _ => {}
        }
    }

    fn launch(&mut self, pane: PaneId, opts: PaneOptions, adopted: Option<Pty>) {
        let retryable = adopted.is_none();
        let opts = Arc::new(opts);
        match crate::pane::start_pane(opts.clone(), adopted) {
            Ok(handle) => {
                let events = handle.events.clone();
                let tx = self.tx.clone();
                thread::spawn(move || {
                    for ev in SessionReceiver::new(&events) {
                        if tx.send(Ev::Pane(pane, ev)).is_err() {
                            return;
                        }
                    }
                });
                self.panes.insert(pane, handle);
                if self.model.clear_exit(pane) {
                    self.model.note_title(pane, String::new());
                }
            }
            Err(e) => {
                if retryable {
                    self.failed_starts.insert(pane, Arc::unwrap_or_clone(opts));
                }
                tracing::warn!("pane {pane}: could not start shell: {e}");
                self.model.note_title(pane, format!("could not start: {e}"));
                self.model.note_exit(pane, 1);
            }
        }
    }

    /// Where `pane`'s history is saved across a server stop (none without a layout file).
    fn snapshot_path(&self, pane: PaneId) -> Option<PathBuf> {
        Some(snapshot_dir(self.layout.as_deref()?).join(format!("{pane}.snap")))
    }

    /// Ask every pane to save its history next to the layout, waiting at most `SNAPSHOT_BUDGET` in all.
    fn save_scrollback(&mut self, rx: &Receiver<Ev>) {
        let mut pending: HashSet<PaneId> = HashSet::new();
        for (&pane, h) in &self.panes {
            if let Some(path) = self.snapshot_path(pane)
                && h.send(PaneCmd::SaveScrollback(path.display().to_string()))
                    .is_ok()
            {
                pending.insert(pane);
            }
        }
        let deadline = Instant::now() + SNAPSHOT_BUDGET;
        while !pending.is_empty() {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match rx.recv_timeout(left) {
                Ok(Ev::Pane(p, PaneEvent::ScrollbackSaved)) => {
                    pending.remove(&p);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if !pending.is_empty() {
            tracing::warn!(panes = ?pending, "history not saved in time; skipped");
        }
    }

    /// The user can see `pane`: a window in the foreground draws it (one behind others does not count).
    fn visible(&self, pane: PaneId) -> bool {
        self.clients
            .values()
            .any(|c| c.showing_terminals() && c.subs.contains(&pane))
    }

    /// Feed one agent event through the state engine. A hook event for a pane with no agent yet
    /// attaches one first (named by `harness`).
    fn agent_signal(&mut self, pane: PaneId, harness: Option<&str>, sig: AgentSignal, src: Source) {
        // A terminal can request a desktop notification without running an agent. With an
        // agent, use the usual Ask handling so hook priority and deduplication still apply.
        if let AgentSignal::DesktopNotification { title, body } = &sig
            && !self.agents.contains_key(&pane)
        {
            let title = sanitize(title);
            let body = sanitize(body);
            if title.is_empty() && body.is_empty() {
                return;
            }
            let title = if title.is_empty() {
                "Bratan".into()
            } else {
                title
            };
            return self.notify_window(pane, title, body, true);
        }
        let ctx = Ctx {
            visible: self.visible(pane),
            now: Instant::now(),
        };
        let mut a = self.agents.remove(&pane);
        let before = a.as_ref().map(|a| (a.state, a.attention));
        if a.is_none()
            && src == Source::Hook
            && !matches!(sig, AgentSignal::Detached | AgentSignal::Attached)
        {
            a = step(
                None,
                &crate::agents::signal(AgentSignal::Attached, harness),
                src,
                &ctx,
            );
        }
        if let Some(a) = step(a, &crate::agents::signal(sig, harness), src, &ctx) {
            self.agents.insert(pane, a);
        }
        self.agent_changed(pane, before);
    }

    /// Apply a user-side change (typed, became visible) to the pane's agent.
    fn agent_edit(&mut self, pane: PaneId, f: fn(&mut Agent)) {
        let Some(a) = self.agents.get_mut(&pane) else {
            return;
        };
        let before = (a.state, a.attention);
        f(a);
        self.agent_changed(pane, Some(before));
    }

    /// Mirror the agent into the model and route new alerts to the window that owns the policy.
    fn agent_changed(&mut self, pane: PaneId, before: Option<(State, bool)>) {
        let info = self
            .agents
            .get(&pane)
            .map(|a| crate::agents::info(a, self.epoch));
        if self.model.note_agent(pane, info) && self.push_due.is_none() {
            self.push_due = Some((self.last_push + AGENT_PUSH_GAP).max(Instant::now()));
        }
        let Some(a) = self.agents.get(&pane) else {
            return;
        };
        // A visible completion has no unread state. The client still needs the event for
        // agent-notify-when = always, and suppresses it by default.
        let needs_attention = a.attention && !before.is_some_and(|(_, attention)| attention);
        let finished_in_view = !a.attention
            && a.state == State::Waiting(Wait::TurnEnd)
            && !before.is_some_and(|(state, _)| state == a.state);
        if !needs_attention && !finished_in_view {
            return;
        }
        let snap = self.model.snapshot();
        let ws = self.model.workspace_of(pane);
        let ws_name = ws
            .and_then(|w| snap.workspace(w))
            .map_or(String::new(), |w| w.name.clone());
        let tab = snap
            .tabs
            .iter()
            .find(|t| t.root.contains(pane))
            .map_or(String::new(), |t| snap.tab_title(t.id));
        let title = crate::agents::notify_title(a, &ws_name, &tab);
        self.notify_window(pane, title, a.message.clone(), needs_attention);
    }

    fn notify_window(&mut self, pane: PaneId, title: String, body: String, unread: bool) {
        // Send any new state first, without rebroadcasting an unchanged snapshot for each OSC.
        if (unread && self.model.note_notification(pane)) || self.push_due.is_some() {
            self.push_snapshot();
        }
        // The window showing the workspace, else the one the user used last.
        let ws = self.model.workspace_of(pane);
        let gui = |c: &&Client| c.kind == Some(ClientKind::Gui);
        let target = self
            .clients
            .iter()
            .filter(|(_, c)| gui(c) && ws.is_some() && c.workspace == ws)
            .map(|(&id, _)| id)
            .next()
            .or_else(|| {
                self.clients
                    .iter()
                    .filter(|(_, c)| gui(c))
                    .max_by_key(|(id, c)| (c.focused_at, **id))
                    .map(|(&id, _)| id)
            });
        if let Some(id) = target {
            self.send(id, ServerMsg::Notify { pane, title, body });
        }
    }

    fn pane_event(&mut self, pane: PaneId, ev: PaneEvent) {
        if !self.panes.contains_key(&pane) {
            return; // closed since the event was queued
        }
        if ev == PaneEvent::ScrollbackSaved {
            return; // only awaited during a server stop
        }
        if ev == PaneEvent::Restarted {
            if self.model.clear_exit(pane) {
                self.push_snapshot();
            }
            return;
        }
        if ev == PaneEvent::PasteWritten {
            return self.agent_edit(pane, typed);
        }
        if let PaneEvent::Agent(sig) = ev {
            return self.agent_signal(pane, None, sig, Source::Passive);
        }
        if let PaneEvent::AgentProcess(found) = ev {
            return match found {
                Some(h) => {
                    self.agent_signal(pane, Some(&h), AgentSignal::Attached, Source::Passive)
                }
                None => self.agent_signal(pane, None, AgentSignal::Detached, Source::Passive),
            };
        }
        if let PaneEvent::Title(t) = &ev
            && let Some(a) = self.agents.get(&pane)
            && bratan_agent::harness(&a.harness)
                .and_then(|h| h.ask_title.as_ref())
                .is_some_and(|r| r.is_match(t))
        {
            self.agent_signal(
                pane,
                None,
                AgentSignal::Ask { message: t.clone() },
                Source::Passive,
            );
        }
        let changed = match &ev {
            PaneEvent::Bell => self.model.note_notification(pane),
            PaneEvent::Title(t) => self.model.note_title(pane, t.clone()),
            PaneEvent::Exited(code) => {
                self.agents.remove(&pane);
                self.model.note_exit(pane, *code)
            }
            PaneEvent::Cwd(c) => self.model.note_cwd(pane, c.clone()),
            _ => false,
        };
        if changed
            && matches!(
                ev,
                PaneEvent::Title(_) | PaneEvent::Cwd(_) | PaneEvent::Bell
            )
        {
            self.push_due
                .get_or_insert((self.last_push + AGENT_PUSH_GAP).max(Instant::now()));
        } else if changed {
            self.push_snapshot();
        }
        self.forward_event(pane, ev);
    }

    fn forward_event(&mut self, pane: PaneId, ev: PaneEvent) {
        // Frames and images only go to windows that draw this pane; everything else to the workspace's window.
        let subscribed_only = matches!(
            ev,
            PaneEvent::Frame(_)
                | PaneEvent::ImageUpload { .. }
                | PaneEvent::ImageDelete { .. }
                | PaneEvent::MouseTracking(_)
                | PaneEvent::InputWritten { .. }
        );
        // With nobody subscribed, frames go unacked and the pane stops producing them by itself.
        let ws = self.model.workspace_of(pane);
        let to: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.kind == Some(ClientKind::Gui) || c.subs.contains(&pane))
            .filter(|(_, c)| {
                if subscribed_only {
                    c.subs.contains(&pane)
                } else {
                    c.workspace.is_some() && c.workspace == ws
                }
            })
            .map(|(&id, _)| id)
            .collect();
        let Some((&last, rest)) = to.split_last() else {
            return;
        };
        for &id in rest {
            self.send(
                id,
                ServerMsg::Event {
                    pane,
                    ev: ev.clone(),
                },
            );
        }
        self.send(last, ServerMsg::Event { pane, ev });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subscribe(server: &mut Server, id: ClientId, pane: PaneId) -> Receiver<ServerMsg> {
        let (tx, rx) = bounded(1);
        server.connected(id, tx);
        let c = server.clients.get_mut(&id).unwrap();
        c.kind = Some(ClientKind::Gui);
        c.subs.insert(pane);
        rx
    }

    fn upload() -> PaneEvent {
        PaneEvent::ImageUpload {
            image_id: 1,
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        }
    }

    #[test]
    fn exactly_one_subscriber_gets_the_original_image_buffer() {
        for count in [0, 1, 3] {
            let mut server = Server::new(unbounded().0, String::new(), Model::new(), None);
            let other = subscribe(&mut server, 9, 2);
            let clients: Vec<_> = (0..count).map(|id| subscribe(&mut server, id, 1)).collect();
            let ev = upload();
            let PaneEvent::ImageUpload { ref rgba, .. } = ev else {
                unreachable!()
            };
            let original = rgba.as_ptr();
            server.forward_event(1, ev);
            assert!(other.is_empty());
            let mut moved = 0;
            for rx in clients {
                let ServerMsg::Event { pane: 1, ev } = rx.try_recv().unwrap() else {
                    panic!()
                };
                assert_eq!(ev, upload());
                let PaneEvent::ImageUpload { rgba, .. } = ev else {
                    unreachable!()
                };
                moved += usize::from(rgba.as_ptr() == original);
            }
            assert_eq!(moved, usize::from(count > 0));
        }
    }

    #[test]
    fn a_full_queue_detaches_only_the_slow_subscriber() {
        let mut server = Server::new(unbounded().0, String::new(), Model::new(), None);
        let slow = subscribe(&mut server, 1, 1);
        let fast = subscribe(&mut server, 2, 1);
        server.send(1, ServerMsg::Panes(vec![]));
        server.forward_event(1, upload());
        assert!(!server.clients.contains_key(&1));
        assert!(server.clients.contains_key(&2));
        assert!(matches!(slow.try_recv(), Ok(ServerMsg::Panes(_))));
        assert_eq!(
            fast.try_recv().unwrap(),
            ServerMsg::Event {
                pane: 1,
                ev: upload()
            }
        );
    }
}
