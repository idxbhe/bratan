//! Config hot reload, diagnostics toasts and the frame-time overlay.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify::{RecursiveMode, Watcher};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use bratan_config::{Action, Config, Diagnostic};
use bratan_server::profile::Profile;

use crate::app::{App, KeybindMatcher, themes_dir};

const DEBOUNCE: Duration = Duration::from_millis(200);
const TOAST_FOR: Duration = Duration::from_secs(5);
const TOAST_THROTTLE: Duration = Duration::from_secs(3);

/// At most one toast per kind every 3 s (held keys or rapid saves must not spam).
#[derive(Default)]
pub struct Toasts {
    last: HashMap<&'static str, Instant>,
}

impl Toasts {
    pub fn allow(&mut self, kind: &'static str, now: Instant) -> bool {
        if self
            .last
            .get(kind)
            .is_some_and(|t| now.duration_since(*t) < TOAST_THROTTLE)
        {
            return false;
        }
        self.last.insert(kind, now);
        true
    }
}

/// `config: file:line: message` for the first diagnostic, plus how many more there are.
pub fn format_diagnostics(d: &[Diagnostic]) -> Option<String> {
    let first = d.first()?;
    let mut s = format!(
        "config: {}:{}: {}",
        first.file.display(),
        first.line,
        first.message
    );
    if d.len() > 1 {
        s.push_str(&format!(" (and {} more)", d.len() - 1));
    }
    Some(s)
}

/// Load `path`; bad lines keep their defaults and come back as one toast line.
pub fn reload_file(path: &Path, themes: &Path) -> (Config, Option<String>) {
    let (c, d) = bratan_config::load(path, themes);
    log_and_format(c, &d)
}

fn log_and_format(c: Config, d: &[Diagnostic]) -> (Config, Option<String>) {
    for diag in d {
        tracing::warn!(file = %diag.file.display(), line = diag.line, "{}", diag.message);
    }
    (c, format_diagnostics(d))
}

#[derive(Default)]
pub(crate) struct State {
    _watcher: Option<notify::RecommendedWatcher>,
    changed_at: Arc<Mutex<Option<Instant>>>,
    path: PathBuf,
    toasts: Toasts,
    /// Diagnostics of the last load, for the settings panel's warning marks.
    pub(crate) diags: Vec<Diagnostic>,
    toast_until: Option<Instant>,
    overlay: bool,
    echo: Echo,
    render_start: Option<Instant>,
}

/// Watch the parent so atomic renames and the first save both reach the window.
fn watch_config(
    path: &Path,
    changed: impl Fn() + Send + 'static,
) -> notify::Result<notify::RecommendedWatcher> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(notify::Error::io)?;
    let name = path.file_name().map(|n| n.to_owned());
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res
            && ev.paths.iter().any(|p| p.file_name() == name.as_deref())
        {
            changed();
        }
    })?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

#[test]
fn first_import_and_later_external_edits_reach_the_config_watcher() {
    let root = std::env::temp_dir().join(format!("bratan-fresh-watch-{}", std::process::id()));
    let config = root.join("roaming/bratan/config");
    assert!(!config.parent().unwrap().exists());
    let (tx, rx) = std::sync::mpsc::channel();
    let watcher = watch_config(&config, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let wt = bratan_config::wt::WtSettings {
        profiles: vec![bratan_config::wt::WtProfile {
            name: "Imported".into(),
            command: "cmd.exe".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    bratan_config::wt::import(&config, &root, &wt).unwrap();
    rx.recv_timeout(Duration::from_secs(5))
        .expect("first import");
    let (cfg, _) = reload_file(&config, &root);
    assert_eq!(cfg.profiles[0].0, "Imported");
    while rx.recv_timeout(DEBOUNCE).is_ok() {}
    std::fs::write(&config, "font-size = 19\n").unwrap();
    rx.recv_timeout(Duration::from_secs(5))
        .expect("external edit");
    assert_eq!(reload_file(&config, &root).0.font_size, 19.0);
    drop(watcher);
    std::fs::remove_dir_all(root).unwrap();
}

pub(crate) fn start(app: &mut App, path: &Path, diags: Vec<Diagnostic>) {
    app.rs.path = path.to_path_buf();
    let changed = app.rs.changed_at.clone();
    let hwnd = app.win.hwnd().0 as usize;
    let watcher = watch_config(path, move || {
        *changed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP, WPARAM(0), LPARAM(0));
        }
    });
    match watcher {
        Ok(w) => app.rs._watcher = Some(w),
        Err(e) => tracing::warn!("config watch {}: {e}", path.display()),
    }
    toast(app, "config", format_diagnostics(&diags));
    app.rs.diags = diags;
}

fn toast(app: &mut App, kind: &'static str, text: Option<String>) {
    if let Some(text) = text {
        toast_text(app, kind, text);
    }
}

/// Show `text` bottom-right for a few seconds, at most one toast per kind every 3 s.
pub(crate) fn toast_text(app: &mut App, kind: &'static str, text: String) {
    if app.rs.toasts.allow(kind, Instant::now()) {
        app.toast = Some(text);
        app.rs.toast_until = Some(Instant::now() + TOAST_FOR);
        app.request_redraw();
    }
}

pub(crate) fn action(app: &mut App, a: Action) {
    match a {
        Action::ReloadConfig => reload(app),
        Action::ToggleFrameOverlay => {
            app.rs.overlay = !app.rs.overlay;
            if !app.rs.overlay {
                app.stats = None;
            }
            app.request_redraw();
        }
        _ => {}
    }
}

/// Key to the first present after the server's next frame: the time to see a typed character's echo.
/// A repaint before that frame (cursor blink, local state) isn't the echo, so it doesn't count.
#[derive(Default)]
pub struct Echo {
    key: Option<Instant>,
    frame: bool,
}

impl Echo {
    pub fn key(&mut self, t: Instant) {
        *self = Echo {
            key: Some(t),
            frame: false,
        };
    }

    pub fn frame(&mut self) {
        self.frame = self.key.is_some();
    }

    pub fn presented(&mut self, t: Instant) -> Option<std::time::Duration> {
        if !self.frame {
            return None;
        }
        self.frame = false;
        Some(t.duration_since(self.key.take()?))
    }
}

pub(crate) fn note_input(app: &mut App) {
    app.rs.echo.key(Instant::now());
}

pub(crate) fn note_frame(app: &mut App) {
    app.rs.echo.frame();
}

pub(crate) fn render_start(app: &mut App) {
    app.rs.render_start = Some(Instant::now());
}

pub(crate) fn poll(app: &mut App) {
    let due = {
        let mut c = app
            .rs
            .changed_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *c {
            Some(t) if t.elapsed() >= DEBOUNCE => c.take().is_some(),
            _ => false,
        }
    };
    if due {
        reload(app);
    }
    if app.rs.toast_until.is_some_and(|t| Instant::now() >= t) {
        app.rs.toast_until = None;
        app.toast = None;
        app.request_redraw();
    }
}

/// Wake-up budget for pending debounce/toast timers, if any.
pub(crate) fn next_deadline(app: &App) -> Option<Instant> {
    let changed = app
        .rs
        .changed_at
        .lock()
        .map(|c| c.map(|t| t + DEBOUNCE))
        .unwrap_or(None);
    [changed, app.rs.toast_until].into_iter().flatten().min()
}

pub(crate) fn presented(app: &mut App) {
    let now = Instant::now();
    let echo = app.rs.echo.presented(now);
    if let Some(d) = echo {
        tracing::debug!(echo_us = d.as_micros() as u64, "key echoed"); // read by scripts/bench.ps1
    }
    if !app.rs.overlay {
        return;
    }
    let latency = echo.map(|d| d.as_secs_f32() * 1000.0);
    let frame = app
        .rs
        .render_start
        .map_or(0.0, |t| now.duration_since(t).as_secs_f32() * 1000.0);
    let text = match latency {
        Some(l) => format!(
            " key→echo {l:.1} ms · frame {frame:.1} ms · atlas {:.0}% ",
            app.atlas.fill_ratio() * 100.0
        ),
        None => format!(
            " frame {frame:.1} ms · atlas {:.0}% ",
            app.atlas.fill_ratio() * 100.0
        ),
    };
    app.stats = Some(text);
}

pub(crate) fn path(app: &App) -> &Path {
    &app.rs.path
}

/// Match each setting to the diagnostic on its winning line, including nested files.
pub fn row_states(path: &Path, diags: &[Diagnostic]) -> Vec<crate::settings::RowState> {
    use bratan_config::settings::all;
    let keys: Vec<_> = all().iter().map(|s| (s.key, s.which)).collect();
    bratan_config::edit::origins(path, &keys)
        .into_iter()
        .map(|origin| {
            use bratan_config::edit::Origin;
            let source = match &origin {
                Origin::Here { line } => Some((path, *line)),
                Origin::Included { file, line } => Some((file.as_path(), *line)),
                Origin::Default => None,
            };
            let warning = source.and_then(|(file, line)| {
                diags
                    .iter()
                    .find(|d| d.file == file && d.line == line)
                    .map(|d| d.message.clone())
            });
            crate::settings::RowState { origin, warning }
        })
        .collect()
}

pub(crate) fn reload(app: &mut App) {
    match bratan_config::load_checked(&app.rs.path, &themes_dir()) {
        Ok((new, d)) => {
            let (new, msg) = log_and_format(new, &d);
            apply_config(app, new);
            toast(app, "config", msg);
            app.rs.diags = d;
            app.settings_reloaded();
        }
        // Unreadable (e.g. caught mid-save): keep running with the current config.
        Err(d) => toast(app, "config", format_diagnostics(&[d])),
    }
}

/// Apply a freshly loaded config to the running app.
pub(crate) fn apply_config(app: &mut App, new: Config) {
    let old = std::mem::replace(&mut app.config, new);
    app.view.set_tooltips(app.config.tooltips);
    if app.config.animations != old.animations {
        app.refresh_animations();
    }
    if app.config.keybinds != old.keybinds {
        app.matcher = KeybindMatcher::new(&app.config.keybinds);
    }
    let schemes = |a: &App| {
        (
            a.spawn_ctx
                .profiles
                .iter()
                .map(|p| (p.name.clone(), p.scheme.clone()))
                .collect::<Vec<_>>(),
            a.spawn_ctx.schemes.clone(),
        )
    };
    let old_schemes = schemes(app);
    let old_profiles = app.spawn_ctx.profiles.clone();
    // Rebuilt first: resend_colors reads each pane's colours from it.
    app.rebuild_spawn_ctx();
    if (
        app.config.foreground,
        app.config.background,
        app.config.palette,
    ) != (old.foreground, old.background, old.palette)
        || schemes(app) != old_schemes
    {
        app.resend_colors();
    }
    // shortcut: `command` changes apply on the next app start, not on pane restart (pane keeps its options).
    if fonts_changed(&old, &app.config, &old_profiles, &app.spawn_ctx.profiles) {
        app.rebuild_fonts();
    } else {
        if opacity_changed(&old, &app.config, &old_profiles, &app.spawn_ctx.profiles) {
            app.rebuild_looks();
        }
        if app.config.tab_width != old.tab_width {
            app.refresh_geometry();
        }
    }
    app.sync_swapchain(crate::app::needs_transparency(&old, &old_profiles));
    if app.config.background_blur != old.background_blur && app.sc.is_composition() {
        crate::window::set_blur(app.win.hwnd(), app.config.background_blur);
    }
    if app.config.server_exit_on_last_window != old.server_exit_on_last_window
        && app.quick.is_none()
        && !app.delegated
    {
        let _ = app
            .link
            .send(bratan_proto::wire::ClientMsg::ExitOnLastWindow(
                app.config.server_exit_on_last_window,
            ));
    }
    if let Some((visible, cols)) = sidebar_change(&old, &app.config) {
        let msgs = app.view.set_sidebar(visible, cols);
        app.send_all(msgs);
    }
    if !app.delegated {
        crate::quick::on_reload(app, &old);
    }
    app.request_redraw();
}

/// The sidebar to show after a reload, when `sidebar-visible` or `sidebar-width` changed. Unchanged
/// keys give `None`, so an unrelated reload keeps a sidebar the user toggled with its key.
pub fn sidebar_change(old: &Config, new: &Config) -> Option<(bool, u16)> {
    ((old.sidebar_visible, old.sidebar_width) != (new.sidebar_visible, new.sidebar_width))
        .then_some((new.sidebar_visible, new.sidebar_width))
}

/// Whether only the looks need rebuilding (no new fonts): the global or any profile's opacity changed.
pub fn opacity_changed(old: &Config, new: &Config, old_p: &[Profile], new_p: &[Profile]) -> bool {
    let opacities = |c: &Config, ps: &[Profile]| {
        (
            c.background_opacity,
            ps.iter().map(|p| p.opacity).collect::<Vec<_>>(),
        )
    };
    opacities(old, old_p) != opacities(new, new_p)
}

/// Whether a reload needs a new font table and atlas: the window font, padding, or any profile's
/// font, size or padding changed (spec §3.5).
pub fn fonts_changed(old: &Config, new: &Config, old_p: &[Profile], new_p: &[Profile]) -> bool {
    let profiles = |ps: &[Profile]| {
        ps.iter()
            .map(|p| (p.name.clone(), p.font.clone(), p.font_size, p.padding))
            .collect::<Vec<_>>()
    };
    (&new.font_family, &new.font_feature) != (&old.font_family, &old.font_feature)
        || new.font_size != old.font_size
        || new.ui_font_family != old.ui_font_family
        || new.ui_font_size != old.ui_font_size
        || (new.window_padding_x, new.window_padding_y)
            != (old.window_padding_x, old.window_padding_y)
        || profiles(old_p) != profiles(new_p)
}
