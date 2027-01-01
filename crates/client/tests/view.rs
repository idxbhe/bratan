//! The window view: snapshot mirror, pane rectangles, subscriptions and actions → protocol messages.
//! No window or GPU involved.
use std::path::PathBuf;
use std::time::Duration;

use bratan_client::chrome::Hit;
use bratan_client::paste::PasteButton;
use bratan_client::view::{Geometry, Out, SpawnCtx, Ui, WindowView};
use bratan_config::{Action, Config, SplitTarget};
use bratan_proto::model::*;
use bratan_proto::pane::{PaneCmd, ScrollTo};
use bratan_proto::wire::{ClientMsg, PaneId};
use bratan_proto::{KeyAction, KeyCode, KeyEvent, Mods};
use bratan_server::profile::{Profile, ShellKind};

fn geom() -> Geometry {
    Geometry {
        client: (1000, 600),
        cell: (8, 16),
        pad: (2, 2),
        bar_h: 26,
        sidebar_cols: None,
        caption_w: 0,
        chrome: bratan_client::chrome::Chrome {
            bar_h: 26,
            tab_max: 192,
            tab_min: 120,
            button: 16,
            gear: 24,
            close: 16,
            pad: 4,
            tab_radius: 6,
            tab_gap: 4,
        },
    }
}

fn ctx() -> SpawnCtx {
    SpawnCtx {
        config: Config::default(),
        profiles: vec![
            Profile {
                name: "pwsh".into(),
                kind: ShellKind::Pwsh,
                command: "pwsh.exe".into(),
                ..Profile::default()
            },
            Profile {
                name: "cmd".into(),
                kind: ShellKind::Cmd,
                command: "cmd.exe".into(),
                ..Profile::default()
            },
        ],
        schemes: Default::default(),
        scripts: PathBuf::from(r"C:\s"),
        env: vec![],
    }
}

fn split(axis: Axis, a: PaneNode, b: PaneNode) -> PaneNode {
    PaneNode::Split {
        axis,
        ratio: 0.5,
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn leaf(id: PaneId) -> PaneNode {
    PaneNode::Leaf(id)
}

fn meta(id: PaneId, cwd: Option<&str>, profile: &str, exit: Option<u32>) -> PaneMeta {
    PaneMeta {
        id,
        title: format!("t{id}"),
        cwd: cwd.map(Into::into),
        exit,
        profile: profile.into(),
        cmdline: "x".into(),
        agent: None,
        unread: false,
    }
}

fn tab(id: TabId, root: PaneNode, focused: PaneId) -> Tab {
    Tab {
        id,
        workspace: 1,
        title_override: None,
        root,
        focused,
        zoomed: None,
    }
}

/// Workspace 1 with tab 10 = [1|2] (focus 2, pane 2 in C:\work under cmd) and tab 11 = [3].
fn snap(active: TabId) -> ModelSnapshot {
    ModelSnapshot {
        rev: 1,
        workspaces: vec![Workspace {
            id: 1,
            name: "w".into(),
            root_dir: None,
            color: 0,
            tabs: vec![10, 11],
            active_tab: Some(active),
            profile: "pwsh".into(),
            attached: true,
            last_used: 1,
            quick: false,
        }],
        tabs: vec![
            tab(10, split(Axis::Horizontal, leaf(1), leaf(2)), 2),
            tab(11, leaf(3), 3),
        ],
        panes: vec![
            meta(1, None, "pwsh", None),
            meta(2, Some(r"C:\work"), "cmd", None),
            meta(3, None, "pwsh", None),
        ],
    }
}

fn view() -> WindowView {
    let mut v = WindowView::new(geom(), Duration::from_millis(500));
    v.set_workspace(1);
    v
}

fn cmd(pane: PaneId, c: PaneCmd) -> ClientMsg {
    ClientMsg::Cmd { pane, cmd: c }
}

#[test]
fn shortcut_prefix_is_cancelled_on_target_or_keyboard_owner_change() {
    use bratan_client::app::{KeybindMatcher, Match};
    use bratan_client::palette::Mode;
    use bratan_client::settings::{SettingsView, Sources};
    use std::time::Instant;

    let now = Instant::now();
    let ctx = ctx();
    let a = KeyEvent {
        mods: Mods(Mods::CTRL),
        ..key(KeyCode::KeyA)
    };
    let c = key(KeyCode::KeyC);
    let start = || {
        let mut v = view();
        v.on_snapshot(snap(10), &ctx);
        let mut k =
            KeybindMatcher::new(&[bratan_config::parse_keybind("ctrl+a>c=new_tab").unwrap()]);
        assert_eq!(k.feed(&a, now), Match::Pending);
        k.sync_target(&v);
        (v, k)
    };
    let cancelled = |change: fn(&mut WindowView, &SpawnCtx)| {
        let (mut v, mut k) = start();
        change(&mut v, &ctx);
        k.sync_target(&v);

        // Returning to the original target before the deadline cannot revive the prefix.
        let mut original = view();
        original.on_snapshot(snap(10), &ctx);
        k.sync_target(&original);
        assert!(k.tick(now + Duration::from_millis(1100)).is_empty());
        let up = KeyEvent {
            action: KeyAction::Release,
            ..a.clone()
        };
        assert_eq!(k.feed(&up, now), Match::None(vec![]));
        assert_eq!(k.feed(&c, now), Match::None(vec![c.clone()]));
    };
    cancelled(|v, ctx| v.send_focus(1, ctx, |_| true));
    cancelled(|v, _| {
        v.select_local(11);
    });
    cancelled(|v, _| v.set_workspace(2));
    cancelled(|v, _| v.on_reconnect());
    cancelled(|v, ctx| {
        let mut s = snap(10);
        s.panes.retain(|p| p.id != 2);
        v.on_snapshot(s, ctx);
    });
    cancelled(|v, ctx| {
        let mut s = snap(10);
        s.panes[1].exit = Some(1);
        v.on_snapshot(s, ctx);
    });
    cancelled(|v, _| assert!(v.begin_paste(2, "a\nb".into())));
    cancelled(|v, ctx| v.open_palette(Mode::Palette, ctx));
    cancelled(|v, ctx| v.open_menu(ctx));
    cancelled(|v, ctx| {
        v.action(Action::Find, ctx);
    });
    cancelled(|v, _| {
        v.open_settings(SettingsView::new(Sources::default(), vec![]));
    });

    // A snapshot with the same live pane must leave the shortcut intact.
    let (mut v, mut k) = start();
    let mut s = snap(10);
    s.rev += 1;
    v.on_snapshot(s, &ctx);
    k.sync_target(&v);
    assert_eq!(k.feed(&c, now), Match::Action(Action::NewTab));
}

#[test]
fn confirm_paste_once_in_the_origin_even_after_focus_changes() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert!(v.begin_paste(1, "first\nsecond".into()));
    assert!(!v.begin_paste(2, "other\nrequest".into()));
    v.on_snapshot(snap(11), &ctx());
    assert_eq!(v.focused(), Some(3));
    assert_eq!(
        v.finish_paste(PasteButton::Paste),
        Some(cmd(1, PaneCmd::PasteConfirmed("first\nsecond".into())))
    );
    assert_eq!(v.finish_paste(PasteButton::Paste), None);
}

#[test]
fn cancelled_or_stale_paste_requests_cannot_be_confirmed() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert!(!v.begin_paste(99, "missing".into()));
    for button in [PasteButton::Cancel, PasteButton::Close] {
        assert!(v.begin_paste(2, "a\nb".into()));
        assert_eq!(v.finish_paste(button), None);
        assert_eq!(v.finish_paste(PasteButton::Paste), None);
    }
    let mut exited = snap(10);
    exited.panes[1].exit = Some(0);
    let mut removed = snap(11);
    removed.tabs[0].root = leaf(1);
    removed.tabs[0].focused = 1;
    removed.panes.remove(1);
    for changed in [exited, removed] {
        v.on_snapshot(snap(10), &ctx());
        assert!(v.begin_paste(2, "a\nb".into()));
        v.on_snapshot(changed, &ctx());
        assert_eq!(v.finish_paste(PasteButton::Paste), None);
    }
    assert!(v.begin_paste(3, "a\nb".into()));
    v.on_workspace_taken(1);
    assert_eq!(v.finish_paste(PasteButton::Paste), None);
    v.set_workspace(1);
    assert!(v.begin_paste(3, "a\nb".into()));
    v.on_reconnect();
    assert_eq!(v.finish_paste(PasteButton::Paste), None);
}

fn resizes(msgs: &[ClientMsg]) -> Vec<(PaneId, u16, u16)> {
    msgs.iter()
        .filter_map(|m| match m {
            ClientMsg::Cmd {
                pane,
                cmd: PaneCmd::Resize { cols, rows, .. },
            } => Some((*pane, *cols, *rows)),
            _ => None,
        })
        .collect()
}

fn subscribes(msgs: &[ClientMsg]) -> Vec<Vec<PaneId>> {
    msgs.iter()
        .filter_map(|m| {
            if let ClientMsg::Subscribe { panes } = m {
                Some(panes.clone())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn snapshot_creates_views_and_subscribes_only_visible_tab() {
    let mut v = view();
    let msgs = v.on_snapshot(snap(10), &ctx());
    assert_eq!(subscribes(&msgs), vec![vec![1, 2]]);
    // 1000x574 content, one 1 px divider: panes 500 and 499 px wide, minus 2 px padding a side.
    assert_eq!(resizes(&msgs), vec![(1, 62, 35), (2, 61, 35)]);
    let colors: Vec<PaneId> = msgs
        .iter()
        .filter_map(|m| match m {
            ClientMsg::Cmd {
                pane,
                cmd: PaneCmd::SetColors { .. },
            } => Some(*pane),
            _ => None,
        })
        .collect();
    assert_eq!(colors, vec![1, 2]);
    assert!(
        matches!(msgs.last(), Some(ClientMsg::Subscribe { .. })),
        "subscribe last, so the first frame has the right size and colors"
    );
    let ids: Vec<PaneId> = v.visible().iter().map(|(p, _)| *p).collect();
    assert_eq!(ids, vec![1, 2]);
}

#[test]
fn settings_counts_as_a_tab_for_next_and_previous_actions() {
    use bratan_client::settings::{RowState, SettingsView, Sources};
    use bratan_config::edit::Origin;
    use bratan_config::settings::all;
    let mut view = view();
    view.on_snapshot(snap(10), &ctx());
    view.open_settings(SettingsView::new(
        Sources::default(),
        all()
            .iter()
            .map(|_| RowState {
                origin: Origin::Default,
                warning: None,
            })
            .collect(),
    ));
    assert!(
        view.action(Action::NextTab, &ctx())
            .msgs
            .contains(&ClientMsg::Model(ModelCmd::SelectTab(10)))
    );
    view.show_settings();
    assert_eq!(
        view.action(Action::NextTab, &ctx()).msgs,
        vec![ClientMsg::Model(ModelCmd::SelectTab(10))]
    );
    view.show_settings();
    assert_eq!(
        view.action(Action::PreviousTab, &ctx()).msgs,
        vec![ClientMsg::Model(ModelCmd::SelectTab(11))]
    );
    view.show_settings();
    assert_eq!(
        view.action(Action::GotoTab(3), &ctx()).msgs,
        Vec::<ClientMsg>::new()
    );
    assert!(view.settings().is_some());
}

#[test]
fn relayout_sends_resize_only_on_cell_change() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let mut g = geom();
    g.client.1 += 5; // not enough for another row
    assert!(resizes(&v.set_geometry(g)).is_empty());
    g.client.0 += 16;
    assert_eq!(resizes(&v.set_geometry(g)), vec![(1, 63, 35), (2, 62, 35)]);
    let mut tiny = geom();
    tiny.client = (0, 0);
    assert!(
        v.set_geometry(tiny).is_empty(),
        "a minimized window must not resize shells"
    );
}

#[test]
fn workspace_handoff_resizes_the_server_once_per_owner() {
    use bratan_client::link::ServerLink;
    use bratan_proto::pane::PaneEvent;
    use bratan_proto::wire::ServerMsg;
    use std::time::Instant;

    let pipe = format!(r"\\.\pipe\bratan-size-test-{}", std::process::id());
    let server = bratan_server::session::spawn_server_thread(&pipe).unwrap();
    let connect = || ServerLink::connect(&pipe, std::path::Path::new("unused")).unwrap();
    let mut a = connect();
    let b = connect();
    let mut wide = view();
    let mut narrow = view();
    let mut g = geom();
    g.client.0 = 600;
    narrow.set_geometry(g);
    let ctx = ctx();
    let attach = ClientMsg::AttachWindow { workspace: Some(1) };
    a.send(attach.clone());
    let mut spawn = ctx.spawn(&ctx.profiles[1], None, (80, 24), (8, 16));
    spawn.cmdline = "cmd.exe /d /q /k".into();
    a.send(ClientMsg::Model(ModelCmd::NewTab {
        workspace: 1,
        profile: "cmd".into(),
        spawn,
    }));

    // Ignore snapshots from before WindowAttached, and acknowledge even the initial 80x24 frame.
    let render = |link: &ServerLink, v: &mut WindowView, cols| {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut attached = false;
        let mut sizes = Vec::new();
        loop {
            match link.msgs.recv_deadline(deadline).expect("full frame") {
                ServerMsg::WorkspaceTaken { workspace } => {
                    v.on_workspace_taken(workspace);
                    attached = false;
                }
                ServerMsg::WindowAttached { workspace } => {
                    v.set_workspace(workspace);
                    attached = true;
                }
                ServerMsg::Snapshot(s) if attached && !s.panes.is_empty() => {
                    let msgs = v.on_snapshot(s.clone(), &ctx);
                    sizes.extend(resizes(&msgs));
                    assert!(resizes(&v.on_snapshot(s, &ctx)).is_empty());
                    for msg in msgs {
                        link.send(msg);
                    }
                }
                ServerMsg::Event {
                    pane,
                    ev: PaneEvent::Frame(f),
                } if attached => {
                    link.send(cmd(pane, PaneCmd::Ready(f.seq)));
                    if f.full && f.rows == 35 {
                        assert_eq!((f.cols, f.rows), (cols, 35));
                        assert_eq!(sizes, [(pane, cols, 35)]);
                        break;
                    }
                }
                ServerMsg::Error(e) => panic!("{e}"),
                _ => {}
            }
        }
    };
    render(&a, &mut wide, 124);
    b.send(attach.clone());
    render(&b, &mut narrow, 74);
    a.send(attach);
    render(&a, &mut wide, 124);
    a.finish(ClientMsg::ServerStop);
    server.join().unwrap().unwrap();
}

#[test]
fn voluntary_workspace_switch_forgets_previous_pane_sizes() {
    let mut v = view();
    let ctx = ctx();
    let s = snap(11);
    let first = resizes(&v.on_snapshot(s.clone(), &ctx));
    v.set_workspace(2);
    v.on_snapshot(s.clone(), &ctx);
    v.set_workspace(1);
    assert_eq!(resizes(&v.on_snapshot(s.clone(), &ctx)), first);
    assert!(resizes(&v.on_snapshot(s, &ctx)).is_empty());
}

#[test]
fn zoomed_tab_shows_only_the_zoomed_pane() {
    let mut v = view();
    let mut s = snap(10);
    s.tabs[0].focused = 1;
    s.tabs[0].zoomed = Some(1);
    let msgs = v.on_snapshot(s, &ctx());
    assert_eq!(subscribes(&msgs), vec![vec![1]]);
    assert_eq!(
        v.visible(),
        vec![(
            1,
            Rect {
                x: 0,
                y: 26,
                w: 1000,
                h: 574
            }
        )]
    );
    assert!(v.dividers().is_empty());
}

#[test]
fn zoomed_split_navigation_keeps_input_visible_and_subscribed() {
    use bratan_server::model::Model;

    let c = ctx();
    let mut v = view();
    let mut m = Model::new();
    let spawn = c.spawn(c.profile(None), None, (80, 24), (8, 16));
    m.apply(ModelCmd::NewTab {
        workspace: 1,
        profile: "pwsh".into(),
        spawn: spawn.clone(),
    })
    .unwrap();
    m.apply(ModelCmd::Split {
        pane: 1,
        axis: Axis::Horizontal,
        new_first: false,
        profile: "pwsh".into(),
        spawn,
    })
    .unwrap();
    m.apply(ModelCmd::ToggleZoom(1)).unwrap();
    v.on_snapshot(m.snapshot(), &c);

    for (target, expected) in [
        (Some(SplitTarget::Next), 1),
        (Some(SplitTarget::Previous), 2),
        (None, 1), // Click an agent in the other split.
    ] {
        let msgs = match target {
            Some(dir) => v.action(Action::GotoSplit(dir), &c).msgs,
            None => v.focus_pane(expected),
        };
        for msg in msgs {
            let ClientMsg::Model(command) = msg else {
                panic!("unexpected message")
            };
            m.apply(command).unwrap();
        }
        m = Model::from_json(&m.to_json()).unwrap();
        let out = v.on_snapshot(m.snapshot(), &c);
        assert_eq!(subscribes(&out), vec![vec![expected]]);
        assert_eq!(v.visible(), vec![(expected, v.regions().content)]);
        let input = PaneCmd::Text("x".into());
        assert_eq!(v.input(input.clone()), Some(cmd(expected, input)));
    }
}

#[test]
fn older_server_snapshot_shows_the_input_target_when_zoomed() {
    let mut v = view();
    let mut s = snap(10);
    s.tabs[0].zoomed = Some(1);
    let msgs = v.on_snapshot(s, &ctx());
    assert_eq!(v.focused(), Some(2));
    assert_eq!(v.visible(), vec![(2, v.regions().content)]);
    assert_eq!(subscribes(&msgs), vec![vec![2]]);
}

#[test]
fn new_workspace_snapshot_without_tabs_requests_new_tab() {
    let mut v = view();
    let mut s = snap(10);
    s.workspaces[0].tabs.clear();
    s.workspaces[0].active_tab = None;
    s.tabs.clear();
    s.panes.clear();
    let msgs = v.on_snapshot(s.clone(), &ctx());
    let ClientMsg::Model(ModelCmd::NewTab {
        workspace,
        profile,
        spawn,
    }) = &msgs[0]
    else {
        panic!("{msgs:?}")
    };
    assert_eq!((*workspace, profile.as_str()), (1, "pwsh"));
    assert!(
        spawn.cmdline.starts_with("pwsh.exe -NoExit"),
        "shell integration is on by default: {}",
        spawn.cmdline
    );
    assert!(
        v.on_snapshot(s, &ctx()).is_empty(),
        "asked once, not on every snapshot"
    );
}

#[test]
fn new_tab_starts_in_root_dir_else_focused_cwd() {
    let mut v = view();
    let mut s = snap(10);
    v.on_snapshot(s.clone(), &ctx());
    let out = v.action(Action::NewTab, &ctx());
    let ClientMsg::Model(ModelCmd::NewTab { spawn, .. }) = &out.msgs[0] else {
        panic!("{out:?}")
    };
    assert_eq!(
        spawn.cwd.as_deref(),
        Some(r"C:\work"),
        "the focused pane's directory"
    );
    s.workspaces[0].root_dir = Some(r"C:\proj".into());
    v.on_snapshot(s, &ctx());
    let out = v.action(Action::NewTab, &ctx());
    let ClientMsg::Model(ModelCmd::NewTab { spawn, .. }) = &out.msgs[0] else {
        panic!("{out:?}")
    };
    assert_eq!(
        spawn.cwd.as_deref(),
        Some(r"C:\proj"),
        "the workspace root wins"
    );
}

#[test]
fn new_split_action_uses_focused_pane_cwd_and_profile() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    for (dir, axis, first) in [
        (Dir::Right, Axis::Horizontal, false),
        (Dir::Left, Axis::Horizontal, true),
        (Dir::Down, Axis::Vertical, false),
        (Dir::Up, Axis::Vertical, true),
    ] {
        let out = v.action(Action::NewSplit(dir), &ctx());
        let [
            ClientMsg::Model(ModelCmd::Split {
                pane,
                axis: a,
                new_first,
                profile,
                spawn,
            }),
        ] = out.msgs.as_slice()
        else {
            panic!("{out:?}")
        };
        assert_eq!(
            (*pane, *a, *new_first, profile.as_str()),
            (2, axis, first, "cmd")
        );
        assert_eq!(
            (spawn.cmdline.as_str(), spawn.cwd.as_deref()),
            ("cmd.exe", Some(r"C:\work"))
        );
    }
}

#[test]
fn goto_split_uses_geometry() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    // Focus is on pane 2 (right): left reaches pane 1, right is the edge.
    assert_eq!(
        v.action(Action::GotoSplit(SplitTarget::Dir(Dir::Left)), &ctx())
            .msgs,
        vec![ClientMsg::Model(ModelCmd::FocusPane(1))]
    );
    assert!(
        v.action(Action::GotoSplit(SplitTarget::Dir(Dir::Right)), &ctx())
            .msgs
            .is_empty()
    );
    assert_eq!(
        v.action(Action::GotoSplit(SplitTarget::Next), &ctx()).msgs,
        vec![ClientMsg::Model(ModelCmd::FocusPane(1))],
        "next wraps"
    );
    assert_eq!(
        v.action(Action::GotoSplit(SplitTarget::Previous), &ctx())
            .msgs,
        vec![ClientMsg::Model(ModelCmd::FocusPane(1))]
    );
}

#[test]
fn tab_navigation_actions() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(
        v.action(Action::GotoTab(2), &ctx()).msgs,
        vec![ClientMsg::Model(ModelCmd::SelectTab(11))]
    );
    assert!(
        v.action(Action::GotoTab(5), &ctx()).msgs.is_empty(),
        "out of range is a no-op"
    );
    assert_eq!(
        v.action(Action::NextTab, &ctx()).msgs,
        vec![ClientMsg::Model(ModelCmd::SelectTab(11))]
    );
    assert_eq!(
        v.action(Action::PreviousTab, &ctx()).msgs,
        vec![ClientMsg::Model(ModelCmd::SelectTab(11))],
        "previous wraps"
    );
    assert_eq!(
        v.action(Action::CloseTab, &ctx()).msgs,
        vec![ClientMsg::CloseTabIfIdle(10)]
    );
}

#[test]
fn closing_a_single_surface_honors_tab_confirmation_policy() {
    use bratan_config::ConfirmTabClose;
    let mut window = view();
    let mut context = ctx();
    window.on_snapshot(snap(11), &context);
    assert_eq!(
        window.action(Action::CloseSurface, &context).msgs,
        vec![ClientMsg::CloseTabIfIdle(11)]
    );
    context.config.confirm_tab_close = ConfirmTabClose::Never;
    assert_eq!(
        window.action(Action::CloseTab, &context).msgs,
        vec![ClientMsg::Model(ModelCmd::CloseTab(11))]
    );
    context.config.confirm_tab_close = ConfirmTabClose::Always;
    assert!(
        window
            .action(Action::CloseSurface, &context)
            .msgs
            .is_empty()
    );
    assert_eq!(
        window.tab_popup(),
        Some(bratan_client::palette::Mode::ConfirmTab(11))
    );
    assert!(window.accept_palette(&context).msgs.is_empty());
}

#[test]
fn close_surface_on_running_shell_asks_confirm() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let out = v.action(Action::CloseSurface, &ctx());
    assert!(out.msgs.is_empty());
    assert_eq!(out.confirm_close, Some(2));
    assert_eq!(
        v.close_pane(2),
        vec![ClientMsg::Model(ModelCmd::ClosePane(2))]
    );
    let mut s = snap(10);
    s.panes[1].exit = Some(0);
    v.on_snapshot(s, &ctx());
    let out = v.action(Action::CloseSurface, &ctx());
    assert_eq!(
        (out.msgs, out.confirm_close),
        (vec![ClientMsg::Model(ModelCmd::ClosePane(2))], None),
        "an exited shell closes without asking"
    );
}

#[test]
fn exited_pane_restarts_on_enter() {
    let mut v = view();
    let mut s = snap(10);
    s.panes[1].exit = Some(3);
    v.on_snapshot(s, &ctx());
    let key = |code, action| KeyEvent {
        code,
        mods: Mods(0),
        text: None,
        action,
        composing: false,
        unshifted: None,
        win32: None,
    };
    assert_eq!(v.pane_exit(2), Some(3));
    assert_eq!(
        v.restart_key(&key(KeyCode::Enter, KeyAction::Press)),
        Some(cmd(2, PaneCmd::Restart))
    );
    assert_eq!(
        v.restart_key(&key(KeyCode::Enter, KeyAction::Release)),
        None
    );
    assert_eq!(v.restart_key(&key(KeyCode::KeyA, KeyAction::Press)), None);
    let mut running = view();
    running.on_snapshot(snap(10), &ctx());
    assert_eq!(
        running.restart_key(&key(KeyCode::Enter, KeyAction::Press)),
        None
    );
}

#[test]
fn unfocused_panes_get_dim_only_when_split() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.set_dim_opacity(0.85);
    assert_eq!(v.dim_alpha(2), 0.0);
    assert!((v.dim_alpha(1) - 0.15).abs() < 1e-6);
    v.on_snapshot(snap(11), &ctx());
    assert_eq!(v.dim_alpha(3), 0.0, "a lone pane is never dimmed");
}

#[test]
fn queued_focus_routes_keys_ime_and_paste_until_the_latest_snapshot() {
    let c = ctx();
    for zoom in [false, true] {
        let snapshot = |rev, pane| {
            let mut s = snap(10);
            s.rev = rev;
            s.tabs[0].focused = pane;
            s.tabs[0].zoomed = zoom.then_some(pane);
            s
        };
        let mut v = view();
        v.on_snapshot(snapshot(1, 2), &c);
        let mut sent = Vec::new();
        for target in [1, 2] {
            sent.clear();
            v.send_focus(target, &c, |m| {
                sent.push(m);
                true
            });
            assert_eq!(sent[0], ClientMsg::Model(ModelCmd::FocusPane(target)));
            assert_terminal_input(&mut v, target);
            let paste = PaneCmd::Paste("test".into());
            assert_eq!(v.input(paste.clone()), Some(cmd(target, paste)));
            if zoom {
                assert_eq!(v.visible(), vec![(target, v.regions().content)]);
                assert_eq!(subscribes(&sent), vec![vec![target]]);
            } else {
                assert_eq!(sent.len(), 1);
            }
        }
        // An unrelated update still shows 2. Then the first request is acknowledged.
        for stale in [snapshot(2, 2), snapshot(3, 1)] {
            assert!(subscribes(&v.on_snapshot(stale, &c)).is_empty());
            assert_terminal_input(&mut v, 2);
        }
        v.on_snapshot(snapshot(4, 2), &c);
        v.on_snapshot(snapshot(3, 1), &c);
        assert_terminal_input(&mut v, 2);
        v.on_snapshot(snapshot(5, 1), &c);
        assert_terminal_input(&mut v, 1);
    }
}

#[test]
fn failed_or_obsolete_focus_does_not_redirect_input() {
    let c = ctx();
    let mut v = view();
    v.on_snapshot(snap(10), &c);
    v.send_focus(1, &c, |_| false);
    assert_terminal_input(&mut v, 2);
    v.send_focus(99, &c, |_| true);
    assert_terminal_input(&mut v, 2);
    v.send_focus(1, &c, |_| true);
    assert_terminal_input(&mut v, 1);
    let mut removed = snap(10);
    removed.rev = 2;
    removed.tabs[0].root = leaf(2);
    removed.panes.retain(|p| p.id != 1);
    v.on_snapshot(removed, &c);
    assert_terminal_input(&mut v, 2);
    v.on_reconnect();
    v.set_workspace(1);
    v.on_snapshot(snap(10), &c);
    assert_terminal_input(&mut v, 2);
}

#[test]
fn keys_route_to_focused_pane_only() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(
        v.input(PaneCmd::Text("a".into())),
        Some(cmd(2, PaneCmd::Text("a".into())))
    );
    v.action(Action::GotoSplit(SplitTarget::Dir(Dir::Left)), &ctx());
    let mut s = snap(10);
    s.tabs[0].focused = 1;
    v.on_snapshot(s, &ctx());
    assert_eq!(
        v.input(PaneCmd::Text("b".into())),
        Some(cmd(1, PaneCmd::Text("b".into())))
    );
    assert_eq!(
        view().input(PaneCmd::Text("c".into())),
        None,
        "no pane, no input"
    );
}

#[test]
fn clicking_and_dragging() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(v.hit(100, 300), Hit::Pane(1));
    assert_eq!(v.hit(700, 300), Hit::Pane(2));
    assert_eq!(
        v.pane_click(1),
        vec![ClientMsg::Model(ModelCmd::FocusPane(1))]
    );
    assert!(v.pane_click(2).is_empty(), "already focused");
    let Hit::Divider(i) = v.hit(500, 300) else {
        panic!("{:?}", v.hit(500, 300))
    };
    v.start_divider_drag(i);
    let msgs = v.drag_divider(250, 300);
    assert!(
        matches!(&msgs[0], ClientMsg::Model(ModelCmd::SetRatio { tab: 10, path, ratio }) if path.is_empty() && (*ratio - 0.25).abs() < 0.01),
        "{msgs:?}"
    );
    assert!(
        !resizes(&msgs).is_empty(),
        "the panes are resized as the divider moves"
    );
    let rects = v.visible();
    assert!(rects[0].1.w < 300 && rects[1].1.w > 600, "{rects:?}");
}

#[test]
fn cancelling_a_drag_clears_the_selection_anchor() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let t = Instant::now();
    let press = pointer(MouseAction::Press, 20., 0);
    let movement = pointer(MouseAction::Motion, 100., 0);
    let release = pointer(MouseAction::Release, 100., 0);
    assert_eq!(
        v.pane_mouse(1, press, t, true),
        Some(cmd(1, PaneCmd::SetSelection(None)))
    );
    assert!(v.pane_mouse(1, movement, t, true).is_some());
    assert!(v.cancel_drag().is_empty());
    assert_eq!(v.drag_pane(), None);
    assert_eq!(v.panes.get_mut(&1).unwrap().sel.drag((1, 1)), None);
    assert_eq!(v.pane_mouse(1, movement, t, true), None);
    assert_eq!(v.pane_mouse(1, release, t, true), None);
    assert_eq!(
        v.pane_mouse(1, press, t, true),
        Some(cmd(1, PaneCmd::SetSelection(None)))
    );
    v.on_snapshot(snap(11), &ctx());
    assert_eq!(v.drag_pane(), None);
    assert_eq!(v.pane_mouse(3, release, t, true), None);
}

#[test]
fn cancelled_divider_stays_put_and_can_be_grabbed_again() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.start_divider_drag(0);
    assert!(!v.drag_divider(300, 120).is_empty());
    let before = v.visible();
    assert!(v.cancel_drag().is_empty());
    assert!(v.drag_divider(600, 120).is_empty());
    assert_eq!(v.visible(), before);
    v.start_divider_drag(0);
    assert!(!v.drag_divider(600, 120).is_empty());
}

use bratan_proto::{MouseAction, MouseButton, MouseEvent};

fn pointer(action: MouseAction, x: f32, mods: u8) -> MouseEvent {
    MouseEvent {
        action,
        x_px: x,
        y_px: 60.,
        button: (action != MouseAction::Motion).then_some(MouseButton::Left),
        mods: Mods(mods),
    }
}

#[test]
fn scrolling_extends_a_stationary_selection_in_its_original_pane() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let t = Instant::now();
    v.panes.get_mut(&1).unwrap().mouse_tracking = true;
    let press = pointer(MouseAction::Press, 20., Mods::SHIFT | Mods::ALT);
    v.pane_mouse(1, press, t, true);
    assert!(v.selecting());
    let scroll = ScrollTo::Delta(-3);
    let [first, second] = v.scroll_selection(scroll).unwrap();
    assert_eq!(first, cmd(1, PaneCmd::Scroll(scroll)));
    let ClientMsg::Cmd {
        pane: 1,
        cmd: PaneCmd::SetSelection(Some(initial)),
    } = second
    else {
        panic!("missing initial selection");
    };
    assert_eq!(initial.start, initial.end);
    assert!(initial.rectangle);

    let movement = pointer(MouseAction::Motion, 800., 0);
    let range = v.pane_mouse(2, movement, t, true).unwrap();
    assert_eq!(
        v.scroll_selection(ScrollTo::PageDown).unwrap(),
        [cmd(1, PaneCmd::Scroll(ScrollTo::PageDown)), range]
    );
    assert_eq!(
        v.pane_mouse(2, pointer(MouseAction::Release, 800., 0), t, true),
        Some(cmd(1, PaneCmd::CopySelection))
    );
    assert!(!v.selecting());
    assert_eq!(v.scroll_selection(scroll), None);
}

#[test]
fn dragging_beyond_the_grid_scrolls_until_reentry_release_or_cancel() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let t = Instant::now();
    let press = pointer(MouseAction::Press, 100., 0);
    let motion = pointer(MouseAction::Motion, 100., 0);
    let above = MouseEvent {
        y_px: -100.,
        ..motion
    };
    let below = MouseEvent {
        y_px: 700.,
        ..motion
    };
    v.pane_mouse(1, press, t, true);
    let range = v.pane_mouse(1, above, t, true).unwrap();
    let due = v.next_deadline().unwrap();
    assert_eq!(v.auto_scroll_selection(t), None);
    // More motion must not postpone the timer indefinitely.
    v.pane_mouse(1, above, due, true);
    let [scroll, selected] = v.auto_scroll_selection(due).unwrap();
    assert!(
        matches!(scroll, ClientMsg::Cmd { pane: 1, cmd: PaneCmd::Scroll(ScrollTo::Delta(d)) } if d < 0)
    );
    assert_eq!(selected, range);
    let next = v.next_deadline().unwrap();
    assert!(next > due);
    assert!(v.auto_scroll_selection(next).is_some());
    v.pane_mouse(1, motion, next, true);
    assert_eq!(v.next_deadline(), None);
    v.pane_mouse(1, below, next, true);
    let due = v.next_deadline().unwrap();
    let [scroll, _] = v.auto_scroll_selection(due).unwrap();
    assert!(
        matches!(scroll, ClientMsg::Cmd { pane: 1, cmd: PaneCmd::Scroll(ScrollTo::Delta(d)) } if d > 0)
    );
    v.pane_mouse(1, pointer(MouseAction::Release, 100., 0), due, true);
    assert_eq!(v.next_deadline(), None);

    let t = due + Duration::from_secs(2);
    v.pane_mouse(1, press, t, true);
    v.pane_mouse(1, above, t, true);
    assert!(v.next_deadline().is_some());
    v.cancel_drag();
    assert_eq!(v.next_deadline(), None);
    assert_eq!(v.auto_scroll_selection(t + Duration::from_secs(1)), None);
}

#[test]
fn auto_scroll_stops_at_the_limit_of_the_dragged_pane_only() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let t = Instant::now();
    v.pane_mouse(1, pointer(MouseAction::Press, 100., 0), t, false);
    let above = MouseEvent {
        y_px: -1.,
        ..pointer(MouseAction::Motion, 100., 0)
    };
    v.pane_mouse(1, above, t, false);
    let top = bratan_proto::Scrollbar {
        offset: 0,
        len: 20,
        total: 100,
    };
    v.selection_viewport(2, top);
    v.selection_viewport(1, bratan_proto::Scrollbar { offset: 80, ..top });
    assert!(v.next_deadline().is_some());
    v.selection_viewport(1, top);
    assert_eq!(v.next_deadline(), None);
    assert!(v.selecting());
}

#[test]
fn tracked_drag_keeps_its_pane_button_and_modifiers() {
    use MouseAction::{Motion, Press, Release};
    for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
        let mut v = view();
        v.on_snapshot(snap(10), &ctx());
        for pane in v.panes.values_mut() {
            pane.mouse_tracking = true;
        }
        let t = Instant::now();
        let press = MouseEvent {
            button: Some(button),
            ..pointer(Press, 18., Mods::CTRL)
        };
        let release = MouseEvent {
            button: Some(button),
            ..pointer(Release, 800., 0)
        };
        let motion = pointer(Motion, 800., Mods::ALT);
        for (pane, ev) in [(1, press), (2, motion), (2, release)] {
            let Some(ClientMsg::Cmd {
                pane,
                cmd: PaneCmd::Mouse(report),
            }) = v.pane_mouse(pane, ev, t, true)
            else {
                panic!("missing {ev:?}");
            };
            assert_eq!(pane, 1);
            assert_eq!(
                (report.action, report.button, report.mods),
                (ev.action, Some(button), ev.mods)
            );
            assert!(report.x_px >= 0. && report.x_px < f32::from(v.panes[&1].cells.0) * 8.);
            assert!(!v.selecting());
            assert_eq!(v.scroll_selection(ScrollTo::PageUp), None);
        }
        assert_eq!(v.drag_pane(), None);
        assert!(matches!(
            v.pane_mouse(2, motion, t, true),
            Some(ClientMsg::Cmd {
                pane: 2,
                cmd: PaneCmd::Mouse(MouseEvent { button: None, .. })
            })
        ));
        v.pane_mouse(1, press, t, true);
        let cancel = v.cancel_drag();
        assert!(matches!(&cancel[..], [ClientMsg::Cmd { pane: 1,
            cmd: PaneCmd::Mouse(MouseEvent { action: Release, button: Some(b), .. })
        }] if *b == button));
        assert_eq!(v.pane_mouse(2, release, t, true), None);
    }
}

#[test]
fn tracking_does_not_steal_a_shift_selection_or_capture_the_wheel() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.panes.get_mut(&1).unwrap().mouse_tracking = true;
    let t = Instant::now();
    let down = pointer(MouseAction::Press, 100., Mods::SHIFT);
    assert_eq!(
        v.pane_mouse(1, down, t, true),
        Some(cmd(1, PaneCmd::SetSelection(None)))
    );
    assert!(matches!(
        v.pane_mouse(1, pointer(MouseAction::Motion, 150., 0), t, true),
        Some(ClientMsg::Cmd {
            cmd: PaneCmd::SetSelection(Some(_)),
            ..
        })
    ));
    assert_eq!(
        v.pane_mouse(1, pointer(MouseAction::Release, 150., 0), t, true),
        Some(cmd(1, PaneCmd::CopySelection))
    );
    let wheel = MouseEvent {
        button: Some(MouseButton::WheelDown),
        ..pointer(MouseAction::Press, 100., Mods::CTRL | Mods::ALT)
    };
    for pane in [1, 2] {
        assert!(matches!(v.pane_mouse(pane, wheel, t, false),
            Some(ClientMsg::Cmd { cmd: PaneCmd::Mouse(m), .. }) if m.mods == wheel.mods && m.button == wheel.button));
        assert_eq!(v.drag_pane(), None);
    }
}

#[test]
fn copy_on_select_fires_once_per_completed_gesture() {
    for copy in [false, true] {
        let mut v = view();
        v.on_snapshot(snap(10), &ctx());
        let t = Instant::now();
        let press = pointer(MouseAction::Press, 20., 0);
        let release = pointer(MouseAction::Release, 20., 0);
        let expected = copy.then_some(cmd(1, PaneCmd::CopySelection));
        for n in 1..=3 {
            let msg = v.pane_mouse(1, press, t, copy).unwrap();
            assert_eq!(v.selecting(), n == 1);
            match n {
                1 => assert_eq!(msg, cmd(1, PaneCmd::SetSelection(None))),
                2 => assert!(matches!(
                    msg,
                    ClientMsg::Cmd {
                        cmd: PaneCmd::SelectWord { .. },
                        ..
                    }
                )),
                _ => assert!(matches!(
                    msg,
                    ClientMsg::Cmd {
                        cmd: PaneCmd::SelectLine { .. },
                        ..
                    }
                )),
            }
            assert_eq!(
                v.pane_mouse(1, release, t, copy),
                if n == 1 { None } else { expected.clone() }
            );
            assert_eq!(v.pane_mouse(1, release, t, copy), None);
        }
        for mods in [0, Mods::ALT] {
            let press = pointer(MouseAction::Press, 100. + f32::from(mods) * 10., mods);
            v.pane_mouse(1, press, t, copy);
            let motion = pointer(MouseAction::Motion, 800., 0);
            let msg = v.pane_mouse(2, motion, t, copy);
            assert!(
                matches!(msg, Some(ClientMsg::Cmd { pane: 1, cmd: PaneCmd::SetSelection(Some(r)) })
                if r.rectangle == (mods == Mods::ALT) && r.end.0 == v.panes[&1].cells.0 - 1)
            );
            assert_eq!(v.pane_mouse(2, release, t, copy), expected);
        }
    }
}

#[test]
fn dragging_a_nested_split_sends_the_ratio_drawn_on_screen() {
    let mut v = view();
    let mut g = geom();
    g.client.0 = 120;
    v.set_geometry(g);
    let mut s = snap(10);
    s.tabs[0].root = split(Axis::Horizontal, s.tabs[0].root.clone(), leaf(4));
    s.panes.push(meta(4, None, "cmd", None));
    v.on_snapshot(s, &ctx());
    v.start_divider_drag(0);
    let msgs = v.drag_divider(-20, 100);
    assert_eq!(
        msgs[0],
        ClientMsg::Model(ModelCmd::SetRatio {
            tab: 10,
            path: vec![],
            ratio: 41.0 / 119.0,
        })
    );
    assert_eq!(v.dividers()[0].line.x, 41);
    assert_eq!(
        v.visible().iter().map(|(_, r)| r.w).collect::<Vec<_>>(),
        [20, 20, 78]
    );
}

#[test]
fn clean_exit_closes_the_pane_failed_exit_stays() {
    use bratan_client::view::ExitOut;
    use bratan_config::CloseOnExit;
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let close = |p| ExitOut::ClosePane(vec![ClientMsg::Model(ModelCmd::ClosePane(p))]);
    assert_eq!(v.on_exit(1, 0, CloseOnExit::Clean), close(1));
    assert_eq!(
        v.on_exit(1, 1, CloseOnExit::Clean),
        ExitOut::Keep,
        "a failure stays visible"
    );
    assert_eq!(v.on_exit(1, 1, CloseOnExit::Always), close(1));
    assert_eq!(v.on_exit(1, 0, CloseOnExit::Never), ExitOut::Keep);
}

#[test]
fn clean_exit_of_the_windows_last_pane_closes_the_window() {
    use bratan_client::view::ExitOut;
    use bratan_config::CloseOnExit;
    let mut v = view();
    let mut s = snap(11);
    s.workspaces[0].tabs = vec![11];
    s.tabs.retain(|t| t.id == 11);
    v.on_snapshot(s, &ctx());
    assert_eq!(
        v.on_exit(3, 0, CloseOnExit::Clean),
        ExitOut::CloseWindow(vec![ClientMsg::Model(ModelCmd::ClosePane(3))])
    );
}

#[test]
fn a_free_workspace_has_no_window_and_is_not_ours_or_the_quick_one() {
    let mut v = view(); // shows workspace 1
    let mut s = three_workspaces(); // 1 (ours), web (2), infra (3), both detached
    v.on_snapshot(s.clone(), &ctx());
    assert!(v.has_free_workspace());
    s.workspaces[1].attached = true;
    s.workspaces[2].quick = true;
    v.on_snapshot(s, &ctx());
    assert!(
        !v.has_free_workspace(),
        "web has a window, infra is the quick workspace"
    );
}

#[test]
fn hover_tracks_grabbed_tab_until_release() {
    use bratan_client::chrome::Hit;
    let mut window = view();
    window.on_snapshot(snap(10), &ctx());
    let (slots, _) = window.tab_layout();
    let first = slots[0].1;
    let second = slots[1].1;
    let row = first.y + first.h / 2;
    window.hover_at(first.x + 5, row);
    window.grab_tab(10, first.x + 5);
    window.drag_tab(second.x - 10, row);
    assert_eq!(window.hovered(), Some(&Hit::Tab(10)));
    window.drop_tab();
    assert_eq!(window.hovered(), Some(&window.hit(second.x - 10, row)));
}

#[test]
fn dragging_a_tab_over_another_reorders_once() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let (tabs, _) = v.tab_layout();
    let over_second = tabs[1].1.x + tabs[1].1.w / 2;
    let y = tabs[0].1.y + 3;
    v.start_tab_drag(10);
    assert!(
        v.drag_tab(tabs[0].1.x + 3, y).is_empty(),
        "still over its own slot"
    );
    assert_eq!(
        v.drag_tab(over_second, y),
        vec![ClientMsg::Model(ModelCmd::MoveTab {
            tab: 10,
            to: 1,
            index: Some(1)
        })]
    );
    assert!(
        v.drag_tab(over_second + 2, y).is_empty(),
        "the move is shown at once, so it is not sent again"
    );
    assert_eq!(
        v.tab_layout().0.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
        vec![11, 10]
    );
    assert!(
        v.drop_tab().is_empty(),
        "a reorder is already sent; release adds nothing"
    );
    assert!(v.drag_tab(0, y).is_empty(), "no drag after release");
}

#[test]
fn tab_profile_follows_focused_split_and_snapshot() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(v.tab_profile(10), Some("cmd"));
    assert_eq!(v.tab_profile(11), Some("pwsh"));
    v.focus_local(1);
    assert_eq!(v.tab_profile(10), Some("pwsh"));
    v.on_snapshot(snap(11), &ctx());
    assert_eq!(v.tab_profile(10), Some("cmd"));
    assert_eq!(v.tab_profile(99), None);
}

#[test]
fn unread_bells_require_a_presented_terminal_in_the_foreground() {
    use bratan_client::settings::{RowState, SettingsView, Sources};
    use bratan_config::edit::Origin;
    let mut v = view();
    let mut s = snap(11);
    s.panes[0].unread = true;
    v.on_snapshot(s.clone(), &ctx());
    assert!(v.tab_unread(10));
    assert!(!v.tab_unread(11));
    assert_eq!(v.presented_tab(true), None);
    v.select_local(10);
    assert_eq!(v.presented_tab(false), None);
    assert_eq!(v.presented_tab(true), Some(ClientMsg::TabSeen(10)));
    let rows = bratan_config::settings::all()
        .iter()
        .map(|_| RowState {
            origin: Origin::Default,
            warning: None,
        })
        .collect();
    v.open_settings(SettingsView::new(Sources::default(), rows));
    assert_eq!(v.presented_tab(true), None);
    v.hide_settings();
    assert_eq!(v.presented_tab(true), Some(ClientMsg::TabSeen(10)));
    s.panes[0].unread = false;
    v.on_snapshot(s, &ctx());
    assert!(!v.tab_unread(10));
    assert_eq!(v.presented_tab(true), None);
}

#[test]
fn changing_tab_width_moves_the_close_targets() {
    use bratan_client::chrome::{close_rect, sizes_with_tab_width};
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let mut g = geom();
    for width in [80, 200, 350] {
        g.chrome = sizes_with_tab_width(96, width);
        g.bar_h = g.chrome.bar_h;
        v.set_geometry(g);
        for (id, r) in v.tab_layout().0 {
            assert_eq!(r.w, i32::from(width));
            let close = close_rect(r, &g.chrome);
            assert_eq!(v.hit(close.x - 1, 16), Hit::Tab(id));
            assert_eq!(v.hit(close.x, 16), Hit::TabClose(id));
        }
    }
}

fn many_tabs(active: TabId) -> ModelSnapshot {
    let mut s = snap(active);
    for id in 12..30 {
        s.workspaces[0].tabs.push(id);
        s.tabs.push(tab(id, leaf(id), id));
        s.panes.push(meta(id, None, "cmd", None));
    }
    s
}

#[test]
fn wheel_reaches_hidden_tabs_and_keeps_hits_and_context_actions_aligned() {
    use bratan_client::chrome::close_rect;
    let mut v = view();
    let c = ctx();
    v.on_snapshot(many_tabs(10), &c);
    let (initial, plus) = v.tab_layout();
    assert_eq!(initial.len(), 8);
    assert!(!v.scroll_tabs(-1));
    v.hover_at(30, 16);
    assert!(v.scroll_tabs(1));
    assert_eq!(v.hovered(), Some(&Hit::Tab(11)));
    assert!(v.scroll_tabs(100));
    assert!(!v.scroll_tabs(1));
    v.on_snapshot(many_tabs(10), &c);
    assert_eq!(v.active_tab().unwrap().id, 10);
    assert_eq!(v.tab_layout().0.last().unwrap().0, 29);
    assert_eq!(v.tab_layout().1, plus);
    assert_eq!(v.hit(plus.x + 1, 16), Hit::NewTab);
    for (id, r) in v.tab_layout().0 {
        assert!(r.w >= v.geometry().chrome.tab_min);
        assert_eq!(v.hit(r.x + r.w / 2, 16), Hit::Tab(id));
        let close = close_rect(r, &v.geometry().chrome);
        assert_eq!(v.hit(close.x + 1, 16), Hit::TabClose(id));
    }
    assert_eq!(
        v.tab_click(29),
        vec![ClientMsg::Model(ModelCmd::SelectTab(29))]
    );
    right_click_tab(&mut v, 29, &c);
    assert_eq!(
        click_tab_menu(&mut v, "Close Tab", &c).ui,
        Some(Ui::CloseTab(29))
    );
    assert!(v.scroll_tabs(-100));
    assert_eq!(v.tab_layout().0, initial);
}

#[test]
fn selecting_resizing_and_closing_tabs_reveal_the_active_slot() {
    let mut v = view();
    let c = ctx();
    v.on_snapshot(snap(10), &c);
    v.on_snapshot(many_tabs(29), &c);
    assert_eq!(v.tab_layout().0.last().unwrap().0, 29);
    let mut g = geom();
    g.client.0 = 400;
    v.set_geometry(g);
    assert_eq!(v.tab_layout().0.len(), 3);
    assert_eq!(v.tab_layout().0.last().unwrap().0, 29);
    v.select_local(12);
    assert_eq!(v.tab_layout().0[0].0, 12);
    v.on_snapshot(many_tabs(29), &c);
    let mut s = many_tabs(28);
    s.workspaces[0].tabs.pop();
    s.tabs.pop();
    s.panes.pop();
    v.on_snapshot(s, &c);
    let (id, r) = *v.tab_layout().0.last().unwrap();
    assert_eq!(id, 28);
    assert_eq!(v.hit(r.x + 10, 16), Hit::Tab(28));
    let x = bratan_client::chrome::close_rect(r, &g.chrome).x;
    assert_eq!(v.hit(x, 16), Hit::TabClose(28));
    g.client.0 = 3000;
    v.set_geometry(g);
    assert_eq!(v.tab_layout().0.len(), 19);
    assert_eq!(v.tab_layout().0[0].0, 10);
    assert!(!v.scroll_tabs(1));
}

#[test]
fn scrolled_settings_and_drag_reorder_use_absolute_tab_positions() {
    use bratan_client::settings::{SettingsView, Sources};
    let mut v = view();
    v.on_snapshot(many_tabs(10), &ctx());
    v.open_settings(SettingsView::new(Sources::default(), vec![]));
    let r = v.settings_tab_rect().unwrap();
    assert_eq!(v.hit(r.x + 10, 16), Hit::SettingsTab);
    v.hide_settings();
    assert!(v.settings_tab_rect().is_none());
    assert_eq!(v.tab_layout().0[0].0, 10);
    v.show_settings();
    assert_eq!(v.settings_tab_rect(), Some(r));
    v.close_settings();
    v.scroll_tabs(100);
    let slots = v.tab_layout().0;
    v.grab_tab(29, slots[7].1.x + 10);
    assert_eq!(
        v.drag_tab(slots[6].1.x + 10, 16),
        vec![ClientMsg::Model(ModelCmd::MoveTab {
            tab: 29,
            to: 1,
            index: Some(18)
        })]
    );
    v.drop_tab();
    assert_eq!(v.hit(slots[6].1.x + 10, 16), Hit::Tab(29));
}

#[test]
fn tabs_leave_room_for_caption_buttons() {
    // The reserve comes with the geometry the window is created with, not a later resize.
    let mut v = WindowView::new(
        Geometry {
            caption_w: 138,
            ..geom()
        },
        Duration::from_millis(500),
    );
    v.set_workspace(1);
    v.on_snapshot(snap(10), &ctx());
    let (tabs, plus) = v.tab_layout();
    assert!(plus.x + plus.w <= 1000 - 138, "{plus:?}");
    assert!(tabs.iter().all(|(_, r)| r.x + r.w <= 1000 - 138));
    assert_ne!(
        v.hit(1000 - 10, 5),
        Hit::NewTab,
        "the caption area is not a tab target"
    );
}

#[test]
fn palette_and_window_actions_are_ui_requests() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(
        v.action(Action::CommandPalette, &ctx()).ui,
        Some(Ui::Palette)
    );
    assert_eq!(
        v.action(Action::WorkspacePicker, &ctx()).ui,
        Some(Ui::Picker)
    );
    assert_eq!(v.action(Action::NewWindow, &ctx()).ui, Some(Ui::NewWindow));
}

// ---- Task 9: sidebar and workspace switching ----

use bratan_config::WorkspaceDef;
use std::time::Instant;

fn ws(id: WorkspaceId, name: &str, attached: bool) -> Workspace {
    Workspace {
        id,
        name: name.into(),
        root_dir: None,
        color: 0x3366cc,
        tabs: vec![],
        active_tab: None,
        profile: "pwsh".into(),
        attached,
        last_used: id,
        quick: false,
    }
}

/// `snap(10)` plus workspaces 2 and 3 (both empty, detached).
fn three_workspaces() -> ModelSnapshot {
    let mut s = snap(10);
    s.workspaces.push(ws(2, "web", false));
    s.workspaces.push(ws(3, "infra", false));
    s
}

fn with_sidebar() -> WindowView {
    let mut v = view();
    v.set_sidebar(true, 24);
    v
}

#[test]
fn toggle_sidebar_changes_regions() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    assert_eq!(
        v.regions().sidebar,
        Some(Rect {
            x: 0,
            y: 0,
            w: 192,
            h: 600
        })
    );
    assert_eq!(v.regions().content.x, 192);
    let docked_cols = v.visible()[0].1.w;
    let out = v.action(Action::ToggleSidebar, &ctx());
    assert_eq!(v.regions().sidebar, None);
    assert_eq!(v.regions().content.x, 0);
    assert!(v.visible()[0].1.w > docked_cols);
    assert!(
        !resizes(&out.msgs).is_empty(),
        "panes grow into the freed space"
    );
    v.action(Action::ToggleSidebar, &ctx());
    assert!(v.regions().sidebar.is_some());
}

#[test]
fn hover_strip_reveals_after_grace_and_hides_after_300ms() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    v.action(Action::ToggleSidebar, &ctx());
    let t0 = Instant::now();
    assert!(v.floating_sidebar().is_none());
    v.pointer_moved(3, 100, t0);
    assert_eq!(
        v.floating_sidebar(),
        Some(Rect {
            x: 0,
            y: 0,
            w: 192,
            h: 600
        })
    );
    assert_eq!(
        v.regions().content.x,
        0,
        "revealing floats over the panes, it does not resize them"
    );
    v.pointer_moved(100, 100, t0 + Duration::from_millis(100));
    assert!(
        v.floating_sidebar().is_some(),
        "inside the sidebar it stays"
    );
    v.pointer_moved(600, 100, t0 + Duration::from_millis(200));
    assert!(
        !v.tick(t0 + Duration::from_millis(300)),
        "300 ms grace not over yet"
    );
    assert!(v.floating_sidebar().is_some());
    assert!(v.next_deadline().is_some());
    assert!(v.tick(t0 + Duration::from_millis(520)));
    assert!(v.floating_sidebar().is_none());
    v.pointer_moved(3, 100, t0 + Duration::from_secs(1));
    v.pointer_left(t0 + Duration::from_secs(1));
    assert!(
        v.tick(t0 + Duration::from_millis(1400)),
        "leaving the window starts the grace too"
    );
    assert!(v.floating_sidebar().is_none());
}

#[test]
fn left_resize_edge_reveals_and_hands_off_to_the_floating_sidebar() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    let now = Instant::now();
    let content = v.regions().content;
    assert!(v.set_left_edge_hover(true, now));
    // A delayed WM_MOUSELEAVE from the client must not dismiss the edge hover.
    v.pointer_left(now);
    assert!(!v.tick(now + Duration::from_millis(400)));
    assert!(v.floating_sidebar().is_some());
    assert_eq!(v.regions().content, content);

    let inside = now + Duration::from_millis(500);
    v.pointer_moved(50, 100, inside);
    v.set_left_edge_hover(false, inside);
    assert!(!v.tick(inside + Duration::from_millis(400)));
    assert!(v.floating_sidebar().is_some());
    v.pointer_moved(600, 100, inside + Duration::from_millis(500));
    assert!(v.tick(inside + Duration::from_millis(800)));
    assert!(v.floating_sidebar().is_none());
}

#[test]
fn leaving_the_resize_edge_starts_grace_and_reentry_cancels_it() {
    let mut v = view();
    let now = Instant::now();
    v.pointer_left(now);
    assert!(v.set_left_edge_hover(true, now));
    v.set_left_edge_hover(false, now);
    assert_eq!(v.next_deadline(), Some(now + Duration::from_millis(300)));
    assert!(!v.set_left_edge_hover(true, now + Duration::from_millis(200)));
    assert_eq!(v.next_deadline(), None);
    v.set_left_edge_hover(false, now + Duration::from_millis(400));
    assert!(v.tick(now + Duration::from_millis(700)));
    assert!(v.floating_sidebar().is_none());

    v.set_sidebar(true, 24);
    assert!(!v.set_left_edge_hover(true, now));
    assert!(v.floating_sidebar().is_none());
}

#[test]
fn clicking_workspace_sends_attach_window() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    let (rows, _) = v.workspace_rects();
    assert_eq!(
        rows.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    let r2 = rows[1].1;
    assert_eq!(v.hit(r2.x + 5, r2.y + 5), Hit::Workspace(2));
    assert_eq!(
        v.workspace_click(2),
        vec![ClientMsg::AttachWindow { workspace: Some(2) }]
    );
    assert!(v.workspace_click(1).is_empty(), "already showing it");
}

#[test]
fn next_previous_workspace_wrap() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    let attach = |id| {
        vec![ClientMsg::AttachWindow {
            workspace: Some(id),
        }]
    };
    assert_eq!(v.action(Action::NextWorkspace, &ctx()).msgs, attach(2));
    assert_eq!(v.action(Action::PreviousWorkspace, &ctx()).msgs, attach(3));
}

#[test]
fn taking_a_scrolled_workspace_leaves_only_settings_until_the_next_snapshot() {
    use bratan_client::settings::{SettingsView, Sources};
    let c = ctx();
    for active in [true, false] {
        let mut v = view();
        let mut g = geom();
        g.client.0 = 600;
        v.set_geometry(g);
        let mut s = many_tabs(21);
        s.workspaces[0].tabs.truncate(12);
        s.tabs.truncate(12);
        s.panes.retain(|p| p.id <= 21);
        v.on_snapshot(s.clone(), &c);
        v.open_settings(SettingsView::new(Sources::default(), vec![]));
        if !active {
            v.hide_settings();
        }
        assert_eq!(v.bar_slots().0.len(), 4);
        assert_ne!(v.tab_layout().0[0].0, 10);
        v.on_workspace_taken(1);
        for _ in 0..2 {
            let slots = v.bar_slots().0;
            assert_eq!(slots.len(), 1);
            assert_eq!(slots[0].0, None);
            v.on_snapshot(s.clone(), &c);
        }
        v.set_workspace(1);
        v.on_snapshot(s, &c);
        assert_eq!(v.bar_slots().0.len(), 4);
        assert_eq!(v.settings().is_some(), active);
    }
}

#[test]
fn workspace_taken_attaches_another_without_closing_window() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    assert!(v.on_workspace_taken(9).is_empty(), "not our workspace");
    assert_eq!(v.workspace(), Some(1));
    assert_eq!(
        v.on_workspace_taken(1),
        vec![ClientMsg::AttachWindow { workspace: None }]
    );
    assert_eq!(v.workspace(), None);
    assert!(
        v.visible().is_empty(),
        "nothing is drawn for a workspace we no longer hold"
    );
}

#[test]
fn new_workspace_waits_for_window_attached_instead_of_guessing_from_snapshots() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    let out = v.action(Action::NewWorkspace, &ctx());
    let [
        ClientMsg::Model(ModelCmd::NewWorkspace {
            attach: true,
            name,
            root_dir,
            profile,
            layout,
            ..
        }),
    ] = out.msgs.as_slice()
    else {
        panic!("{out:?}")
    };
    assert_eq!(
        (
            name.as_deref(),
            root_dir.as_deref(),
            profile.as_str(),
            layout.as_str()
        ),
        (None, None, "pwsh", "single")
    );
    let mut s = three_workspaces();
    s.workspaces.push(ws(4, "someone else's", true));
    let no_attach = |msgs: Vec<ClientMsg>| {
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m, ClientMsg::AttachWindow { .. })),
            "{msgs:?}"
        );
    };
    no_attach(v.on_snapshot(s.clone(), &ctx()));
    assert_eq!(v.workspace(), Some(1));
    v.set_workspace(5);
    s.workspaces.push(ws(5, "Workspace 5", true));
    no_attach(v.on_snapshot(s, &ctx()));
    assert_eq!(v.workspace(), Some(5));

    v.action(Action::NewWorkspace, &ctx());
    v.on_reconnect();
    v.set_workspace(1);
    let mut s = three_workspaces();
    s.workspaces.push(ws(6, "unrelated", true));
    no_attach(v.on_snapshot(s, &ctx()));
    assert_eq!(v.workspace(), Some(1));
}

#[test]
fn configured_workspaces_missing_from_snapshot_are_created_once() {
    let mut c = ctx();
    c.config.workspaces = vec![
        WorkspaceDef {
            name: "api".into(),
            dir: Some("C:/src".into()),
            layout: "cols".into(),
        },
        WorkspaceDef {
            name: "web".into(),
            dir: None,
            layout: "single".into(),
        },
    ];
    let mut v = view();
    let msgs = v.on_snapshot(three_workspaces(), &c); // "web" exists already
    let made: Vec<_> = msgs
        .iter()
        .filter_map(|m| match m {
            ClientMsg::Model(ModelCmd::NewWorkspace {
                attach: false,
                name,
                root_dir,
                layout,
                spawn,
                ..
            }) => Some((
                name.clone(),
                root_dir.clone(),
                layout.clone(),
                spawn.cwd.clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        made,
        vec![(
            Some("api".to_string()),
            Some("C:/src".to_string()),
            "cols".to_string(),
            Some("C:/src".to_string())
        )]
    );
    let again = v.on_snapshot(three_workspaces(), &c);
    assert!(
        !again
            .iter()
            .any(|m| matches!(m, ClientMsg::Model(ModelCmd::NewWorkspace { .. }))),
        "created once per window"
    );
    assert_eq!(v.workspace(), Some(1));

    // The same definition explicitly picked by the user should switch windows.
    v.open_palette(Mode::Picker, &c);
    type_all(&mut v, "api");
    let out = v.palette_key(&key(KeyCode::Enter), &c).unwrap();
    assert!(matches!(
        out.msgs.as_slice(),
        [ClientMsg::Model(ModelCmd::NewWorkspace {
            attach: true, name: Some(name), ..
        })] if name == "api"
    ));
}

#[test]
fn close_workspace_asks_when_shells_run() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    let out = v.action(Action::CloseWorkspace, &ctx());
    assert!(out.msgs.is_empty());
    assert_eq!(out.confirm_close_workspace, Some(1));
    assert_eq!(
        v.close_workspace(1),
        vec![ClientMsg::Model(ModelCmd::CloseWorkspace(1))]
    );
}

#[test]
fn sidebar_rows_list_workspaces() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    let rows = v.sidebar_rows();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| !r.attention), "no agents, no dots");
    assert!(rows[0].current && !rows[1].current);
    assert_eq!(rows[1].name, "web");
}

// ---- Move tab by drag (into the sidebar) ----

use bratan_client::view::TabDrop;

fn mv(tab: TabId, to: WorkspaceId, index: Option<usize>) -> Vec<ClientMsg> {
    vec![ClientMsg::Model(ModelCmd::MoveTab { tab, to, index })]
}

fn mid(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn row(v: &WindowView, id: WorkspaceId) -> (i32, i32) {
    mid(v
        .workspace_rects()
        .0
        .into_iter()
        .find(|(w, _)| *w == id)
        .unwrap()
        .1)
}

fn tab_row(v: &WindowView, id: TabId) -> (i32, i32) {
    mid(v
        .sidebar_tab_rects()
        .into_iter()
        .find(|(t, _)| *t == id)
        .unwrap()
        .1)
}

/// `three_workspaces` with tab 12 = [4] in workspace 2.
fn with_tab_in_web() -> ModelSnapshot {
    let mut s = three_workspaces();
    s.workspaces[1].tabs = vec![12];
    s.workspaces[1].active_tab = Some(12);
    s.tabs.push(Tab {
        workspace: 2,
        ..tab(12, leaf(4), 4)
    });
    s.panes.push(meta(4, None, "pwsh", None));
    s
}

#[test]
fn dragging_a_tab_onto_a_workspace_row_moves_it_there() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    let (tabs, _) = v.tab_layout();
    let bar_y = tabs[0].1.y + 3;
    v.start_tab_drag(10);
    assert_eq!(
        v.drag_tab(tabs[1].1.x + tabs[1].1.w / 2, bar_y),
        mv(10, 1, Some(1)),
        "over the bar it reorders"
    );
    let (x, y) = row(&v, 2);
    assert_eq!(
        v.drag_tab(x, y),
        mv(10, 1, Some(0)),
        "over the sidebar the reorder is undone"
    );
    assert_eq!(v.tab_drop(), Some((TabDrop::Workspace(2), true)));
    assert_eq!(
        v.drop_tab(),
        mv(10, 2, None),
        "a workspace row takes it at the end"
    );
    assert!(!v.dragging_tab());
}

#[test]
fn dropping_on_a_sidebar_tab_row_inserts_before_that_tab() {
    let mut v = with_sidebar();
    v.on_snapshot(with_tab_in_web(), &ctx());
    v.start_tab_drag(10);
    let (x, y) = tab_row(&v, 12);
    assert!(v.drag_tab(x, y).is_empty());
    assert_eq!(v.tab_drop(), Some((TabDrop::Before(12), true)));
    assert_eq!(v.drop_tab(), mv(10, 2, Some(0)));
}

#[test]
fn a_sidebar_tab_of_this_workspace_can_be_dragged_and_reordered() {
    let mut v = with_sidebar();
    v.on_snapshot(with_tab_in_web(), &ctx());
    v.start_sidebar_tab_drag(12);
    assert!(
        !v.dragging_tab(),
        "another workspace's tab is not this window's to move"
    );
    v.start_sidebar_tab_drag(11);
    let (x, y) = tab_row(&v, 10);
    v.drag_tab(x, y);
    assert_eq!(v.drop_tab(), mv(11, 1, Some(0)));
}

#[test]
fn refused_rows_take_no_drop() {
    let mut v = with_sidebar();
    let mut s = with_tab_in_web();
    s.workspaces[1].attached = true; // another window shows "web"
    s.workspaces[2].quick = true;
    v.on_snapshot(s, &ctx());
    v.start_tab_drag(10);
    for (target, (x, y)) in [
        (TabDrop::Workspace(2), row(&v, 2)),
        (TabDrop::Before(12), tab_row(&v, 12)),
        (TabDrop::Workspace(3), row(&v, 3)),
    ] {
        v.drag_tab(x, y);
        assert_eq!(v.tab_drop(), Some((target, false)));
    }
    assert!(v.drop_tab().is_empty());

    // The source's own row, when the dragged tab is its only one.
    let mut s = three_workspaces();
    s.workspaces[0].tabs = vec![11];
    s.tabs.retain(|t| t.id == 11);
    v.on_snapshot(s, &ctx());
    v.start_tab_drag(11);
    let (x, y) = row(&v, 1);
    v.drag_tab(x, y);
    assert_eq!(v.tab_drop(), Some((TabDrop::Workspace(1), false)));
    let (x, y) = row(&v, 2);
    v.drag_tab(x, y);
    assert_eq!(
        v.tab_drop(),
        Some((TabDrop::Workspace(2), true)),
        "its last tab may still go elsewhere"
    );
}

#[test]
fn escape_cancels_a_tab_drag_and_restores_the_order() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    let (tabs, _) = v.tab_layout();
    v.start_tab_drag(10);
    v.drag_tab(tabs[1].1.x + tabs[1].1.w / 2, tabs[1].1.y + 3);
    assert_eq!(v.cancel_drag(), mv(10, 1, Some(0)));
    assert!(!v.dragging_tab());
    assert!(v.drop_tab().is_empty());
}

#[test]
fn releasing_off_any_target_moves_nothing() {
    let mut v = with_sidebar();
    v.on_snapshot(three_workspaces(), &ctx());
    v.start_tab_drag(10);
    let (_, new_ws) = v.workspace_rects();
    v.drag_tab(new_ws.x + 4, new_ws.y + new_ws.h + 40);
    assert_eq!(v.tab_drop(), None);
    assert!(v.drop_tab().is_empty());
}

// ---- Task 10: command palette and workspace picker in the view ----

use bratan_client::palette::Mode;

fn key_text(code: KeyCode, text: &str) -> KeyEvent {
    KeyEvent {
        code,
        mods: Mods(0),
        text: Some(text.into()),
        action: KeyAction::Press,
        composing: false,
        unshifted: None,
        win32: None,
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        mods: Mods(0),
        text: None,
        action: KeyAction::Press,
        composing: false,
        unshifted: None,
        win32: None,
    }
}

fn type_all(v: &mut WindowView, s: &str) {
    for ch in s.chars() {
        let out = v.palette_key(&key_text(KeyCode::KeyA, &ch.to_string()), &ctx());
        assert!(out.is_some(), "the open palette takes every key");
    }
}

#[test]
fn palette_opens_filters_and_runs_an_action() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert!(
        v.palette().is_none() && v.palette_key(&key(KeyCode::Enter), &ctx()).is_none(),
        "closed: keys are not consumed"
    );
    v.open_palette(Mode::Palette, &ctx());
    type_all(&mut v, "new tab");
    let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
    assert!(v.palette().is_none(), "accepting closes it");
    assert_eq!(
        out,
        bratan_client::view::Out {
            app: Some(Action::NewTab),
            ..Default::default()
        }
    );
}

#[test]
fn rename_starts_from_the_current_name_and_sends_the_new_one() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.action(Action::RenameWorkspace, &ctx());
    assert_eq!(v.palette().unwrap().query, "w");
    v.palette_key(&key(KeyCode::Backspace), &ctx());
    type_all(&mut v, " api ");
    let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
    assert!(v.palette().is_none());
    assert_eq!(
        out.msgs,
        vec![ClientMsg::Model(ModelCmd::RenameWorkspace(1, "api".into()))],
        "trimmed"
    );
    for typed in ["", "   "] {
        v.open_rename(1);
        v.palette_key(&key(KeyCode::Backspace), &ctx());
        type_all(&mut v, typed);
        assert!(
            v.palette_key(&key(KeyCode::Enter), &ctx())
                .unwrap()
                .msgs
                .is_empty(),
            "blank {typed:?} keeps the name"
        );
    }
    v.open_rename(1);
    assert!(
        v.palette_key(&key(KeyCode::Enter), &ctx())
            .unwrap()
            .msgs
            .is_empty(),
        "unchanged sends nothing"
    );
}

#[test]
fn a_double_click_on_one_workspace_row_is_a_double_click() {
    use std::time::Instant;
    let mut v = view();
    let t = Instant::now();
    assert!(!v.workspace_double_click(2, t));
    assert!(v.workspace_double_click(2, t + Duration::from_millis(100)));
    assert!(
        !v.workspace_double_click(2, t + Duration::from_millis(200)),
        "a third press starts over"
    );
    assert!(
        !v.workspace_double_click(3, t + Duration::from_millis(250)),
        "another row"
    );
    assert!(
        !v.workspace_double_click(3, t + Duration::from_secs(2)),
        "too slow"
    );
}

#[test]
fn palette_hands_every_action_to_the_app() {
    // The app runs the ones that need its fonts, clipboard and config, and passes the rest to the view,
    // so no list of app-level actions has to be kept in step here.
    for (query, action) in [
        ("reset font", Action::ResetFontSize),
        ("copy", Action::Copy),
        ("reload config", Action::ReloadConfig),
        ("equalize", Action::EqualizeSplits),
    ] {
        let mut v = view();
        v.on_snapshot(snap(10), &ctx());
        v.open_palette(Mode::Palette, &ctx());
        type_all(&mut v, query);
        let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
        assert_eq!((out.app, out.msgs), (Some(action), vec![]), "{query}");
    }
}

#[test]
fn escape_closes_and_returns_focus() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.open_palette(Mode::Palette, &ctx());
    type_all(&mut v, "sp");
    let out = v.palette_key(&key(KeyCode::Escape), &ctx()).unwrap();
    assert!(out.msgs.is_empty() && v.palette().is_none());
    assert!(
        v.palette_key(&key_text(KeyCode::KeyA, "a"), &ctx())
            .is_none(),
        "keys reach the pane again"
    );
    assert_eq!(
        v.input(PaneCmd::Text("a".into())),
        Some(cmd(2, PaneCmd::Text("a".into())))
    );
}

#[test]
fn palette_arrows_and_backspace() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.open_palette(Mode::Palette, &ctx());
    v.palette_key(&key(KeyCode::ArrowDown), &ctx());
    v.palette_key(&key(KeyCode::ArrowDown), &ctx());
    assert_eq!(v.palette().unwrap().selected, 2);
    v.palette_key(&key(KeyCode::ArrowUp), &ctx());
    assert_eq!(v.palette().unwrap().selected, 1);
    type_all(&mut v, "xy");
    v.palette_key(&key(KeyCode::Backspace), &ctx());
    assert_eq!(v.palette().unwrap().query, "x");
    let ctrl_a = KeyEvent {
        mods: Mods(Mods::CTRL),
        ..key_text(KeyCode::KeyA, "a")
    };
    v.palette_key(&ctrl_a, &ctx());
    assert_eq!(
        v.palette().unwrap().query,
        "x",
        "chords are not typed into the query"
    );
}

#[test]
fn picker_attaches_a_workspace_or_creates_one_for_a_directory() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    v.open_palette(Mode::Picker, &ctx());
    type_all(&mut v, "web");
    let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
    assert_eq!(
        out.msgs,
        vec![ClientMsg::AttachWindow { workspace: Some(2) }]
    );

    let mut s = three_workspaces();
    s.panes[0].cwd = Some(r"C:\src\newproj".into());
    v.on_snapshot(s, &ctx());
    v.open_palette(Mode::Picker, &ctx());
    type_all(&mut v, "newproj");
    let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
    let [
        ClientMsg::Model(ModelCmd::NewWorkspace {
            attach: true,
            name,
            root_dir,
            spawn,
            ..
        }),
    ] = out.msgs.as_slice()
    else {
        panic!("{out:?}")
    };
    assert_eq!(
        (name.as_deref(), root_dir.as_deref(), spawn.cwd.as_deref()),
        (
            Some("newproj"),
            Some(r"C:\src\newproj"),
            Some(r"C:\src\newproj")
        )
    );
}

#[test]
fn move_tab_mode_moves_the_active_tab() {
    let mut v = view();
    v.on_snapshot(three_workspaces(), &ctx());
    let out = v.action(Action::MoveTabToWorkspace, &ctx());
    assert_eq!(out.ui, Some(Ui::MoveTab));
    v.open_palette(Mode::MoveTab, &ctx());
    assert_eq!(
        v.palette().unwrap().visible().len(),
        2,
        "every workspace but this one"
    );
    type_all(&mut v, "infra");
    let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
    assert_eq!(
        out.msgs,
        vec![ClientMsg::Model(ModelCmd::MoveTab {
            tab: 10,
            to: 3,
            index: None
        })]
    );
}

// ---- M4 Task 5: agents in the window ----

fn agent(state: AgentState, attention: bool, since: u64) -> Option<AgentInfo> {
    Some(AgentInfo {
        harness: "claude".into(),
        name: "Claude Code".into(),
        icon: '*',
        state,
        attention,
        message: format!("m{since}"),
        since,
    })
}

/// Workspace 1 (tabs 10 = [1|2], 11 = [3]) plus workspace 2 with tab 20 = [4], panes carrying agents.
fn agents_snap(a: [Option<AgentInfo>; 4]) -> ModelSnapshot {
    let mut s = snap(10);
    s.workspaces.push(Workspace {
        tabs: vec![20],
        active_tab: Some(20),
        ..ws(2, "web", false)
    });
    s.tabs.push(Tab {
        id: 20,
        workspace: 2,
        title_override: None,
        root: leaf(4),
        focused: 4,
        zoomed: None,
    });
    s.panes.push(meta(4, None, "pwsh", None));
    for (p, info) in s.panes.iter_mut().zip(a) {
        p.agent = info;
    }
    s
}

#[test]
fn attention_dots_match_badges_in_all_mixed_layout_states() {
    use bratan_client::motion::Dot;
    use bratan_server::model::Model;
    use std::collections::HashSet;

    fn check(v: &WindowView) {
        let mut expected = HashSet::new();
        for t in &v.snapshot().tabs {
            if v.tab_agent(t.id).is_some_and(|a| a.attention) {
                expected.insert(Dot::Tab(t.id));
            }
        }
        for w in v.sidebar_rows().into_iter().filter(|w| w.attention) {
            expected.insert(Dot::Workspace(w.id));
        }
        for row in v.agent_rows().into_iter().filter(|r| r.agent.attention) {
            expected.insert(Dot::Agent(row.pane));
        }
        assert_eq!(v.attention_dots(), expected);
    }

    let mut v = with_sidebar();
    let c = ctx();
    let mut m = Model::new();
    let spawn = c.spawn(&c.profiles[1], None, (80, 24), (8, 16));
    for _ in 0..5 {
        m.apply(ModelCmd::NewTab {
            workspace: 1,
            profile: "cmd".into(),
            spawn: spawn.clone(),
        })
        .unwrap();
    }
    for layout in ["grid", "cols", "rows"] {
        m.apply(ModelCmd::NewWorkspace {
            attach: false,
            name: None,
            root_dir: None,
            profile: "cmd".into(),
            layout: layout.into(),
            spawn: spawn.clone(),
        })
        .unwrap();
    }
    let mut s = m.snapshot();
    assert_eq!(s.panes.len(), 13);
    for mask in 0..8192 {
        for (i, p) in s.panes.iter_mut().enumerate() {
            let attention = mask & (1 << i) != 0;
            p.agent = if i % 2 == 0 {
                agent(AgentState::Working, attention, p.id)
            } else if attention {
                agent(AgentState::Asking, true, p.id)
            } else {
                None
            };
        }
        v.on_snapshot(s.clone(), &c);
        check(&v);
    }
    m.note_agent(1, agent(AgentState::Asking, true, 1));
    m.apply(ModelCmd::MoveTab {
        tab: 1,
        to: 2,
        index: None,
    })
    .unwrap();
    v.on_snapshot(m.snapshot(), &c);
    check(&v);
    assert_eq!(
        v.attention_dots(),
        HashSet::from([Dot::Tab(1), Dot::Agent(1), Dot::Workspace(2)])
    );
    m.note_agent(1, None);
    v.on_snapshot(m.snapshot(), &c);
    assert!(v.attention_dots().is_empty());
}

#[test]
fn agent_rows_sorted_waiting_oldest_first_then_working_then_idle() {
    let mut v = with_sidebar();
    v.on_snapshot(
        agents_snap([
            agent(AgentState::Idle, false, 1),
            agent(AgentState::Working, false, 2),
            agent(AgentState::Asking, true, 9),
            agent(AgentState::Done, true, 5),
        ]),
        &ctx(),
    );
    let order: Vec<PaneId> = v.agent_rows().iter().map(|r| r.pane).collect();
    assert_eq!(
        order,
        vec![4, 3, 2, 1],
        "waiting (oldest first), working, idle"
    );
    let row = v.agent_rows().into_iter().find(|r| r.pane == 4).unwrap();
    assert_eq!((row.workspace, row.tab), (2, 20));
}

#[test]
fn workspace_attention_rolls_up() {
    let mut v = with_sidebar();
    v.on_snapshot(
        agents_snap([
            None,
            None,
            agent(AgentState::Working, false, 1),
            agent(AgentState::Asking, true, 2),
        ]),
        &ctx(),
    );
    let dots: Vec<bool> = v.sidebar_rows().iter().map(|r| r.attention).collect();
    assert_eq!(
        dots,
        vec![false, true],
        "only workspace 2 has an agent needing the user"
    );
}

#[test]
fn agent_row_click_focuses_pane_across_workspace() {
    let mut v = with_sidebar();
    v.on_snapshot(
        agents_snap([None, None, None, agent(AgentState::Asking, true, 1)]),
        &ctx(),
    );
    assert_eq!(
        v.focus_pane(4),
        vec![
            ClientMsg::AttachWindow { workspace: Some(2) },
            ClientMsg::Model(ModelCmd::SelectTab(20)),
            ClientMsg::Model(ModelCmd::FocusPane(4)),
        ]
    );
    assert_eq!(
        v.focus_pane(1),
        vec![ClientMsg::Model(ModelCmd::FocusPane(1))],
        "same workspace, active tab: just focus"
    );
    assert_eq!(
        v.focus_pane(3),
        vec![
            ClientMsg::Model(ModelCmd::SelectTab(11)),
            ClientMsg::Model(ModelCmd::FocusPane(3))
        ]
    );
    assert!(v.focus_pane(999).is_empty());
}

#[test]
fn sidebar_rectangles_and_clicks_follow_agent_priority_changes() {
    for n in [1, 8, 32] {
        let mut v = with_sidebar();
        let mut g = v.geometry();
        g.client.1 = 2200;
        v.set_geometry(g);
        let mut s = ModelSnapshot::default();
        let mut w = ws(1, "agents", true);
        w.active_tab = Some(1);
        for id in 1..=n {
            w.tabs.push(id);
            s.tabs.push(tab(id, leaf(id), id));
            let mut p = meta(id, None, "cmd", None);
            p.agent = agent(AgentState::Idle, false, n - id);
            s.panes.push(p);
        }
        s.workspaces.push(w);
        for changed in [false, true] {
            let mut order: Vec<_> = (1..=n).rev().collect();
            if changed {
                s.panes[0].agent = agent(AgentState::Asking, true, 8);
                if n >= 8 {
                    s.panes[1].agent = agent(AgentState::Working, false, 0);
                    s.panes[2].agent = agent(AgentState::Done, true, 4);
                    order.truncate(order.len() - 3);
                    order.splice(..0, [3, 1, 2]);
                }
            }
            v.on_snapshot(s.clone(), &ctx());
            let rows = v.agent_rows();
            let rects = v.agent_rects_for(&rows);
            assert_eq!(rows.iter().map(|r| r.pane).collect::<Vec<_>>(), order);
            assert_eq!(rects.len(), order.len());
            let (_, base) = v.workspace_rects();
            for (i, &(pane, rect)) in rects.iter().enumerate() {
                assert_eq!(pane, order[i]);
                assert_eq!(
                    rect,
                    Rect {
                        y: base.y + (2 + i as i32) * base.h + 6,
                        ..base
                    }
                );
                assert_eq!(v.hit(rect.x + 5, rect.y + 2), Hit::Agent(pane));
            }
        }
    }
}

#[test]
fn agent_rows_are_clickable_in_the_sidebar() {
    let mut v = with_sidebar();
    v.on_snapshot(
        agents_snap([None, None, None, agent(AgentState::Asking, true, 1)]),
        &ctx(),
    );
    let rects = v.agent_rects();
    assert_eq!(rects.len(), 1);
    let (pane, r) = rects[0];
    let (_, new_ws) = v.workspace_rects();
    assert!(r.y > new_ws.y, "below the workspace list");
    assert_eq!(v.hit(r.x + 5, r.y + 2), Hit::Agent(pane));
}

#[test]
fn tab_badge_picks_the_most_urgent_agent() {
    let mut v = view();
    v.on_snapshot(
        agents_snap([
            agent(AgentState::Working, false, 1),
            agent(AgentState::Asking, true, 2),
            None,
            None,
        ]),
        &ctx(),
    );
    assert_eq!(v.tab_agent(10).map(|a| a.state), Some(AgentState::Asking));
    assert_eq!(v.tab_agent(11), None);
}

// ---- Sidebar: each workspace's tabs as a tree under it ----

#[test]
fn sidebar_layout_and_hits_agree_when_docked_or_floating_at_high_dpi() {
    for docked in [true, false] {
        let mut v = view();
        let mut g = v.geometry();
        g.chrome = bratan_client::chrome::sizes(192);
        g.bar_h = g.chrome.bar_h;
        g.cell = (18, 36);
        g.client = (1440, 900);
        v.set_geometry(g);
        v.set_sidebar(docked, 24);
        v.on_snapshot(
            agents_snap([None, None, None, agent(AgentState::Working, false, 1)]),
            &ctx(),
        );
        if !docked {
            v.pointer_moved(1, 100, Instant::now());
        }
        let panel = v.sidebar_rect().unwrap();
        let (ws, add) = v.workspace_rects();
        let tabs = v.sidebar_tab_rects();
        let (pane, agent_row) = v.agent_rects()[0];
        assert_eq!(ws[0].1.y, g.bar_h + g.chrome.tab_gap);
        assert_eq!(tabs[0].1.x, panel.x + 3 * g.chrome.pad);
        assert_eq!(v.hit(40, g.bar_h / 2), Hit::Sidebar);
        for (r, hit) in [
            (ws[0].1, Hit::Workspace(1)),
            (tabs[0].1, Hit::SidebarTab(10)),
            (tabs[2].1, Hit::SidebarTab(20)),
            (add, Hit::NewWorkspace),
            (agent_row, Hit::Agent(pane)),
        ] {
            assert_eq!(r.x + r.w, panel.x + panel.w);
            assert_eq!(r.h, g.bar_h);
            assert_eq!(v.hit(r.x + r.w / 2, r.y + r.h / 2), hit);
        }
    }
}

#[test]
fn sidebar_lists_each_workspace_tabs_under_it() {
    let mut v = with_sidebar();
    v.on_snapshot(agents_snap([None, None, None, None]), &ctx());
    let (ws, new_ws) = v.workspace_rects();
    let tabs = v.sidebar_tab_rects();
    let y = |id: TabId| tabs.iter().find(|(t, _)| *t == id).unwrap().1.y;
    assert_eq!(
        tabs.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
        vec![10, 11, 20],
        "workspace order, then tab order"
    );
    assert!(
        ws[0].1.y < y(10) && y(10) < y(11) && y(11) < ws[1].1.y,
        "workspace 1's tabs sit under it"
    );
    assert!(
        ws[1].1.y < y(20) && y(20) < new_ws.y,
        "workspace 2's tab under workspace 2"
    );
    assert!(tabs.iter().all(|(_, r)| r.x > ws[0].1.x), "indented");
    assert!(v.agent_rects().is_empty());
}

#[test]
fn clicking_a_sidebar_tab_shows_it() {
    let mut v = with_sidebar();
    v.on_snapshot(agents_snap([None, None, None, None]), &ctx());
    let r = v
        .sidebar_tab_rects()
        .into_iter()
        .find(|(t, _)| *t == 20)
        .unwrap()
        .1;
    assert_eq!(v.hit(r.x + 4, r.y + 2), Hit::SidebarTab(20));
    assert_eq!(
        v.tab_click(20),
        vec![
            ClientMsg::AttachWindow { workspace: Some(2) },
            ClientMsg::Model(ModelCmd::SelectTab(20))
        ]
    );
    assert_eq!(
        v.tab_click(11),
        vec![ClientMsg::Model(ModelCmd::SelectTab(11))]
    );
    assert!(v.tab_click(10).is_empty(), "already showing");
}

// ---- M5: scrollback search ----

use bratan_proto::pane::SearchCmd;

fn search_cmd(msgs: &[ClientMsg]) -> Vec<(PaneId, SearchCmd)> {
    msgs.iter()
        .filter_map(|m| {
            if let ClientMsg::Cmd {
                pane,
                cmd: PaneCmd::Search(c),
            } = m
            {
                Some((*pane, c.clone()))
            } else {
                None
            }
        })
        .collect()
}

fn searching() -> WindowView {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.action(Action::Find, &ctx());
    v.find_text("abc").unwrap();
    v
}

fn assert_terminal_input(v: &mut WindowView, pane: PaneId) {
    assert!(v.find().is_none());
    let key = key_text(KeyCode::KeyA, "a");
    assert!(v.find_key(&key).is_none());
    assert_eq!(
        v.input(PaneCmd::Key(key.clone())),
        Some(cmd(pane, PaneCmd::Key(key)))
    );
    assert_eq!(
        v.ime_text("漢".into()).msgs,
        vec![cmd(pane, PaneCmd::Text("漢".into()))]
    );
}

#[test]
fn closing_only_marks_explicit_panes_and_members_of_closed_tabs() {
    let mut v = searching();
    let mut closing = HashSet::from([99]);
    let out = v.find_text("x").unwrap();
    v.mark_closing(&mut closing, &out.msgs);
    assert_eq!(closing, HashSet::from([99]));
    v.mark_closing(&mut closing, &[ClientMsg::Model(ModelCmd::ClosePane(3))]);
    assert_eq!(closing, HashSet::from([3, 99]));
    v.mark_closing(
        &mut closing,
        &[
            ClientMsg::Model(ModelCmd::CloseTab(10)),
            ClientMsg::Model(ModelCmd::CloseTab(999)),
            ClientMsg::Model(ModelCmd::ClosePane(1)),
        ],
    );
    assert_eq!(closing, HashSet::from([1, 2, 3, 99]));
}

#[test]
fn switching_tabs_closes_find_once_with_or_without_a_cached_grid() {
    for cached in [false, true] {
        let mut v = searching();
        assert_eq!(
            v.tab_click(11),
            vec![ClientMsg::Model(ModelCmd::SelectTab(11))]
        );
        let mut msgs = Vec::new();
        if cached {
            msgs.extend(v.select_local(11));
            assert_terminal_input(&mut v, 3);
        }
        msgs.extend(v.on_snapshot(snap(11), &ctx()));
        assert_eq!(search_cmd(&msgs), vec![(2, SearchCmd::Close)]);
        assert_terminal_input(&mut v, 3);
    }
}

#[test]
fn hiding_a_split_closes_find_but_removing_it_needs_no_server_command() {
    for removed in [false, true] {
        let mut v = searching();
        let mut s = snap(10);
        s.tabs[0].focused = 1;
        v.on_snapshot(s.clone(), &ctx());
        assert_eq!(v.find().unwrap().query, "abc");
        if removed {
            s.tabs[0].root = leaf(1);
            s.panes.remove(1);
        } else {
            s.tabs[0].zoomed = Some(1);
        }
        let msgs = v.on_snapshot(s, &ctx());
        let expected = if removed {
            vec![]
        } else {
            vec![(2, SearchCmd::Close)]
        };
        assert_eq!(search_cmd(&msgs), expected);
        assert_terminal_input(&mut v, 1);
    }
}

#[test]
fn find_does_not_follow_a_workspace_or_a_new_connection() {
    for transition in 0..3 {
        let mut v = searching();
        match transition {
            0 => v.on_reconnect(),
            1 => {
                v.on_workspace_taken(1);
            }
            _ => v.set_workspace(2),
        }
        assert!(v.find().is_none());
        v.set_workspace(1);
        assert!(search_cmd(&v.on_snapshot(snap(11), &ctx())).is_empty());
        assert_terminal_input(&mut v, 3);
    }
}

#[test]
fn settings_closes_find_on_open_reselection_and_click() {
    use bratan_client::settings::{SettingsView, Sources};
    let mut v = searching();
    let msgs = v.open_settings(SettingsView::new(Sources::default(), vec![]));
    assert_eq!(search_cmd(&msgs), vec![(2, SearchCmd::Close)]);
    for click in [false, true] {
        v.hide_settings();
        v.action(Action::Find, &ctx());
        assert_eq!(
            search_cmd(&v.ime_text("漢".into()).msgs),
            vec![(2, SearchCmd::Set("漢".into()))]
        );
        let msgs = if click {
            v.grab_settings(0)
        } else {
            v.action(Action::PreviousTab, &ctx()).msgs
        };
        assert_eq!(search_cmd(&msgs), vec![(2, SearchCmd::Close)]);
        assert!(v.find().is_none());
    }
}

#[test]
fn find_keys_drive_search_cmds() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert!(v.find().is_none());
    v.action(Action::Find, &ctx());
    assert_eq!(
        v.find().map(|f| (f.pane, f.query.as_str())),
        Some((2, "")),
        "find opens on the focused pane"
    );
    let t = |v: &mut WindowView, s: &str| v.find_key(&key_text(KeyCode::KeyA, s)).unwrap().msgs;
    assert_eq!(
        search_cmd(&t(&mut v, "a")),
        vec![(2, SearchCmd::Set("a".into()))],
        "search as you type"
    );
    assert_eq!(
        search_cmd(&t(&mut v, "b")),
        vec![(2, SearchCmd::Set("ab".into()))]
    );
    let k = |code| KeyEvent {
        code,
        mods: Mods(0),
        text: None,
        action: KeyAction::Press,
        composing: false,
        unshifted: None,
        win32: None,
    };
    assert_eq!(
        search_cmd(&v.find_key(&k(KeyCode::Backspace)).unwrap().msgs),
        vec![(2, SearchCmd::Set("a".into()))]
    );
    assert_eq!(
        search_cmd(&v.find_key(&k(KeyCode::Enter)).unwrap().msgs),
        vec![(2, SearchCmd::Next)],
        "Enter: older"
    );
    let shift_enter = KeyEvent {
        mods: Mods(Mods::SHIFT),
        ..k(KeyCode::Enter)
    };
    assert_eq!(
        search_cmd(&v.find_key(&shift_enter).unwrap().msgs),
        vec![(2, SearchCmd::Prev)],
        "Shift+Enter: newer"
    );
}

#[test]
fn esc_closes_find_and_clears() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert!(
        v.find_key(&key_text(KeyCode::KeyA, "a")).is_none(),
        "closed: keys go to the pane"
    );
    v.action(Action::Find, &ctx());
    let esc = KeyEvent {
        code: KeyCode::Escape,
        mods: Mods(0),
        text: None,
        action: KeyAction::Press,
        composing: false,
        unshifted: None,
        win32: None,
    };
    assert_eq!(
        search_cmd(&v.find_key(&esc).unwrap().msgs),
        vec![(2, SearchCmd::Close)]
    );
    assert!(v.find().is_none());
}

#[test]
fn find_has_a_default_keybinding() {
    assert!(
        Config::default()
            .keybinds
            .iter()
            .any(|k| k.action == Action::Find),
        "ctrl+shift+f"
    );
}

#[test]
fn hover_reports_only_target_changes() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.hover_at(100, 300);
    assert_eq!(v.hovered(), Some(&Hit::Pane(1)));
    assert!(
        !v.hover_at(120, 310),
        "moving within the same pane changes nothing to draw"
    );
    assert!(v.hover_at(50, 10), "onto a tab");
    assert_eq!(v.hovered(), Some(&Hit::Tab(10)));
    assert!(!v.hover_at(60, 12));
}

#[test]
fn hover_drops_target_that_disappears() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.hover_at(250, 10);
    assert_eq!(v.hovered(), Some(&Hit::Tab(11)));
    let mut s = snap(10);
    s.workspaces[0].tabs = vec![10];
    s.tabs.retain(|t| t.id == 10);
    s.panes.retain(|p| p.id != 3);
    v.on_snapshot(s, &ctx());
    assert_ne!(v.hovered(), Some(&Hit::Tab(11)), "tab 11 is gone");
}

#[test]
fn pointer_left_clears_hover() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.hover_at(50, 10);
    v.pointer_left(std::time::Instant::now());
    assert_eq!(v.hovered(), None);
}

#[test]
fn capture_lost_clears_press() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.press(Hit::Tab(10));
    assert_eq!(v.pressed(), Some(&Hit::Tab(10)));
    v.release();
    assert_eq!(v.pressed(), None);
}

#[test]
fn palette_hit_takes_precedence_over_panes() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let (_, r) = v.palette_layout().map(|l| l.rows[0]).unwrap_or_default();
    assert_eq!(r.w, 0, "closed: no layout");
    v.open_palette(Mode::Palette, &ctx());
    let l = v.palette_layout().unwrap();
    let (i, r) = l.rows[1];
    assert_eq!(
        v.hit(r.x + 20, r.y + 2),
        Hit::PaletteRow(i),
        "over pane 1, but the palette is on top"
    );
    assert_eq!(
        v.hit(l.panel.x + 5, l.panel.y + 2),
        Hit::Palette,
        "the query line"
    );
    assert!(matches!(v.hit(5, 300), Hit::Pane(_)), "outside the panel");
}

#[test]
fn hover_on_palette_row_selects_it() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.open_palette(Mode::Palette, &ctx());
    let (i, r) = v.palette_layout().unwrap().rows[4];
    v.hover_at(r.x + 20, r.y + 2);
    assert_eq!(v.palette().unwrap().selected, i);
}

#[test]
fn click_on_palette_row_runs_it() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.open_palette(Mode::Palette, &ctx());
    type_all(&mut v, "new tab");
    v.palette_key(&key(KeyCode::ArrowDown), &ctx());
    let (i, r) = v.palette_layout().unwrap().rows[0];
    let hit = v.hit(r.x + 20, r.y + 2);
    assert_eq!(hit, Hit::PaletteRow(i));
    let out = v.palette_click(&hit, &ctx()).unwrap();
    assert!(v.palette().is_none(), "running a row closes the palette");
    assert_eq!(
        out.app,
        Some(Action::NewTab),
        "the clicked row, not the selected one: {out:?}"
    );
}

#[test]
fn palette_owns_both_halves_of_outside_clicks_and_only_left_activates_rows() {
    use bratan_proto::MouseButton::{Left, Right};

    let c = ctx();
    let mut v = view();
    v.on_snapshot(snap(10), &c);
    let outside = Hit::Pane(1);
    for button in [Left, Right] {
        v.open_palette(Mode::Palette, &c);
        for hit in [Hit::Palette, outside.clone()] {
            assert_eq!(
                v.palette_button(&hit, button, true, &c),
                Some(Out::default())
            );
            assert_eq!(v.palette().is_some(), hit == Hit::Palette);
            assert_eq!(
                v.palette_button(&outside, button, false, &c),
                Some(Out::default())
            );
        }
        assert!(v.palette_button(&outside, button, true, &c).is_none());
        assert!(v.palette_button(&outside, button, false, &c).is_none());
    }
    v.open_palette(Mode::Palette, &c);
    type_all(&mut v, "new tab");
    let row = Hit::PaletteRow(v.palette_layout().unwrap().rows[0].0);
    assert_eq!(
        v.palette_button(&row, Right, true, &c),
        Some(Out::default())
    );
    assert!(v.palette().is_some());
    assert_eq!(
        v.palette_button(&row, Right, false, &c),
        Some(Out::default())
    );
    assert_eq!(
        v.palette_button(&row, Left, true, &c).unwrap().app,
        Some(Action::NewTab)
    );
    assert!(v.palette().is_none());
    assert_eq!(
        v.palette_button(&outside, Left, false, &c),
        Some(Out::default())
    );
}

#[test]
fn click_outside_palette_closes_it() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert!(
        v.palette_click(&Hit::Pane(1), &ctx()).is_none(),
        "closed: the click is not consumed"
    );
    v.open_palette(Mode::Palette, &ctx());
    assert_eq!(
        v.palette_click(&Hit::Palette, &ctx()),
        Some(Default::default()),
        "inside the panel: stays open"
    );
    assert!(v.palette().is_some());
    assert_eq!(
        v.palette_click(&Hit::Pane(1), &ctx()),
        Some(Default::default()),
        "consumed: the pane gets no click"
    );
    assert!(v.palette().is_none());
}

#[test]
fn tooltip_due_after_rest_and_resets_on_move() {
    use std::time::Instant;
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let x = v.tab_layout().1.x + 2;
    let start = Instant::now();
    v.hover_at(x, 10);
    assert_eq!(v.hovered(), Some(&Hit::NewTab));
    let delay = Duration::from_millis(800);
    let due = v.next_deadline().unwrap();
    assert!((start + delay..=Instant::now() + delay).contains(&due));
    assert!(!v.tooltip_due(due - Duration::from_millis(1)));
    assert!(v.tooltip_due(due));
    assert!(v.tick(due), "showing it needs one redraw");
    assert!(!v.tick(due), "only one");
    assert_eq!(v.next_deadline(), None);
    assert!(!v.hover_at(x, 10), "duplicate mouse move");
    assert!(
        v.hover_at(x + 1, 10),
        "motion on the same button hides the tip"
    );
    assert!(v.next_deadline().is_some());
    v.hover_at(50, 10);
    assert_eq!(v.next_deadline(), None, "no timer on a plain tab");
}

#[test]
fn tooltip_switch_applies_to_buttons_and_caption_on_reload() {
    use bratan_client::titlebar::Caption;
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let parse = |src| bratan_config::parse_str(src, "config".as_ref(), "themes".as_ref()).0;
    let enabled = parse("").tooltips;
    let disabled = parse("tooltips = false").tooltips;
    assert!(enabled && !disabled);
    v.hover_at(v.tab_layout().1.x + 2, 10);
    let due = v.next_deadline().unwrap();
    v.set_tooltips(enabled);
    assert_eq!(v.next_deadline(), Some(due), "unrelated reload");
    v.set_tooltips(disabled);
    assert!(!v.tick(due));
    assert_eq!(v.next_deadline(), None);
    v.pointer_left(due);
    v.set_caption_hover(Some(Caption::Close));
    assert_eq!(v.next_deadline(), None);
    v.set_tooltips(parse("tooltips = true").tooltips);
    let caption_due = v.next_deadline().unwrap();
    assert!(v.tick(caption_due));
    v.set_tooltips(disabled);
    assert!(!v.tooltip_due(caption_due), "hides a visible tooltip");
    v.set_tooltips(enabled);
    v.set_caption_hover(None);
    assert_eq!(v.next_deadline(), None);
}

#[test]
fn settings_tooltip_stops_on_scroll_leave_and_disable() {
    use bratan_client::settings::{RowState, SettingsView, Sources};
    use bratan_config::edit::Origin;
    use bratan_config::settings::all;
    let mut g = geom();
    g.client.1 = 155;
    let mut v = WindowView::new(g, Duration::from_millis(500));
    let mut rows = vec![
        RowState {
            origin: Origin::Default,
            warning: None
        };
        all().len()
    ];
    rows[0].warning = Some("Invalid theme".into());
    v.open_settings(SettingsView::new(Sources::default(), rows));
    let (i, r) = v.settings_layout().unwrap().rows[0];
    v.hover_at(r.x + 8, r.y + 1);
    let due = v.next_deadline().unwrap();
    v.scroll_settings(1);
    assert_eq!(v.next_deadline(), None, "same row under pointer");
    assert!(!v.tooltip_due(due));
    v.hover_at(r.x + 10, r.y + 1);
    assert!(v.tick(v.next_deadline().unwrap()));
    v.scroll_settings(8);
    assert_ne!(v.settings_layout().unwrap().rows[0].0, i);
    assert_eq!(
        v.next_deadline(),
        None,
        "scroll moved a new row under the pointer"
    );
    v.scroll_settings(-9);
    v.set_tooltips(false);
    v.hover_at(r.x + 8, r.y + 1);
    assert_eq!(v.next_deadline(), None);
    assert!(v.settings_tooltip(&v.settings_layout().unwrap()).is_none());
    assert!(v.settings().unwrap().row_parts(i, r, 8).warning.is_some());
    v.set_tooltips(true);
    let due = v.next_deadline().unwrap();
    let (text, anchor) = v.settings_tooltip(&v.settings_layout().unwrap()).unwrap();
    assert!(text.contains("Invalid theme") && text.contains(all()[i].description));
    assert_eq!((anchor.x, anchor.y, anchor.h), (r.x + 8, r.y, r.h));
    v.pointer_left(due);
    assert_eq!(v.next_deadline(), None);
    assert!(!v.tooltip_due(due));
}

#[test]
fn settings_control_has_its_own_wait_even_on_the_same_row() {
    use bratan_client::settings::{RowState, SettingsHit, SettingsView, Sources};
    use bratan_config::edit::Origin;
    use bratan_config::settings::all;
    let mut v = view();
    let rows = all()
        .iter()
        .map(|_| RowState {
            origin: Origin::Default,
            warning: None,
        })
        .collect();
    v.open_settings(SettingsView::new(Sources::default(), rows));
    let layout = v.settings_layout().unwrap();
    let &(hit, inc) = layout
        .targets
        .iter()
        .find(|(h, _)| matches!(h, SettingsHit::Inc(_)))
        .unwrap();
    v.hover_at(layout.rows[0].1.x + 12, inc.y + 1);
    assert!(v.tick(v.next_deadline().unwrap()));
    let label = v.settings_tooltip(&layout).unwrap();
    v.hover_at(inc.x + 1, inc.y + 1);
    assert_eq!(v.hovered(), Some(&Hit::Settings(hit)));
    let due = v.next_deadline().unwrap();
    assert!(!v.tooltip_due(due - Duration::from_millis(1)));
    assert!(v.tick(due));
    let control = v.settings_tooltip(&layout).unwrap();
    assert_eq!(label.0, control.0);
    assert_eq!(control.1.x, inc.x + 1);
}

#[test]
fn snapshot_under_still_pointer_keeps_palette_selection() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.open_palette(Mode::Palette, &ctx());
    let (_, r) = v.palette_layout().unwrap().rows[4];
    v.palette_key(&key(KeyCode::Escape), &ctx());
    v.hover_at(r.x + 20, r.y + 2); // resting where the panel will be
    v.open_palette(Mode::Palette, &ctx());
    v.on_snapshot(snap(10), &ctx()); // a title change, say
    assert_eq!(
        v.palette().unwrap().selected,
        0,
        "only a pointer that moves selects"
    );
}

#[test]
fn pointer_leaving_clears_press() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.press(Hit::NewTab);
    v.pointer_left(std::time::Instant::now());
    assert_eq!(
        v.pressed(),
        None,
        "released outside the window: no stuck highlight"
    );
}

#[test]
fn focus_local_targets_actions_before_the_server_answers() {
    // A right-click menu runs its action at once: it must act on the clicked pane, not the old focus.
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(v.focused(), Some(2));
    v.focus_local(1);
    assert_eq!(v.focused(), Some(1));
    assert!(v.pane_click(1).is_empty(), "already focused locally");
}

#[test]
fn open_settings_asks_for_the_panel() {
    let mut v = WindowView::new(geom(), Duration::from_millis(500));
    assert_eq!(
        v.action(Action::OpenSettings, &ctx()).ui,
        Some(Ui::Settings)
    );
}

#[test]
fn dropdown_scrollbar_wakes_on_hover_and_scroll_then_hides_while_idle() {
    use bratan_client::settings::{RowState, SettingsHit, SettingsView, Sources};
    let mut v = view();
    let rows = bratan_config::settings::all()
        .iter()
        .map(|_| RowState {
            origin: bratan_config::edit::Origin::Default,
            warning: None,
        })
        .collect();
    let cfg = Config::default();
    v.open_settings(SettingsView::new(
        Sources {
            themes: (0..20).map(|i| format!("Theme {i}")).collect(),
            ..Sources::default()
        },
        rows,
    ));
    v.settings_mut().unwrap().key(&key(KeyCode::Enter), &cfg);
    let list = v.settings_layout().unwrap().list.unwrap();
    let (_, r) = list.items[2];
    let (x, y) = (r.x + 5, r.y + 5);
    assert_eq!(v.hit(x, y), Hit::Settings(SettingsHit::ListItem(2)));
    assert_eq!(v.next_deadline(), None);
    assert!(v.hover_at(x, y));
    let deadline = v.next_deadline().unwrap();
    assert!(!v.tick(deadline - Duration::from_millis(1)));
    assert!(v.tick(deadline));
    assert_eq!(v.next_deadline(), None);
    assert!(
        !v.hover_at(x, y),
        "synthetic motion must not rearm the timer"
    );
    let s = v.settings_mut().unwrap();
    s.list_wheel(-120, deadline);
    let second = v.next_deadline().unwrap();
    assert!(second > deadline);
    assert!(v.tick(second));
    assert!(!v.tick(second));
    v.settings_mut().unwrap().key(&key(KeyCode::End), &cfg);
    assert!(v.next_deadline().is_some());
    let l = v.settings_layout().unwrap().list.unwrap();
    assert_eq!(l.items.last().unwrap().0, 19);
    v.hover_at(x, y);
    assert_eq!(v.settings().unwrap().list().unwrap().selected, 19);
    v.settings_mut().unwrap().key(&key(KeyCode::Escape), &cfg);
    assert_eq!(v.next_deadline(), None);
    assert!(!matches!(v.hit(x, y), Hit::Settings(hit) if hit.in_list()));
    assert!(v.settings().unwrap().closing_list().is_some());
    v.settings_mut().unwrap().finish_close();
    assert!(v.settings().unwrap().closing_list().is_none());
}

#[test]
fn open_settings_panel_takes_hits() {
    use bratan_client::settings::{RowState, SettingsView, Sources};
    let mut v = WindowView::new(geom(), Duration::from_millis(500));
    let rows = bratan_config::settings::all()
        .iter()
        .map(|_| RowState {
            origin: bratan_config::edit::Origin::Default,
            warning: None,
        })
        .collect();
    v.open_settings(SettingsView::new(
        Sources {
            themes: vec![],
            fonts: vec![],
            profiles: vec![],
        },
        rows,
    ));
    let l = v.settings_layout().unwrap();
    assert!(matches!(
        v.hit(l.panel.x + 1, l.panel.y + 1),
        Hit::Settings(_)
    ));
    v.close_settings();
    assert!(v.settings().is_none() && v.settings_layout().is_none());
}

/// `ctx()` with cmd starting in C:\cmdhome under a scheme with background (4, 5, 6).
fn ctx_profiles() -> SpawnCtx {
    let mut c = ctx();
    c.profiles[1].dir = Some(r"C:\cmdhome".into());
    c.profiles[1].scheme = Some("Mine".into());
    let rgb = bratan_config::Rgb;
    c.schemes.insert(
        "Mine".into(),
        bratan_config::Scheme {
            fg: rgb(1, 2, 3),
            bg: rgb(4, 5, 6),
            cursor: None,
            palette: [rgb(9, 9, 9); 16],
        },
    );
    c
}

#[test]
fn new_tab_profile_spawns_nth_with_its_dir() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx_profiles());
    let out = v.action(Action::NewTabProfile(2), &ctx_profiles());
    let [ClientMsg::Model(ModelCmd::NewTab { profile, spawn, .. })] = out.msgs.as_slice() else {
        panic!("{out:?}")
    };
    assert_eq!(
        (profile.as_str(), spawn.cwd.as_deref()),
        ("cmd", Some(r"C:\cmdhome"))
    );
    assert_eq!(spawn.default_bg, (4, 5, 6), "the profile's scheme");
    assert!(
        v.action(Action::NewTabProfile(9), &ctx_profiles())
            .msgs
            .is_empty()
    );
}

#[test]
fn split_keeps_focused_cwd_not_profile_dir() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx_profiles());
    let out = v.action(Action::NewSplit(Dir::Right), &ctx_profiles());
    let [ClientMsg::Model(ModelCmd::Split { profile, spawn, .. })] = out.msgs.as_slice() else {
        panic!("{out:?}")
    };
    assert_eq!(
        (profile.as_str(), spawn.cwd.as_deref()),
        ("cmd", Some(r"C:\work"))
    );
}

#[test]
fn chrome_colors_follow_theme_changes_and_panes_keep_the_full_palette() {
    let mut c = ctx_profiles();
    let check = |c: &SpawnCtx, profile, expected| {
        let pair = c.chrome_colors(profile);
        assert_eq!(pair, expected);
        let PaneCmd::SetColors { fg, bg, palette } = c.set_colors(profile) else {
            panic!()
        };
        assert_eq!(pair, (fg, bg));
        assert_eq!(palette.len(), 256);
        let spawn = c.spawn(c.profile(Some(profile)), None, (80, 24), (8, 16));
        assert_eq!(pair, (spawn.default_fg, spawn.default_bg));
        assert_eq!(spawn.palette, palette);
        palette
    };
    let rgb = bratan_config::Rgb;
    c.config.foreground = rgb(20, 21, 22);
    c.config.background = rgb(23, 24, 25);
    let global = ((20, 21, 22), (23, 24, 25));
    let plain = check(&c, "pwsh", global);
    let mine = check(&c, "cmd", ((1, 2, 3), (4, 5, 6)));
    assert_eq!(mine[..16], [(9, 9, 9); 16]);
    assert_eq!(mine[16..], plain[16..]);
    c.schemes.get_mut("Mine").unwrap().bg = rgb(30, 31, 32);
    check(&c, "cmd", ((1, 2, 3), (30, 31, 32)));
    c.schemes.clear();
    assert_eq!(check(&c, "cmd", global), plain);
    assert_eq!(c.chrome_colors("unknown"), global);
}

#[test]
fn subscription_colors_follow_each_panes_profile() {
    let mut v = view();
    let msgs = v.on_snapshot(snap(10), &ctx_profiles());
    let bg = |pane: PaneId| {
        msgs.iter()
            .find_map(|m| match m {
                ClientMsg::Cmd {
                    pane: p,
                    cmd: PaneCmd::SetColors { bg, .. },
                } if *p == pane => Some(*bg),
                _ => None,
            })
            .unwrap()
    };
    let g = Config::default().background;
    assert_eq!(
        bg(1),
        (g.0, g.1, g.2),
        "pane 1 runs pwsh, which has no scheme"
    );
    assert_eq!(bg(2), (4, 5, 6), "pane 2 runs cmd");
}

#[test]
fn open_menu_closes_palette_and_settings() {
    use bratan_client::palette::Mode;
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(
        v.action(Action::OpenNewTabMenu, &ctx()).ui,
        Some(Ui::NewTabMenu)
    );
    v.open_palette(Mode::Palette, &ctx());
    v.open_menu(&ctx());
    assert!(v.menu().is_some() && v.palette().is_none());
    v.open_palette(Mode::Palette, &ctx());
    assert!(v.menu().is_none(), "the palette closes the menu");
    v.open_menu(&ctx());
    let s = bratan_client::settings::SettingsView::new(
        bratan_client::settings::Sources {
            themes: vec![],
            fonts: vec![],
            profiles: vec![],
        },
        bratan_config::settings::all()
            .iter()
            .map(|_| bratan_client::settings::RowState {
                origin: bratan_config::edit::Origin::Default,
                warning: None,
            })
            .collect(),
    );
    v.open_settings(s);
    assert!(v.menu().is_none(), "settings close the menu");
    v.open_menu(&ctx());
    assert!(v.settings().is_none(), "the menu closes settings");
}

#[test]
fn hit_prefers_menu_over_tabs() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let (_, plus) = v.tab_layout();
    assert_eq!(v.hit(plus.x + 2, 5), Hit::NewTab);
    v.open_menu(&ctx());
    let l = v.menu_layout().unwrap();
    let (i, r) = l.rows[0];
    assert_eq!(
        v.hit(r.x + 2, r.y + 2),
        Hit::Menu(bratan_client::new_tab_menu::MenuHit::Row(i))
    );
    assert_eq!(
        v.menu().unwrap().rows.len(),
        5,
        "pwsh, cmd, separator, Settings, Command palette"
    );
}

#[test]
fn split_profile_uses_chosen_profile_along_longer_side() {
    let mut v = view();
    v.on_snapshot(snap(11), &ctx());
    let out = v.split_profile(1, &ctx());
    let [
        ClientMsg::Model(ModelCmd::Split {
            pane,
            axis,
            new_first,
            profile,
            ..
        }),
    ] = out.msgs.as_slice()
    else {
        panic!("{out:?}")
    };
    assert_eq!(
        (*pane, *axis, *new_first, profile.as_str()),
        (3, Axis::Horizontal, false, "cmd"),
        "pane 3 is wider than tall: split right"
    );
    assert!(v.split_profile(7, &ctx()).msgs.is_empty());
}

#[test]
fn hovering_a_menu_row_selects_it() {
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    v.open_menu(&ctx());
    let (i, r) = v.menu_layout().unwrap().rows[1];
    v.hover_at(r.x + 3, r.y + 3);
    assert_eq!(v.menu().unwrap().selected, i);
}

// Per-pane looks (spec §3.3, §3.4).
use bratan_client::view::Look;
use std::collections::{HashMap, HashSet};

fn look(font: u16, cell: (u32, u32), pad: i32) -> Look {
    Look {
        font,
        cell,
        pad: (pad, pad),
        opacity: 1.0,
    }
}

/// Window 8x16 pad 2 (as `geom()`), cmd 10x20 pad 4 in font 1.
fn looked_view() -> WindowView {
    let mut v = view();
    v.set_looks(
        look(0, (8, 16), 2),
        HashMap::from([("cmd".to_string(), look(1, (10, 20), 4))]),
    );
    v
}

/// (pane, cols, rows, cell_w, cell_h) of every Resize.
fn resizes_px(msgs: &[ClientMsg]) -> Vec<(PaneId, u16, u16, u32, u32)> {
    msgs.iter()
        .filter_map(|m| match m {
            ClientMsg::Cmd {
                pane,
                cmd:
                    PaneCmd::Resize {
                        cols,
                        rows,
                        cell_w_px,
                        cell_h_px,
                    },
            } => Some((*pane, *cols, *rows, *cell_w_px, *cell_h_px)),
            _ => None,
        })
        .collect()
}

#[test]
fn panes_resize_with_their_own_cell() {
    let mut v = looked_view();
    let msgs = v.on_snapshot(snap(10), &ctx());
    let r2 = v.visible()[1].1;
    let got = resizes_px(&msgs);
    assert_eq!(got[0], (1, 62, 35, 8, 16), "pwsh keeps the window look");
    assert_eq!(
        got[1],
        (
            2,
            ((r2.w - 8) / 10) as u16,
            ((r2.h - 8) / 20) as u16,
            10,
            20
        )
    );
}

#[test]
fn split_spawns_with_new_profiles_cell() {
    let mut v = looked_view();
    let mut s = snap(10);
    s.tabs[0].focused = 1;
    v.on_snapshot(s, &ctx());
    let r1 = v.visible()[0].1;
    let out = v.split_profile(1, &ctx());
    let [ClientMsg::Model(ModelCmd::Split { profile, spawn, .. })] = out.msgs.as_slice() else {
        panic!("{out:?}")
    };
    assert_eq!(profile, "cmd");
    assert_eq!((spawn.cell_w_px, spawn.cell_h_px), (10, 20));
    // Pane 1 is taller than wide, so it splits down: half its height, in cmd cells.
    assert_eq!(
        (spawn.cols, spawn.rows),
        (((r1.w - 8) / 10) as u16, ((r1.h / 2 - 8) / 20) as u16)
    );
}

#[test]
fn zoom_changes_only_that_pane() {
    let mut v = looked_view();
    v.on_snapshot(snap(10), &ctx());
    let msgs = v.set_zoom(2, 2.0, look(1, (12, 24), 4));
    let got = resizes_px(&msgs);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].0, got[0].3, got[0].4), (2, 12, 24));
    assert_eq!((v.zoom(2), v.zoom(1)), (2.0, 0.0));
    assert_eq!(v.zoomed_panes(), vec![(2, "cmd".to_string(), 2.0)]);
    let back = resizes_px(&v.set_zoom(2, 0.0, look(9, (1, 1), 0)));
    assert_eq!(
        back.iter().map(|r| (r.0, r.3, r.4)).collect::<Vec<_>>(),
        vec![(2, 10, 20)]
    );
    assert_eq!(v.look(2), look(1, (10, 20), 4));
    assert!(v.zoomed_panes().is_empty());
}

#[test]
fn fractional_zoom_steps_return_to_zero() {
    let mut v = looked_view();
    v.on_snapshot(snap(10), &ctx());
    for _ in 0..10 {
        v.set_zoom(2, v.zoom(2) + 0.1, look(1, (12, 24), 4));
    }
    assert_eq!(v.zoom(2), 1.0);
    for _ in 0..10 {
        v.set_zoom(2, v.zoom(2) - 0.1, look(1, (12, 24), 4));
    }
    assert_eq!(v.zoom(2), 0.0);
    assert!(v.zoomed_panes().is_empty(), "{:?}", v.zoomed_panes());
}

#[test]
fn zoom_past_min_size_keeps_at_least_2x1() {
    let mut v = looked_view();
    v.on_snapshot(snap(10), &ctx());
    let got = resizes_px(&v.set_zoom(2, 60.0, look(1, (400, 400), 2)));
    let r = got.iter().find(|r| r.0 == 2).expect("pane 2 resized");
    assert!(r.1 >= 2 && r.2 >= 1, "{r:?}");
}

#[test]
fn tab_min_size_uses_largest_pane_look() {
    let mut v = view();
    v.set_looks(
        look(0, (8, 16), 2),
        HashMap::from([("cmd".to_string(), look(1, (20, 40), 2))]),
    );
    let mut s = snap(10);
    s.tabs[0].root = PaneNode::Split {
        axis: Axis::Horizontal,
        ratio: 0.01,
        a: Box::new(leaf(1)),
        b: Box::new(leaf(2)),
    };
    v.on_snapshot(s, &ctx());
    for (p, r) in v.visible() {
        assert!(r.w >= 2 * 20 + 2 * 2, "pane {p} is {r:?}");
    }
}

#[test]
fn used_fonts_covers_profiles_and_zooms() {
    let mut v = looked_view();
    v.on_snapshot(snap(10), &ctx());
    v.set_zoom(1, 1.0, look(2, (9, 18), 2));
    assert_eq!(v.used_fonts(), HashSet::from([0, 1, 2]));
    v.set_zoom(1, 0.0, look(2, (9, 18), 2));
    assert_eq!(v.used_fonts(), HashSet::from([0, 1]));
}

#[test]
fn zoom_cleared_on_set_workspace() {
    let mut v = looked_view();
    v.on_snapshot(snap(10), &ctx());
    v.set_zoom(2, 2.0, look(1, (12, 24), 4));
    v.set_workspace(7);
    assert!(v.zoomed_panes().is_empty());
    assert_eq!(v.zoom(2), 0.0);
}

#[test]
fn next_workspace_skips_the_quick_workspace() {
    let mut v = view();
    let mut s = three_workspaces();
    s.workspaces[1].quick = true; // 2 is the quick terminal's
    v.on_snapshot(s, &ctx());
    assert_eq!(
        v.action(Action::NextWorkspace, &ctx()).msgs,
        vec![ClientMsg::AttachWindow { workspace: Some(3) }]
    );
    assert_eq!(
        v.action(Action::PreviousWorkspace, &ctx()).msgs,
        vec![ClientMsg::AttachWindow { workspace: Some(3) }]
    );
}

#[test]
fn settings_page_has_its_own_tab_and_fills_the_content() {
    use bratan_client::settings::{RowState, SettingsView, Sources};
    use bratan_config::edit::Origin;
    use bratan_config::settings::all;
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let before = v.tab_layout();
    assert!(
        v.settings_tab_rect().is_none(),
        "no settings tab while the page is closed"
    );
    let rows = all()
        .iter()
        .map(|_| RowState {
            origin: Origin::Default,
            warning: None,
        })
        .collect();
    v.open_settings(SettingsView::new(Sources::default(), rows));
    let (tabs, plus) = v.tab_layout();
    let st = v
        .settings_tab_rect()
        .expect("the page has a tab of its own");
    assert_eq!(tabs.len(), 2);
    assert!(st.x >= tabs[1].1.x + tabs[1].1.w, "after the real tabs");
    assert!(plus.x >= st.x + st.w, "before the + button");
    assert!(st.w > 0 && st.h > 0);
    assert_eq!(plus, before.1);
    let l = v.settings_layout().unwrap();
    assert_eq!(
        l.panel,
        v.regions().content,
        "the page fills the content area, not a popup"
    );
}

#[test]
fn settings_visibility_survives_reconnect_and_cached_tab_changes() {
    use bratan_client::settings::{SettingsView, Sources};
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    assert_eq!(v.visibility_change(), None);
    let sizes = v.visible();
    v.open_settings(SettingsView::new(Sources::default(), vec![]));
    assert_eq!(
        v.visibility_change(),
        Some(ClientMsg::TerminalVisible(false))
    );
    assert_eq!(v.visibility_change(), None);
    assert!(v.on_snapshot(snap(10), &ctx()).is_empty());
    assert_eq!(v.visible(), sizes);
    v.on_reconnect();
    v.set_workspace(1);
    let msgs = v.on_snapshot(snap(10), &ctx());
    let hide = msgs
        .iter()
        .position(|m| m == &ClientMsg::TerminalVisible(false))
        .unwrap();
    let subscribe = msgs
        .iter()
        .position(|m| matches!(m, ClientMsg::Subscribe { .. }))
        .unwrap();
    assert!(hide < subscribe);
    assert_eq!(v.visible(), sizes);
    v.select_local(11);
    assert_eq!(v.visibility_change(), None, "tab 10 is still subscribed");
    assert_eq!(subscribes(&v.on_snapshot(snap(11), &ctx())), vec![vec![3]]);
    assert_eq!(
        v.visibility_change(),
        Some(ClientMsg::TerminalVisible(true))
    );
    v.show_settings();
    assert_eq!(
        v.visibility_change(),
        Some(ClientMsg::TerminalVisible(false))
    );
    v.close_settings();
    assert_eq!(
        v.visibility_change(),
        Some(ClientMsg::TerminalVisible(true))
    );
}

#[test]
fn settings_uses_the_full_window_without_resizing_the_background_terminal() {
    use bratan_client::settings::{SettingsHit, SettingsView, Sources};
    for dpi in [96, 120, 144, 192] {
        let mut v = with_sidebar();
        let mut g = v.geometry();
        let cw = dpi / 12;
        g.chrome = bratan_client::chrome::sizes(dpi);
        g.cell = (cw, cw * 2);
        g.bar_h = g.chrome.bar_h;
        g.client = (110 * cw as i32, 64 * cw as i32);
        v.set_geometry(g);
        v.on_snapshot(snap(10), &ctx());
        let terminal = v.regions();
        let panes = v.visible();
        assert!(v.sidebar_visible());
        v.open_settings(SettingsView::new(Sources::default(), vec![]));
        assert!(!v.sidebar_visible());
        assert!(v.sidebar_rect().is_none());
        assert_eq!(v.regions().tabbar.x, 0);
        assert_eq!(v.regions().tabbar.w, g.client.0);
        let l = v.settings_layout().unwrap();
        assert_eq!((l.panel.x, l.panel.w), (0, g.client.0));
        let (page, r) = l.pages[0];
        assert_eq!(v.hit(r.x, r.y), Hit::Settings(SettingsHit::Page(page)));
        assert_eq!(v.visible(), panes);
        assert!(resizes(&v.on_snapshot(snap(10), &ctx())).is_empty());

        v.action(Action::NextTab, &ctx());
        assert_eq!(v.regions(), terminal);
        let st = v.settings_tab_rect().unwrap();
        assert_eq!(v.hit(st.x + 1, st.y + 1), Hit::SettingsTab);
        v.grab_settings(st.x + 1);
        v.drop_tab();
        assert!(v.sidebar_rect().is_none());
        g.client.0 = 74 * cw as i32;
        v.set_geometry(g);
        assert_eq!(v.settings_layout().unwrap().panel.w, g.client.0);
        let resized = v.visible();
        v.close_settings();
        assert_eq!(v.sidebar_rect(), terminal.sidebar);
        assert_eq!(v.visible(), resized);
        let content = v.regions().content;
        assert_eq!(resized[0].1.x, content.x);
        assert_eq!(resized[1].1.x + resized[1].1.w, content.x + content.w);
    }
}

#[test]
fn settings_suppresses_edge_hover_and_respects_sidebar_changes() {
    use bratan_client::settings::{SettingsView, Sources};
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let now = Instant::now();
    v.pointer_moved(0, 80, now);
    assert!(v.floating_sidebar().is_some());
    v.open_settings(SettingsView::new(Sources::default(), vec![]));
    v.pointer_moved(0, 80, now);
    assert!(!v.set_left_edge_hover(true, now));
    assert!(v.sidebar_rect().is_none());
    assert!(matches!(v.hit(0, 80), Hit::Settings(_)));
    v.select_local(11);
    assert!(v.sidebar_rect().is_none());
    v.pointer_moved(0, 80, now);
    assert!(v.floating_sidebar().is_some());
    v.action(Action::GotoTab(3), &ctx());
    assert!(v.sidebar_rect().is_none());
    v.set_sidebar(true, 19);
    assert!(v.sidebar_rect().is_none());
    v.hide_settings();
    assert_eq!(v.sidebar_rect().unwrap().w, 19 * 8);
    v.show_settings();
    v.set_sidebar(false, 19);
    v.close_settings();
    assert!(v.sidebar_rect().is_none());
}

#[test]
fn settings_drag_reorders_locally_and_can_be_cancelled() {
    use bratan_client::settings::{SettingsView, Sources};
    let mut window = view();
    window.on_snapshot(snap(10), &ctx());
    window.open_settings(SettingsView::new(Sources::default(), vec![]));
    let last = window.settings_tab_rect().unwrap();
    let first = window.tab_layout().0[0].1;
    window.hide_settings();
    window.grab_settings(last.x + 8);
    assert!(window.drag_tab(first.x + 8, first.y + 8).is_empty());
    assert!(window.drop_tab().is_empty());
    assert_eq!(window.settings_tab_rect(), Some(first));
    assert!(window.settings().is_some());
    window.grab_settings(first.x + 8);
    window.drag_tab(last.x + 8, last.y + 8);
    assert_eq!(window.settings_tab_rect(), Some(last));
    assert!(window.cancel_tab_drag().is_empty());
    assert_eq!(window.settings_tab_rect(), Some(first));
}

#[test]
fn settings_tab_stays_open_when_another_tab_is_selected() {
    use bratan_client::settings::{RowState, SettingsView, Sources};
    use bratan_config::edit::Origin;
    use bratan_config::settings::all;
    let mut v = view();
    v.on_snapshot(snap(10), &ctx());
    let rows = all()
        .iter()
        .map(|_| RowState {
            origin: Origin::Default,
            warning: None,
        })
        .collect();
    v.open_settings(SettingsView::new(Sources::default(), rows));
    assert!(v.settings().is_some() && v.settings_open());
    v.hide_settings();
    assert!(
        v.settings().is_none(),
        "the page is not shown on another tab"
    );
    assert!(
        v.settings_open() && v.settings_tab_rect().is_some(),
        "but its tab stays in the bar"
    );
    assert!(v.settings_layout().is_none());
    v.show_settings();
    assert!(
        v.settings().is_some(),
        "clicking the tab brings the page back"
    );
    v.close_settings();
    assert!(
        !v.settings_open() && v.settings_tab_rect().is_none(),
        "its close button removes the tab"
    );
}

fn right_click_tab(v: &mut WindowView, id: TabId, c: &SpawnCtx) {
    let (_, r) = v
        .tab_layout()
        .0
        .into_iter()
        .find(|(t, _)| *t == id)
        .unwrap();
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    let hit = v.hit(x, y);
    assert_eq!(hit, Hit::Tab(id));
    assert!(v.open_tab_menu(&hit, x, y, c));
    assert_eq!(v.tab_popup(), Some(Mode::TabMenu(id, x, y)));
}

fn click_tab_menu(v: &mut WindowView, label: &str, c: &SpawnCtx) -> Out {
    use bratan_client::palette::TAB_MENU;
    let index = TAB_MENU
        .iter()
        .position(|(name, _)| *name == label)
        .unwrap();
    let layout = v.palette_layout().unwrap();
    assert_eq!(layout.rows.len(), TAB_MENU.len());
    let (i, r) = layout.rows[index];
    let hit = v.hit(r.x + r.w / 2, r.y + r.h / 2);
    assert_eq!(hit, Hit::PaletteRow(i));
    v.palette_click(&hit, c).unwrap()
}

#[test]
fn tab_menu_duplicates_the_clicked_tabs_focused_profile_and_cwd() {
    let c = ctx_profiles();
    for active in [10, 11] {
        let mut v = looked_view();
        let mut s = snap(active);
        s.workspaces[0].root_dir = Some(r"K:\root".into());
        v.on_snapshot(s, &c);
        right_click_tab(&mut v, 10, &c);
        let out = click_tab_menu(&mut v, "Duplicate Tab", &c);
        let [
            ClientMsg::Model(ModelCmd::NewTab {
                workspace,
                profile,
                spawn,
            }),
        ] = out.msgs.as_slice()
        else {
            panic!("expected one new tab")
        };
        assert_eq!(
            (*workspace, profile.as_str(), spawn.cmdline.as_str()),
            (1, "cmd", "cmd.exe")
        );
        assert_eq!(spawn.cwd.as_deref(), Some(r"C:\work"));
        assert_eq!(spawn.default_bg, (4, 5, 6));
        assert_eq!(
            (spawn.cols, spawn.rows),
            (99, 28),
            "a full tab in cmd cells"
        );
        assert!(v.tab_popup().is_none());
        assert_eq!(v.active_tab().unwrap().id, active);
    }
}

#[test]
fn tab_menu_duplicate_without_cwd_uses_profile_then_workspace_defaults() {
    let mut v = view();
    let mut c = ctx();
    let mut s = snap(10);
    s.workspaces[0].root_dir = Some(r"K:\root".into());
    v.on_snapshot(s, &c);
    for dir in [Some(r"K:\profile"), None] {
        c.profiles[0].dir = dir.map(str::to_owned);
        right_click_tab(&mut v, 11, &c);
        let out = click_tab_menu(&mut v, "Duplicate Tab", &c);
        let [ClientMsg::Model(ModelCmd::NewTab { profile, spawn, .. })] = out.msgs.as_slice()
        else {
            panic!("expected one new tab")
        };
        assert_eq!(profile, "pwsh");
        assert_eq!(spawn.cwd.as_deref(), dir.or(Some(r"K:\root")));
    }
}

#[test]
fn tab_menu_splits_the_clicked_pane_along_its_longer_side() {
    let c = ctx_profiles();
    for active in [10, 11] {
        let mut v = view();
        v.on_snapshot(snap(active), &c);
        for (id, target, direction, name, cwd, size) in [
            (10, 2, Axis::Vertical, "cmd", Some(r"C:\work"), (61, 17)),
            (11, 3, Axis::Horizontal, "pwsh", None, (62, 35)),
        ] {
            right_click_tab(&mut v, id, &c);
            let out = click_tab_menu(&mut v, "Split Tab", &c);
            let [
                ClientMsg::Model(ModelCmd::Split {
                    pane,
                    axis,
                    new_first,
                    profile,
                    spawn,
                }),
            ] = out.msgs.as_slice()
            else {
                panic!("expected one split")
            };
            assert_eq!((*pane, *axis, *new_first), (target, direction, false));
            assert_eq!((profile.as_str(), spawn.cwd.as_deref()), (name, cwd));
            assert_eq!((spawn.cols, spawn.rows), size);
            assert_eq!(v.active_tab().unwrap().id, active);
            assert!(v.tab_popup().is_none());
        }
    }
}

#[test]
fn tab_menu_excludes_settings_and_its_close_button() {
    use bratan_client::settings::{SettingsView, Sources};
    let mut v = view();
    let c = ctx();
    v.on_snapshot(snap(10), &c);
    v.open_settings(SettingsView::new(Sources::default(), vec![]));
    let r = v.settings_tab_rect().unwrap();
    let close = bratan_client::chrome::close_rect(r, &v.geometry().chrome);
    for (rect, expected) in [(r, Hit::SettingsTab), (close, Hit::SettingsTabClose)] {
        let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
        let hit = v.hit(x, y);
        assert_eq!(hit, expected);
        assert!(!v.open_tab_menu(&hit, x, y, &c));
        assert!(v.tab_popup().is_none());
    }
    right_click_tab(&mut v, 11, &c);
    assert!(v.settings().is_some());
    click_tab_menu(&mut v, "Duplicate Tab", &c);
    assert!(v.settings_open() && v.settings().is_none());
}

#[test]
fn tab_menu_keyboard_wraps_and_close_keeps_confirmation_on_the_clicked_tab() {
    let mut v = view();
    let mut c = ctx();
    c.config.confirm_tab_close = bratan_config::ConfirmTabClose::Always;
    v.on_snapshot(snap(10), &c);
    right_click_tab(&mut v, 11, &c);
    for (code, expected) in [
        (KeyCode::ArrowUp, 3),
        (KeyCode::ArrowDown, 0),
        (KeyCode::Tab, 1),
    ] {
        v.palette_key(&key(code), &c);
        assert_eq!(v.palette().unwrap().selected, expected);
    }
    let out = click_tab_menu(&mut v, "Close Tab", &c);
    assert_eq!(out.ui, Some(Ui::CloseTab(11)));
    assert!(out.msgs.is_empty());
    v.request_tab_close(11, &c);
    assert_eq!(v.tab_popup(), Some(Mode::ConfirmTab(11)));
    assert_eq!(v.palette_layout().unwrap().rows.len(), 2);
    assert_eq!(v.palette().unwrap().selected, 1, "Cancel by default");
    v.palette_key(&key(KeyCode::ArrowUp), &c);
    let close = v.palette_key(&key(KeyCode::Enter), &c).unwrap();
    assert_eq!(close.msgs, vec![ClientMsg::Model(ModelCmd::CloseTab(11))]);
}

#[test]
fn tab_menu_does_not_retarget_a_disappearing_tab() {
    let mut v = with_sidebar();
    let c = ctx();
    v.on_snapshot(agents_snap([None, None, None, None]), &c);
    assert!(!v.open_tab_menu(&Hit::SidebarTab(20), 8, 8, &c));
    assert!(v.open_tab_menu(&Hit::SidebarTab(11), 8, 8, &c));
    v.palette_key(&key(KeyCode::ArrowDown), &c);
    let mut s = snap(10);
    s.tabs.pop();
    s.workspaces[0].tabs.pop();
    s.panes.pop();
    v.on_snapshot(s, &c);
    assert_eq!(
        v.palette_key(&key(KeyCode::Enter), &c),
        Some(Out::default())
    );
    assert!(v.tab_popup().is_none());
}

#[test]
fn rename_inactive_tab_and_restore_automatic_title() {
    let mut v = view();
    let mut snapshot = snap(10);
    snapshot
        .tabs
        .iter_mut()
        .find(|t| t.id == 11)
        .unwrap()
        .title_override = Some("x".into());
    v.on_snapshot(snapshot, &ctx());
    for (typed, expected) in [(" api ", Some("api".to_string())), ("", None)] {
        right_click_tab(&mut v, 11, &ctx());
        assert_eq!(click_tab_menu(&mut v, "Rename Tab", &ctx()), Out::default());
        assert_eq!(v.tab_popup(), Some(Mode::RenameTab(11)));
        assert_eq!(v.palette_layout().unwrap().rows.len(), 2);
        assert!(v.palette().unwrap().query.is_empty());
        type_all(&mut v, typed);
        assert_eq!(v.palette().unwrap().query, typed);
        let out = v.palette_key(&key(KeyCode::Enter), &ctx()).unwrap();
        assert_eq!(
            out.msgs,
            vec![ClientMsg::Model(ModelCmd::RenameTab(11, expected))]
        );
    }
}
