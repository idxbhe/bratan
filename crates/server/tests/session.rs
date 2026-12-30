#![cfg(windows)]
//! Server session over a real pipe: windows, workspaces, subscriptions, persistence, routing, latency.
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bratan_ipc::{PipeWriter, connect};
use bratan_proto::model::{Axis, ModelCmd, ModelSnapshot, PaneNode, TabId, WorkspaceId};
use bratan_proto::pane::{PaneCmd, PaneEvent, SpawnOpts};
use bratan_proto::wire::{
    ClientKind, ClientMsg, PROTO_VERSION, PaneId, PaneInfo, ServerMsg, read_frame, write_frame,
};
use bratan_server::pty::is_alive;
use bratan_server::session::{layout_path_in, spawn_server_thread, spawn_server_thread_at};
use crossbeam_channel::{Receiver, unbounded};

#[test]
fn elevated_server_keeps_its_own_layout_and_history() {
    // Both servers number panes from 1: sharing a folder would cross-restore and delete each other's history.
    let base = std::path::Path::new(r"C:\Users\me\AppData\Local");
    let normal = layout_path_in(base, false);
    let admin = layout_path_in(base, true);
    assert_eq!(normal, base.join(r"bratan\layout.json"));
    assert_ne!(normal.parent(), admin.parent(), "{admin:?}");
    assert!(admin.starts_with(base.join("bratan")), "{admin:?}");
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn unique() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        r"\\.\pipe\bratan-session-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn layout_path(tag: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "bratan-layout-test-{}-{}-{tag}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("layout.json")
}

fn emit(args: &str) -> String {
    format!("\"{}\" {args}", env!("CARGO_BIN_EXE_emit-seq"))
}

fn spawn(cmdline: &str) -> SpawnOpts {
    SpawnOpts {
        cmdline: cmdline.into(),
        cwd: None,
        env: vec![],
        cols: 80,
        rows: 24,
        cell_w_px: 8,
        cell_h_px: 16,
        scrollback_lines: 1000,
        default_fg: (255, 255, 255),
        default_bg: (0, 0, 0),
        palette: vec![(1, 2, 3); 256],
        image_storage_limit: 320 * 1024 * 1024,
        agent_detect: vec![],
    }
}

/// A pipe client: writes on the caller's thread, reads on a helper thread into a channel.
struct Client {
    w: PipeWriter,
    rx: Receiver<ServerMsg>,
    snap: ModelSnapshot,
    ws: WorkspaceId,
}

impl Client {
    fn connect(pipe: &str, kind: ClientKind) -> Client {
        let (mut r, w) = connect(pipe).unwrap().split();
        let (tx, rx) = unbounded();
        thread::spawn(move || {
            while let Ok(m) = read_frame::<ServerMsg>(&mut r) {
                if tx.send(m).is_err() {
                    break;
                }
            }
        });
        let mut c = Client {
            w,
            rx,
            snap: ModelSnapshot::default(),
            ws: 0,
        };
        c.send(ClientMsg::Hello {
            proto_version: PROTO_VERSION,
            kind,
        });
        assert!(matches!(c.next(secs(5)), Some(ServerMsg::Welcome { .. })));
        c
    }
    fn gui(pipe: &str) -> Client {
        Client::connect(pipe, ClientKind::Gui)
    }
    fn send(&mut self, m: ClientMsg) {
        write_frame(&mut self.w, &m).unwrap();
    }
    /// Next message; snapshots are remembered on the way past.
    fn next(&mut self, t: Duration) -> Option<ServerMsg> {
        let m = bratan_server::session::SessionReceiver::new(&self.rx)
            .recv(Some(Instant::now() + t))
            .ok()?;
        match &m {
            ServerMsg::Snapshot(s) => self.snap = s.clone(),
            ServerMsg::WindowAttached { workspace } => self.ws = *workspace,
            _ => {}
        }
        Some(m)
    }
    /// Attach a window and return the workspace it got (after its first snapshot).
    fn attach_window(&mut self, ws: Option<WorkspaceId>) -> WorkspaceId {
        self.attach(ClientMsg::AttachWindow { workspace: ws })
    }
    /// Send an attach message and return the workspace it got (after its first snapshot).
    fn attach(&mut self, m: ClientMsg) -> WorkspaceId {
        self.send(m);
        let mut got = None;
        loop {
            match self.next(secs(5)).expect("attach reply") {
                ServerMsg::WindowAttached { workspace } => got = Some(workspace),
                ServerMsg::Snapshot(_) if got.is_some() => break,
                ServerMsg::Error(e) => panic!("attach failed: {e}"),
                _ => {}
            }
        }
        self.ws = got.unwrap();
        self.ws
    }
    /// Send a model command and read everything the server sends up to a `List` barrier, so every
    /// snapshot the command caused (and any re-attach) has been seen when this returns.
    fn model(&mut self, cmd: ModelCmd) -> Result<(), String> {
        self.send(ClientMsg::Model(cmd));
        self.send(ClientMsg::List);
        let mut err = None;
        loop {
            match self.next(secs(5)).expect("model reply") {
                ServerMsg::Panes(_) => return err.map_or(Ok(()), Err),
                ServerMsg::Error(e) => err = Some(e),
                _ => {}
            }
        }
    }
    fn new_tab(&mut self, cmdline: &str) -> (TabId, PaneId) {
        self.model(ModelCmd::NewTab {
            workspace: self.ws,
            profile: "test".into(),
            spawn: spawn(cmdline),
        })
        .unwrap();
        let tab = self.snap.workspace(self.ws).unwrap().active_tab.unwrap();
        (tab, self.snap.tab(tab).unwrap().focused)
    }
    fn split(&mut self, pane: PaneId, cmdline: &str) -> PaneId {
        self.model(ModelCmd::Split {
            pane,
            axis: Axis::Horizontal,
            new_first: false,
            profile: "test".into(),
            spawn: spawn(cmdline),
        })
        .unwrap();
        let tab = self.snap.workspace(self.ws).unwrap().active_tab.unwrap();
        self.snap.tab(tab).unwrap().focused
    }
    fn subscribe(&mut self, panes: &[PaneId]) {
        self.send(ClientMsg::Subscribe {
            panes: panes.to_vec(),
        });
    }
    fn list(&mut self) -> Vec<PaneInfo> {
        self.send(ClientMsg::List);
        loop {
            if let ServerMsg::Panes(p) = self.next(secs(5)).expect("list reply") {
                return p;
            }
        }
    }
    /// Pump events (acking frames) until `pred` sees visible text or an event.
    fn pump_until(
        &mut self,
        pane: PaneId,
        t: Duration,
        mut pred: impl FnMut(&str, &PaneEvent) -> bool,
    ) -> bool {
        let deadline = Instant::now() + t;
        let mut screen = std::collections::BTreeMap::new();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let Some(ServerMsg::Event { pane: p, ev }) = self.next(left) else {
                continue;
            };
            if p != pane {
                continue;
            }
            if let PaneEvent::Frame(f) = &ev {
                if f.full {
                    screen.clear();
                }
                for r in &f.dirty_rows {
                    screen.insert(
                        r.y,
                        r.runs.iter().map(|s| s.text.clone()).collect::<String>(),
                    );
                }
                self.send(ClientMsg::Cmd {
                    pane,
                    cmd: PaneCmd::Ready(f.seq),
                });
            }
            let text: String = screen.values().cloned().collect::<Vec<_>>().join("\n");
            if pred(&text, &ev) {
                return true;
            }
        }
        false
    }
    /// Wait for a snapshot satisfying `pred`.
    fn wait_snapshot(&mut self, t: Duration, mut pred: impl FnMut(&ModelSnapshot) -> bool) -> bool {
        if pred(&self.snap) {
            return true;
        }
        let deadline = Instant::now() + t;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if let Some(ServerMsg::Snapshot(s)) = self.next(left)
                && pred(&s)
            {
                return true;
            }
        }
        false
    }
}

/// A server with a private layout file.
fn server() -> String {
    let pipe = unique();
    spawn_server_thread(&pipe).unwrap();
    pipe
}

#[test]
fn attach_window_creates_workspace_and_snapshot() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    let ws = c.attach_window(None);
    let w = c.snap.workspace(ws).unwrap();
    assert!(w.attached && w.tabs.is_empty());
    assert_eq!(c.snap.workspaces.len(), 1);
}

#[test]
fn creating_a_workspace_attaches_only_the_requester_in_either_order() {
    for b_first in [true, false] {
        let pipe = unique();
        let server = spawn_server_thread(&pipe).unwrap();
        let mut a = Client::gui(&pipe);
        let mut b = Client::gui(&pipe);
        assert_eq!(a.attach_window(None), 1);
        let create = ClientMsg::Model(ModelCmd::NewWorkspace {
            attach: true,
            name: Some("A".into()),
            root_dir: None,
            profile: "test".into(),
            layout: "single".into(),
            spawn: spawn("cmd.exe /k"),
        });
        // Leave B's snapshot queued on A's connection when B wins the race.
        let (a_ws, b_ws) = if b_first {
            assert_eq!(b.attach_window(None), 2);
            assert_eq!(a.attach(create), 3);
            (3, 2)
        } else {
            assert_eq!(a.attach(create), 2);
            // A's old workspace is now detached and available to B.
            assert_eq!(b.attach_window(None), 1);
            (2, 1)
        };
        for client in [&mut a, &mut b] {
            client.send(ClientMsg::List);
            loop {
                match client.next(secs(5)).expect("list barrier") {
                    ServerMsg::Panes(_) => break,
                    ServerMsg::Snapshot(_) => {}
                    m => panic!("unexpected workspace change: {m:?}"),
                }
            }
            let created = client.snap.workspace(a_ws).unwrap();
            assert_eq!(created.name, "A");
            assert!(created.attached && client.snap.workspace(b_ws).unwrap().attached);
        }
        assert_eq!((a.ws, b.ws), (a_ws, b_ws));
        drop((a, b));
        stop_and_join(&pipe, server);
    }
}

#[test]
fn failed_or_background_creation_leaves_the_window_on_its_workspace() {
    let pipe = unique();
    let server = spawn_server_thread(&pipe).unwrap();
    let mut a = Client::gui(&pipe);
    let home = a.attach_window(None);
    let create = |attach, layout: &str| ModelCmd::NewWorkspace {
        attach,
        name: Some("configured".into()),
        root_dir: None,
        profile: "test".into(),
        layout: layout.into(),
        spawn: spawn("cmd.exe /k"),
    };
    assert!(a.model(create(true, "bad")).unwrap_err().contains("layout"));
    assert_eq!(a.ws, home);
    a.model(create(false, "single")).unwrap();
    assert_eq!(a.ws, home);
    assert!(a.snap.workspace(home).unwrap().attached);
    assert_eq!(a.snap.workspaces.len(), 2);
    assert!(!a.snap.workspaces[1].attached);
    drop(a);
    stop_and_join(&pipe, server);
}

#[test]
fn snapshot_broadcast_preserves_handoff_order_for_windows_and_watchers() {
    let pipe = unique();
    let server = spawn_server_thread(&pipe).unwrap();
    let mut cli = Client::connect(&pipe, ClientKind::Cli);
    let mut first = Client::gui(&pipe);
    let workspace = first.attach_window(None);

    let mut watcher = Client::connect(&pipe, ClientKind::Cli);
    watcher.send(ClientMsg::Watch);
    assert_eq!(
        watcher.next(secs(5)),
        Some(ServerMsg::Snapshot(first.snap.clone()))
    );

    let mut second = Client::gui(&pipe);
    second.send(ClientMsg::AttachWindow {
        workspace: Some(workspace),
    });
    assert_eq!(
        first.next(secs(5)),
        Some(ServerMsg::WorkspaceTaken { workspace })
    );
    assert_eq!(
        second.next(secs(5)),
        Some(ServerMsg::WindowAttached { workspace })
    );
    let message = second.next(secs(5)).unwrap();
    let ServerMsg::Snapshot(snapshot) = &message else {
        panic!("expected snapshot after attach, got {message:?}");
    };
    assert!(snapshot.workspace(workspace).unwrap().attached);
    assert!(snapshot.rev > watcher.snap.rev);
    assert_eq!(first.next(secs(5)).as_ref(), Some(&message));
    assert_eq!(watcher.next(secs(5)).as_ref(), Some(&message));

    cli.send(ClientMsg::List);
    assert_eq!(cli.next(secs(5)), Some(ServerMsg::Panes(Vec::new())));
    cli.send(ClientMsg::ServerStop);
    server.join().unwrap().unwrap();
}

#[test]
fn new_tab_then_split_spawns_two_panes_and_pushes_snapshots() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (tab, p1) = c.new_tab("cmd.exe /k");
    let p2 = c.split(p1, "cmd.exe /k");
    assert_eq!(c.snap.tab(tab).unwrap().root.leaves(), vec![p1, p2]);
    let list = c.list();
    assert_eq!(list.iter().map(|p| p.id).collect::<Vec<_>>(), vec![p1, p2]);
    assert!(
        list.iter()
            .all(|p| is_alive(p.shell_pid) && p.attached && p.workspace == c.ws)
    );
}

#[test]
fn cli_truecolor_diff_reaches_frame() {
    use bratan_proto::Color;
    let pipe = server();
    let mut client = Client::gui(&pipe);
    client.attach_window(None);
    let (_, pane) = client.new_tab(r#"powershell.exe -NoProfile -Command "if ($env:COLORTERM -eq 'truecolor') { $esc=[char]27; [Console]::Write(('{0}[38;2;195;145;221;48;2;72;34;28mold{0}[48;2;32;57;43mnew{0}[0m' -f $esc)) }""#);
    client.subscribe(&[pane]);
    assert!(client.pump_until(pane, secs(10), |_, event| {
        let PaneEvent::Frame(frame) = event else {
            return false;
        };
        let runs = frame.dirty_rows.iter().flat_map(|row| &row.runs);
        [
            ("old", Color::Rgb(72, 34, 28)),
            ("new", Color::Rgb(32, 57, 43)),
        ]
        .into_iter()
        .all(|(label, bg)| {
            runs.clone().any(|run| {
                run.text.contains(label) && run.fg == Color::Rgb(195, 145, 221) && run.bg == bg
            })
        })
    }));
}

#[test]
fn subscribe_gates_frames() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab(&emit("print hello-session"));
    assert!(
        !c.pump_until(pane, Duration::from_millis(1200), |_, ev| matches!(
            ev,
            PaneEvent::Frame(_)
        )),
        "frames flowed with no subscription"
    );
    c.subscribe(&[pane]);
    let mut first_frame_full = None;
    assert!(c.pump_until(pane, secs(5), |t, ev| {
        if let PaneEvent::Frame(f) = ev {
            first_frame_full.get_or_insert(f.full);
        }
        t.contains("hello-session")
    }));
    assert_eq!(
        first_frame_full,
        Some(true),
        "subscribing must deliver a full frame first"
    );
}

#[test]
fn title_updates_reach_the_snapshot_without_a_subscription() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab(&emit("title"));
    assert!(c.wait_snapshot(secs(5), |s| {
        s.pane(pane).is_some_and(|p| p.title == "bratan-title")
    }));
}

#[test]
fn second_window_steals_workspace() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let ws = a.attach_window(None);
    let (_, pane) = a.new_tab("cmd.exe /k");
    let mut b = Client::gui(&pipe);
    assert_eq!(b.attach_window(Some(ws)), ws);
    let mut taken = false;
    let deadline = Instant::now() + secs(5);
    while Instant::now() < deadline && !taken {
        taken = matches!(a.next(Duration::from_millis(200)), Some(ServerMsg::WorkspaceTaken { workspace }) if workspace == ws);
    }
    assert!(taken, "A was never told its workspace moved");
    assert!(
        a.list().iter().any(|p| p.id == pane),
        "A's connection still works"
    );
    // A may no longer touch the pane; B may.
    a.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("echo from-a\r".into()),
    });
    b.subscribe(&[pane]);
    assert!(!b.pump_until(pane, Duration::from_millis(1200), |t, _| {
        t.contains("from-a")
    }));
}

#[test]
fn a_second_window_gets_its_own_workspace() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let mut b = Client::gui(&pipe);
    let wa = a.attach_window(None);
    let wb = b.attach_window(None);
    assert_ne!(wa, wb);
    assert!(b.snap.workspaces.len() >= 2);
}

#[test]
fn detached_workspace_keeps_shells_and_next_window_reattaches() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let ws = a.attach_window(None);
    let (_, pane) = a.new_tab("cmd.exe /k");
    a.subscribe(&[pane]);
    a.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("set BRATAN_X=kept\r".into()),
    });
    assert!(a.pump_until(pane, secs(5), |t, _| t.contains("BRATAN_X=kept")));
    // Detach as a closing window does: dropping `a` alone leaves the pipe open in its reader thread
    // until the server happens to send it something.
    a.send(ClientMsg::DetachWindow);
    drop(a);
    // `b` is another connection, so the server may see its attach first: wait until `ws` is free.
    let mut cli = Client::connect(&pipe, ClientKind::Cli);
    let deadline = Instant::now() + secs(5);
    while cli.list().iter().any(|p| p.id == pane && p.attached) {
        assert!(
            Instant::now() < deadline,
            "server never noticed the window left"
        );
        thread::sleep(Duration::from_millis(10));
    }

    let mut b = Client::gui(&pipe);
    assert_eq!(
        b.attach_window(None),
        ws,
        "most recently detached workspace"
    );
    b.subscribe(&[pane]);
    assert!(b.pump_until(
        pane,
        secs(5),
        |_, ev| matches!(ev, PaneEvent::Frame(f) if f.full)
    ));
    b.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("echo got-%BRATAN_X%\r".into()),
    });
    assert!(
        b.pump_until(pane, secs(5), |t, _| t.contains("got-kept")),
        "shell state survived the detach"
    );
}

#[test]
fn reattach_picks_most_recently_detached() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let mut b = Client::gui(&pipe);
    let wa = a.attach_window(None);
    let wb = b.attach_window(None);
    a.send(ClientMsg::DetachWindow);
    thread::sleep(Duration::from_millis(100));
    b.send(ClientMsg::DetachWindow);
    thread::sleep(Duration::from_millis(100));
    let mut c = Client::gui(&pipe);
    assert_eq!(c.attach_window(None), wb);
    let mut d = Client::gui(&pipe);
    assert_eq!(d.attach_window(None), wa);
}

#[test]
fn close_surface_kills_shell() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    let (_, p1) = a.new_tab("cmd.exe /k");
    let p2 = a.split(p1, "cmd.exe /k");
    let pid = a.list().iter().find(|p| p.id == p2).unwrap().shell_pid;
    assert!(is_alive(pid));
    a.model(ModelCmd::ClosePane(p2)).unwrap();
    let deadline = Instant::now() + secs(2);
    while is_alive(pid) {
        assert!(Instant::now() < deadline, "shell {pid} survived ClosePane");
        thread::sleep(Duration::from_millis(50));
    }
    assert!(a.list().iter().all(|p| p.id != p2));
}

#[test]
fn kill_message_closes_the_pane() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    let (_, p1) = a.new_tab("cmd.exe /k");
    let p2 = a.split(p1, "cmd.exe /k");
    a.send(ClientMsg::Kill { pane: p2 });
    assert!(a.wait_snapshot(secs(5), |s| s.pane(p2).is_none() && s.pane(p1).is_some()));
}

#[test]
fn version_mismatch_is_reported() {
    let pipe = server();
    let (mut r, mut w) = connect(&pipe).unwrap().split();
    write_frame(
        &mut w,
        &ClientMsg::Hello {
            proto_version: 999,
            kind: ClientKind::Gui,
        },
    )
    .unwrap();
    assert!(matches!(
        read_frame::<ServerMsg>(&mut r).unwrap(),
        ServerMsg::VersionMismatch { .. }
    ));
}

#[test]
fn version_mismatch_is_reported_every_time() {
    // The reply must reach the client even though the server is done with it (no lost-reply race).
    let pipe = server();
    for i in 0..60 {
        let (mut r, mut w) = connect(&pipe).unwrap().split();
        write_frame(
            &mut w,
            &ClientMsg::Hello {
                proto_version: 999,
                kind: ClientKind::Gui,
            },
        )
        .unwrap();
        let reply = read_frame::<ServerMsg>(&mut r);
        assert!(
            matches!(reply, Ok(ServerMsg::VersionMismatch { .. })),
            "attempt {i}: {reply:?}"
        );
    }
}

#[test]
fn gui_cannot_touch_other_workspaces_panes() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let mut b = Client::gui(&pipe);
    a.attach_window(None);
    b.attach_window(None);
    let (_, pa) = a.new_tab("cmd.exe /k");
    a.subscribe(&[pa]);
    b.send(ClientMsg::Cmd {
        pane: pa,
        cmd: PaneCmd::Text("echo from-b\r".into()),
    });
    assert!(
        !a.pump_until(pa, Duration::from_millis(1500), |t, _| t.contains("from-b")),
        "GUI client B typed into A's pane"
    );
    assert!(
        b.model(ModelCmd::ClosePane(pa)).is_err(),
        "B closed A's pane"
    );
    b.send(ClientMsg::Kill { pane: pa });
    thread::sleep(Duration::from_millis(300));
    assert!(
        b.list().iter().any(|p| p.id == pa),
        "pane survived B's Kill"
    );
    let mut cli = Client::connect(&pipe, ClientKind::Cli);
    cli.send(ClientMsg::Cmd {
        pane: pa,
        cmd: PaneCmd::Text("echo from-cli\r".into()),
    });
    assert!(
        a.pump_until(pa, secs(5), |t, _| t.contains("from-cli")),
        "CLI clients may target any pane"
    );
}

#[test]
fn client_crash_detaches_workspace_and_shell_survives() {
    let pipe = unique();
    let handle = spawn_server_thread(&pipe).unwrap();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    let (_, pane) = a.new_tab(&emit("flood"));
    a.subscribe(&[pane]);
    a.pump_until(pane, Duration::from_millis(500), |_, _| false);
    drop(a); // mid-flood, with a frame possibly unacked
    thread::sleep(Duration::from_millis(300));
    let mut b = Client::connect(&pipe, ClientKind::Cli);
    let t = Instant::now();
    let list = b.list();
    assert!(
        t.elapsed() < Duration::from_millis(100),
        "server main loop stalled: {:?}",
        t.elapsed()
    );
    let p = list
        .iter()
        .find(|p| p.id == pane)
        .expect("pane survives its client");
    assert!(!p.attached && p.exited.is_none() && is_alive(p.shell_pid));
    // The detached shell is deliberately flooding forever. Stop it before the next test.
    stop_and_join(&pipe, handle);
}

#[test]
fn remote_input_round_trip_is_fast() {
    let pipe = unique();
    let handle = spawn_server_thread(&pipe).unwrap();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    let (_, pane) = a.new_tab(&emit("flood"));
    a.subscribe(&[pane]);
    a.pump_until(pane, Duration::from_millis(500), |_, _| false);
    let mut samples = Vec::with_capacity(50);
    for _ in 0..50 {
        let sent = Instant::now();
        a.send(ClientMsg::Cmd {
            pane,
            cmd: PaneCmd::Text("x".into()),
        });
        let mut pane_wait = Duration::ZERO;
        let got = a.pump_until(pane, secs(2), |_, ev| {
            if let PaneEvent::InputWritten { waited } = ev {
                pane_wait = *waited;
                return true;
            }
            false
        });
        assert!(got, "no InputWritten");
        samples.push((sent.elapsed(), pane_wait));
        thread::sleep(Duration::from_millis(20));
    }
    stop_and_join(&pipe, handle);
    samples.sort_unstable();
    // Keep each round trip paired with its own pane wait. The rest includes
    // both directions of the pipe and dispatch on the server and client.
    let (p99, max) = (samples[48].0, samples[49].0);
    for (label, (rtt, waited)) in [("p99", samples[48]), ("max", samples[49])] {
        eprintln!(
            "{label} round trip {rtt:?}, pane wait {waited:?}, outside pane {:?}",
            rtt - waited
        );
    }
    // Shared CI runners stall for a few ms on their own; the 3 ms target holds on a real machine.
    let slack = if std::env::var_os("CI").is_some() {
        2
    } else {
        1
    };
    assert!(max < Duration::from_millis(10 * slack), "max {max:?}");
    assert!(p99 < Duration::from_millis(3 * slack), "p99 {p99:?}");
}

#[test]
fn server_stop_kills_all_shells() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    a.new_tab("cmd.exe /k");
    a.new_tab("cmd.exe /k");
    let pids: Vec<u32> = a.list().iter().map(|p| p.shell_pid).collect();
    assert_eq!(pids.len(), 2);
    a.send(ClientMsg::ServerStop);
    let deadline = Instant::now() + secs(3);
    while pids.iter().any(|&p| is_alive(p)) {
        assert!(
            Instant::now() < deadline,
            "shells survived ServerStop: {pids:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_millis(200));
    assert!(
        connect(&pipe).is_err(),
        "pipe still served after ServerStop"
    );
}

#[test]
fn handoff_delivers_early_exit_once_and_leaves_the_running_server_alone() {
    let normal = unique();
    let persistent = spawn_server_thread(&normal).unwrap();
    let mut existing = Client::gui(&normal);
    existing.attach_window(None);
    let (_, original) = existing.new_tab("cmd.exe /d /q");
    let original_pid = existing.list()[0].shell_pid;

    let pipe = unique();
    let pty = bratan_server::pty::Pty::spawn("cmd.exe /d /c exit 37", None, &[], 80, 24).unwrap();
    let pid = pty.pid();
    let private = bratan_server::session::spawn_handoff_server(
        &pipe,
        pty,
        "external".into(),
        spawn("must-never-be-launched.exe"),
    )
    .unwrap();
    let mut window = Client::gui(&pipe);
    // Hold off attaching until the server has seen the real exit.
    let deadline = Instant::now() + secs(5);
    let pane = loop {
        let list = window.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].shell_pid, pid);
        if let Some(code) = list[0].exited {
            assert_eq!(code, 37);
            break list[0].id;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    };
    let ws = window.attach_window(None);
    assert_eq!(
        window.snap.workspaces.len(),
        1,
        "spare workspace would open a replacement shell"
    );
    assert_eq!(window.snap.workspace(ws).unwrap().tabs.len(), 1);
    assert_eq!(window.snap.pane(pane).unwrap().exit, Some(37));
    assert!(matches!(window.next(secs(2)),
        Some(ServerMsg::Event { pane: id, ev: PaneEvent::Exited(37) }) if id == pane));
    window.send(ClientMsg::DetachWindow);
    window.attach_window(Some(ws));
    window.send(ClientMsg::List);
    assert!(matches!(window.next(secs(2)), Some(ServerMsg::Panes(_))));
    stop_and_join(&pipe, private);

    let list = existing.list();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id, list[0].shell_pid), (original, original_pid));
    assert!(is_alive(original_pid));
    stop_and_join(&normal, persistent);
}

#[test]
fn missing_executable_remains_retryable_and_keeps_the_latest_size() {
    let pipe = unique();
    let server = spawn_server_thread(&pipe).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let exe = layout_path("retry").with_file_name("cmd.exe");
    let (_, pane) = c.new_tab(&format!("\"{}\" /d /q /k", exe.display()));
    let restart = ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Restart,
    };
    for _ in 0..2 {
        c.send(restart.clone());
        let info = c.list().pop().unwrap();
        assert_eq!((info.exited, info.shell_pid), (Some(1), 0));
        assert_eq!(c.snap.pane(pane).unwrap().exit, Some(1));
    }
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Resize {
            cols: 92,
            rows: 31,
            cell_w_px: 8,
            cell_h_px: 16,
        },
    });
    c.subscribe(&[pane]);
    std::fs::copy(std::env::var_os("COMSPEC").unwrap(), &exe).unwrap();
    c.send(restart.clone());
    assert!(c.pump_until(pane, secs(5), |_, ev| matches!(
        ev, PaneEvent::Frame(f) if f.full && (f.cols, f.rows) == (92, 31)
    )));
    let info = c.list().pop().unwrap();
    assert_eq!(info.exited, None);
    assert!(info.shell_pid != 0 && is_alive(info.shell_pid));
    assert!(!c.snap.pane(pane).unwrap().title.contains("could not start"));
    c.send(restart);
    assert_eq!(c.list()[0].shell_pid, info.shell_pid);
    stop_and_join(&pipe, server);
}

#[test]
fn workspace_takeover_clears_the_previous_windows_find_highlight() {
    use bratan_proto::pane::SearchCmd;
    let pipe = server();
    let mut first = Client::gui(&pipe);
    let ws = first.attach_window(None);
    let (_, pane) = first.new_tab("cmd.exe /d /k echo find-me");
    first.subscribe(&[pane]);
    first.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Search(SearchCmd::Set("find-me".into())),
    });
    assert!(first.pump_until(pane, secs(5), |_, ev| matches!(
        ev, PaneEvent::Frame(f) if f.search.is_some()
    )));
    let mut second = Client::gui(&pipe);
    second.attach_window(Some(ws));
    second.subscribe(&[pane]);
    assert!(second.pump_until(pane, secs(5), |_, ev| matches!(
        ev, PaneEvent::Frame(f) if f.full && f.search.is_none()
    )));
}

#[test]
fn process_scan_redetects_the_same_agent_after_restart() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    let workspace = c.attach_window(None);
    let mut opts = spawn("cmd.exe /d /q /k");
    opts.agent_detect
        .push(("claude".into(), r"(?i)cmd\.exe".into()));
    c.model(ModelCmd::NewTab {
        workspace,
        profile: "cmd".into(),
        spawn: opts,
    })
    .unwrap();
    let pane = c.snap.panes[0].id;
    let scanned = |s: &ModelSnapshot| {
        s.pane(pane).is_some_and(|p| {
            p.exit.is_none()
                && p.agent.as_ref().is_some_and(|a| {
                    a.harness == "claude" && a.state == AgentState::Idle && !a.attention
                })
        })
    };
    assert!(c.wait_snapshot(secs(5), scanned));
    hook(&pipe, pane, AgentSignal::Working);
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Working, false))));
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("exit 37\r".into()),
    });
    assert!(c.wait_snapshot(secs(5), |s| s.pane(pane).unwrap().exit == Some(37)));
    assert_eq!(agent_state(&c.snap, pane), None);
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Restart,
    });
    assert!(c.wait_snapshot(secs(5), scanned));
}

#[test]
fn pty_restart_clears_exit_only_after_a_successful_launch() {
    let pipe = unique();
    let server = spawn_server_thread(&pipe).unwrap();
    let mut c = Client::gui(&pipe);
    let workspace = c.attach_window(None);
    let dir = layout_path("restart-cwd").with_file_name("work");
    std::fs::create_dir(&dir).unwrap();
    let mut opts = spawn("cmd.exe /d /q /k");
    opts.cwd = Some(dir.to_str().unwrap().into());
    c.model(ModelCmd::NewTab {
        workspace,
        profile: "cmd".into(),
        spawn: opts,
    })
    .unwrap();
    let pane = c.snap.panes[0].id;
    let pid = c.list()[0].shell_pid;
    hook(&pipe, pane, AgentSignal::Working);
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Working, false))));
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("exit 37\r".into()),
    });
    assert!(c.wait_snapshot(secs(5), |s| s.pane(pane).unwrap().exit == Some(37)));
    assert_eq!(agent_state(&c.snap, pane), None);
    // A delayed hook from the dead shell must not recreate the agent.
    let mut late = Client::connect(&pipe, ClientKind::Cli);
    late.send(ClientMsg::AgentEvent {
        pane,
        harness: Some("claude".into()),
        signal: AgentSignal::Working,
    });
    late.list();
    std::fs::remove_dir(&dir).unwrap();
    let restart = ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Restart,
    };
    c.send(restart.clone());
    c.send(restart.clone());
    // Reattach is handled on the pane thread after both restart attempts.
    c.subscribe(&[pane]);
    assert!(c.pump_until(pane, secs(5), |_, ev| matches!(
        ev,
        PaneEvent::MouseTracking(_)
    )));
    assert_eq!(c.list()[0].exited, Some(37));
    assert_eq!(c.snap.pane(pane).unwrap().exit, Some(37));
    assert_eq!(agent_state(&c.snap, pane), None);
    // Snapshot and List helpers don't acknowledge frames. Subscribe again for the new shell.
    c.subscribe(&[]);
    std::fs::create_dir(&dir).unwrap();
    c.send(restart.clone());
    c.send(restart);
    assert!(c.wait_snapshot(secs(5), |s| s.pane(pane).unwrap().exit.is_none()));
    let info = c.list().pop().unwrap();
    assert_eq!(agent_state(&c.snap, pane), None);
    assert_ne!(info.shell_pid, pid);
    assert!(info.shell_pid != 0 && is_alive(info.shell_pid));
    c.subscribe(&[pane]);
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("echo retry-ok\r".into()),
    });
    assert!(c.pump_until(pane, secs(5), |text, _| text.contains("retry-ok")));
    assert_eq!(c.list()[0].shell_pid, info.shell_pid);
    stop_and_join(&pipe, server);
}

#[test]
fn exited_pane_survives_detach() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let ws = a.attach_window(None);
    let (_, dead) = a.new_tab("cmd.exe /c exit 3");
    assert!(a.wait_snapshot(secs(5), |s| s.pane(dead).is_some_and(|p| p.exit == Some(3))));
    a.send(ClientMsg::DetachWindow);
    thread::sleep(Duration::from_millis(200));
    let mut b = Client::gui(&pipe);
    assert_eq!(b.attach_window(Some(ws)), ws);
    assert_eq!(
        b.snap.pane(dead).unwrap().exit,
        Some(3),
        "the exit code is still shown after reattach"
    );
    assert!(b.list().iter().any(|p| p.id == dead && p.exited == Some(3)));
}

#[test]
fn image_upload_precedes_placement_and_ready_allows_the_next_frame() {
    let pipe = unique();
    let server = spawn_server_thread(&pipe).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab(&emit("kitty"));
    c.subscribe(&[pane]);
    let mut uploaded = false;
    let mut placed = None;
    let deadline = Instant::now() + secs(5);
    loop {
        match c
            .next(deadline.saturating_duration_since(Instant::now()))
            .expect("image frame")
        {
            ServerMsg::Event {
                ev: PaneEvent::ImageUpload { rgba, .. },
                ..
            } => {
                assert_eq!(rgba, [0, 0, 0, 255]);
                uploaded = true;
            }
            ServerMsg::Event {
                ev: PaneEvent::Frame(f),
                ..
            } => {
                if !f.images.is_empty() {
                    assert!(uploaded);
                    if let Some(first) = placed {
                        assert!(f.seq > first);
                        break;
                    }
                    placed = Some(f.seq);
                    c.send(ClientMsg::Cmd {
                        pane,
                        cmd: PaneCmd::Redraw,
                    });
                }
                c.send(ClientMsg::Cmd {
                    pane,
                    cmd: PaneCmd::Ready(f.seq),
                });
            }
            _ => {}
        }
    }
    stop_and_join(&pipe, server);
}

#[test]
fn slow_client_survives_input_burst_and_keeps_shell_on_hard_overflow() {
    let pipe = server();
    let (mut r, mut w) = connect(&pipe).unwrap().split();
    write_frame(
        &mut w,
        &ClientMsg::Hello {
            proto_version: PROTO_VERSION,
            kind: ClientKind::Gui,
        },
    )
    .unwrap();
    let _: ServerMsg = read_frame(&mut r).unwrap();
    write_frame(&mut w, &ClientMsg::AttachWindow { workspace: None }).unwrap();
    let ws = loop {
        if let ServerMsg::WindowAttached { workspace } = read_frame(&mut r).unwrap() {
            break workspace;
        }
    };
    write_frame(
        &mut w,
        &ClientMsg::Model(ModelCmd::NewTab {
            workspace: ws,
            profile: "t".into(),
            spawn: spawn("cmd.exe /k"),
        }),
    )
    .unwrap();
    let pane = loop {
        if let ServerMsg::Snapshot(s) = read_frame(&mut r).unwrap()
            && let Some(t) = s.workspace(ws).and_then(|w| w.active_tab)
        {
            break s.tab(t).unwrap().focused;
        }
    };
    write_frame(&mut w, &ClientMsg::Subscribe { panes: vec![pane] }).unwrap();
    write_frame(&mut w, &ClientMsg::ExitOnLastWindow(true)).unwrap();
    for _ in 0..20_000 {
        write_frame(
            &mut w,
            &ClientMsg::Cmd {
                pane,
                cmd: PaneCmd::Text(String::new()),
            },
        )
        .unwrap();
    }
    thread::sleep(Duration::from_millis(500));
    write_frame(&mut w, &ClientMsg::List).unwrap();
    let pid = loop {
        if let ServerMsg::Panes(panes) = read_frame(&mut r).unwrap() {
            break panes[0].shell_pid;
        }
    };
    for _ in 0..20_000 {
        if write_frame(&mut w, &ClientMsg::List).is_err() {
            break;
        }
    }
    let (tx, done) = crossbeam_channel::bounded(1);
    thread::spawn(move || {
        while read_frame::<ServerMsg>(&mut r).is_ok() {}
        let _ = tx.send(());
    });
    assert!(
        done.recv_timeout(secs(10)).is_ok(),
        "a client the server dropped must see EOF, not hang forever"
    );
    let mut resumed = Client::gui(&pipe);
    assert_eq!(resumed.attach_window(None), ws);
    assert_eq!(resumed.list()[0].shell_pid, pid);
    assert!(is_alive(pid));
}

#[test]
fn wire_cannot_shut_down_or_reattach_a_pane() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    let (_, pane) = a.new_tab("cmd.exe /k");
    a.subscribe(&[pane]);
    a.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Shutdown,
    });
    thread::sleep(Duration::from_millis(300));
    a.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("echo still-alive\r".into()),
    });
    assert!(
        a.pump_until(pane, secs(5), |t, _| t.contains("still-alive")),
        "Shutdown must not be accepted from the pipe"
    );
}

#[test]
fn idle_and_exited_tabs_close_without_confirmation() {
    let pipe = server();
    let mut window = Client::gui(&pipe);
    window.attach_window(None);
    let (idle, _) = window.new_tab("cmd.exe /k");
    let (finished, pane) = window.new_tab("cmd.exe /c exit 3");
    assert!(window.wait_snapshot(secs(5), |snap| {
        snap.pane(pane).is_some_and(|meta| meta.exit == Some(3))
    }));
    for tab in [idle, finished] {
        window.send(ClientMsg::CloseTabIfIdle(tab));
        assert!(window.wait_snapshot(secs(5), |snap| snap.tab(tab).is_none()));
    }
}

#[test]
fn busy_unfocused_split_and_direct_program_require_confirmation() {
    let pipe = server();
    let mut window = Client::gui(&pipe);
    window.attach_window(None);
    let (split, pane) = window.new_tab("cmd.exe /k");
    window.subscribe(&[pane]);
    let command = format!("{}\r", emit("stream 300 100"));
    window.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text(command),
    });
    assert!(window.pump_until(pane, secs(5), |text, _| text.contains("t0@")));
    window.split(pane, "cmd.exe /k");
    let (direct, _) = window.new_tab(&emit("stream 300 100"));
    for tab in [split, direct] {
        window.send(ClientMsg::CloseTabIfIdle(tab));
        window.send(ClientMsg::List);
        let mut asked = false;
        loop {
            match window.next(secs(5)).unwrap() {
                ServerMsg::ConfirmTabClose(target) => asked = target == tab,
                ServerMsg::Panes(_) => break,
                _ => {}
            }
        }
        assert!(asked && window.snap.tab(tab).is_some());
        window.model(ModelCmd::CloseTab(tab)).unwrap();
    }
}

#[test]
fn closing_the_last_tab_moves_the_window_to_a_workspace() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let ws = a.attach_window(None);
    let (tab, _) = a.new_tab("cmd.exe /k");
    a.model(ModelCmd::CloseTab(tab)).unwrap();
    assert_ne!(a.ws, ws, "window left on a workspace that no longer exists");
    assert!(a.snap.workspace(a.ws).is_some_and(|w| w.attached));
    assert!(a.snap.workspace(ws).is_none());
}

#[test]
fn moving_the_last_tab_takes_the_window_with_it() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let home = a.attach_window(None);
    let (tab, _) = a.new_tab("cmd.exe /k");
    let new_ws = |a: &mut Client, name: &str| {
        a.model(ModelCmd::NewWorkspace {
            attach: false,
            name: Some(name.into()),
            root_dir: None,
            profile: "test".into(),
            layout: "single".into(),
            spawn: spawn("cmd.exe /k"),
        })
        .unwrap();
        a.snap
            .workspaces
            .iter()
            .find(|w| w.name == name)
            .unwrap()
            .id
    };
    let (recent, dest) = (new_ws(&mut a, "recent"), new_ws(&mut a, "dest"));
    // Visit `recent` so it is the workspace a lost window would be given by default.
    a.attach_window(Some(recent));
    a.attach_window(Some(home));
    a.model(ModelCmd::MoveTab {
        tab,
        to: dest,
        index: None,
    })
    .unwrap();
    assert!(a.snap.workspace(home).is_none());
    assert_eq!(a.ws, dest, "the window follows its last tab");
    assert!(
        a.snap
            .workspace(dest)
            .is_some_and(|w| w.attached && w.active_tab == Some(tab))
    );
}

fn stop_and_join(pipe: &str, handle: thread::JoinHandle<std::io::Result<()>>) {
    let mut c = Client::connect(pipe, ClientKind::Cli);
    c.send(ClientMsg::ServerStop);
    handle.join().unwrap().unwrap();
}

#[test]
fn failed_layout_save_is_retried() {
    // A file where the layout's folder should be makes the write fail, like a full disk or a locked file.
    let blocker = layout_path("retry").parent().unwrap().join("blocked");
    std::fs::write(&blocker, "").unwrap();
    let path = blocker.join("layout.json");
    let pipe = unique();
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut a = Client::gui(&pipe);
    let ws = a.attach_window(None);
    a.model(ModelCmd::RenameWorkspace(ws, "kept".into()))
        .unwrap();
    thread::sleep(Duration::from_millis(1500));
    std::fs::remove_file(&blocker).unwrap();
    let deadline = Instant::now() + secs(5);
    while !path.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        std::fs::read_to_string(&path).is_ok_and(|s| s.contains("kept")),
        "the unsaved change was written once the disk worked again"
    );
    drop(a);
    stop_and_join(&pipe, h);
}

#[test]
fn layout_survives_server_restart() {
    let path = layout_path("restart");
    let pipe = unique();
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut a = Client::gui(&pipe);
    let ws = a.attach_window(None);
    a.model(ModelCmd::RenameWorkspace(ws, "api".into()))
        .unwrap();
    let mut sp = spawn("cmd.exe /k");
    sp.cwd = Some(r"C:\Windows".into());
    a.model(ModelCmd::NewTab {
        workspace: ws,
        profile: "test".into(),
        spawn: sp.clone(),
    })
    .unwrap();
    let tab = a.snap.workspace(ws).unwrap().active_tab.unwrap();
    let p1 = a.snap.tab(tab).unwrap().focused;
    a.model(ModelCmd::Split {
        pane: p1,
        axis: Axis::Vertical,
        new_first: false,
        profile: "test".into(),
        spawn: sp,
    })
    .unwrap();
    a.model(ModelCmd::NewWorkspace {
        attach: false,
        name: Some("web".into()),
        root_dir: None,
        profile: "test".into(),
        layout: "cols".into(),
        spawn: spawn("cmd.exe /k"),
    })
    .unwrap();
    let old_pids: Vec<u32> = a.list().iter().map(|p| p.shell_pid).collect();
    assert_eq!(old_pids.len(), 4);
    let before = a.snap.clone();
    drop(a);
    stop_and_join(&pipe, h);
    assert!(path.exists(), "ServerStop must leave the layout on disk");

    // The old server's per-client threads close their pipe instances after it returns; until the
    // last one goes, the first-instance bind fails with AddrInUse.
    let deadline = Instant::now() + secs(5);
    let h = loop {
        match spawn_server_thread_at(&pipe, Some(path.clone())) {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            r => break r.unwrap(),
        }
    };
    let mut b = Client::gui(&pipe);
    let got = b.attach_window(Some(ws));
    assert_eq!(got, ws);
    let names: Vec<_> = b.snap.workspaces.iter().map(|w| w.name.clone()).collect();
    assert!(
        names.contains(&"api".to_string()) && names.contains(&"web".to_string()),
        "{names:?}"
    );
    let t = b.snap.tab(tab).unwrap();
    assert_eq!(t.root, before.tab(tab).unwrap().root, "same split tree");
    assert!(matches!(
        t.root,
        PaneNode::Split {
            axis: Axis::Vertical,
            ..
        }
    ));
    assert!(
        b.snap
            .panes
            .iter()
            .filter(|p| p.cwd.as_deref() == Some(r"C:\Windows"))
            .count()
            >= 2,
        "cwd preserved"
    );
    let list = b.list();
    assert_eq!(list.len(), 4);
    assert!(
        list.iter()
            .all(|p| !old_pids.contains(&p.shell_pid) && is_alive(p.shell_pid)),
        "fresh shells"
    );
    stop_and_join(&pipe, h);
}

#[test]
fn bad_layout_file_is_quarantined() {
    let junk: [&[u8]; 4] = [
        b"garbage",
        b"{\"version\":1,\"workspaces\":[",
        b"",
        br#"{"version":99,"workspaces":[],"tabs":[],"panes":[],"clock":0}"#,
    ];
    for (i, bytes) in junk.iter().enumerate() {
        let path = layout_path(&format!("bad{i}"));
        std::fs::write(&path, bytes).unwrap();
        let pipe = unique();
        let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
        let mut c = Client::gui(&pipe);
        c.attach_window(None);
        assert_eq!(c.snap.workspaces.len(), 1, "case {i}");
        assert!(c.snap.tabs.is_empty(), "case {i}");
        let bad = PathBuf::from(format!("{}.bad", path.display()));
        assert!(bad.exists(), "case {i}: bad file not quarantined");
        assert_eq!(std::fs::read(&bad).unwrap(), *bytes, "case {i}");
        drop(c);
        stop_and_join(&pipe, h);
    }
}

#[test]
fn save_is_debounced() {
    let path = layout_path("debounce");
    let pipe = unique();
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    let ws = c.attach_window(None);
    for i in 0..10 {
        c.model(ModelCmd::RenameWorkspace(ws, format!("name-{i}")))
            .unwrap();
    }
    thread::sleep(Duration::from_millis(300));
    let early = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        !early.contains("name-9"),
        "saved before the 1 s debounce elapsed"
    );
    thread::sleep(Duration::from_millis(1500));
    // A save already in progress may still be flushing the temporary file.
    // Wait for the server to handle a read-only request before checking the rename.
    c.list();
    let late = std::fs::read_to_string(&path).unwrap();
    assert!(late.contains("name-9"), "the debounced save never happened");
    drop(c);
    stop_and_join(&pipe, h);
}

// ---- Agents (spec §5): hook clients, tracking, attention, notify ----

use bratan_proto::model::AgentState;
use bratan_proto::pane::AgentSignal;

fn hook(pipe: &str, pane: PaneId, signal: AgentSignal) {
    let mut h = Client::connect(pipe, ClientKind::Hook);
    h.send(ClientMsg::AgentEvent {
        pane,
        harness: Some("claude".into()),
        signal,
    });
}

fn ask(message: &str) -> AgentSignal {
    AgentSignal::Ask {
        message: message.into(),
    }
}

fn agent_state(c: &ModelSnapshot, pane: PaneId) -> Option<(AgentState, bool)> {
    c.pane(pane)
        .and_then(|p| p.agent.as_ref())
        .map(|a| (a.state, a.attention))
}

/// Notifies seen within `t` (other messages are consumed, snapshots remembered).
fn notifies(c: &mut Client, t: Duration) -> Vec<PaneId> {
    let deadline = Instant::now() + t;
    let mut out = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Some(ServerMsg::Notify { pane, .. }) = c.next(left) {
            out.push(pane);
        }
    }
    out
}

#[test]
fn hook_client_may_only_send_agent_events() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    let ws = c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    let mut h = Client::connect(&pipe, ClientKind::Hook);
    h.send(ClientMsg::Model(ModelCmd::NewTab {
        workspace: ws,
        profile: "x".into(),
        spawn: spawn("cmd.exe /k"),
    }));
    h.send(ClientMsg::Kill { pane });
    h.send(ClientMsg::ServerStop);
    h.send(ClientMsg::AgentEvent {
        pane,
        harness: Some("claude".into()),
        signal: AgentSignal::Working,
    });
    assert!(
        c.wait_snapshot(secs(5), |s| agent_state(s, pane)
            == Some((AgentState::Working, false))),
        "the agent event counts (and the server did not stop)"
    );
    assert_eq!(
        c.snap.workspace(ws).unwrap().tabs.len(),
        1,
        "a hook client cannot create tabs"
    );
    assert!(
        c.list().iter().any(|p| p.id == pane),
        "a hook client cannot kill panes"
    );
}

#[test]
fn hook_event_for_unknown_pane_is_ignored() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    hook(&pipe, 9999, ask("x"));
    hook(&pipe, pane, AgentSignal::Working);
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane).is_some()));
    assert!(c.snap.pane(9999).is_none());
}

#[test]
fn paste_acknowledges_an_ask_only_when_written_to_the_original_pane() {
    let pipe = unique();
    let server = spawn_server_thread(&pipe).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /d /q /k");
    let other = c.split(pane, "cmd.exe /d /q /k");
    c.subscribe(&[pane, other]);
    let asking = Some((AgentState::Asking, true));
    let text = "echo first\necho second";
    let send = |c: &mut Client, cmd| c.send(ClientMsg::Cmd { pane, cmd });
    // A prompt from the same pane is an ordered barrier for earlier writes.
    let prompt = |c: &mut Client, expected| {
        send(c, PaneCmd::Paste(text.into()));
        let mut writes = 0;
        assert!(c.pump_until(pane, secs(5), |_, ev| {
            if matches!(ev, PaneEvent::InputWritten { .. }) {
                writes += 1;
            }
            matches!(ev, PaneEvent::PasteNeedsConfirm(t) if t == text)
        }));
        assert_eq!(writes, expected);
        // Force a current snapshot even when agent updates are coalesced.
        c.model(ModelCmd::FocusPane(other)).unwrap();
    };
    hook(&pipe, pane, ask("waiting"));
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane) == asking));
    // Cancel, Esc and close all leave the prompt unanswered on the wire.
    prompt(&mut c, 0);
    assert_eq!(agent_state(&c.snap, pane), asking);
    send(&mut c, PaneCmd::PasteConfirmed(String::new()));
    prompt(&mut c, 0);
    assert_eq!(agent_state(&c.snap, pane), asking);
    for cmd in [
        PaneCmd::PasteConfirmed(text.into()),
        PaneCmd::Paste("single".into()),
        PaneCmd::PasteConfirmed("warning\noff".into()),
    ] {
        if agent_state(&c.snap, pane) != asking {
            hook(&pipe, pane, ask("waiting"));
            assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane) == asking));
        }
        send(&mut c, cmd);
        prompt(&mut c, 1);
        assert_eq!(agent_state(&c.snap, pane), Some((AgentState::Idle, false)));
    }
    stop_and_join(&pipe, server);
}

#[test]
fn agent_info_reaches_snapshot() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    hook(&pipe, pane, AgentSignal::Attached);
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane).is_some()));
    let a = c.snap.pane(pane).unwrap().agent.clone().unwrap();
    assert_eq!(
        (a.harness.as_str(), a.name.as_str(), a.state),
        ("claude", "Claude Code", AgentState::Idle)
    );
    hook(&pipe, pane, AgentSignal::Detached);
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane).is_none()));
}

#[test]
fn desktop_notifications_reach_one_window_without_an_agent() {
    let pipe = server();
    let mut owner = Client::gui(&pipe);
    owner.attach_window(None);
    let (_, pane) = owner.new_tab("cmd.exe /d /q /k");
    let mut other = Client::gui(&pipe);
    other.attach_window(None);
    other.send(ClientMsg::Foreground(true));
    other.list();

    // The pane flushes the bell after its signals. Wait for it even in the silent cases.
    let trigger = |owner: &mut Client, seq: &str| {
        owner.send(ClientMsg::Cmd {
            pane,
            cmd: PaneCmd::Text(format!("{}\r", emit(seq))),
        });
        let deadline = Instant::now() + secs(5);
        let mut alerts = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match owner
                .next(left)
                .unwrap_or_else(|| panic!("no bell for {seq}"))
            {
                ServerMsg::Notify {
                    pane: id,
                    title,
                    body,
                } => {
                    assert_eq!(id, pane);
                    let meta = owner.snap.pane(pane).unwrap();
                    assert!(meta.unread && meta.agent.is_none());
                    alerts.push((title, body));
                }
                ServerMsg::Event {
                    pane: id,
                    ev: PaneEvent::Bell,
                } if id == pane => return alerts,
                _ => {}
            }
        }
    };
    assert_eq!(
        trigger(&mut owner, "osc9"),
        [("Bratan".into(), "bratan-osc9".into())]
    );
    assert_eq!(
        trigger(&mut owner, "osc777"),
        [("T".into(), "bratan-777".into())]
    );
    assert!(trigger(&mut owner, "bel").is_empty());
    // A hook owns agent state and supplies its own notification.
    hook(&pipe, pane, AgentSignal::Working);
    assert!(owner.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Working, false))));
    assert!(trigger(&mut owner, "osc9").is_empty());
    assert_eq!(
        agent_state(&owner.snap, pane),
        Some((AgentState::Working, false))
    );
    assert!(notifies(&mut other, Duration::from_millis(100)).is_empty());
}

#[test]
fn visible_turn_end_reaches_the_window_for_always_without_marking_unread() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /d /q /k");
    c.subscribe(&[pane]);
    c.send(ClientMsg::Foreground(true));
    c.list();
    let done = AgentSignal::TurnEnd {
        message: "done".into(),
    };
    hook(&pipe, pane, done.clone());
    hook(&pipe, pane, done);
    assert_eq!(notifies(&mut c, Duration::from_millis(600)), vec![pane]);
    assert_eq!(agent_state(&c.snap, pane), Some((AgentState::Done, false)));
    assert!(!c.snap.pane(pane).unwrap().unread);
}

#[test]
fn terminal_notifications_follow_the_pane_until_its_tab_is_seen() {
    let pipe = server();
    let mut owner = Client::gui(&pipe);
    let ws = owner.attach_window(None);
    let (tab, first) = owner.new_tab(&emit("bel"));
    let second = owner.split(first, &emit("osc777"));
    let (other_tab, other) = owner.new_tab(&emit("osc9"));
    owner.subscribe(&[other]);
    let unread = |s: &ModelSnapshot, p| s.pane(p).is_some_and(|p| p.unread);
    assert!(owner.wait_snapshot(secs(5), |s| {
        [first, second, other]
            .into_iter()
            .all(|id| unread(s, id) && s.pane(id).unwrap().agent.is_none())
    }));

    // Neither a background window nor another window can acknowledge these tabs.
    owner.send(ClientMsg::TabSeen(other_tab));
    let mut other_window = Client::gui(&pipe);
    assert_ne!(other_window.attach_window(None), ws);
    other_window.send(ClientMsg::Foreground(true));
    other_window.send(ClientMsg::TabSeen(other_tab));
    other_window.list();
    other_window.send(ClientMsg::Foreground(false));
    owner.send(ClientMsg::Foreground(true));
    owner.send(ClientMsg::TabSeen(tab));
    owner.list();
    assert!(
        [first, second, other]
            .into_iter()
            .all(|p| unread(&owner.snap, p))
    );
    owner.send(ClientMsg::TabSeen(other_tab));
    assert!(owner.wait_snapshot(secs(5), |s| !unread(s, other)));
    assert!(unread(&owner.snap, first) && unread(&owner.snap, second));
    assert!(notifies(&mut owner, Duration::from_millis(100)).is_empty());

    // Closing one split preserves the other bell. Taking the workspace transfers it.
    owner.model(ModelCmd::ClosePane(first)).unwrap();
    assert!(owner.snap.pane(first).is_none() && unread(&owner.snap, second));
    other_window.attach_window(Some(ws));
    assert!(unread(&other_window.snap, second));
    other_window.model(ModelCmd::SelectTab(tab)).unwrap();
    other_window.send(ClientMsg::Foreground(true));
    other_window.send(ClientMsg::TabSeen(tab));
    assert!(other_window.wait_snapshot(secs(5), |s| !unread(s, second)));
    assert!(other_window.snap.pane(second).is_some());
}

#[test]
fn ask_in_hidden_pane_notifies_owner_window_once() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (hidden_tab, hidden) = c.new_tab("cmd.exe /k");
    let (_, shown) = c.new_tab("cmd.exe /k");
    c.subscribe(&[shown]);
    hook(&pipe, hidden, ask("Allow Bash?"));
    assert_eq!(
        notifies(&mut c, Duration::from_millis(1500)),
        vec![hidden],
        "one notify, within 1 s"
    );
    assert_eq!(
        agent_state(&c.snap, hidden),
        Some((AgentState::Asking, true))
    );
    hook(&pipe, hidden, ask("Allow Bash?"));
    assert!(
        notifies(&mut c, Duration::from_millis(800)).is_empty(),
        "already waiting: no second notify"
    );
    assert!(c.snap.pane(hidden).unwrap().unread);
    assert!(!c.snap.pane(shown).unwrap().unread);
    c.model(ModelCmd::SelectTab(hidden_tab)).unwrap();
    c.send(ClientMsg::Foreground(true));
    c.send(ClientMsg::TabSeen(hidden_tab));
    assert!(c.wait_snapshot(secs(5), |s| !s.pane(hidden).unwrap().unread));
    assert_eq!(
        agent_state(&c.snap, hidden),
        Some((AgentState::Asking, true))
    );
}

#[test]
fn ask_notifies_last_focused_window_when_workspace_detached() {
    let pipe = server();
    let mut a = Client::gui(&pipe);
    let ws1 = a.attach_window(None);
    let (_, pane) = a.new_tab("cmd.exe /k");
    a.model(ModelCmd::NewWorkspace {
        attach: false,
        name: None,
        root_dir: None,
        profile: "x".into(),
        layout: "single".into(),
        spawn: spawn("cmd.exe /k"),
    })
    .unwrap();
    let ws2 = *a.snap.workspaces.iter().map(|w| &w.id).max().unwrap();
    a.attach_window(Some(ws2));
    assert!(
        !a.snap.workspace(ws1).unwrap().attached,
        "ws1 is now in no window"
    );
    let mut b = Client::gui(&pipe);
    b.attach_window(None);
    a.send(ClientMsg::Foreground(true));
    a.send(ClientMsg::Foreground(false));
    b.send(ClientMsg::Foreground(true));
    thread::sleep(Duration::from_millis(200));
    hook(&pipe, pane, ask("?"));
    assert_eq!(
        notifies(&mut b, Duration::from_millis(1500)),
        vec![pane],
        "the last focused window tells the user"
    );
    assert!(
        notifies(&mut a, Duration::from_millis(300)).is_empty(),
        "and only that one"
    );
}

#[test]
fn typing_clears_ask() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    c.subscribe(&[pane]);
    hook(&pipe, pane, ask("?"));
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Asking, true))));
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("y".into()),
    });
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Idle, false))));
}

#[test]
fn viewing_clears_turn_end_attention() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    c.send(ClientMsg::Foreground(true));
    hook(
        &pipe,
        pane,
        AgentSignal::TurnEnd {
            message: "done".into(),
        },
    );
    assert!(
        c.wait_snapshot(secs(5), |s| agent_state(s, pane)
            == Some((AgentState::Done, true))),
        "hidden: attention"
    );
    c.subscribe(&[pane]);
    assert!(
        c.wait_snapshot(secs(5), |s| agent_state(s, pane)
            == Some((AgentState::Idle, false))),
        "seen: cleared"
    );
}

#[test]
fn settings_overlay_is_unseen_until_terminal_content_is_visible_again() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (tab, pane) = c.new_tab("cmd.exe /d /k");
    c.subscribe(&[pane]);
    c.send(ClientMsg::Foreground(true));
    c.send(ClientMsg::TerminalVisible(false));
    c.list(); // The other connection may only send its hook after Settings is up.
    hook(
        &pipe,
        pane,
        AgentSignal::TurnEnd {
            message: "done".into(),
        },
    );
    assert!(c.wait_snapshot(secs(5), |s| {
        agent_state(s, pane) == Some((AgentState::Done, true)) && s.pane(pane).unwrap().unread
    }));
    c.send(ClientMsg::Foreground(false));
    c.send(ClientMsg::Foreground(true));
    c.send(ClientMsg::TabSeen(tab));
    assert_eq!(notifies(&mut c, Duration::from_millis(300)), vec![pane]);
    assert_eq!(agent_state(&c.snap, pane), Some((AgentState::Done, true)));
    assert!(c.snap.pane(pane).unwrap().unread);
    c.send(ClientMsg::TerminalVisible(true));
    c.send(ClientMsg::TabSeen(tab));
    assert!(c.wait_snapshot(secs(5), |s| {
        agent_state(s, pane) == Some((AgentState::Idle, false)) && !s.pane(pane).unwrap().unread
    }));

    c.send(ClientMsg::TerminalVisible(false));
    c.list();
    hook(&pipe, pane, ask("continue?"));
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Asking, true))));
    c.send(ClientMsg::TerminalVisible(true));
    c.send(ClientMsg::TabSeen(tab));
    c.list();
    assert_eq!(agent_state(&c.snap, pane), Some((AgentState::Asking, true)));
    assert!(!c.snap.pane(pane).unwrap().unread);
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text("y".into()),
    });
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane)
        == Some((AgentState::Idle, false))));
}

#[test]
fn turn_end_in_a_background_window_counts_as_unseen() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    c.subscribe(&[pane]);
    c.send(ClientMsg::Foreground(false));
    hook(
        &pipe,
        pane,
        AgentSignal::TurnEnd {
            message: "done".into(),
        },
    );
    assert_eq!(
        notifies(&mut c, Duration::from_millis(1500)),
        vec![pane],
        "drawn, but the window is behind others"
    );
    assert_eq!(agent_state(&c.snap, pane), Some((AgentState::Done, true)));
    c.send(ClientMsg::Foreground(true));
    assert!(
        c.wait_snapshot(secs(5), |s| agent_state(s, pane)
            == Some((AgentState::Idle, false))),
        "bringing the window up is seeing it"
    );
}

#[test]
fn live_notifications_do_not_rewrite_the_layout() {
    let path = layout_path("live-only");
    let pipe = unique();
    let server = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (tab, pane) = c.new_tab(&emit("bel"));
    assert!(c.wait_snapshot(secs(5), |s| {
        s.pane(pane).is_some_and(|p| p.exit.is_some() && p.unread)
    }));
    // Keep the exited pane's unread bell, but deliver the agent hook to a
    // running shell. Both changes must leave the saved split layout untouched.
    let live = c.split(pane, "cmd.exe /d /q /k");
    let after_debounce = |c: &mut Client| {
        thread::sleep(Duration::from_millis(1500));
        c.list(); // wait for any in-progress rename
        std::fs::metadata(&path).unwrap().modified().unwrap()
    };
    let saved = after_debounce(&mut c);
    let bytes = std::fs::read(&path).unwrap();
    c.send(ClientMsg::Foreground(true));
    c.send(ClientMsg::TabSeen(tab));
    assert!(c.wait_snapshot(secs(5), |s| !s.pane(pane).unwrap().unread));
    hook(&pipe, live, ask("waiting"));
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, live)
        == Some((AgentState::Asking, true))));
    let after = after_debounce(&mut c);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(after, saved, "live changes rewrote identical layout bytes");

    // Stop before the debounce deadline. The last durable change must still reach disk.
    c.model(ModelCmd::RenameTab(tab, Some("final-name".into())))
        .unwrap();
    stop_and_join(&pipe, server);
    assert!(
        std::fs::read_to_string(path)
            .unwrap()
            .contains("final-name")
    );
}

#[test]
fn agents_are_not_saved_in_the_layout() {
    let path = layout_path("agents");
    let pipe = unique();
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (tab, pane) = c.new_tab("cmd.exe /k");
    hook(&pipe, pane, ask("?"));
    assert!(c.wait_snapshot(secs(5), |s| agent_state(s, pane).is_some()));
    c.model(ModelCmd::RenameTab(tab, Some("saved-tab".into())))
        .unwrap();
    // Shutdown saves the live model synchronously while the agent is still attached.
    stop_and_join(&pipe, h);
    let layout = std::fs::read_to_string(&path).unwrap();
    assert!(layout.contains("saved-tab"), "expected the renamed tab");
    assert!(!layout.contains("Claude"), "agent state is live only");
}

// ---- M5: scrollback persistence across a server restart ----

use bratan_proto::pane::ScrollTo;

/// Start a server on a pipe a stopped server may still be releasing (its client threads hold the
/// pipe briefly after it stops).
fn restart_server_at(
    pipe: &str,
    path: &std::path::Path,
) -> thread::JoinHandle<std::io::Result<()>> {
    let deadline = Instant::now() + secs(5);
    loop {
        match spawn_server_thread_at(pipe, Some(path.to_path_buf())) {
            Ok(h) => return h,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20))
            }
            Err(e) => panic!("restart: {e}"),
        }
    }
}

fn snap_file(layout: &std::path::Path, pane: PaneId) -> PathBuf {
    layout
        .parent()
        .unwrap()
        .join("scrollback")
        .join(format!("{pane}.snap"))
}

/// A server on `path` with one pane that printed `marker`; stops it and returns the pane.
fn pane_with_history(path: &std::path::Path, pipe: &str, marker: &str) -> PaneId {
    let h = spawn_server_thread_at(pipe, Some(path.to_path_buf())).unwrap();
    let mut c = Client::gui(pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab(&format!("cmd.exe /k echo {marker}"));
    c.subscribe(&[pane]);
    assert!(
        c.pump_until(pane, secs(10), |text, _| text.contains(marker)),
        "marker printed"
    );
    drop(c);
    stop_and_join(pipe, h);
    pane
}

fn assert_history_restored(c: &mut Client, pane: PaneId) {
    assert_eq!(c.snap.panes[0].id, pane);
    c.subscribe(&[pane]);
    // The shell repeats its own command. Only a decoded snapshot adds this marker.
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Search(bratan_proto::pane::SearchCmd::Set("restored".into())),
    });
    assert!(c.pump_until(pane, secs(10), |_, ev| matches!(
        ev, PaneEvent::Frame(f) if f.search.as_ref().is_some_and(|s| s.total == 1)
    )));
}

#[test]
fn transient_layout_lock_recovers_and_prunes_only_stale_history() {
    use std::os::windows::fs::OpenOptionsExt;

    let path = layout_path("transient-lock");
    let pane = pane_with_history(&path, &unique(), "LOCKED-HISTORY");
    let stale = snap_file(&path, 999);
    std::fs::write(&stale, b"stale").unwrap();
    let lock = std::fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let pipe = unique();
    let h = restart_server_at(&pipe, &path);
    thread::sleep(Duration::from_millis(75));
    drop(lock);
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    assert_history_restored(&mut c, pane);
    assert!(!stale.exists());
    stop_and_join(&pipe, h);
}

#[test]
fn locked_layout_survives_autosave_and_server_stop() {
    use std::os::windows::fs::OpenOptionsExt;

    for unlock_before_stop in [true, false] {
        let path = layout_path("locked-layout");
        let pane = pane_with_history(&path, &unique(), "LOCKED-HISTORY");
        let history = snap_file(&path, pane);
        let saved = std::fs::read(&path).unwrap();
        let bytes = std::fs::read(&history).unwrap();
        let lock = std::fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let pipe = unique();
        let h = restart_server_at(&pipe, &path);
        let mut c = Client::gui(&pipe);
        c.attach_window(None);
        assert!(c.snap.panes.is_empty());
        // A temporary pane can have the old pane's ID. It must neither load
        // the saved terminal nor replace it when the server stops.
        assert_eq!(c.new_tab("cmd.exe /d /k").1, pane);
        if unlock_before_stop {
            drop(lock);
            thread::sleep(Duration::from_millis(1250));
            c.list();
            assert!(
                std::fs::read(&path).unwrap() == saved,
                "autosave replaced the layout"
            );
            stop_and_join(&pipe, h);
        } else {
            stop_and_join(&pipe, h);
            drop(lock);
        }
        assert!(
            std::fs::read(&path).unwrap() == saved,
            "shutdown replaced the layout"
        );
        assert!(
            std::fs::read(&history).unwrap() == bytes,
            "saved history changed"
        );
        assert!(!path.with_added_extension("tmp").exists());

        let pipe = unique();
        let h = restart_server_at(&pipe, &path);
        let mut c = Client::gui(&pipe);
        c.attach_window(None);
        assert_history_restored(&mut c, pane);
        stop_and_join(&pipe, h);
    }
}

#[test]
fn failed_layout_quarantine_keeps_both_originals() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let path = layout_path("quarantine-failed");
    let history = snap_file(&path, 1);
    std::fs::create_dir_all(history.parent().unwrap()).unwrap();
    std::fs::write(&history, b"old history").unwrap();
    std::fs::write(&path, b"broken layout").unwrap();
    // Allow parsing but prevent the rename. Release before opening a new pane.
    let lock = std::fs::File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&path)
        .unwrap();
    let pipe = unique();
    let h = restart_server_at(&pipe, &path);
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    drop(lock);
    c.new_tab("cmd.exe /d /k");
    stop_and_join(&pipe, h);
    assert!(std::fs::read(&path).unwrap() == b"broken layout");
    assert_eq!(std::fs::read(history).unwrap(), b"old history");
}

#[test]
fn bad_layout_keeps_its_history_away_from_reused_pane_ids() {
    let path = layout_path("quarantine-history");
    let history = snap_file(&path, 1);
    let bad = path.with_added_extension("bad");
    let archived = bad.with_added_extension("scrollback").join("1.snap");
    std::fs::create_dir_all(history.parent().unwrap()).unwrap();
    std::fs::write(&history, b"old history").unwrap();
    std::fs::write(&path, b"broken layout").unwrap();
    let pane = pane_with_history(&path, &unique(), "NEW-HISTORY");
    assert_eq!(pane, 1);
    assert_eq!(std::fs::read(&bad).unwrap(), b"broken layout");
    assert_eq!(std::fs::read(&archived).unwrap(), b"old history");
    let second_history = std::fs::read(&history).unwrap();
    assert_ne!(second_history, b"old history");

    // A second failure must not replace the previous recovery files.
    std::fs::write(&path, b"broken again").unwrap();
    let pipe = unique();
    let h = restart_server_at(&pipe, &path);
    stop_and_join(&pipe, h);
    let second = bad.with_added_extension("1");
    assert_eq!(std::fs::read(&second).unwrap(), b"broken again");
    let snapshot = second.with_added_extension("scrollback").join("1.snap");
    assert!(std::fs::read(snapshot).unwrap() == second_history);
    assert_eq!(std::fs::read(bad).unwrap(), b"broken layout");
    assert_eq!(std::fs::read(archived).unwrap(), b"old history");
}

#[test]
fn restored_scrollback_keeps_more_than_ten_thousand_lines() {
    let path = layout_path("long-history");
    let pipe = unique();
    let server = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    let workspace = c.attach_window(None);
    let mut opts = spawn("cmd.exe /d /q /k");
    opts.scrollback_lines = 104_166;
    c.model(ModelCmd::NewTab {
        workspace,
        profile: "cmd".into(),
        spawn: opts,
    })
    .unwrap();
    let pane = c.snap.panes[0].id;
    c.subscribe(&[pane]);
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Text(format!("{}\r", emit("flood 11000"))),
    });
    assert!(c.pump_until(pane, secs(20), |text, _| text.contains("line-11000 ")));
    drop(c);
    stop_and_join(&pipe, server);

    let server = restart_server_at(&pipe, &path);
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    c.subscribe(&[pane]);
    assert!(c.pump_until(pane, secs(10), |_, ev| matches!(ev, PaneEvent::Frame(_))));
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Scroll(ScrollTo::Top),
    });
    assert!(
        c.pump_until(pane, secs(5), |text, ev| {
            matches!(ev, PaneEvent::Frame(f) if f.scrollbar.total > 11_000)
                && text.contains("line-1 ")
        }),
        "the first line of the old shell must still be reachable"
    );
    stop_and_join(&pipe, server);
}

#[test]
fn server_stop_saves_and_restart_restores_history() {
    let path = layout_path("history");
    let pipe = unique();
    // The marker scrolls far into history (a full screen and more of output after it).
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab(&format!(
        "cmd.exe /k \"echo M5-HISTORY-MARKER & {}\"",
        emit("flood 100")
    ));
    c.subscribe(&[pane]);
    assert!(
        c.pump_until(pane, secs(10), |text, _| text.contains("line-100 ")),
        "output printed"
    );
    drop(c);
    stop_and_join(&pipe, h);
    assert!(
        snap_file(&path, pane).exists(),
        "server-stop saved the pane's history"
    );

    let h = restart_server_at(&pipe, &path);
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    c.subscribe(&[pane]);
    // The restored pane re-runs its command; let that finish before looking at history.
    assert!(
        c.pump_until(pane, secs(10), |text, _| text.contains("line-100 ")),
        "fresh shell ran"
    );
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Scroll(ScrollTo::Top),
    });
    let mut last = String::new();
    let ok = c.pump_until(pane, secs(10), |text, _| {
        last = text.to_string();
        text.lines()
            .next()
            .is_some_and(|l| l.contains("M5-HISTORY-MARKER"))
    });
    assert!(
        ok,
        "the oldest restored line is at the top of history; top was:
{last}"
    );
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Search(bratan_proto::pane::SearchCmd::Set("restored".into())),
    });
    assert!(
        c.pump_until(pane, secs(10), |_, ev| matches!(ev, PaneEvent::Frame(f) if f.search.as_ref().is_some_and(|s| s.total == 1))),
        "exactly one marker line"
    );
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Search(bratan_proto::pane::SearchCmd::Set("line-".into())),
    });
    let mut total = 0;
    let all = c.pump_until(pane, secs(10), |_, ev| {
        if let PaneEvent::Frame(f) = ev
            && let Some(s) = &f.search
        {
            total = s.total;
        }
        total == 200
    });
    assert!(
        all,
        "every old line survives next to the 100 new ones (the marker overwrote none); found {total}"
    );
    assert!(
        !snap_file(&path, pane).exists(),
        "a loaded snapshot is removed"
    );
    drop(c);
    stop_and_join(&pipe, h);
}

#[test]
fn corrupt_snapshot_gives_fresh_pane() {
    let path = layout_path("corrupt-snap");
    let pipe = unique();
    let pane = pane_with_history(&path, &pipe, "M5-CORRUPT");
    std::fs::write(
        snap_file(&path, pane),
        b"GHOSTSNP\x01\x00 not really a snapshot",
    )
    .unwrap();
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    c.subscribe(&[pane]);
    assert!(
        c.pump_until(pane, secs(10), |text, _| text.contains('>')),
        "a fresh shell prompt"
    );
    assert!(!snap_file(&path, pane).exists(), "the bad file is removed");
    drop(c);
    stop_and_join(&pipe, h);
}

#[test]
fn stale_snapshots_are_removed() {
    let path = layout_path("stale-snap");
    let dir = path.parent().unwrap().join("scrollback");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("999.snap"), b"x").unwrap();
    let pipe = unique();
    let h = spawn_server_thread_at(&pipe, Some(path.clone())).unwrap();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    assert!(!dir.join("999.snap").exists(), "no pane 999 in the layout");
    drop(c);
    stop_and_join(&pipe, h);
}

#[test]
fn clients_cannot_send_save_scrollback() {
    let pipe = server();
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    let (_, pane) = c.new_tab("cmd.exe /k");
    let target = std::env::temp_dir().join(format!("bratan-evil-{}.snap", std::process::id()));
    let _ = std::fs::remove_file(&target);
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::SaveScrollback(target.display().to_string()),
    });
    c.list();
    thread::sleep(Duration::from_millis(500));
    assert!(
        !target.exists(),
        "only the server itself may write snapshots"
    );
}

#[test]
fn attach_quick_gets_the_quick_workspace_and_takes_it_back() {
    let pipe = server();
    let mut q = Client::gui(&pipe);
    let wq = q.attach(ClientMsg::AttachQuick);
    assert!(q.snap.workspace(wq).unwrap().quick);
    q.send(ClientMsg::DetachWindow);
    thread::sleep(Duration::from_millis(100));
    let mut a = Client::gui(&pipe);
    assert_ne!(
        a.attach_window(None),
        wq,
        "a normal window skips the quick workspace"
    );
    assert_eq!(
        a.attach_window(Some(wq)),
        wq,
        "but may open it by id while the quick terminal is gone"
    );
    let mut q2 = Client::gui(&pipe);
    assert_eq!(q2.attach(ClientMsg::AttachQuick), wq);
    assert!(
        std::iter::from_fn(|| a.next(secs(2)))
            .any(|m| matches!(m, ServerMsg::WorkspaceTaken { workspace } if workspace == wq))
    );
}

#[test]
fn quick_terminal_closing_its_last_tab_gets_a_new_quick_workspace() {
    let pipe = server();
    let mut normal = Client::gui(&pipe);
    let wn = normal.attach_window(None);
    normal.send(ClientMsg::DetachWindow);
    thread::sleep(Duration::from_millis(100));
    let mut q = Client::gui(&pipe);
    q.attach(ClientMsg::AttachQuick);
    let (tab, _) = q.new_tab("cmd.exe /k");
    q.model(ModelCmd::CloseTab(tab)).unwrap();
    assert_ne!(q.ws, wn, "never the user's detached normal workspace");
    assert!(
        q.snap.workspace(q.ws).is_some_and(|w| w.quick),
        "re-attached to a quick workspace: {:?}",
        q.snap.workspaces
    );
}

#[test]
fn quick_workspace_is_refused_while_the_quick_terminal_holds_it() {
    let pipe = server();
    let mut q = Client::gui(&pipe);
    let wq = q.attach(ClientMsg::AttachQuick);
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    a.send(ClientMsg::AttachWindow {
        workspace: Some(wq),
    });
    assert!(
        std::iter::from_fn(|| a.next(secs(2))).any(|m| matches!(m, ServerMsg::Error(_))),
        "refused"
    );
    q.send(ClientMsg::AttachWindow { workspace: None });
    q.send(ClientMsg::List);
    let moved = std::iter::from_fn(|| q.next(secs(2))).any(|m| {
        matches!(
            m,
            ServerMsg::WorkspaceTaken { .. } | ServerMsg::WindowAttached { .. }
        )
    });
    assert!(!moved, "the quick terminal keeps its workspace");
    assert_eq!(q.ws, wq);
}

/// A window taller than the saved pane must not pull the old screen and the restore marker back into
/// view: the first resize after launch used to flash them for a frame.
#[test]
fn growing_a_restored_pane_shows_no_old_screen() {
    let path = layout_path("restore-grow");
    let pipe = unique();
    let pane = pane_with_history(&path, &pipe, "M5-GROW");
    let h = restart_server_at(&pipe, &path);
    let mut c = Client::gui(&pipe);
    c.attach_window(None);
    c.subscribe(&[pane]);
    c.send(ClientMsg::Cmd {
        pane,
        cmd: PaneCmd::Resize {
            cols: 100,
            rows: 40,
            cell_w_px: 9,
            cell_h_px: 18,
        },
    });
    let mut seen = None;
    c.pump_until(pane, secs(5), |text, _| {
        if text.contains("restored") {
            seen = Some(text.to_string());
        }
        seen.is_some()
    });
    assert!(
        seen.is_none(),
        "old screen pulled into view after a grow:
{}",
        seen.unwrap_or_default()
    );
    drop(c);
    stop_and_join(&pipe, h);
}

#[test]
fn exit_on_last_window_stops_the_server_and_its_shells() {
    let pipe = unique();
    let h = spawn_server_thread(&pipe).unwrap();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    a.send(ClientMsg::ExitOnLastWindow(true));
    a.new_tab("cmd.exe /k");
    let pid = a.list()[0].shell_pid;
    // A quick terminal that was never summoned is not a window: it must not keep the server up.
    let mut q = Client::gui(&pipe);
    q.send(ClientMsg::QuickTerminal);
    drop(a);
    let deadline = Instant::now() + secs(5);
    while !h.is_finished() {
        assert!(
            Instant::now() < deadline,
            "the server outlived its last window"
        );
        thread::sleep(Duration::from_millis(50));
    }
    h.join().unwrap().unwrap();
    // PaneHandle queues shutdown on the pane thread, which may finish after the server.
    while is_alive(pid) {
        assert!(
            Instant::now() < deadline,
            "shell {pid} survived the last window"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn without_the_option_the_server_keeps_the_shells() {
    let pipe = unique();
    let h = spawn_server_thread(&pipe).unwrap();
    let mut a = Client::gui(&pipe);
    a.attach_window(None);
    a.send(ClientMsg::ExitOnLastWindow(false));
    drop(a);
    thread::sleep(Duration::from_millis(500));
    assert!(
        !h.is_finished(),
        "the server must outlive its window by default"
    );
    let mut b = Client::connect(&pipe, ClientKind::Cli);
    b.send(ClientMsg::ServerStop);
    h.join().unwrap().unwrap();
}
