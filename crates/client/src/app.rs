//! The M1 app: one window, one pane. Window messages are always handled before frame work (spec §6.3).
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, GetKeyboardLayout, GetKeyboardState, ReleaseCapture,
    SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_ESCAPE,
    VK_F4, VK_MENU, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DefWindowProcW, DestroyMenu, DestroyWindow, GetCursorPos,
    HTCLIENT, IDC_ARROW, IDC_IBEAM, IDC_NO, IDC_SIZENS, IDC_SIZEWE, IDRETRY, IDYES, LoadCursorW,
    MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_RETRYCANCEL, MB_YESNO, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MessageBoxW, PostMessageW, SC_CLOSE, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE,
    SC_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor, SetWindowPos, SetWindowTextW,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WA_INACTIVE, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_DISPLAYCHANGE, WM_HOTKEY, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCHITTEST,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETFOCUS, WM_SETTINGCHANGE, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{PCWSTR, Result};
use bratan_config::{Action, Config, Keybind, RightClick, Trigger, TriggerKey};
use bratan_proto::model::{AgentState, Rect, TabId};
use bratan_proto::pane::{PaneCmd, PaneEvent, ScrollTo};
use bratan_proto::wire::{ClientMsg, PaneId, ServerMsg};
use bratan_proto::{KeyCode, KeyEvent, Mods, MouseAction, MouseButton, MouseEvent};
use bratan_server::profile::Profile;

use crate::chrome::{self, Cursor, Hit, chrome_colors};
use crate::images::ImageStore;
use crate::link::{AttachError, ServerLink, kill_server, retry_attach};
use crate::motion::{Dot, Layout, Motion, SlideSlot};
use crate::new_tab_menu::{MenuDo, MenuHit, MenuOutcome, MenuRow, menu_action};
use crate::paint::{Painter, text_width};
use crate::palette::{Choice, Mode, TAB_MENU};
use crate::paste::PasteButton;
use crate::profile_icons::{IconQuad, ProfileIcons};
use crate::settings::{Edit, SettingsHit, SettingsView, Sources};
use crate::titlebar::{self, Caption, NcGeom};
use crate::view::{ExitOut, Geometry, Look, Out, SpawnCtx, TabDrop, Ui, WindowView};

use crate::atlas::GlyphAtlas;
use crate::font::{CellMetrics, FontStack};
use crate::font_table::{FontKey, FontTable};
use crate::gpu::{Gpu, SwapChain};
use crate::grid::{DrawOpts, FrameBatches, GridRenderer, Overlay, Pipeline};
use crate::input::{Ime, ImeUpdate, KeyTranslator};
use crate::profiles::appearance;
use crate::selection::{Clip, read_clipboard, set_clipboard};
pub use crate::selection::{SelAction, Selection};
use crate::window::{Idle, LoopControl, WinMsg, Window, run_message_loop};

/// Whether the window needs a composition swap chain: any opacity below 1 (spec §4.2).
pub fn needs_transparency(c: &Config, profiles: &[Profile]) -> bool {
    c.background_opacity < 1.0 || profiles.iter().any(|p| p.opacity.is_some_and(|o| o < 1.0))
}

/// The opacity a pane is drawn at: an HWND swap chain ignores alpha, so below 1 it would only
/// darken the pane (kept after a reload, spec §4.2).
pub fn drawn_opacity(composition: bool, look_opacity: f32) -> f32 {
    if composition { look_opacity } else { 1.0 }
}

/// What a reload does to the swap chain (spec §4.2).
#[derive(Debug, PartialEq, Eq)]
pub enum ScChange {
    Keep,
    /// Transparency is wanted but the window has an HWND swap chain: it stays, and the user is told once.
    KeepAndNotify,
}

/// A window keeps the swap chain kind it has. HWND to composition cannot switch live (DWM keeps the
/// released HWND swap chain's last frame under the new visual); a composition window drawn at opacity 1
/// costs nothing measurable, so it stays. `was_wanted` makes the notice once per crossing.
pub fn swapchain_change(is_composition: bool, was_wanted: bool, wanted: bool) -> ScChange {
    if !is_composition && wanted && !was_wanted {
        ScChange::KeepAndNotify
    } else {
        ScChange::Keep
    }
}

/// Grid that fits a client area, or `None` for a zero-size (minimized) window. Never below 2×1.
pub fn grid_size(
    client_w: u32,
    client_h: u32,
    m: &CellMetrics,
    pad_x: u16,
    pad_y: u16,
) -> Option<(u16, u16)> {
    if client_w == 0 || client_h == 0 {
        return None;
    }
    let cols = client_w.saturating_sub(2 * u32::from(pad_x)) / m.w.max(1);
    let rows = client_h.saturating_sub(2 * u32::from(pad_y)) / m.h.max(1);
    Some((
        cols.clamp(2, u32::from(u16::MAX)) as u16,
        rows.clamp(1, u32::from(u16::MAX)) as u16,
    ))
}

/// Whole wheel notches in `acc + delta`; the remainder carries over (precision touchpads send small deltas).
pub fn wheel_notches(acc: &mut i32, delta: i16) -> i32 {
    *acc += i32::from(delta);
    let n = *acc / 120;
    *acc -= n * 120;
    n
}

pub fn pixel_to_cell(x: f32, y: f32, origin: (f32, f32), m: &CellMetrics) -> (u16, u16) {
    let cx = ((x - origin.0) / m.w as f32).floor().max(0.0);
    let cy = ((y - origin.1) / m.h as f32).floor().max(0.0);
    (cx as u16, cy as u16)
}

#[derive(Debug, PartialEq)]
pub enum Match {
    Action(Action),
    /// A sequence prefix matched; keys are held until it completes or times out.
    Pending,
    /// No binding: send these keys to the pane (buffered prefix included).
    None(Vec<KeyEvent>),
}

pub struct KeybindMatcher {
    binds: Vec<Keybind>,
    pending: Vec<KeyEvent>,
    since: Option<Instant>,
}

const SEQUENCE_TIMEOUT: Duration = Duration::from_secs(1);

impl KeybindMatcher {
    pub fn new(binds: &[Keybind]) -> KeybindMatcher {
        KeybindMatcher {
            binds: binds.to_vec(),
            pending: Vec::new(),
            since: None,
        }
    }

    pub fn feed(&mut self, ev: &KeyEvent, now: Instant) -> Match {
        if is_modifier(ev.code) {
            return if self.pending.is_empty() {
                Match::None(vec![ev.clone()])
            } else {
                Match::Pending
            };
        }
        self.pending.push(ev.clone());
        let n = self.pending.len();
        let mut prefix = false;
        for b in &self.binds {
            if b.trigger.len() >= n
                && b.trigger[..n]
                    .iter()
                    .zip(&self.pending)
                    .all(|(t, e)| trigger_matches(t, e))
            {
                if b.trigger.len() == n {
                    self.pending.clear();
                    self.since = None;
                    return Match::Action(b.action);
                }
                prefix = true;
            }
        }
        if prefix {
            self.since = Some(now);
            Match::Pending
        } else {
            self.since = None;
            Match::None(std::mem::take(&mut self.pending))
        }
    }

    /// Forget a half-typed sequence, so it is never flushed to the terminal.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.since = None;
    }

    /// Keys to forward once a pending sequence has timed out.
    pub fn tick(&mut self, now: Instant) -> Vec<KeyEvent> {
        match self.since {
            Some(t) if now.duration_since(t) > SEQUENCE_TIMEOUT => {
                self.since = None;
                std::mem::take(&mut self.pending)
            }
            _ => Vec::new(),
        }
    }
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
    const MASK: u8 = Mods::SHIFT | Mods::CTRL | Mods::ALT | Mods::SUPER;
    if t.mods.0 != e.mods.0 & MASK {
        return false;
    }
    match &t.key {
        TriggerKey::Physical(code) => format!("{:?}", e.code) == *code,
        TriggerKey::Char(c) => key_char(e.code) == Some(*c),
        TriggerKey::Named(n) => named_key(n) == Some(e.code),
    }
}

/// The unshifted US character a physical key is named by in keybinds.
pub(crate) fn key_char(c: KeyCode) -> Option<char> {
    let name = format!("{c:?}");
    if let Some(l) = name.strip_prefix("Key") {
        return l.chars().next().map(|c| c.to_ascii_lowercase());
    }
    if let Some(d) = name.strip_prefix("Digit") {
        return d.chars().next();
    }
    use KeyCode as K;
    Some(match c {
        K::Minus => '-',
        K::Equal => '=',
        K::BracketLeft => '[',
        K::BracketRight => ']',
        K::Backslash => '\\',
        K::Semicolon => ';',
        K::Quote => '\'',
        K::Backquote => '`',
        K::Comma => ',',
        K::Period => '.',
        K::Slash => '/',
        _ => return None,
    })
}

pub(crate) fn named_key(n: &str) -> Option<KeyCode> {
    use KeyCode as K;
    let digits = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    if let Some(i) = digits.iter().position(|d| *d == n) {
        return Some(
            [
                K::Digit0,
                K::Digit1,
                K::Digit2,
                K::Digit3,
                K::Digit4,
                K::Digit5,
                K::Digit6,
                K::Digit7,
                K::Digit8,
                K::Digit9,
            ][i],
        );
    }
    if let Some(f) = n
        .strip_prefix('f')
        .and_then(|f| f.parse::<u8>().ok())
        .filter(|f| (1..=24).contains(f))
    {
        let all = [
            K::F1,
            K::F2,
            K::F3,
            K::F4,
            K::F5,
            K::F6,
            K::F7,
            K::F8,
            K::F9,
            K::F10,
            K::F11,
            K::F12,
            K::F13,
            K::F14,
            K::F15,
            K::F16,
            K::F17,
            K::F18,
            K::F19,
            K::F20,
            K::F21,
            K::F22,
            K::F23,
            K::F24,
        ];
        return Some(all[f as usize - 1]);
    }
    Some(match n {
        "enter" | "return" => K::Enter,
        "escape" => K::Escape,
        "tab" => K::Tab,
        "space" => K::Space,
        "backspace" => K::Backspace,
        "delete" => K::Delete,
        "insert" => K::Insert,
        "home" => K::Home,
        "end" => K::End,
        "page_up" => K::PageUp,
        "page_down" => K::PageDown,
        "up" | "arrow_up" => K::ArrowUp,
        "down" | "arrow_down" => K::ArrowDown,
        "left" | "arrow_left" => K::ArrowLeft,
        "right" | "arrow_right" => K::ArrowRight,
        "equal" | "plus" => K::Equal,
        "minus" => K::Minus,
        "comma" => K::Comma,
        "period" => K::Period,
        "slash" => K::Slash,
        "semicolon" => K::Semicolon,
        "grave_accent" | "backquote" => K::Backquote,
        _ => return None,
    })
}

/// The program Windows opens `.txt` files with.
fn txt_editor() -> Option<String> {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let pw = windows::core::PWSTR(buf.as_mut_ptr());
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            windows::core::w!(".txt"),
            windows::core::w!("open"),
            Some(pw),
            &mut len,
        )
    }
    .ok()
    .ok()?;
    let s = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
    (!s.is_empty()).then_some(s)
}

/// Bundled themes ship beside the exe; fall back to the repo copy for `cargo run`.
// shortcut: repo fallback until the installer (M5) lays out themes/ next to bratan.exe.
pub fn themes_dir() -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("themes")));
    beside
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes"))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Open `url` in the default browser. Callers pass only http(s) URLs: ShellExecute would run any other path.
fn open_url(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let url = wide(url);
    let null = windows::core::PCWSTR::null();
    unsafe {
        let _ = ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(url.as_ptr()),
            null,
            null,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

/// Not exported by the windows crate.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Tab badge for a working agent, one frame per `SPIN_MS`.
const SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];
const SPIN_MS: u128 = 150;
const WM_NCMOUSELEAVE: u32 = 0x02A2;

enum RenderAttempt {
    Done,
    AtlasReset,
}

pub(crate) struct App {
    pub(crate) win: Window,
    pub(crate) gpu: Gpu,
    pub(crate) sc: SwapChain,
    /// Entry 0 is the window font (chrome and the window look); the rest are profile and zoom fonts.
    pub(crate) fonts: FontTable<FontStack>,
    pub(crate) atlas: GlyphAtlas,
    /// Profile font families already warned about as not installed.
    missing_fonts: HashSet<String>,
    pipe: Rc<Pipeline>,
    /// Row caches of the panes drawn so far; a pane's entry appears with its first frame.
    grids: HashMap<PaneId, GridRenderer>,
    batches: FrameBatches,
    /// Inline image textures, per pane.
    images: ImageStore,
    profile_icons: ProfileIcons,
    /// Theme-tinted raster settings glyph, shared by the toolbar and new-tab menu.
    settings_icon: Option<Icon>,
    /// Raster chrome glyphs sourced from the shared icon set.
    plus_icon: Option<Icon>,
    close_icon: Option<Icon>,
    bell_icon: Option<Icon>,
    chevrons: Chevrons,
    pub(crate) link: ServerLink,
    pub(crate) view: WindowView,
    pub(crate) spawn_ctx: SpawnCtx,
    pub(crate) pipe_name: String,
    /// Set by the wake thread when the server's pipe closes (spec §8).
    server_lost: Arc<AtomicBool>,
    server_stopped: bool,
    pub(crate) delegated: bool,
    pub(crate) events: Receiver<ServerMsg>,
    forward_tx: crossbeam_channel::Sender<ServerMsg>,
    pub(crate) woken: Arc<AtomicBool>,
    pub(crate) config: Config,
    keys: KeyTranslator,
    ime: Ime,
    pub(crate) matcher: KeybindMatcher,
    pub(crate) rs: crate::reload::State,
    focused: bool,
    /// In front of the user (foreground, not minimized), as last told to the server.
    foreground: bool,
    dirty: bool,
    /// Newest frame applied (debug timing only).
    last_seq: Option<u64>,
    size_px: (u32, u32),
    blink_on: bool,
    next_blink: Instant,
    /// Working-agent spinner: animation clock and next frame.
    started: Instant,
    next_spin: Instant,
    /// When chrome motion (or `agent-tab-pulse` breathing) next wants a frame.
    next_frame: Instant,
    /// The pane a selection drag started in.
    mouse_down: Option<PaneId>,
    /// Consume repeats and releases even after the key press dismissed the dialog.
    paste_keys: HashSet<KeyCode>,
    wheel_acc: i32,
    tab_wheel_acc: i32,
    /// The title last given to the window.
    title: String,
    /// A present acquired from the swap chain's frame-latency object but not yet used.
    present_token: bool,
    /// Bottom-right notice (config diagnostics and similar) and the top-right frame-time overlay.
    pub(crate) toast: Option<String>,
    pub(crate) stats: Option<String>,
    pub(crate) quit: bool,
    /// The caption button a press started on.
    caption_down: Option<Caption>,
    /// Toasts, taskbar flash and badge for agents that need the user (spec §5.4).
    notifier: crate::notify::Notifier,
    /// Chrome motion: slides, fades and pulses, evaluated at draw time.
    motion: Motion,
    popup_offset_y: i32,
    /// Panes this window asked the server to close: their exit is ours, not the shell's, so it never
    /// closes the window (`on_exit`).
    closing: HashSet<PaneId>,
    /// The config from before a settings list started previewing; Esc puts it back.
    preview_base: Option<Config>,
    /// Set in the `--quick-terminal` process (quick-terminal spec §3).
    pub(crate) quick: Option<crate::quick::State>,
}

impl App {
    /// Padding in points, as pixels at the window's DPI.
    fn pad_px(&self, pad: (u16, u16)) -> (i32, i32) {
        let s = self.win.dpi() as f32 / 96.0;
        (
            (f32::from(pad.0) * s).round() as i32,
            (f32::from(pad.1) * s).round() as i32,
        )
    }

    fn geometry(&self) -> Geometry {
        let m = self.fonts.get(0).metrics();
        // The tab bar keeps its size as the font changes: only the DPI moves it.
        let chrome = chrome::sizes_with_tab_width(self.win.dpi(), self.config.tab_width);
        Geometry {
            client: (self.size_px.0 as i32, self.size_px.1 as i32),
            cell: (m.w, m.h),
            pad: self.pad_px((self.config.window_padding_x, self.config.window_padding_y)),
            bar_h: chrome.bar_h,
            sidebar_cols: self.view.geometry().sidebar_cols,
            caption_w: titlebar::caption_width(self.win.dpi()),
            chrome,
        }
    }

    fn caption_rects(&self) -> [(Caption, Rect); 3] {
        titlebar::caption_rects(self.size_px.0 as i32, self.geometry().bar_h, self.win.dpi())
    }

    /// The caption button for a `WM_NCHITTEST` code.
    fn caption_of(ht: usize) -> Option<Caption> {
        match ht as isize {
            titlebar::HTMINBUTTON => Some(Caption::Minimize),
            titlebar::HTMAXBUTTON => Some(Caption::Maximize),
            titlebar::HTCLOSE => Some(Caption::Close),
            _ => None,
        }
    }

    fn nc_hit_test(&self, lparam: LPARAM) -> isize {
        if self.view.paste_dialog.is_some() || self.view.tab_popup().is_some() {
            return HTCLIENT as isize;
        }
        let mut pt = POINT {
            x: i32::from(lparam.0 as i16),
            y: i32::from((lparam.0 >> 16) as i16),
        };
        unsafe {
            let _ = ScreenToClient(self.win.hwnd(), &mut pt);
        }
        let g = NcGeom {
            client: (self.size_px.0 as i32, self.size_px.1 as i32),
            border: (8 * self.win.dpi() / 96) as i32,
            caption_h: self.geometry().bar_h,
            maximized: self.win.is_maximized(),
            caps: self.caption_rects(),
        };
        let interactive = !matches!(
            self.view.hit(pt.x, pt.y),
            Hit::Bar | Hit::Sidebar | Hit::None
        );
        titlebar::nc_hit(&g, pt.x, pt.y, interactive)
    }

    pub(crate) fn send_all(&mut self, msgs: Vec<ClientMsg>) {
        for m in msgs {
            // The quick terminal holds the quick workspace (server refuses it): show that window instead.
            if let ClientMsg::AttachWindow { workspace: Some(w) } = m
                && self.quick.is_none()
                && self
                    .view
                    .snapshot()
                    .workspaces
                    .iter()
                    .any(|ws| ws.id == w && ws.quick && ws.attached)
                && crate::quick::summon_other()
            {
                continue;
            }
            if let ClientMsg::Model(bratan_proto::model::ModelCmd::SelectTab(tab)) = &m {
                let tab = *tab;
                if self.link.send(m)
                    && self
                        .view
                        .snapshot()
                        .tab(tab)
                        .is_some_and(|target| self.grids.contains_key(&target.focused))
                {
                    for resize in self.view.select_local(tab) {
                        self.link.send(resize);
                    }
                    self.dirty = true;
                }
            } else {
                self.link.send(m);
            }
        }
    }

    fn send_pane(&self, pane: PaneId, cmd: PaneCmd) {
        self.link.send(ClientMsg::Cmd { pane, cmd });
    }

    fn send_focused(&self, cmd: PaneCmd) {
        if let Some(m) = self.view.input(cmd) {
            self.link.send(m);
        }
    }

    /// Normalised like every look's key, so a profile that sets nothing shares entry 0. Entry 0 is the
    /// chrome's font: it is `ui-font-size` (fixed), never the terminal's `font-size`.
    fn window_key(&self) -> FontKey {
        FontKey {
            families: self.config.ui_families(),
            size_pt: clamp_font_size(self.config.ui_font_size),
            features: self.config.font_feature.clone(),
        }
    }

    /// The look of a pane of `profile` (the window's for `None`) at `zoom` points, loading its font.
    fn look_for(&mut self, profile: Option<&str>, zoom: f32) -> Look {
        let p = profile.and_then(|n| self.spawn_ctx.profiles.iter().find(|p| p.name == n));
        let window = self.fonts.get(0);
        let a = appearance(p, &self.config, zoom, &|f| window.installed(f));
        if a.fell_back
            && let Some(fs) = p.and_then(|p| p.font.as_ref())
        {
            for f in fs
                .iter()
                .filter(|f| self.missing_fonts.insert((*f).clone()))
            {
                tracing::warn!(
                    "font `{f}` of profile `{}` is not installed; using font-family",
                    p.map_or("", |p| p.name.as_str())
                );
            }
        }
        let (pad, opacity) = (self.pad_px(a.pad), a.opacity);
        let key = if profile.is_none() {
            self.window_key()
        } else {
            FontKey {
                families: a.families,
                size_pt: a.size_pt,
                features: self.config.font_feature.clone(),
            }
        };
        let dpi = self.win.dpi();
        let font = self
            .fonts
            .get_or_load(&key, |k| {
                FontStack::new(&k.families, k.size_pt, dpi, &k.features)
            })
            .unwrap_or_else(|e| {
                tracing::warn!("font {:?} {}pt: {e}", key.families, key.size_pt);
                0
            });
        let m = self.fonts.get(font).metrics();
        Look {
            font,
            cell: (m.w, m.h),
            pad,
            opacity,
        }
    }

    /// Recompute the window look, every profile's and every zoomed pane's from the config; drop unused fonts.
    pub(crate) fn rebuild_looks(&mut self) {
        let window = self.look_for(None, 0.0);
        let names: Vec<String> = self
            .spawn_ctx
            .profiles
            .iter()
            .map(|p| p.name.clone())
            .collect();
        let by_profile = names
            .into_iter()
            .map(|n| (n.clone(), self.look_for(Some(&n), 0.0)))
            .collect();
        let msgs = self.view.set_looks(window, by_profile);
        self.send_all(msgs);
        for (pane, profile, delta) in self.view.zoomed_panes() {
            let look = self.look_for(Some(&profile), delta);
            let msgs = self.view.set_zoom(pane, delta, look);
            self.send_all(msgs);
        }
        self.fonts.retain(&self.view.used_fonts());
        self.dirty = true;
    }

    /// New font table and atlas (DPI or font config changed), then every look again.
    pub(crate) fn rebuild_fonts(&mut self) {
        let key = self.window_key();
        // Both or neither: a new table reuses ids, so it must never meet the old atlas.
        match (
            FontStack::new(&key.families, key.size_pt, self.win.dpi(), &key.features),
            GlyphAtlas::new(&self.gpu, 2048),
        ) {
            (Ok(f), Ok(a)) => (self.fonts, self.atlas) = (FontTable::new(key, f), a),
            (Err(e), _) => tracing::warn!("font: {e}"),
            (_, Err(e)) => tracing::warn!("atlas: {e}"),
        }
        self.rebuild_looks();
        self.resize(self.size_px.0, self.size_px.1);
        // Cached rows hold glyph and face ids from the old fonts; drop them and get every row re-sent even if
        // the cell size is unchanged.
        self.grids.clear();
        for (p, _) in self.view.visible() {
            self.send_pane(p, PaneCmd::Redraw);
        }
    }

    pub(crate) fn refresh_geometry(&mut self) {
        let msgs = self.view.set_geometry(self.geometry());
        self.send_all(msgs);
    }

    fn resize(&mut self, w: u32, h: u32) {
        self.size_px = (w, h);
        self.refresh_geometry();
        if let Err(e) = self.sc.resize(w, h) {
            tracing::warn!("swap chain resize to {w}x{h}: {e}");
        }
        self.dirty = true;
    }

    fn send_key(&mut self, ev: KeyEvent) {
        if self.server_stopped {
            if ev.code == KeyCode::Enter && ev.action != bratan_proto::KeyAction::Release {
                self.reconnect();
            }
            return;
        }
        if let Some(m) = self.view.restart_key(&ev) {
            self.link.send(m);
            return;
        }
        if self
            .view
            .focused()
            .is_some_and(|p| self.view.pane_exit(p).is_some())
        {
            return; // an exited shell takes no input
        }
        self.send_focused(PaneCmd::Key(ev));
    }

    fn on_key(&mut self, ev: KeyEvent) {
        use bratan_proto::KeyAction;
        match ev.action {
            KeyAction::Release if self.paste_keys.remove(&ev.code) => return,
            KeyAction::Repeat if self.paste_keys.contains(&ev.code) => return,
            _ => {}
        }
        if let Some(dialog) = &mut self.view.paste_dialog {
            if ev.action == KeyAction::Press {
                self.paste_keys.insert(ev.code);
                self.dirty = true;
                if let Some(button) = dialog.key(ev.code, ev.mods) {
                    self.finish_paste(button);
                }
            }
            return;
        }
        if matches!(self.view.tab_popup(), Some(Mode::RenameTab(_)))
            && ev.mods.has(Mods::CTRL)
            && key_char(ev.code) == Some('v')
        {
            if ev.action == bratan_proto::KeyAction::Press
                && let Some(Clip::Text(t)) = read_clipboard(self.win.hwnd())
            {
                self.view.palette_text(&t);
                self.request_redraw();
            }
            return;
        }
        if let Some(out) = self.view.palette_key(&ev, &self.spawn_ctx) {
            self.run_out(out);
            self.dirty = true;
            return;
        }
        if self.view.menu().is_some() {
            return self.menu_key(ev);
        }
        if self.view.settings().is_some() {
            return self.settings_key(ev);
        }
        if let Some(out) = self.view.find_key(&ev) {
            self.run_out(out);
            self.dirty = true;
            return;
        }
        if ev.action == bratan_proto::KeyAction::Release {
            return self.send_key(ev);
        }
        match self.matcher.feed(&ev, Instant::now()) {
            Match::Action(a) => self.action(a),
            Match::Pending => {}
            Match::None(keys) => keys.into_iter().for_each(|k| self.send_key(k)),
        }
    }

    /// While the new-tab menu is open it takes every key. A bound Ctrl chord closes it and runs (its own
    /// binding just closes it).
    fn menu_key(&mut self, ev: KeyEvent) {
        self.dirty = true;
        if ev.action != bratan_proto::KeyAction::Release && ev.mods.has(Mods::CTRL) {
            match self.matcher.feed(&ev, Instant::now()) {
                Match::Action(a) => {
                    self.view.close_menu();
                    if a != Action::OpenNewTabMenu {
                        self.action(a);
                    }
                }
                _ => self.matcher.reset(),
            }
            return;
        }
        if let Some(o) = self.view.menu_mut().and_then(|m| m.key(&ev)) {
            self.menu_outcome(o);
        }
    }

    fn menu_outcome(&mut self, o: MenuOutcome) {
        self.view.close_menu();
        self.dirty = true;
        match menu_action(o) {
            Some(MenuDo::Action(a)) => self.action(a),
            Some(MenuDo::Split(i)) => {
                let out = self.view.split_profile(i, &self.spawn_ctx);
                self.run_out(out);
            }
            None => {}
        }
    }

    /// While the panel is open it takes every key; of the bound actions only the panel's own and the
    /// palette's still run.
    fn settings_key(&mut self, ev: KeyEvent) {
        self.dirty = true;
        self.view.cancel_tooltip();
        if ev.action != bratan_proto::KeyAction::Release && ev.mods.has(Mods::CTRL) {
            if key_char(ev.code) == Some('v')
                && let Some(settings) = self.view.settings_mut()
                && settings.text_edit().is_some()
            {
                if ev.action == bratan_proto::KeyAction::Press
                    && let Some(Clip::Text(value)) = read_clipboard(self.win.hwnd())
                {
                    settings.text(value.lines().next().unwrap_or_default());
                }
                return;
            }
            match self.matcher.feed(&ev, Instant::now()) {
                Match::Action(
                    a @ (Action::OpenSettings
                    | Action::CommandPalette
                    | Action::NextTab
                    | Action::PreviousTab
                    | Action::GotoTab(_)),
                ) => self.action(a),
                Match::Action(Action::CloseTab | Action::CloseSurface) => self.close_settings(),
                // A sequence prefix must not time out into the terminal later.
                _ => self.matcher.reset(),
            }
            return;
        }
        let edit = self
            .view
            .settings_mut()
            .and_then(|s| s.key(&ev, &self.config));
        if let Some(e) = edit {
            self.apply_edit(e);
        }
    }

    fn toggle_settings(&mut self) {
        // The gear brings the settings tab to the front, as clicking any tab does.
        if self.view.settings_open() {
            self.view.show_settings();
            self.dirty = true;
            return;
        }
        let mut themes: Vec<String> = std::fs::read_dir(themes_dir())
            .map(|d| {
                d.filter_map(|e| e.ok()?.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        themes.sort();
        let sources = Sources {
            themes,
            fonts: crate::font::monospace_families(),
            profiles: self
                .spawn_ctx
                .profiles
                .iter()
                .map(|p| p.name.clone())
                .collect(),
        };
        let rows = crate::reload::row_states(crate::reload::path(self), &self.rs.diags);
        self.matcher.reset();
        self.view.open_settings(SettingsView::new(sources, rows));
        self.dirty = true;
    }

    fn close_settings(&mut self) {
        self.revert_preview();
        self.view.close_settings();
        self.dirty = true;
    }

    fn dismiss_settings_list(&mut self) {
        if let Some(settings) = self.view.settings_mut()
            && settings.list().is_some()
        {
            if let Some(edit) = settings.drop_list() {
                self.apply_edit(edit);
            }
            self.view.cancel_tooltip();
            self.dirty = true;
        }
    }

    fn revert_preview(&mut self) {
        if let Some(c) = self.preview_base.take() {
            crate::reload::apply_config(self, c);
        }
    }

    /// After any reload, the open panel's read-only rows and warning marks follow the file.
    pub(crate) fn settings_reloaded(&mut self) {
        if self.view.settings_open() {
            let rows = crate::reload::row_states(crate::reload::path(self), &self.rs.diags);
            if let Some(s) = self.view.settings_mut_any() {
                s.set_rows(rows);
                s.set_profiles(
                    self.spawn_ctx
                        .profiles
                        .iter()
                        .map(|p| p.name.clone())
                        .collect(),
                );
            }
        }
    }

    fn apply_edit(&mut self, e: Edit) {
        use bratan_config::edit;
        let path = crate::reload::path(self).to_path_buf();
        match e {
            Edit::Set { key, value, which } => {
                self.save(&path, |s| edit::set(s, key, &value, which))
            }
            Edit::Append { key, value } => {
                let line = edit::append("", key, &value);
                let (_, diagnostics) = bratan_config::parse_str(&line, &path, &themes_dir());
                if let Some(error) = diagnostics.first() {
                    crate::reload::toast_text(self, "settings", error.message.clone());
                } else {
                    self.save(&path, |src| edit::append(src, key, &value));
                }
            }
            Edit::Unset { key } => self.save(&path, |s| edit::unset(s, key)),
            Edit::Preview { key, value, which } => match edit::read(&path) {
                // The parser stays the only thing that interprets values, previews included.
                Ok(src) => {
                    let (c, _) = bratan_config::parse_str(
                        &edit::set(&src, key, &value, which),
                        &path,
                        &themes_dir(),
                    );
                    if self.preview_base.is_none() {
                        self.preview_base = Some(self.config.clone());
                    }
                    crate::reload::apply_config(self, c);
                }
                Err(e) => crate::reload::toast_text(
                    self,
                    "settings",
                    format!("Couldn't read settings: {e}"),
                ),
            },
            Edit::Revert => self.revert_preview(),
            Edit::Close => self.close_settings(),
            Edit::OpenFile(file) => self.open_in_editor(file.unwrap_or(path)),
            Edit::DefaultTerminal => crate::default_terminal::Status::read().choose(self.win.hwnd()),
        }
        self.dirty = true;
    }

    fn save(&mut self, path: &std::path::Path, f: impl FnOnce(&str) -> String) {
        match bratan_config::edit::write(path, f) {
            Ok(()) => {
                self.preview_base = None;
                // Apply now rather than after the watcher's debounce; its reload then changes nothing.
                crate::reload::reload(self);
            }
            Err(e) => {
                self.revert_preview();
                crate::reload::toast_text(self, "settings", format!("Couldn't save settings: {e}"));
            }
        }
    }

    /// Open `file` in the program registered for `.txt` (the config has no extension), else Notepad.
    fn open_in_editor(&mut self, file: PathBuf) {
        if !file.exists()
            && let Err(e) = bratan_config::edit::write(&file, str::to_string)
        {
            return crate::reload::toast_text(
                self,
                "settings",
                format!("Couldn't create {}: {e}", file.display()),
            );
        }
        let spawned = txt_editor()
            .is_some_and(|exe| std::process::Command::new(exe).arg(&file).spawn().is_ok());
        if !spawned && let Err(e) = std::process::Command::new("notepad.exe").arg(&file).spawn() {
            tracing::warn!("open {}: {e}", file.display());
        }
    }

    fn toggle_menu(&mut self) {
        if self.view.menu().is_some() {
            self.view.close_menu();
        } else {
            self.view.open_menu(&self.spawn_ctx);
        }
        self.request_redraw();
    }

    pub(crate) fn action(&mut self, a: Action) {
        match a {
            Action::Copy => self.send_focused(PaneCmd::CopySelection),
            Action::Paste => self.paste(),
            Action::IncreaseFontSize(d) => self.zoom(|z| z + d),
            Action::DecreaseFontSize(d) => self.zoom(|z| z - d),
            Action::ResetFontSize => self.zoom(|_| 0.0),
            Action::ScrollPageUp => self.scroll(ScrollTo::PageUp),
            Action::ScrollPageDown => self.scroll(ScrollTo::PageDown),
            Action::ScrollToTop => self.scroll(ScrollTo::Top),
            Action::ScrollToBottom => self.scroll(ScrollTo::Bottom),
            Action::ClearScreen => self.send_focused(PaneCmd::Text("\x0c".into())),
            Action::ReloadConfig | Action::ToggleFrameOverlay | Action::Unbind => {
                crate::reload::action(self, a)
            }
            Action::ImportWtProfiles => {
                // The config watcher reloads the written file.
                let text = match bratan_config::wt::load() {
                    None => "Couldn't import: Windows Terminal's settings.json was not found"
                        .to_string(),
                    Some(Err(e)) => format!("Couldn't import: {e}"),
                    Some(Ok(wt)) => match bratan_config::wt::import(
                        crate::reload::path(self),
                        &themes_dir(),
                        &wt,
                    ) {
                        Ok(r) => format!("Imported {} Windows Terminal profiles", r.imported()),
                        Err(e) => format!("Couldn't import: {e}"),
                    },
                };
                crate::reload::toast_text(self, "import", text);
            }
            _ => {
                let out = self.view.action(a, &self.spawn_ctx);
                self.run_out(out);
            }
        }
        self.dirty = true;
    }

    /// Carry out what a view action asked for: messages, confirmations, UI.
    fn run_out(&mut self, out: Out) {
        self.mark_closing(&out.msgs);
        self.send_all(out.msgs);
        if let Some(a) = out.app {
            self.action(a);
        }
        if let Some(pane) = out.confirm_close
            && self.confirm("A process is still running in this terminal. End it?")
        {
            self.closing.insert(pane);
            let msgs = self.view.close_pane(pane);
            self.send_all(msgs);
        }
        if let Some(ws) = out.confirm_close_workspace
            && self.confirm("Processes are still running in this workspace. Close it?")
        {
            let msgs = self.view.close_workspace(ws);
            self.send_all(msgs);
        }
        match out.ui {
            Some(Ui::NewWindow) => self.new_window(),
            Some(Ui::CloseTab(id)) => self.close_tab(id),
            Some(Ui::Palette) => self.view.open_palette(Mode::Palette, &self.spawn_ctx),
            Some(Ui::Picker) => self.view.open_palette(Mode::Picker, &self.spawn_ctx),
            Some(Ui::MoveTab) => self.view.open_palette(Mode::MoveTab, &self.spawn_ctx),
            Some(Ui::Settings) => self.toggle_settings(),
            Some(Ui::NewTabMenu) => self.toggle_menu(),
            None => {}
        }
    }

    fn confirm(&self, text: &str) -> bool {
        let text = wide(text);
        unsafe {
            MessageBoxW(
                Some(self.win.hwnd()),
                PCWSTR(text.as_ptr()),
                windows::core::w!("Bratan"),
                MB_YESNO | MB_ICONQUESTION,
            ) == IDYES
        }
    }

    /// Another window is another client process: it attaches the most recently detached workspace or makes one.
    fn new_window(&self) {
        if let Ok(exe) = std::env::current_exe()
            && let Err(e) = std::process::Command::new(exe).spawn()
        {
            tracing::warn!("new window: {e}");
        }
    }

    /// Change the focused pane's zoom delta (spec §3.4); chrome keeps the window font.
    fn zoom(&mut self, delta: impl FnOnce(f32) -> f32) {
        let Some(pane) = self.view.focused() else {
            return;
        };
        if self.fonts.exhausted() {
            self.rebuild_fonts();
            if self.fonts.exhausted() {
                return;
            }
        }
        let profile = self.view.snapshot().pane(pane).map(|m| m.profile.clone());
        let p = profile
            .as_deref()
            .and_then(|n| self.spawn_ctx.profiles.iter().find(|p| p.name == n));
        // Keep the delta inside the clamp, so zooming back from a limit takes effect at once.
        let base = appearance(p, &self.config, 0.0, &|_| true).size_pt;
        let delta =
            crate::view::round_zoom(clamp_font_size(base + delta(self.view.zoom(pane))) - base);
        let look = self.look_for(profile.as_deref(), delta);
        let msgs = self.view.set_zoom(pane, delta, look);
        self.send_all(msgs);
        self.fonts.retain(&self.view.used_fonts());
        // Cached rows hold the old font's glyph and face ids, even if the cell size is unchanged; the
        // pane shows its fill until the redraw arrives.
        self.grids.remove(&pane);
        self.send_pane(pane, PaneCmd::Redraw);
    }

    fn scroll(&mut self, s: ScrollTo) {
        self.send_focused(PaneCmd::Scroll(s));
    }

    fn paste(&mut self) {
        if let Some(pane) = self.view.focused() {
            self.paste_into(pane);
        }
    }

    fn paste_into(&mut self, pane: PaneId) {
        if let Some(text) = self.paste_text(pane) {
            let cmd = if self.config.paste_warning {
                PaneCmd::Paste(text)
            } else {
                PaneCmd::PasteConfirmed(text)
            };
            self.send_pane(pane, cmd);
        }
    }

    fn finish_paste(&mut self, button: PasteButton) {
        if let Some(msg) = self.view.finish_paste(button) {
            self.link.send(msg);
        }
        self.request_redraw();
    }

    /// What a paste into `pane` sends: the clipboard's text, else copied files' paths, else a copied
    /// image saved as a PNG and its path, when an agent runs in the pane (other programs can't use it).
    fn paste_text(&mut self, pane: PaneId) -> Option<String> {
        let clip = read_clipboard(self.win.hwnd())?;
        let meta = self.view.snapshot().pane(pane);
        let agent = meta.is_some_and(|m| m.agent.is_some());
        let wsl = meta.is_some_and(|m| {
            matches!(
                self.spawn_ctx.profile(Some(&m.profile)).kind,
                bratan_server::profile::ShellKind::Wsl { .. }
            )
        });
        let toast = |app: &mut Self, text: String| crate::reload::toast_text(app, "paste", text);
        match clip {
            Clip::Text(t) => Some(t),
            Clip::Files(f) => Some(crate::paste::paths_text(&f, wsl)),
            Clip::Image(_) if !agent => {
                toast(
                    self,
                    "The clipboard holds an image; it pastes only into an agent".into(),
                );
                None
            }
            Clip::Image(None) => {
                toast(self, "Couldn't read the clipboard image".into());
                None
            }
            Clip::Image(Some(png)) => match crate::paste::save_png(
                &std::env::temp_dir().join("bratan"),
                &png,
                std::time::SystemTime::now(),
            ) {
                Ok(p) => Some(crate::paste::paths_text(&[p.display().to_string()], wsl)),
                Err(e) => {
                    toast(self, format!("Couldn't save the clipboard image: {e}"));
                    None
                }
            },
        }
    }

    /// Close one tab, asking first if a shell in it is still running.
    /// Esc or a lost capture during a tab drag: the tab goes back where it started.
    fn cancel_tab_drag(&mut self) {
        let msgs = self.view.cancel_tab_drag();
        self.send_all(msgs);
        self.view.end_drag();
        self.view.release();
        self.dirty = true;
        unsafe {
            let _ = ReleaseCapture();
        }
    }

    fn close_tab(&mut self, tab: TabId) {
        let out = self.view.request_tab_close(tab, &self.spawn_ctx);
        self.run_out(out);
        self.request_redraw();
    }

    fn confirm_tab_close(&mut self, tab: TabId) {
        if self
            .view
            .snapshot()
            .tab(tab)
            .is_some_and(|target| Some(target.workspace) == self.view.workspace())
        {
            self.view
                .open_palette(Mode::ConfirmTab(tab), &self.spawn_ctx);
            self.request_redraw();
        }
    }

    /// Remember the panes these messages close, so their exit events are not mistaken for the shell
    /// exiting on its own: that would close the window when one pane is left.
    fn mark_closing(&mut self, msgs: &[ClientMsg]) {
        let snap = self.view.snapshot().clone();
        for m in msgs {
            if let ClientMsg::Model(cmd) = m {
                match cmd {
                    bratan_proto::model::ModelCmd::ClosePane(p) => {
                        self.closing.insert(*p);
                    }
                    bratan_proto::model::ModelCmd::CloseTab(t) => {
                        if let Some(tab) = snap.tab(*t) {
                            self.closing.extend(tab.root.leaves());
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Window X: close the window, keep the workspace's shells running in the server for the next launch.
    fn detach_and_close(&mut self) {
        if self.quick.is_none() && !self.delegated {
            self.win.save_placement();
        }
        if !self.server_stopped {
            self.link.finish(ClientMsg::DetachWindow);
        }
        unsafe {
            let _ = DestroyWindow(self.win.hwnd());
        }
    }

    fn reconnect(&mut self) {
        match attach_with_restart(self.win.hwnd(), &self.pipe_name) {
            Some(link) => {
                start_forwarder(
                    &link,
                    self.forward_tx.clone(),
                    self.woken.clone(),
                    self.server_lost.clone(),
                    self.win.hwnd(),
                );
                match &self.quick {
                    Some(st) if st.attached => _ = link.send(ClientMsg::AttachQuick),
                    Some(_) => _ = link.send(ClientMsg::QuickTerminal), // not summoned yet: it attaches on the first show
                    None => {
                        _ = link.send(ClientMsg::AttachWindow { workspace: None });
                        _ = link.send(ClientMsg::ExitOnLastWindow(
                            self.config.server_exit_on_last_window,
                        ));
                    }
                }
                self.link = link;
                self.foreground = false; // a new server starts at false; resent by the next sync
                self.view.on_reconnect();
                self.grids.clear();
                self.server_stopped = false;
                self.dirty = true;
            }
            None => self.quit = true,
        }
    }

    fn mouse(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        let mut x = i32::from((lparam.0 & 0xffff) as i16);
        let mut y = i32::from(((lparam.0 >> 16) & 0xffff) as i16);
        if msg == WM_MOUSEMOVE {
            // Clear hover on exit even when a modal dialog owns the pointer.
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.win.hwnd(),
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut track);
            }
        }
        let geom = self.view.geometry();
        if let Some(dialog) = &mut self.view.paste_dialog {
            let hit = dialog.layout(geom.client, geom.cell).hit(x, y);
            match msg {
                WM_MOUSEMOVE if dialog.hovered != hit => {
                    dialog.hovered = hit;
                    self.dirty = true;
                }
                WM_LBUTTONDOWN => {
                    dialog.pressed = hit;
                    self.dirty = true;
                }
                WM_LBUTTONUP => {
                    if let Some(button) = dialog.pressed.take()
                        && hit == Some(button)
                    {
                        self.finish_paste(button);
                    }
                    self.dirty = true;
                }
                _ => {}
            }
            return;
        }
        if let Some(mode) = self.view.tab_popup() {
            let layout = self.view.palette_layout().unwrap();
            let y = y - self.popup_offset_y;
            let row = layout
                .rows
                .iter()
                .find(|(_, r)| r.contains(x, y))
                .map(|(i, _)| *i);
            match msg {
                WM_MOUSEMOVE if matches!(mode, Mode::TabMenu(..)) => {
                    if let Some(i) = row {
                        self.view.popup_select(i);
                        self.dirty = true;
                    }
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                    if let Some(i) = row.filter(|_| msg == WM_LBUTTONDOWN) {
                        self.view.popup_select(i);
                        let out = self.view.accept_palette(&self.spawn_ctx);
                        self.run_out(out);
                    } else if !layout.panel.contains(x, y) && matches!(mode, Mode::TabMenu(..)) {
                        self.view.dismiss_popup();
                    } else if matches!(mode, Mode::RenameTab(_)) {
                        self.view.popup_select(0);
                    }
                    self.request_redraw();
                }
                _ => {}
            }
            return;
        }
        let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
        let alt = unsafe { GetKeyState(i32::from(VK_MENU.0)) } < 0;
        if msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16;
            // Wheel coordinates are screen-relative.
            let mut pt = POINT { x, y };
            unsafe {
                let _ = ScreenToClient(self.win.hwnd(), &mut pt);
            }
            let hit = self.view.hit(pt.x, pt.y);
            if matches!(
                hit,
                Hit::Tab(_) | Hit::TabClose(_) | Hit::SettingsTab
                    | Hit::SettingsTabClose | Hit::Bar | Hit::NewTab
            ) {
                let n = wheel_notches(&mut self.tab_wheel_acc, delta);
                let steps = if msg == WM_MOUSEHWHEEL { n } else { -n };
                self.dirty |= self.view.scroll_tabs(steps);
                return;
            }
            if msg == WM_MOUSEHWHEEL {
                return;
            }
            // A popup owns even partial notches, empty results and attempts past either end.
            if let Hit::Settings(h) = hit
                && h.in_list()
                && let Some(settings) = self.view.settings_mut()
            {
                settings.list_wheel(delta, Instant::now());
                self.view.cancel_tooltip();
                self.dirty = true;
                return;
            }
            let n = wheel_notches(&mut self.wheel_acc, delta);
            if n == 0 {
                return;
            }
            match hit {
                Hit::PaletteRow(_) | Hit::Palette => {
                    self.view.scroll_palette(-n);
                    self.dirty = true;
                    return;
                }
                Hit::Settings(_) => {
                    self.dismiss_settings_list();
                    self.view.scroll_settings(-n);
                    self.dirty = true;
                    return;
                }
                Hit::Menu(_) => return,
                _ => {}
            }
            let pane = match hit {
                Hit::Pane(p) => Some(p),
                _ => self.view.focused(),
            };
            let Some((pane, rect)) =
                pane.and_then(|p| self.view.panes.get(&p).map(|v| (p, v.rect)))
            else {
                return;
            };
            let button = if n > 0 {
                MouseButton::WheelUp
            } else {
                MouseButton::WheelDown
            };
            let pad = self.view.look(pane).pad;
            for _ in 0..n.unsigned_abs() {
                let ev = MouseEvent {
                    x_px: (pt.x - rect.x - pad.0) as f32,
                    y_px: (pt.y - rect.y - pad.1) as f32,
                    button: Some(button),
                    action: MouseAction::Press,
                    mods: Mods(0),
                };
                self.send_pane(pane, PaneCmd::Mouse(ev));
            }
            return;
        }
        if self.view.dragging() || self.view.dragging_tab() {
            match msg {
                WM_MOUSEMOVE => {
                    let msgs = if self.view.dragging_tab() {
                        self.view.drag_tab(x, y)
                    } else {
                        self.view.drag_divider(x, y)
                    };
                    self.send_all(msgs);
                    self.dirty = true;
                }
                WM_LBUTTONUP => {
                    if self.view.dragging_tab() {
                        self.view.hover_at(x, y);
                    }
                    let msgs = self.view.drop_tab();
                    self.send_all(msgs);
                    self.view.end_drag();
                    self.view.release();
                    self.dirty = true;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                _ => {}
            }
            return;
        }
        if msg == WM_MOUSEMOVE {
            let before = self.view.floating_sidebar();
            self.view.pointer_moved(x, y, Instant::now());
            self.dirty |= before != self.view.floating_sidebar();
            self.dirty |= self.view.hover_at(x, y);
        }
        let hit = self.view.hit(x, y);
        if msg == WM_LBUTTONUP && self.view.pressed().is_some() {
            self.view.release();
            self.dirty = true;
        }
        if msg == WM_LBUTTONDOWN
            && let Some(out) = self.view.palette_click(&hit, &self.spawn_ctx)
        {
            self.dirty = true;
            return self.run_out(out);
        }
        // A press while the new-tab menu is open: a row acts; anywhere else, its button included, closes
        // it (and the press goes no further).
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) && self.view.menu().is_some() {
            self.dirty = true;
            match hit {
                Hit::Menu(h) if msg == WM_LBUTTONDOWN => {
                    if let Some(o) = self.view.menu_mut().and_then(|m| m.click(&h, alt)) {
                        self.menu_outcome(o);
                    }
                }
                Hit::Menu(_) => {}
                _ => self.view.close_menu(),
            }
            return;
        }
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN)
            && self.view.settings().is_some_and(|s| s.list().is_some())
            && !matches!(hit, Hit::Settings(h) if h.in_list())
        {
            self.dismiss_settings_list();
            return;
        }
        if msg == WM_RBUTTONDOWN && self.view.palette().is_none() {
            if hit == Hit::NewTab {
                return self.toggle_menu();
            }
            if self.view.open_tab_menu(&hit, x, y, &self.spawn_ctx) {
                self.request_redraw();
                return;
            }
        }
        // Settings owns the content area. Only switching to a terminal restores the workspace sidebar.
        if msg == WM_LBUTTONDOWN && self.view.settings().is_some() {
            self.dirty = true;
            match hit {
                Hit::Settings(h) => {
                    self.view.cancel_tooltip();
                    if h != SettingsHit::Panel {
                        self.view.press(hit.clone());
                    }
                    let edit = self
                        .view
                        .settings_mut()
                        .and_then(|s| s.click(&h, &self.config));
                    if let Some(e) = edit {
                        self.apply_edit(e);
                    }
                    return;
                }
                Hit::SettingsTabClose => return self.close_settings(),
                // A tab like any other: clicking the selected tab or the gear changes nothing.
                Hit::SettingsTab | Hit::TabClose(_) => {}
                Hit::Gear => {
                    self.view.press(hit);
                    return;
                }
                // Another tab takes the window; the settings tab stays open, waiting to be picked again.
                Hit::Tab(_) | Hit::NewTab => self.view.hide_settings(),
                _ => return,
            }
        }
        if msg == WM_LBUTTONDOWN {
            if !matches!(
                hit,
                Hit::Pane(_)
                    | Hit::Divider(_)
                    | Hit::Sidebar
                    | Hit::Bar
                    | Hit::None
                    | Hit::PaletteRow(_)
                    | Hit::Palette
            ) {
                self.view.press(hit.clone());
                self.dirty = true;
            }
            match hit {
                Hit::Workspace(w) => {
                    if self.view.workspace_double_click(w, Instant::now()) {
                        self.view.open_rename(w);
                        self.dirty = true;
                        return;
                    }
                    let msgs = self.view.workspace_click(w);
                    return self.send_all(msgs);
                }
                Hit::NewWorkspace => return self.action(Action::NewWorkspace),
                Hit::Gear => return self.toggle_settings(),
                Hit::SidebarTab(t) => {
                    let msgs = self.view.tab_click(t);
                    self.send_all(msgs);
                    // A press on one of this workspace's tabs may become a drag onto another workspace.
                    self.view.start_sidebar_tab_drag(t);
                    if self.view.dragging_tab() {
                        unsafe {
                            SetCapture(self.win.hwnd());
                        }
                    }
                    return;
                }
                Hit::Agent(p) => {
                    let msgs = self.view.focus_pane(p);
                    return self.send_all(msgs);
                }
                Hit::Divider(i) => {
                    self.view.start_divider_drag(i);
                    unsafe {
                        SetCapture(self.win.hwnd());
                    }
                    return;
                }
                Hit::Tab(t) => {
                    self.send_all(self.view.tab_click(t));
                    // A press on a tab may become a drag along the bar (reorder).
                    self.view.grab_tab(t, x);
                    unsafe {
                        SetCapture(self.win.hwnd());
                    }
                    return;
                }
                Hit::TabClose(t) => return self.close_tab(t),
                Hit::SettingsTab => {
                    self.view.grab_settings(x);
                    unsafe {
                        SetCapture(self.win.hwnd());
                    }
                    return;
                }
                Hit::SettingsTabClose => return self.close_settings(),
                Hit::NewTab => return self.action(Action::NewTab),
                Hit::Pane(p) => {
                    let msgs = self.view.pane_click(p);
                    self.send_all(msgs);
                }
                _ => return,
            }
        }
        let pane = self.mouse_down.or(if let Hit::Pane(p) = hit {
            Some(p)
        } else {
            None
        });
        let Some(pane) = pane else { return };
        let (copy_on_select, right_paste) = (
            self.config.copy_on_select,
            self.config.right_click_action == RightClick::Paste,
        );
        let right_menu = self.config.right_click_action == RightClick::Menu;
        let (mut open_menu, mut paste) = (false, false);
        let look = self.view.look(pane);
        let (m, pad) = (self.fonts.get(look.font).metrics(), look.pad);
        let Some(pv) = self.view.panes.get_mut(&pane) else {
            return;
        };
        let (ox, oy) = (pv.rect.x + pad.0, pv.rect.y + pad.1);
        // Ctrl+click on a URL opens it, even when the program in the pane tracks the mouse.
        if msg == WM_LBUTTONDOWN && unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0 {
            let (cx, cy) = pixel_to_cell(
                x.max(ox) as f32,
                y.max(oy) as f32,
                (ox as f32, oy as f32),
                &m,
            );
            if let Some(url) = self.grids.get(&pane).and_then(|g| g.url_at(cx, cy)) {
                return open_url(&url);
            }
        }
        if pv.mouse_tracking && !shift {
            let (button, action) = match msg {
                WM_LBUTTONDOWN => (Some(MouseButton::Left), MouseAction::Press),
                WM_LBUTTONUP => (Some(MouseButton::Left), MouseAction::Release),
                WM_RBUTTONDOWN => (Some(MouseButton::Right), MouseAction::Press),
                WM_RBUTTONUP => (Some(MouseButton::Right), MouseAction::Release),
                WM_MBUTTONDOWN => (Some(MouseButton::Middle), MouseAction::Press),
                WM_MBUTTONUP => (Some(MouseButton::Middle), MouseAction::Release),
                _ => (None, MouseAction::Motion),
            };
            let ev = MouseEvent {
                x_px: (x - ox) as f32,
                y_px: (y - oy) as f32,
                button,
                action,
                mods: Mods(0),
            };
            return self.send_pane(pane, PaneCmd::Mouse(ev));
        }
        x = x.max(ox);
        y = y.max(oy);
        let cell = pixel_to_cell(x as f32, y as f32, (ox as f32, oy as f32), &m);
        let cell = (
            cell.0.min(pv.cells.0.saturating_sub(1)),
            cell.1.min(pv.cells.1.saturating_sub(1)),
        );
        let mut out = Vec::new();
        match msg {
            WM_LBUTTONDOWN => {
                self.mouse_down = Some(pane);
                out.push(match pv.sel.press(cell, Instant::now(), alt) {
                    SelAction::Start => PaneCmd::SetSelection(None),
                    SelAction::Word { x, y } => PaneCmd::SelectWord { x, y },
                    SelAction::Line { y } => PaneCmd::SelectLine { y },
                });
            }
            WM_MOUSEMOVE if self.mouse_down.is_some() => {
                if let Some(r) = pv.sel.drag(cell) {
                    out.push(PaneCmd::SetSelection(Some(r)));
                }
            }
            WM_LBUTTONUP => {
                self.mouse_down = None;
                if pv.sel.release().is_some() && copy_on_select {
                    out.push(PaneCmd::CopySelection);
                }
            }
            WM_RBUTTONDOWN if right_paste => paste = true,
            // Only reached without mouse tracking: a program that tracks the mouse got the click above.
            WM_RBUTTONDOWN if right_menu => open_menu = true,
            _ => {}
        }
        for c in out {
            self.send_pane(pane, c);
        }
        if paste {
            self.paste_into(pane);
        }
        if open_menu {
            self.context_menu(pane, x, y);
        }
    }

    /// `right-click-action = menu`: focus the pane, then run the chosen row's action on it.
    fn context_menu(&mut self, pane: PaneId, x: i32, y: i32) {
        let msgs = self.view.pane_click(pane);
        self.send_all(msgs);
        self.view.focus_local(pane);
        let has_selection = self
            .grids
            .get(&pane)
            .is_some_and(GridRenderer::has_selection);
        let items = chrome::context_menu(has_selection, &self.config.keybinds);
        let rows = items.iter().map(|item| {
            let flags = match item.action {
                None => MF_SEPARATOR,
                Some(_) if item.enabled => MF_STRING,
                Some(_) => MF_STRING | MF_GRAYED,
            };
            (item.label.as_str(), flags)
        });
        if let Some(a) = self
            .popup_choice(x, y, rows)
            .and_then(|i| items.get(i))
            .and_then(|it| it.action)
        {
            self.action(a);
        }
    }

    fn popup_choice<'a>(
        &self,
        x: i32,
        y: i32,
        rows: impl IntoIterator<
            Item = (
                &'a str,
                windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
            ),
        >,
    ) -> Option<usize> {
        let hwnd = self.win.hwnd();
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            for (i, (text, flags)) in rows.into_iter().enumerate() {
                let label = wide(text);
                let _ = AppendMenuW(menu, flags, i + 1, PCWSTR(label.as_ptr()));
            }
            let mut pt = POINT { x, y };
            let _ = ClientToScreen(hwnd, &mut pt);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            )
            .0 as usize;
            let _ = DestroyMenu(menu);
            id.checked_sub(1)
        }
    }

    fn on_msg(&mut self, hwnd: HWND, msg: WinMsg) -> Option<LRESULT> {
        match msg {
            WinMsg::Resize { w, h } => {
                self.resize(w, h);
                self.render_now(true);
            }
            WinMsg::DpiChanged { suggested: r, .. } => {
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                let (w, h) = self.win.client_size();
                self.size_px = (w, h);
                self.rebuild_fonts();
            }
            WinMsg::Close => {
                if self.view.paste_dialog.is_some() {
                    self.finish_paste(PasteButton::Close);
                    return Some(LRESULT(0));
                }
                // The quick terminal hides; its process and workspace stay (spec §3.3).
                if self.quick.is_some() {
                    crate::quick::hide(self);
                } else {
                    self.detach_and_close();
                }
                return Some(LRESULT(0));
            }
            WinMsg::Raw {
                msg,
                wparam,
                lparam,
            } => match msg {
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    let vk = wparam.0 as u16;
                    let mut state = [0u8; 256];
                    unsafe {
                        let _ = GetKeyboardState(&mut state);
                    }
                    if vk == VK_ESCAPE.0 && self.view.dragging_tab() {
                        self.cancel_tab_drag();
                        return Some(LRESULT(0));
                    }
                    if msg == WM_SYSKEYDOWN
                        && vk == VK_F4.0
                        && self.view.paste_dialog.is_none()
                        && !self.paste_keys.contains(&KeyCode::F4)
                    {
                        return None; // Alt+F4 closes the window as usual.
                    }
                    if self.view.paste_dialog.is_none() && msg == WM_SYSKEYDOWN && vk == VK_SPACE.0
                    {
                        // Alt+Space: the window menu. Keys skip TranslateMessage, so no WM_SYSCHAR would open it.
                        unsafe {
                            DefWindowProcW(
                                hwnd,
                                WM_SYSCOMMAND,
                                WPARAM(SC_KEYMENU as usize),
                                LPARAM(i32::from(b' ') as isize),
                            )
                        };
                        return Some(LRESULT(0));
                    }
                    let sc = ((lparam.0 >> 16) & 0xff) as u16;
                    let ext = (lparam.0 >> 24) & 1 == 1;
                    let repeat = (lparam.0 >> 30) & 1 == 1;
                    let hkl = unsafe { GetKeyboardLayout(0) };
                    if let Some(mut ev) = self.keys.on_keydown(vk, sc, ext, repeat, &state, hkl) {
                        if let Some(record) = &mut ev.win32 {
                            record.repeat_count = (lparam.0 as u16).max(1);
                        }
                        crate::reload::note_input(self);
                        self.on_key(ev);
                    }
                    return Some(LRESULT(0));
                }
                WM_KEYUP | WM_SYSKEYUP => {
                    let mut state = [0u8; 256];
                    unsafe {
                        let _ = GetKeyboardState(&mut state);
                    }
                    let hkl = unsafe { GetKeyboardLayout(0) };
                    let mut ev = self.keys.on_keyup(
                        wparam.0 as u16,
                        ((lparam.0 >> 16) & 0xff) as u16,
                        (lparam.0 >> 24) & 1 == 1,
                        &state,
                        hkl,
                    );
                    if let Some(record) = &mut ev.win32 {
                        record.repeat_count = (lparam.0 as u16).max(1);
                        if msg == WM_SYSKEYUP {
                            record.units.clear();
                        }
                    }
                    self.on_key(ev);
                    return Some(LRESULT(0));
                }
                WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION
                    if self.view.paste_dialog.is_some() =>
                {
                    return Some(LRESULT(0));
                }
                WM_IME_STARTCOMPOSITION => {
                    if let Some(p) = self.view.focused()
                        && let Some(c) = self.grids.get(&p).and_then(GridRenderer::cursor_pos)
                        && let Some(v) = self.view.panes.get(&p)
                    {
                        let look = self.view.look(p);
                        let (m, pad) = (self.fonts.get(look.font).metrics(), look.pad);
                        Ime::set_candidate_pos(
                            hwnd,
                            v.rect.x + pad.0 + (u32::from(c.0) * m.w) as i32,
                            v.rect.y + pad.1 + (u32::from(c.1) * m.h) as i32,
                            m.h as i32,
                        );
                    }
                }
                // Bratan draws the composition itself; the IME still shows its candidate list.
                WM_IME_SETCONTEXT => {
                    let lp = LPARAM(
                        lparam.0
                            & !(windows::Win32::UI::Input::Ime::ISC_SHOWUICOMPOSITIONWINDOW
                                as isize),
                    );
                    return Some(unsafe { DefWindowProcW(hwnd, msg, wparam, lp) });
                }
                WM_IME_ENDCOMPOSITION => {
                    self.ime.end();
                    self.dirty = true;
                }
                WM_IME_COMPOSITION => {
                    let u = self.ime.on_composition(hwnd, lparam);
                    if matches!(u, ImeUpdate::Preedit(_)) {
                        self.dirty = true;
                        return Some(LRESULT(0));
                    }
                    if let ImeUpdate::Commit(t) = u {
                        self.dirty = true; // a partial commit leaves the rest of the composition to draw
                        if self.view.palette().is_some() {
                            self.view.palette_text(&t);
                            self.dirty = true;
                        } else if self.view.menu().is_some() {
                            // The menu has no text field; typed text must not reach the shell behind it.
                        } else if let Some(s) = self.view.settings_mut() {
                            s.text(&t);
                        } else if let Some(out) = self.view.find_text(&t) {
                            self.run_out(out);
                            self.dirty = true;
                        } else {
                            self.send_focused(PaneCmd::Text(t));
                        }
                        return Some(LRESULT(0));
                    }
                }
                WM_MOUSELEAVE => {
                    if let Some(dialog) = &mut self.view.paste_dialog {
                        dialog.hovered = None;
                        dialog.pressed = None;
                    }
                    self.view.pointer_left(Instant::now());
                    self.dirty = true;
                }
                WM_NCHITTEST => return Some(LRESULT(self.nc_hit_test(lparam))),
                WM_NCMOUSEMOVE => {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut track);
                    }
                    self.dirty |= self.view.set_caption_hover(Self::caption_of(wparam.0));
                }
                WM_NCMOUSELEAVE => {
                    self.dirty |= self.view.set_caption_hover(None);
                    self.caption_down = None;
                }
                WM_NCLBUTTONDOWN if Self::caption_of(wparam.0).is_some() => {
                    // Our buttons, not DefWindowProc's (it would draw classic ones over the bar).
                    self.caption_down = Self::caption_of(wparam.0);
                    self.dirty = true;
                    return Some(LRESULT(0));
                }
                WM_NCLBUTTONUP if Self::caption_of(wparam.0).is_some() => {
                    let cap = Self::caption_of(wparam.0);
                    let pressed = self.caption_down.take() == cap;
                    if pressed && self.quick.is_some() {
                        // Minimize and close hide the quick terminal; maximize does nothing.
                        if cap != Some(Caption::Maximize) {
                            crate::quick::hide(self);
                        }
                    } else if pressed {
                        let sc = match cap {
                            Some(Caption::Minimize) => SC_MINIMIZE,
                            Some(Caption::Maximize) if self.win.is_maximized() => SC_RESTORE,
                            Some(Caption::Maximize) => SC_MAXIMIZE,
                            _ => SC_CLOSE,
                        };
                        unsafe {
                            let _ = PostMessageW(
                                Some(hwnd),
                                WM_SYSCOMMAND,
                                WPARAM(sc as usize),
                                LPARAM(0),
                            );
                        }
                    }
                    self.dirty = true;
                    return Some(LRESULT(0));
                }
                WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                        let _ = ScreenToClient(hwnd, &mut pt);
                    }
                    let hit = self.view.hit(pt.x, pt.y);
                    let tracking = matches!(hit, Hit::Pane(p) if self.view.panes.get(&p).is_some_and(|v| v.mouse_tracking));
                    let id = match chrome::cursor_for(&hit, &self.view.dividers(), tracking) {
                        _ if self.view.paste_dialog.is_some() => IDC_ARROW,
                        _ if matches!(self.view.tab_drop(), Some((_, false))) => IDC_NO,
                        Cursor::Arrow => IDC_ARROW,
                        Cursor::IBeam => IDC_IBEAM,
                        Cursor::SizeWE => IDC_SIZEWE,
                        Cursor::SizeNS => IDC_SIZENS,
                    };
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, id) {
                            SetCursor(Some(c));
                        }
                    }
                    return Some(LRESULT(1));
                }
                WM_SETTINGCHANGE => {
                    self.refresh_animations();
                }
                WM_CAPTURECHANGED => {
                    if self.view.dragging_tab() {
                        self.cancel_tab_drag();
                    }
                    if self.view.pressed().is_some() {
                        self.view.release();
                        self.dirty = true;
                    }
                }
                WM_SETFOCUS | WM_KILLFOCUS => {
                    if msg == WM_KILLFOCUS {
                        self.paste_keys.clear();
                        if let Some(dialog) = &mut self.view.paste_dialog {
                            dialog.pressed = None;
                        }
                        self.dismiss_settings_list();
                        self.view.release();
                        self.ime.end();
                    }
                    self.focused = msg == WM_SETFOCUS;
                    self.dirty = true;
                }
                WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL
                | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => {
                    self.dirty |= self.view.set_caption_hover(None);
                    self.mouse(msg, wparam, lparam);
                    return Some(LRESULT(0));
                }
                crate::notify::WM_TOAST_CLICKED => {
                    // The user clicked an agent's toast: bring its pane up here.
                    let msgs = self.view.focus_pane(wparam.0 as PaneId);
                    self.send_all(msgs);
                    if self.quick.is_some() {
                        // Restoring would show the quick terminal unplaced and undrawn: summon it instead.
                        crate::quick::summon(self);
                        return Some(LRESULT(0));
                    }
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                            hwnd,
                            windows::Win32::UI::WindowsAndMessaging::SW_RESTORE,
                        );
                        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
                    }
                    return Some(LRESULT(0));
                }
                WM_HOTKEY => {
                    crate::quick::on_hotkey(self);
                    return Some(LRESULT(0));
                }
                WM_ACTIVATE if (wparam.0 & 0xffff) as u32 == WA_INACTIVE => {
                    crate::quick::on_deactivate(self, HWND(lparam.0 as *mut _));
                }
                WM_DISPLAYCHANGE => crate::quick::replace(self),
                WM_APP => {
                    // Server messages arrived; also delivered inside modal size/move loops.
                    self.render_now(false);
                    return Some(LRESULT(0));
                }
                _ => {}
            },
        }
        None
    }

    fn set_title(&mut self) {
        let snap = self.view.snapshot();
        let Some(tab) = self.view.active_tab().map(|t| t.id) else {
            return;
        };
        let ws = self
            .view
            .workspace()
            .and_then(|w| snap.workspace(w))
            .map(|w| w.name.clone())
            .unwrap_or_default();
        let title = format!("{} - {ws}", snap.tab_title(tab));
        if title != self.title {
            let w = wide(&title);
            unsafe {
                let _ = SetWindowTextW(self.win.hwnd(), PCWSTR(w.as_ptr()));
            }
            self.title = title;
        }
    }

    fn on_server_msg(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::WindowAttached { workspace } => {
                self.view.set_workspace(workspace);
                // Zooms were cleared with the workspace; so go their fonts.
                self.fonts.retain(&self.view.used_fonts());
                self.grids.clear();
                self.images = ImageStore::default();
            }
            ServerMsg::Snapshot(s) => {
                let msgs = self.view.on_snapshot(s, &self.spawn_ctx);
                self.send_all(msgs);
                let live: std::collections::HashSet<PaneId> =
                    self.view.snapshot().panes.iter().map(|p| p.id).collect();
                self.grids.retain(|p, _| live.contains(p));
                self.images.retain_panes(|p| live.contains(&p));
                self.closing.retain(|p| live.contains(p));
                self.set_title();
                self.dirty = true;
            }
            ServerMsg::WorkspaceTaken { workspace } => {
                // Another window took ours: show whatever is free (or a new workspace).
                let mut msgs = self.view.on_workspace_taken(workspace);
                if self.quick.is_some() {
                    msgs = vec![ClientMsg::AttachQuick];
                }
                self.send_all(msgs);
                self.fonts.retain(&self.view.used_fonts());
                self.grids.clear();
                self.images = ImageStore::default();
                self.dirty = true;
            }
            ServerMsg::Event { pane, ev } => self.on_pane_event(pane, ev),
            ServerMsg::ConfirmTabClose(tab) => self.confirm_tab_close(tab),
            ServerMsg::Error(e) => {
                tracing::warn!("server: {e}");
                crate::reload::toast_text(self, "server", e);
            }
            ServerMsg::Notify { pane, title, body } => {
                let visible = self.view.settings().is_none()
                    && self.view.visible().iter().any(|(p, _)| *p == pane);
                let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                self.sync_foreground();
                let ways = crate::notify::notify_ways(
                    &self.config.agent_notify,
                    self.foreground,
                    visible,
                    u32::from(t.wHour) * 60 + u32::from(t.wMinute),
                );
                tracing::info!(
                    pane,
                    visible,
                    foreground = self.foreground,
                    ?ways,
                    "agent notify"
                );
                self.notifier.show(ways, pane, &title, &body);
            }
            ServerMsg::Welcome { .. } | ServerMsg::VersionMismatch { .. } | ServerMsg::Panes(_) => {
            }
        }
    }

    fn on_pane_event(&mut self, pane: PaneId, ev: PaneEvent) {
        match ev {
            PaneEvent::Frame(f) => {
                // The UI has taken ownership of this delta. Let the pane prepare
                // one successor while we shape these rows on the UI thread.
                self.send_pane(pane, PaneCmd::Ready(f.seq));
                let t = Instant::now();
                let pipe = self.pipe.clone();
                let fonts = self.fonts.get(self.view.look(pane).font);
                let (seq, rows) = (f.seq, f.dirty_rows.len());
                self.grids
                    .entry(pane)
                    .or_insert_with(|| GridRenderer::with_pipeline(pipe))
                    .apply_owned(f, fonts);
                tracing::debug!(
                    seq,
                    rows,
                    apply_us = t.elapsed().as_micros() as u64,
                    "frame arrived"
                );
                crate::reload::note_frame(self);
                self.last_seq = Some(seq);
                self.dirty = true;
            }
            // The snapshot carries the unread state, including bells from other tabs.
            PaneEvent::Title(_)
            | PaneEvent::Bell
            | PaneEvent::InputWritten { .. }
            | PaneEvent::Cwd(_)
            | PaneEvent::Agent(_)
            | PaneEvent::AgentProcess(_)
            | PaneEvent::Restarted
            | PaneEvent::PasteWritten
            | PaneEvent::ScrollbackSaved => {}
            PaneEvent::Clipboard(t) | PaneEvent::Copied(t) => set_clipboard(self.win.hwnd(), &t),
            PaneEvent::PasteNeedsConfirm(t) => {
                if !self.closing.contains(&pane) && self.view.begin_paste(pane, t) {
                    self.matcher.reset();
                    self.ime.end();
                    self.mouse_down = None;
                    self.caption_down = None;
                    if self.view.dragging() || self.view.dragging_tab() {
                        self.cancel_tab_drag();
                    }
                    self.view.release();
                    self.request_redraw();
                }
            }
            PaneEvent::Exited(code) => {
                if self
                    .view
                    .paste_dialog
                    .as_ref()
                    .is_some_and(|d| d.pane == pane)
                {
                    self.finish_paste(PasteButton::Cancel);
                }
                // A pane this window asked to close: its exit is ours to ignore, never a reason to
                // close the window while other panes are open.
                if self.closing.remove(&pane) {
                    return;
                }
                match self.view.on_exit(pane, code, self.config.close_on_exit) {
                    ExitOut::Keep => {}
                    ExitOut::ClosePane(msgs) => self.send_all(msgs),
                    ExitOut::CloseWindow(msgs) => {
                        self.send_all(msgs);
                        // The quick terminal hides; its empty workspace gets a new shell (spec §3.3).
                        if self.quick.is_some() {
                            crate::quick::hide(self);
                        } else if self.view.has_free_workspace() {
                            // Our workspace closes with its last pane; the server moves us to a free one.
                        } else {
                            self.detach_and_close();
                        }
                    }
                }
                self.dirty = true;
            }
            PaneEvent::MouseTracking(on) => {
                if let Some(v) = self.view.panes.get_mut(&pane) {
                    v.mouse_tracking = on;
                }
            }
            PaneEvent::ImageUpload {
                image_id,
                width,
                height,
                rgba,
            } => {
                if let Err(e) = self
                    .images
                    .upload(&self.gpu, pane, image_id, width, height, &rgba)
                {
                    tracing::warn!(pane, image_id, "image upload: {e}");
                }
                self.dirty = true;
            }
            PaneEvent::ImageDelete { image_id } => {
                self.images.delete(pane, image_id);
                self.dirty = true;
            }
        }
    }

    fn drain_server_msgs(&mut self) {
        self.woken.store(false, Ordering::Release);
        // A fast producer can replace a frame before apply_owned returns.
        // Draw after this batch. Later arrivals post their own wake.
        for _ in 0..self.events.len() {
            let Ok(m) = self.events.try_recv() else { break };
            self.on_server_msg(m);
        }
        if self.events.is_empty() && self.server_lost.swap(false, Ordering::AcqRel) {
            self.server_stopped = true;
            self.dirty = true;
            // Nobody sees a hidden quick terminal's "press Enter": it ends with its server (spec §3.1).
            if self.quick.is_some() || self.delegated {
                tracing::info!("private window: server gone; exiting");
                self.quit = true;
            }
        }
    }

    /// Frame work from inside a window message. While the user drags the window edge, Windows runs
    /// its own modal sizing loop and our idle never runs, so resize and wake messages render here.
    /// `blocking` waits for the compositor; only resize uses it (the sizing loop never reaches our
    /// idle, so a skipped frame there would not be retried).
    fn render_now(&mut self, blocking: bool) {
        self.drain_server_msgs();
        self.try_render(blocking);
    }

    /// Draw if something changed and the compositor can take a frame. Never blocks unless asked:
    /// a blocked UI thread cannot take in newer frames, so what it finally draws is stale.
    fn try_render(&mut self, blocking: bool) {
        if !self.dirty || self.quick.as_ref().is_some_and(crate::quick::State::idle) {
            return;
        }
        if !self.present_token {
            self.present_token = if blocking {
                self.sc.wait();
                true
            } else {
                self.sc.try_acquire()
            };
        }
        if self.present_token && matches!(self.render(false), RenderAttempt::AtlasReset) {
            // The aborted attempt never called Present. Rebuild the UVs once using the same slot,
            // even in the modal resize loop or before the first frame is shown.
            self.render(true);
        }
    }

    /// Drain server messages, render if possible, and say how the loop should wait.
    /// Tell the server when the window comes to or leaves the user's view. Asked of Windows rather than
    /// taken from WM_SETFOCUS, which tracks thread focus: a background or minimized window can hold
    /// it, and the first one arrives before the handler is installed.
    fn sync_foreground(&mut self) {
        let hwnd = self.win.hwnd();
        let fg = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == hwnd
                && !windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd).as_bool()
        };
        if fg != self.foreground {
            self.foreground = fg;
            self.link.send(ClientMsg::Foreground(fg));
            if fg {
                if let Some(settings) = self.view.settings_mut() {
                    settings.default_terminal = crate::default_terminal::Status::read();
                }
                self.dirty = true;
                self.notifier.clear_badge();
            }
        }
    }

    fn idle(&mut self, signaled: bool) -> Idle {
        if self.quit {
            return Idle {
                ctl: LoopControl::Exit,
                sleep_ms: 0,
                wait_on: None,
            };
        }
        // The loop's wait on the frame-latency object acquired a present for us.
        self.present_token |= signaled;
        // A hidden quick terminal only takes in server messages and config changes: no timers, no frames.
        if self.quick.as_ref().is_some_and(crate::quick::State::idle) {
            // Hidden is out of the user's view: the server must know, or agents here count as seen.
            self.sync_foreground();
            self.drain_server_msgs();
            crate::reload::poll(self);
            let sleep_ms = crate::reload::next_deadline(self).map_or(u32::MAX, |t| {
                t.saturating_duration_since(Instant::now()).as_millis() as u32 + 1
            });
            let ctl = if self.quit {
                LoopControl::Exit
            } else {
                LoopControl::Continue
            };
            return Idle {
                ctl,
                sleep_ms,
                wait_on: None,
            };
        }
        self.sync_foreground();
        self.drain_server_msgs();
        for k in self.matcher.tick(Instant::now()) {
            self.send_key(k);
        }
        let now = Instant::now();
        if self.config.cursor_style_blink && now >= self.next_blink {
            self.blink_on = !self.blink_on;
            self.next_blink = now + Duration::from_millis(600);
            self.dirty = true;
        }
        if self.view.tick(now) {
            self.dirty = true;
        }
        if self.motion.due(now, self.next_frame) {
            self.next_frame = now + self.motion.frame_interval(now).unwrap_or_default();
            self.dirty = true;
        }
        let spinning = self.motion.on
            && self.view.tab_layout().0.iter().any(|(t, _)| {
                self.view
                    .tab_agent(*t)
                    .is_some_and(|a| a.state == AgentState::Working)
            });
        if spinning && now >= self.next_spin {
            self.next_spin = now + Duration::from_millis(SPIN_MS as u64);
            self.dirty = true;
        }
        let slide = crate::quick::tick(self, now);
        crate::reload::poll(self);
        self.try_render(false);
        let until_blink = self
            .next_blink
            .saturating_duration_since(Instant::now())
            .as_millis() as u32;
        let mut sleep = if self.config.cursor_style_blink {
            until_blink.max(1)
        } else {
            1000
        };
        if let Some(t) = crate::reload::next_deadline(self)
            .into_iter()
            .chain(self.view.next_deadline())
            .min()
        {
            sleep = sleep.min(t.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
        }
        if spinning {
            sleep = sleep.min(SPIN_MS as u32);
        }
        if let Some(ms) = slide {
            sleep = sleep.min(ms);
        }
        // Still moving after this frame: ask for the next one at vsync (the swap chain's waitable paces
        // it). Tabs that only breathe wake at their 50 ms deadline instead; nothing moving costs nothing.
        let (redraw, wake) = self.motion.after_frame(Instant::now(), self.next_frame);
        self.dirty |= redraw;
        if let Some(w) = wake {
            sleep = sleep.min(w.as_millis() as u32);
        }
        // A pending key sequence must time out even with no other activity.
        let sleep_ms = if self.matcher.since.is_some() {
            sleep.min(100)
        } else {
            sleep
        };
        // Still dirty: wake as soon as the compositor can take the frame.
        let wait_on = (self.dirty && !self.present_token).then(|| self.sc.waitable());
        Idle {
            ctl: LoopControl::Continue,
            sleep_ms,
            wait_on,
        }
    }

    pub(crate) fn request_redraw(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn refresh_animations(&mut self) {
        self.motion.set_enabled(
            self.config
                .animations
                .unwrap_or_else(crate::window::animations_enabled),
        );
        self.request_redraw();
    }

    /// Re-read keyboard focus from Windows after the window was shown or hidden from inside a message
    /// handler, whose nested WM_SETFOCUS / WM_KILLFOCUS never reach the app (it is borrowed).
    pub(crate) fn sync_focus(&mut self) {
        let focused =
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == self.win.hwnd();
        if self.focused && !focused {
            self.view.release();
            self.ime.end();
        }
        self.focused = focused;
        self.dirty = true;
    }

    /// A plain Windows toast (no pane to focus on click).
    pub(crate) fn notify_text(&mut self, title: &str, body: &str) {
        self.notifier.show(
            crate::notify::Ways {
                toast: true,
                ..Default::default()
            },
            0,
            title,
            body,
        );
    }

    /// Catch up after the window was moved from inside a message handler, whose nested WM_SIZE and
    /// WM_DPICHANGED never reach the app (it is borrowed).
    pub(crate) fn sync_window_size(&mut self, (w, h): (u32, u32), dpi_changed: bool) {
        if dpi_changed {
            self.size_px = (w, h);
            self.rebuild_fonts();
        } else if (w, h) != self.size_px {
            self.resize(w, h);
        }
    }

    /// Draw a complete frame now, waiting for the compositor (before a window appears).
    pub(crate) fn render_first_frame(&mut self) {
        self.dirty = true;
        self.render_now(true);
    }

    pub(crate) fn rebuild_spawn_ctx(&mut self) {
        self.spawn_ctx = build_spawn_ctx(&self.config, self.delegated);
        self.profile_icons.reload(&self.spawn_ctx.profiles);
        self.view
            .set_dim_opacity(self.config.unfocused_split_opacity);
    }

    /// Apply a reload's swap chain decision (spec §4.2); `was_wanted` is the answer before it.
    pub(crate) fn sync_swapchain(&mut self, was_wanted: bool) {
        let want = needs_transparency(&self.config, &self.spawn_ctx.profiles);
        if swapchain_change(self.sc.is_composition(), was_wanted, want) == ScChange::KeepAndNotify {
            crate::reload::toast_text(
                self,
                "transparency",
                "Transparency applies to new windows".into(),
            );
        }
    }

    /// Send each pane in view its profile's colors (after a config reload).
    pub(crate) fn resend_colors(&mut self) {
        let msgs = self.view.refresh_colors(&self.spawn_ctx);
        self.send_all(msgs);
    }

    fn render(&mut self, atlas_retrying: bool) -> RenderAttempt {
        // Resize and paint messages may render before the next idle foreground check.
        if self
            .view
            .active_tab()
            .is_some_and(|t| self.view.tab_unread(t.id))
        {
            self.sync_foreground();
        }
        self.dirty = false;
        if self.sc.rtv().is_none() {
            // A resize failed and couldn't go back: nothing to draw on. Keep the present slot (it wasn't
            // used) so drawing resumes when the next resize works.
            return RenderAttempt::Done;
        }
        crate::reload::render_start(self);
        let atlas_generation = self.atlas.generation;
        self.atlas.begin_frame(atlas_retrying);
        let t0 = Instant::now();
        let m = self.fonts.get(0).metrics();
        let c = &self.config;
        let rgb = |p: bratan_config::Rgb| (p.0, p.1, p.2);
        // Chrome follows the active pane's profile theme so tab switches update the
        // bar, border, hover washes, and active card in one frame.
        let active_profile = self
            .view
            .active_tab()
            .and_then(|t| self.view.tab_profile(t.id));
        let (fg, bg) = active_profile
            .map(|profile| {
                let (fg, bg, _) = self.spawn_ctx.colors(profile);
                (fg, bg)
            })
            .unwrap_or((rgb(c.foreground), rgb(c.background)));
        let accent = c.selection_background.map_or(fg, rgb);
        let col = chrome_colors(bg, fg, accent);
        // The hairline that outlines the selected tab and the content's top edge.
        let border = col.divider;
        let now = Instant::now();
        // Where this window's focus is: accent while it is the active window, dimmed otherwise, and
        // easing between the two when the focus changes.
        self.motion.focus.set(
            self.focused,
            now,
            crate::motion::duration(crate::motion::SLIDE, self.motion.on),
        );
        let cue = chrome::mix(col.bar_fg_dim, accent, self.motion.focus.value(now));
        let sel = c.selection_background.map_or((0x3e, 0x44, 0x51), rgb);
        let blink = self.blink_on || !c.cursor_style_blink;
        let regions = self.view.regions();
        let g = self.view.geometry();
        self.motion.begin(Layout {
            client: g.client,
            sidebar_w: regions.tabbar.x,
            cell: g.cell,
            workspace: self.view.workspace(),
        });
        let dropdown_row = self
            .view
            .settings()
            .and_then(SettingsView::list)
            .map(|l| l.row);
        let dropdown_alpha = self.motion.dropdown(dropdown_row, now);
        if let Some(settings) = self.view.settings_mut() {
            if dropdown_alpha == 0.0 {
                settings.finish_close();
            }
            settings.list_offset = ((1.0 - dropdown_alpha) * m.h as f32 * 0.4).round() as i32;
            self.view.rehover();
        }
        let hovered = self.view.hovered().cloned();
        self.motion.hover(hovered.as_ref(), now);
        if self.view.workspace().is_some() {
            // Every attention dot the model lights, drawn or not: a pulse marks only new attention.
            let snap = self.view.snapshot();
            let tabs = snap
                .tabs
                .iter()
                .filter(|t| self.view.tab_agent(t.id).is_some_and(|a| a.attention))
                .map(|t| Dot::Tab(t.id));
            let ws = self
                .view
                .sidebar_rows()
                .into_iter()
                .filter(|r| r.attention)
                .map(|r| Dot::Workspace(r.id));
            let agents = self
                .view
                .agent_rows()
                .into_iter()
                .filter(|r| r.agent.attention)
                .map(|r| Dot::Agent(r.pane));
            self.motion
                .set_lit(tabs.chain(ws).chain(agents).collect(), now);
        }
        // `agent-tab-pulse`: tabs whose agent needs the user breathe until it is answered.
        let needs_user = self
            .view
            .tab_layout()
            .0
            .iter()
            .any(|(t, _)| self.view.tab_agent(*t).is_some_and(|a| a.attention));
        self.motion
            .set_breathing(self.config.agent_tab_pulse && needs_user, now);
        let breath = self.motion.breathe(now);
        let focused_pane = self.view.focused();
        // The settings tab covers the content: its page is drawn instead of the panes.
        let panes = if self.view.settings().is_some() {
            Vec::new()
        } else {
            self.view.visible()
        };
        let split = panes.len() > 1;
        let (mut tabs, plus) = self.view.bar_slots();
        let raised = self
            .motion
            .position_tabs(&mut tabs, self.view.floating_tab(), now);
        let active = self.view.active_tab().map(|tab| tab.id);
        let selected = if self.view.settings().is_some() {
            Some(Hit::SettingsTab)
        } else {
            active.map(Hit::Tab)
        };
        let active_bg = bg;
        let active_opacity = focused_pane.map_or(1.0, |pane| {
            drawn_opacity(self.sc.is_composition(), self.view.look(pane).opacity)
        });
        let transition = self
            .motion
            .content_dim(selected.clone(), now, c.tab_transition_duration);
        // Untextured quads are batched in `q`; image placements split it into more batches.
        let mut batches = std::mem::take(&mut self.batches);
        let mut q = batches.take_quads();
        for &(id, rect) in &panes {
            let exit = self.view.pane_exit(id).map(|code| {
                format!("[process exited {code}] Enter: restart · ctrl+shift+w: close")
            });
            let look = self.view.look(id);
            let opacity = drawn_opacity(self.sc.is_composition(), look.opacity);
            let fonts = self.fonts.get(look.font);
            let focused = self.focused && focused_pane == Some(id);
            let opts = DrawOpts {
                cursor: c.into(),
                font: look.font,
                selection: None,
                selection_color: sel,
                cursor_blink_on: blink,
                focused,
                opacity,
            };
            match self.grids.get_mut(&id) {
                Some(g) => {
                    g.set_overlay(Overlay::Exit, exit.as_deref(), fonts);
                    let origin = ((rect.x + look.pad.0) as f32, (rect.y + look.pad.1) as f32);
                    g.push_layers(
                        &mut batches,
                        &mut q,
                        &self.images,
                        id,
                        &self.gpu,
                        &mut self.atlas,
                        fonts,
                        origin,
                        &fonts.metrics(),
                        &opts,
                        rect,
                    );
                }
                None => Painter { q: &mut q }.rect(rect, bg, opacity),
            }
            let dim = self.view.dim_alpha(id);
            if dim > 0.0 {
                Painter { q: &mut q }.rect(rect, bg, dim);
            }
            if transition > 0.0 {
                let color = self.grids.get(&id).map_or(bg, GridRenderer::background);
                Painter { q: &mut q }.rect(rect, color, transition * opacity);
            }
        }
        // IME composition at the focused pane's cursor (the palette and find bar show it in their query).
        let preedit = self.ime.preedit().to_string();
        if !preedit.is_empty()
            && self.view.palette().is_none()
            && self.view.settings().is_none()
            && self.view.find().is_none()
            && let Some(id) = focused_pane
            && let Some((_, rect)) = panes.iter().find(|(p, _)| *p == id)
            && let Some(v) = self.view.panes.get(&id)
        {
            let look = self.view.look(id);
            let (fonts, pad) = (self.fonts.get(look.font), look.pad);
            let m = fonts.metrics();
            let width = unicode_width::UnicodeWidthStr::width(preedit.as_str()) as u16;
            let cursor = self.grids.get(&id).and_then(GridRenderer::cursor_pos);
            let (cx, cy) = crate::input::preedit_origin(cursor, v.cells.0, v.cells.1, width);
            let (x, y) = (
                rect.x + pad.0 + i32::from(cx) * m.w as i32,
                rect.y + pad.1 + i32::from(cy) * m.h as i32,
            );
            let w = (i32::from(width) * m.w as i32).min(rect.x + rect.w - x);
            let mut p = Painter { q: &mut q };
            p.rect(
                Rect {
                    x,
                    y,
                    w,
                    h: m.h as i32,
                },
                bg,
                1.0,
            );
            p.text_in(
                &self.gpu,
                &mut self.atlas,
                fonts,
                look.font,
                x,
                y,
                &preedit,
                fg,
                1.0,
            );
            p.rect(
                Rect {
                    x,
                    y: y + m.h as i32 - 1,
                    w,
                    h: 1,
                },
                fg,
                1.0,
            );
        }
        // Hover and press washes for clickable chrome.
        let pressed = self
            .view
            .pressed()
            .filter(|hit| Some(*hit) == hovered.as_ref());
        let highlight = self.motion.hover_level(now);
        let level = |hit: &Hit| {
            highlight
                .as_ref()
                .filter(|(target, _)| target == hit)
                .map_or(0.0, |(_, value)| *value)
        };
        let icon_color = |highlight: f32, active: bool| {
            if active {
                accent
            } else {
                chrome::mix(col.bar_fg_dim, col.bar_fg, highlight)
            }
        };
        let lit = |h: &Hit| -> f32 { if pressed == Some(h) { 1.0 } else { level(h) } };
        let wash = |h: &Hit| -> Option<(u8, u8, u8)> {
            if pressed == Some(h) {
                Some(chrome::mix(col.bar_bg, col.bar_fg, 0.16))
            } else {
                let v = level(h);
                (v > 0.01).then(|| chrome::mix(col.bar_bg, col.bar_fg, 0.08 * v))
            }
        };
        let mut p = Painter { q: &mut q };
        let mut icon_quads: Vec<IconQuad> = Vec::new();
        if split {
            for (i, d) in self.view.dividers().into_iter().enumerate() {
                let c = if hovered == Some(Hit::Divider(i)) || self.view.dragging() {
                    accent
                } else {
                    col.divider
                };
                p.rect(d.line, c, 1.0);
            }
            if let Some((_, r)) = panes.iter().find(|(id, _)| Some(*id) == focused_pane) {
                for edge in [
                    Rect {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: 1,
                    },
                    Rect {
                        x: r.x,
                        y: r.y + r.h - 1,
                        w: r.w,
                        h: 1,
                    },
                    Rect {
                        x: r.x,
                        y: r.y,
                        w: 1,
                        h: r.h,
                    },
                    Rect {
                        x: r.x + r.w - 1,
                        y: r.y,
                        w: 1,
                        h: r.h,
                    },
                ] {
                    p.rect(edge, cue, 1.0);
                }
            }
        }
        // Tab bar. The active tab shows the terminal's own background at its opacity (and so the
        // window's blur) while the rest of the bar stays opaque: it reads as one with the pane below.
        let spin_frame = self.started.elapsed().as_millis() / SPIN_MS;
        // The bar is opaque except under the selected tab's card, which shows the terminal's background
        // (and the window's blur) like the pane below.
        let selected_slot = tabs
            .iter()
            .find(|(id, _)| Some(id.map_or(Hit::SettingsTab, Hit::Tab)) == selected)
            .map(|slot| slot.1);
        let sc = self.view.geometry().chrome;
        let selected_body = selected_slot.map(|r| chrome::tab_body(r, &sc));
        let bar = regions.tabbar;
        match selected_body {
            Some(b) => p.bar_with_hole(bar, b, sc.tab_radius as f32, col.bar_bg, 1.0),
            None => p.rect(bar, col.bar_bg, 1.0),
        }
        self.motion.select_tab(selected.clone(), now);
        let paint_tab = |p: &mut Painter,
                         body: Rect,
                         selected: bool,
                         level: f32,
                         hover: f32,
                         wash: Option<_>| {
            let radius = sc.tab_radius as f32;
            if selected {
                // Fill the cutout throughout the fade, including the first frame.
                let fill = chrome::mix(col.bar_bg, active_bg, level);
                p.rounded_top(
                    body,
                    fill,
                    1.0 - level * (1.0 - active_opacity),
                    (radius - 1.0).max(0.0),
                );
                p.rounded_top_border(body, border, level, radius, 1.0);
                if hover > 0.01 {
                    p.rounded_top(body, col.bar_fg, 0.06 * hover, radius);
                }
            } else {
                if let Some(c) = wash {
                    p.rounded_top(body, c, 1.0, radius);
                }
                if level > 0.0 {
                    p.rounded_top(body, active_bg, level, (radius - 1.0).max(0.0));
                    p.rounded_top_border(body, border, level, radius, 1.0);
                }
            }
            chrome::mix(col.bar_fg_dim, col.bar_fg, level.max(hover))
        };
        let pad_x = m.w as i32 / 2;
        for &(id, ref r) in &tabs {
            let tab = id.map_or(Hit::SettingsTab, Hit::Tab);
            let close = id.map_or(Hit::SettingsTabClose, Hit::TabClose);
            let is_active = selected.as_ref() == Some(&tab);
            let tab_wash = wash(&tab).or_else(|| wash(&close));
            let tab_lit = lit(&tab).max(lit(&close));
            let body = chrome::tab_body(*r, &sc);
            let dragging = raised == Some(id);
            if dragging {
                p.rounded_top(
                    body,
                    chrome::mix(active_bg, accent, 0.15),
                    1.0,
                    sc.tab_radius as f32,
                );
            }
            let tc = paint_tab(
                &mut p,
                body,
                is_active,
                if dragging {
                    1.0
                } else {
                    self.motion.tab_level(&tab, now)
                },
                tab_lit,
                tab_wash,
            );
            if dragging {
                p.rounded_top_border(body, accent, 1.0, sc.tab_radius as f32, 2.0);
            }
            let agent = id
                .and_then(|id| self.view.tab_agent(id))
                .map(|agent| (agent.icon, agent.state, agent.attention));
            if breath > 0.0 && agent.is_some_and(|(_, _, attention)| attention) {
                p.rect(*r, accent, 0.25 * breath);
            }
            let badge = agent.and_then(|(_, state, attention)| match state {
                AgentState::Working if self.motion.on => {
                    Some(SPINNER[(spin_frame % SPINNER.len() as u128) as usize])
                }
                AgentState::Working => Some(SPINNER[0]),
                AgentState::Asking | AgentState::Done if attention => Some("●"),
                _ => None,
            });
            let profile = id
                .filter(|_| c.tab_profile_icons)
                .and_then(|id| self.view.tab_profile(id));
            let unread =
                id.is_some_and(|id| self.view.tab_unread(id)) && !(is_active && self.foreground);
            let parts = chrome::tab_parts(
                *r,
                &sc,
                (m.w as i32, m.h as i32),
                profile.is_some(),
                unread,
                badge,
            );
            if let (Some(name), Some(slot)) = (profile, parts.profile) {
                self.profile_icons.paint(
                    &mut p,
                    &mut icon_quads,
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    name,
                    slot,
                    tc,
                );
            }
            let room = parts.title;
            let cells = room.w as usize / m.w as usize;
            let title = id.map_or_else(
                || "Settings".to_owned(),
                |id| self.view.snapshot().tab_title(id),
            );
            let title = truncate_cells(
                &agent.map_or(title.clone(), |(icon, ..)| format!("{icon} {title}")),
                cells,
            );
            let ty = r.y + (r.h - m.h as i32) / 2;
            let title_w = text_width(self.fonts.get(0), &title);
            let tx = room.x + (room.w - title_w).max(0) / 2;
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                tx,
                ty,
                &title,
                tc,
                1.0,
            );
            let x = parts.close;
            if !dragging
                && raised.is_some()
                && selected_body.is_some_and(|card| x.x < card.x + card.w && x.x + x.w > card.x)
            {
                continue;
            }
            let close_wash = wash(&close);
            if x.w > 0
                && let Some(c) = close_wash
            {
                p.button_highlight(x, chrome::mix(c, col.bar_fg, 0.1));
            }
            if let Some((chrome::TabBadge::Bell, slot)) = parts.badge {
                if let Some((srv, _)) = &self.bell_icon {
                    icon_quads.push((srv.clone(), tinted_icon_quad(slot, slot.w, accent)));
                } else {
                    let side = slot.w.min(sc.pad);
                    p.rect(
                        Rect {
                            x: slot.x + (slot.w - side) / 2,
                            y: slot.y + (slot.h - side) / 2,
                            w: side,
                            h: side,
                        },
                        accent,
                        1.0,
                    );
                }
            } else if let Some((chrome::TabBadge::Agent(b), slot)) = parts.badge {
                if let Some(id) = id
                    && agent.is_some_and(|(_, _, attention)| attention)
                {
                    // A dot that just lit up flares once.
                    let v = self.motion.dot(Dot::Tab(id), now);
                    if v > 0.0 {
                        let halo = (m.w as f32 * (1.0 + v)) as i32;
                        p.rect(
                            Rect {
                                x: slot.x + (slot.w - halo) / 2,
                                y: r.y + (r.h - halo) / 2,
                                w: halo,
                                h: halo,
                            },
                            accent,
                            0.35 * v,
                        );
                    }
                }
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    slot.x,
                    ty,
                    b,
                    accent,
                    1.0,
                );
            }
            if x.w == 0 {
                continue;
            }
            let xc = icon_color(lit(&close), false);
            if let Some((srv, _)) = &self.close_icon {
                let size = (12 * self.win.dpi() as i32 / 96).max(8);
                icon_quads.push((srv.clone(), tinted_icon_quad(x, size, xc)));
            } else {
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    x.x + (x.w - m.w as i32) / 2,
                    ty,
                    "×",
                    xc,
                    1.0,
                );
            }
        }
        if let Some(c) = wash(&Hit::NewTab) {
            p.rect(plus, c, 1.0);
        }
        let plus_color = icon_color(lit(&Hit::NewTab), self.view.menu().is_some());
        let ty = plus.y + (plus.h - m.h as i32) / 2;
        if let Some((srv, _)) = &self.plus_icon {
            let size = (14 * self.win.dpi() as i32 / 96).max(9);
            icon_quads.push((srv.clone(), tinted_icon_quad(plus, size, plus_color)));
        } else {
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                plus.x + (plus.w - m.w as i32) / 2,
                ty,
                "+",
                plus_color,
                1.0,
            );
        }
        let gear = self.view.gear_rect();
        if let Some(c) = wash(&Hit::Gear) {
            p.rect(gear, c, 1.0);
        }
        let gc = icon_color(lit(&Hit::Gear), self.view.settings().is_some());
        if let Some((srv, _)) = &self.settings_icon {
            let size = (16 * self.win.dpi() as i32 / 96).max(12);
            icon_quads.push((srv.clone(), tinted_icon_quad(gear, size, gc)));
        } else {
            p.icon(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                gear,
                "⚙",
                gc,
                1.0,
            );
        }
        // Caption buttons, drawn like Windows 11's: a light wash on hover, red behind close.
        let glyph = (10 * self.win.dpi() / 96) as i32;
        let maximized = self.win.is_maximized();
        for (cap, r) in self.caption_rects() {
            let lit = self.view.caption_hover() == Some(cap) || self.caption_down == Some(cap);
            if lit {
                let wash = if cap == Caption::Close {
                    (0xc4, 0x2b, 0x1c)
                } else {
                    chrome::mix(col.bar_bg, col.bar_fg, 0.12)
                };
                p.rect(r, wash, 1.0);
            }
            let fg = if lit && cap == Caption::Close {
                (255, 255, 255)
            } else {
                icon_color(f32::from(lit), false)
            };
            let (gx, gy) = (r.x + (r.w - glyph) / 2, r.y + (r.h - glyph) / 2);
            let outline = |p: &mut Painter, x: i32, y: i32| {
                for e in [
                    Rect {
                        x,
                        y,
                        w: glyph,
                        h: 1,
                    },
                    Rect {
                        x,
                        y: y + glyph - 1,
                        w: glyph,
                        h: 1,
                    },
                    Rect {
                        x,
                        y,
                        w: 1,
                        h: glyph,
                    },
                    Rect {
                        x: x + glyph - 1,
                        y,
                        w: 1,
                        h: glyph,
                    },
                ] {
                    p.rect(e, fg, 1.0);
                }
            };
            match cap {
                Caption::Minimize => p.rect(
                    Rect {
                        x: gx,
                        y: gy + glyph / 2,
                        w: glyph,
                        h: 1,
                    },
                    fg,
                    1.0,
                ),
                Caption::Maximize if maximized => {
                    let o = (2 * self.win.dpi() / 96) as i32;
                    p.rect(
                        Rect {
                            x: gx + o,
                            y: gy - o,
                            w: glyph,
                            h: 1,
                        },
                        fg,
                        1.0,
                    );
                    p.rect(
                        Rect {
                            x: gx + o + glyph - 1,
                            y: gy - o,
                            w: 1,
                            h: glyph,
                        },
                        fg,
                        1.0,
                    );
                    outline(&mut p, gx, gy);
                }
                Caption::Maximize => outline(&mut p, gx, gy),
                Caption::Close => {
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        r.x + (r.w - m.w as i32) / 2,
                        r.y + (r.h - m.h as i32) / 2,
                        "✕",
                        fg,
                        1.0,
                    );
                }
            }
        }
        // Sidebar: docked, or floating over the panes while the pointer rests on the left edge.
        let sidebar_start = p.q.len();
        let floating = self.view.floating_sidebar();
        // The floating sidebar slides in from the left edge; the docked one never moves (panes would resize).
        let slid = self.motion.slide(
            SlideSlot::Sidebar,
            floating,
            floating.map(|f| Rect { x: f.x - f.w, ..f }),
            now,
        );
        if let Some(s) = self.view.sidebar_rect() {
            p.rect(s, col.bar_bg, 1.0);
            if self.view.floating_sidebar().is_some() {
                p.rect(
                    Rect {
                        x: s.x + s.w - 1,
                        y: s.y,
                        w: 1,
                        h: s.h,
                    },
                    col.divider,
                    1.0,
                );
            }
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                s.x + pad_x,
                6,
                "WORKSPACES",
                col.bar_fg_dim,
                1.0,
            );
            let (rects, new_row) = self.view.workspace_rects();
            let rows = self.view.sidebar_rows();
            let chip = m.h as i32 / 2;
            let drop = self.view.tab_drop().filter(|&(_, ok)| ok).map(|(d, _)| d);
            for ((_, r), row) in rects.iter().zip(&rows) {
                if row.current {
                    p.rect(*r, col.tab_active_bg, 1.0);
                } else if let Some(c) = wash(&Hit::Workspace(row.id)) {
                    p.rect(*r, c, 1.0);
                }
                if drop == Some(TabDrop::Workspace(row.id)) {
                    p.rect(*r, accent, 0.3);
                }
                let c = (
                    (row.color >> 16) as u8,
                    (row.color >> 8) as u8,
                    row.color as u8,
                );
                p.rect(
                    Rect {
                        x: r.x + pad_x,
                        y: r.y + (r.h - chip) / 2,
                        w: chip,
                        h: chip,
                    },
                    c,
                    1.0,
                );
                let tx = r.x + pad_x + chip + pad_x;
                let cells = ((r.w - (tx - r.x) - pad_x) / m.w as i32).max(0) as usize;
                let tc = if row.current {
                    col.bar_fg
                } else {
                    chrome::mix(col.bar_fg_dim, col.bar_fg, lit(&Hit::Workspace(row.id)))
                };
                let name = truncate_cells(&row.name, cells);
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    tx,
                    r.y + (r.h - m.h as i32) / 2,
                    &name,
                    tc,
                    if row.elsewhere { 0.6 } else { 1.0 },
                );
                if row.attention {
                    let v = self.motion.dot(Dot::Workspace(row.id), now);
                    attention_dot(
                        &mut p,
                        Rect {
                            x: r.x + r.w - pad_x - chip,
                            y: r.y + (r.h - chip) / 2,
                            w: chip,
                            h: chip,
                        },
                        accent,
                        v,
                    );
                }
            }
            let bar = rects
                .iter()
                .zip(&rows)
                .find(|(_, row)| row.current)
                .map(|((_, r), _)| Rect {
                    x: r.x,
                    y: r.y,
                    w: 2,
                    h: r.h,
                });
            if let Some(b) = self.motion.slide(SlideSlot::WsBar, bar, None, now) {
                p.rect(b, cue, 1.0);
            }
            // Each workspace's tabs, indented under it; the tab this window shows is highlighted.
            let shown = self.view.active_tab().map(|t| t.id);
            for (t, r) in self.view.sidebar_tab_rects() {
                let snap = self.view.snapshot();
                let agent = self.view.tab_agent(t).map(|a| (a.icon, a.attention));
                let current = Some(t) == shown;
                if current {
                    p.rect(r, col.tab_active_bg, 1.0);
                } else if let Some(c) = wash(&Hit::SidebarTab(t)) {
                    p.rect(r, c, 1.0);
                }
                if drop == Some(TabDrop::Before(t)) {
                    p.rect(
                        Rect {
                            x: r.x,
                            y: r.y - 1,
                            w: r.w,
                            h: 2,
                        },
                        accent,
                        1.0,
                    );
                }
                let title = snap.tab_title(t);
                let label = agent.map_or(title.clone(), |(icon, _)| format!("{icon} {title}"));
                let cells = ((r.w - 2 * pad_x - chip - pad_x) / m.w as i32).max(0) as usize;
                let tc = if current {
                    col.bar_fg
                } else {
                    chrome::mix(col.bar_fg_dim, col.bar_fg, lit(&Hit::SidebarTab(t)))
                };
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    r.x + pad_x,
                    r.y + (r.h - m.h as i32) / 2,
                    &truncate_cells(&label, cells),
                    tc,
                    1.0,
                );
                if agent.is_some_and(|(_, attention)| attention) {
                    let v = self.motion.dot(Dot::Tab(t), now);
                    attention_dot(
                        &mut p,
                        Rect {
                            x: r.x + r.w - pad_x - chip,
                            y: r.y + (r.h - chip) / 2,
                            w: chip,
                            h: chip,
                        },
                        accent,
                        v,
                    );
                }
            }
            let new_wash = wash(&Hit::NewWorkspace);
            if let Some(c) = new_wash {
                p.rect(new_row, c, 1.0);
            }
            let nc = icon_color(lit(&Hit::NewWorkspace), false);
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                new_row.x + pad_x,
                new_row.y + (new_row.h - m.h as i32) / 2,
                "+ New workspace",
                nc,
                1.0,
            );
            // Agents: waiting first (oldest first), then working, then idle (spec §4.2).
            let agents = self.view.agent_rects();
            if !agents.is_empty() {
                let hy = agents[0].1.y - new_row.h + (new_row.h - m.h as i32) / 2;
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    s.x + pad_x,
                    hy,
                    "AGENTS",
                    col.bar_fg_dim,
                    1.0,
                );
            }
            let rows = self.view.agent_rows();
            let snap = self.view.snapshot();
            for ((_, r), row) in agents.iter().zip(&rows) {
                let a = &row.agent;
                let (state, color) = match a.state {
                    AgentState::Asking => ("needs input", col.bar_fg),
                    AgentState::Done => ("done", col.bar_fg),
                    AgentState::Working => ("working", col.bar_fg_dim),
                    AgentState::Idle => ("idle", col.bar_fg_dim),
                };
                if let Some(c) = wash(&Hit::Agent(row.pane)) {
                    p.rect(*r, c, 1.0);
                }
                let ws = snap
                    .workspace(row.workspace)
                    .map_or("", |w| w.name.as_str());
                let cells = ((r.w - 2 * pad_x - chip - pad_x) / m.w as i32).max(0) as usize;
                let text =
                    truncate_cells(&format!("{} {} · {state} · {ws}", a.icon, a.name), cells);
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    r.x + pad_x,
                    r.y + (r.h - m.h as i32) / 2,
                    &text,
                    color,
                    1.0,
                );
                if a.attention {
                    let v = self.motion.dot(Dot::Agent(row.pane), now);
                    attention_dot(
                        &mut p,
                        Rect {
                            x: r.x + r.w - pad_x - chip,
                            y: r.y + (r.h - chip) / 2,
                            w: chip,
                            h: chip,
                        },
                        accent,
                        v,
                    );
                }
            }
        }
        if let (Some(f), Some(v)) = (floating, slid) {
            let n = p.q.len();
            crate::paint::shift(&mut p.q[sidebar_start..n], (v.x - f.x) as f32, 0.0, 1.0);
        }
        // Find bar: top right of the pane it searches, with the match count. It fades in, rising 8 px.
        let find_start = p.q.len();
        let find_a = self
            .motion
            .overlay(|m| &mut m.find, self.view.find().is_some(), now);
        if let Some(f) = self.view.find()
            && let Some((_, r)) = panes.iter().find(|(id, _)| *id == f.pane)
        {
            let count = self
                .grids
                .get(&f.pane)
                .and_then(GridRenderer::search)
                .map_or(String::new(), |s| match s.selected {
                    Some(i) => format!("{}/{}", i + 1, s.total),
                    None => format!("{}", s.total),
                });
            let (cw, row_h) = (m.w as i32, m.h as i32 + 8);
            let w = (34 * cw).min(r.w - 2 * cw).max(12 * cw);
            let bar = Rect {
                x: r.x + r.w - w - cw,
                y: r.y + 4,
                w,
                h: row_h,
            };
            p.rect(
                Rect {
                    x: bar.x - 1,
                    y: bar.y - 1,
                    w: bar.w + 2,
                    h: bar.h + 2,
                },
                accent,
                1.0,
            );
            p.rect(bar, col.bar_bg, 1.0);
            let ty = bar.y + (bar.h - m.h as i32) / 2;
            let count_w = crate::paint::text_width(self.fonts.get(0), &count);
            let room = ((bar.w - count_w - 3 * pad_x) / cw).max(0) as usize;
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                bar.x + pad_x,
                ty,
                &truncate_cells(&format!("Find: {}{}▏", f.query, preedit), room),
                col.bar_fg,
                1.0,
            );
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                bar.x + bar.w - pad_x - count_w,
                ty,
                &count,
                col.bar_fg_dim,
                1.0,
            );
        }
        let n = p.q.len();
        crate::paint::shift(
            &mut p.q[find_start..n],
            0.0,
            (8.0 * (1.0 - find_a)).round(),
            find_a,
        );
        let mut draw_profile_icon = |p: &mut Painter,
                                     atlas: &mut GlyphAtlas,
                                     icons: &mut Vec<IconQuad>,
                                     name: &str,
                                     x: i32,
                                     y: i32| {
            let slot = Rect {
                x,
                y,
                w: 2 * m.w as i32,
                h: m.h as i32,
            };
            self.profile_icons.paint(
                p,
                icons,
                &self.gpu,
                atlas,
                self.fonts.get(0),
                name,
                slot,
                col.bar_fg,
            );
        };
        let settings_layout = self.view.settings_layout();
        if let (Some(s), Some(l)) = (self.view.settings(), &settings_layout) {
            use crate::settings::{INDICATOR_WIDTH, label_rect};
            use bratan_config::edit::Origin;
            use bratan_config::settings::{Kind, ListSource, all};
            let (cw, panel) = (m.w as i32, l.panel);
            let defaults = Config::default();
            let mid = |r: Rect| r.y + (r.h - m.h as i32) / 2;
            let radius = (m.h as f32 * 0.3).round();
            let outline = chrome::mix(accent, col.bar_fg, 0.45);
            let mut chevron = |icon: &Option<Icon>, slot: Rect, lit: bool| {
                if let Some((srv, _)) = icon {
                    let color = if lit { col.bar_fg } else { col.bar_fg_dim };
                    icon_quads.push((srv.clone(), tinted_icon_quad(slot, m.h as i32, color)));
                }
            };
            // The page wears the terminal's own theme: the background and opacity of the active tab.
            p.rect(panel, active_bg, active_opacity);
            p.rect(l.divider, col.divider, 1.0);
            let settings_hover = |painter: &mut Painter, rect: Rect, hit: SettingsHit| {
                let target = Hit::Settings(hit);
                let alpha = if pressed == Some(&target) {
                    0.16
                } else {
                    0.08 * level(&target)
                };
                if alpha > 0.0 {
                    painter.rect(rect, col.bar_fg, alpha);
                }
            };
            let indicator = |painter: &mut Painter, r: Rect| {
                if r.w >= INDICATOR_WIDTH {
                    painter.rect(
                        Rect {
                            w: INDICATOR_WIDTH,
                            ..r
                        },
                        accent,
                        1.0,
                    );
                }
            };
            for &(pg, r) in &l.pages {
                let on = pg == s.page;
                settings_hover(&mut p, r, SettingsHit::Page(pg));
                if on {
                    indicator(&mut p, r);
                }
                let label = label_rect(r, cw);
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    label.x,
                    mid(r),
                    &truncate_cells(pg.label(), (label.w / cw) as usize),
                    if on { col.bar_fg } else { col.bar_fg_dim },
                    1.0,
                );
            }
            for &(i, r) in &l.rows {
                let st = &all()[i];
                let row = &s.rows()[i];
                let ro = s.read_only(i);
                settings_hover(&mut p, r, SettingsHit::Row(i));
                if i == s.focus {
                    indicator(&mut p, r);
                }
                let ty = mid(r);
                let parts = s.row_parts(i, r, cw);
                let value = parts.value;
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    parts.label.x,
                    ty,
                    &truncate_cells(st.label, (parts.label.w / cw) as usize),
                    col.bar_fg,
                    1.0,
                );
                let cur = (st.get)(c);
                let room = (value.w / cw).max(0) as usize;
                let text = match (&row.origin, s.text_edit().filter(|t| t.row == i)) {
                    (Origin::Included { file, .. }, _) => {
                        format!(
                            "Set in {} · Open",
                            file.file_name()
                                .map_or(String::new(), |n| n.to_string_lossy().into_owned())
                        )
                    }
                    (_, Some(t)) => {
                        let value = format!("{}{preedit}▏", t.value);
                        let mut remaining = room;
                        let mut start = value.len();
                        for (offset, ch) in value.char_indices().rev() {
                            let Some(left) = remaining.checked_sub(
                                unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0),
                            ) else {
                                break;
                            };
                            remaining = left;
                            start = offset;
                        }
                        value[start..].to_owned()
                    }
                    _ => match s.list().filter(|l| l.row == i) {
                        Some(list) => format!("{}{preedit}▏", list.query),
                        None => {
                            crate::settings::control_text(st, &cur, s.time().filter(|t| t.row == i))
                        }
                    },
                };
                let label = truncate_cells(&text, room);
                let mut text_x = value.x;
                if let Some((left, right)) = parts.arrows {
                    for (button, hit, icon) in [
                        (left, SettingsHit::Dec(i), &self.chevrons.left),
                        (right, SettingsHit::Inc(i), &self.chevrons.right),
                    ] {
                        let target = Hit::Settings(hit);
                        let lit = hovered.as_ref() == Some(&target);
                        if lit {
                            let amount = if pressed == Some(&target) { 0.28 } else { 0.16 };
                            p.button_highlight(button, chrome::mix(active_bg, col.bar_fg, amount));
                        }
                        chevron(icon, button, lit);
                    }
                    text_x += (value.w - text_width(self.fonts.get(0), &label)).max(0) / 2;
                }
                if let Some(button) = parts.dropdown {
                    let open = s.list().is_some_and(|list| list.row == i);
                    let field = Rect {
                        y: parts.control.y + 2,
                        h: parts.control.h - 4,
                        ..parts.control
                    };
                    let lit = open || hovered == Some(Hit::Settings(SettingsHit::Row(i)));
                    let fill = chrome::mix(col.bar_bg, col.bar_fg, if lit { 0.12 } else { 0.05 });
                    let corner = radius.min(field.w as f32 / 2.0);
                    p.rounded_box(field, fill, corner, 0.0);
                    p.rounded_box(field, if open { outline } else { col.divider }, corner, 1.0);
                    chevron(
                        if open {
                            &self.chevrons.up
                        } else {
                            &self.chevrons.down
                        },
                        button,
                        lit,
                    );
                }
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    text_x,
                    ty,
                    &label,
                    if ro { col.bar_fg_dim } else { col.bar_fg },
                    1.0,
                );
                if let Kind::Slider { min, max, .. } = st.kind
                    && !ro
                    && let Ok(v) = cur.parse::<f32>()
                {
                    let bar = Rect {
                        x: value.x,
                        y: r.y + r.h - 4,
                        w: value.w,
                        h: 2,
                    };
                    p.rect(bar, col.divider, 1.0);
                    p.rect(
                        Rect {
                            w: (bar.w as f32 * ((v - min) / (max - min)).clamp(0.0, 1.0)) as i32,
                            ..bar
                        },
                        accent,
                        1.0,
                    );
                }
                if !ro && parts.reset.w >= cw && cur != (st.get)(&defaults) {
                    let dot = if hovered == Some(Hit::Settings(SettingsHit::Reset(i))) {
                        col.bar_fg
                    } else {
                        accent
                    };
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        parts.reset.x + (parts.reset.w - cw) / 2,
                        ty,
                        "●",
                        dot,
                        1.0,
                    );
                }
                if let Some(mark) = parts.warning {
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        mark.x,
                        ty,
                        "⚠",
                        (0xe5, 0xc0, 0x7b),
                        1.0,
                    );
                }
            }
            if let Some((track, thumb)) = l.scrollbar {
                p.rect(track, col.divider, 1.0);
                p.rect(thumb, col.bar_fg_dim, 1.0);
            }
            if let Some(r) = l.default_terminal {
                settings_hover(&mut p, r, SettingsHit::DefaultTerminal);
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    r.x + pad_x,
                    mid(r),
                    &truncate_cells(s.default_terminal.label(), ((r.w - pad_x) / cw).max(0) as usize),
                    accent,
                    1.0,
                );
            }
            let f = l.open_file;
            settings_hover(&mut p, f, SettingsHit::OpenFile);
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                f.x + pad_x,
                mid(f),
                &truncate_cells("Open config file", ((f.w - pad_x) / cw).max(0) as usize),
                col.bar_fg_dim,
                1.0,
            );
            let closing = s
                .closing_list()
                .and_then(|list| s.dropdown_layout(list, &l.rows, panel, cw));
            if let (Some(list), Some(drop)) = (
                s.list().or(s.closing_list()),
                l.list.as_ref().or(closing.as_ref()),
            ) {
                // Submit the controls first so their textures cannot cover the list. Profile
                // icons inside the popup share its animated geometry and opacity.
                flush_icons(&mut batches, p.q, &mut icon_quads, 0.0, 1.0);
                let start = p.q.len();
                let profiles = matches!(all()[list.row].kind, Kind::List(ListSource::Profiles));
                let bounds = drop.bounds;
                let corner = radius.min(bounds.w as f32 / 2.0);
                p.rounded_box(bounds, col.bar_bg, corner, 0.0);
                p.rounded_box(bounds, col.divider, corner, 1.0);
                if drop.items.is_empty() {
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        bounds.x + cw,
                        mid(bounds),
                        &truncate_cells("No matches", (bounds.w / cw - 2).max(0) as usize),
                        col.bar_fg_dim,
                        1.0,
                    );
                }
                for &(k, r) in &drop.items {
                    let name = list.item(k).unwrap_or_default();
                    if k == list.selected {
                        let item = Rect {
                            y: r.y + 2,
                            h: r.h - 4,
                            ..r
                        };
                        let fill = chrome::mix(col.bar_bg, col.bar_fg, 0.18);
                        p.rounded_box(item, fill, (corner * 0.7).min(item.w as f32 / 2.0), 0.0);
                    }
                    if name == list.current && r.w >= cw {
                        let marker = Rect {
                            x: r.x + 2,
                            y: r.y + 5,
                            w: 3,
                            h: r.h - 10,
                        };
                        p.rounded_box(marker, outline, 1.5, 0.0);
                    }
                    // Filtering can change the order, so use the visible name, never the row index.
                    let mut x = r.x + cw.max(6);
                    if profiles && r.x + r.w - x - cw >= 4 * cw {
                        draw_profile_icon(
                            &mut p,
                            &mut self.atlas,
                            &mut icon_quads,
                            name,
                            x,
                            mid(r),
                        );
                        x += 3 * cw;
                    }
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        x,
                        mid(r),
                        &truncate_cells(name, ((r.x + r.w - cw - x) / cw).max(0) as usize),
                        col.bar_fg,
                        1.0,
                    );
                }
                if let Some(thumb) = drop.thumb
                    && list.scrollbar_until().is_some_and(|until| until > now)
                {
                    p.rounded_box(thumb, col.bar_fg_dim, 1.5, 0.0);
                }
                crate::paint::shift(&mut p.q[start..], 0.0, 0.0, dropdown_alpha);
                flush_icons(&mut batches, p.q, &mut icon_quads, 0.0, dropdown_alpha);
            }
            if transition > 0.0 {
                flush_icons(&mut batches, p.q, &mut icon_quads, 0.0, 1.0);
                p.rect(panel, active_bg, transition * active_opacity);
            }
        }
        // The content's top edge: a 1px line on the tab bar's last row (so it never covers the terminal's
        // first row), broken where the selected tab joins the content.
        let content = regions.content;
        if content.h > 0 && content.w > 0 {
            let y = (content.y - 1).max(regions.tabbar.y);
            let line = |p: &mut Painter, x: i32, w: i32| {
                if w > 0 {
                    p.rect(Rect { x, y, w, h: 1 }, border, 1.0);
                }
            };
            match selected_slot.filter(|b| b.x + b.w > content.x && b.x < content.x + content.w) {
                Some(slot) => {
                    let body = chrome::tab_body(slot, &sc);
                    let left_end = body.x.max(content.x);
                    let right_start = (body.x + body.w).min(content.x + content.w);
                    line(&mut p, content.x, (left_end - content.x).max(0));
                    line(
                        &mut p,
                        right_start,
                        (content.x + content.w - right_start).max(0),
                    );
                }
                None => line(&mut p, content.x, content.w),
            }
        }
        // Submit textured chrome icons before the menu and other overlays.
        flush_icons(&mut batches, p.q, &mut icon_quads, 0.0, 1.0);
        // The new-tab menu, under its button. It fades in like the palette.
        let menu_start = p.q.len();
        let menu_a = self
            .motion
            .overlay(|m| &mut m.menu, self.view.menu().is_some(), now);
        if let (Some(menu), Some(l)) = (self.view.menu(), self.view.menu_layout()) {
            let (cw, panel) = (m.w as i32, l.panel);
            p.rect(
                Rect {
                    x: panel.x - 1,
                    y: panel.y - 1,
                    w: panel.w + 2,
                    h: panel.h + 2,
                },
                col.divider,
                1.0,
            );
            // The page wears the terminal's own theme: the background and opacity of the active tab.
            p.rect(panel, active_bg, active_opacity);
            let hovered = match self.view.hovered() {
                Some(Hit::Menu(MenuHit::Row(i))) => Some(*i),
                _ => None,
            };
            for &(i, r) in &l.rows {
                let row = &menu.rows[i];
                if *row == MenuRow::Separator {
                    p.rect(
                        Rect {
                            x: r.x + pad_x,
                            y: r.y + r.h / 2,
                            w: r.w - 2 * pad_x,
                            h: 1,
                        },
                        col.divider,
                        1.0,
                    );
                    continue;
                }
                if i == menu.selected || hovered == Some(i) {
                    p.rect(r, col.tab_active_bg, 1.0);
                }
                if i == menu.selected {
                    p.rect(
                        Rect {
                            x: r.x,
                            y: r.y,
                            w: 2,
                            h: r.h,
                        },
                        accent,
                        1.0,
                    );
                }
                let ty = r.y + (r.h - m.h as i32) / 2;
                let ix = r.x + pad_x;
                let menu_icon =
                    icon_color(f32::from(i == menu.selected || hovered == Some(i)), false);
                let (label, binding, lc) = match row {
                    MenuRow::Profile {
                        name,
                        binding,
                        default,
                        ..
                    } => {
                        draw_profile_icon(&mut p, &mut self.atlas, &mut icon_quads, name, ix, ty);
                        // The default profile's name is in the accent colour (the UI font has no bold).
                        (
                            name.as_str(),
                            binding.as_deref(),
                            if *default { accent } else { col.bar_fg },
                        )
                    }
                    MenuRow::Settings(b) => {
                        if let Some((srv, _)) = &self.settings_icon {
                            let side = (m.h as i32).min(2 * cw);
                            icon_quads.push((
                                srv.clone(),
                                tinted_icon_quad(
                                    Rect {
                                        x: ix,
                                        y: ty,
                                        w: side,
                                        h: m.h as i32,
                                    },
                                    side,
                                    menu_icon,
                                ),
                            ));
                        } else {
                            p.text(
                                &self.gpu,
                                &mut self.atlas,
                                self.fonts.get(0),
                                ix,
                                ty,
                                "⚙",
                                menu_icon,
                                1.0,
                            );
                        }
                        ("Settings", b.as_deref(), col.bar_fg)
                    }
                    MenuRow::Palette(b) => {
                        p.text(
                            &self.gpu,
                            &mut self.atlas,
                            self.fonts.get(0),
                            ix,
                            ty,
                            "›",
                            menu_icon,
                            1.0,
                        );
                        ("Command palette", b.as_deref(), col.bar_fg)
                    }
                    MenuRow::Separator => continue,
                };
                let bw = binding.map_or(0, |b| crate::paint::text_width(self.fonts.get(0), b));
                let room = ((r.w - 3 * cw - bw - 3 * pad_x) / cw).max(0) as usize;
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    ix + 3 * cw,
                    ty,
                    &truncate_cells(label, room),
                    lc,
                    1.0,
                );
                if let Some(b) = binding {
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        r.x + r.w - pad_x - bw,
                        ty,
                        b,
                        col.bar_fg_dim,
                        1.0,
                    );
                }
            }
        }
        let n = p.q.len();
        let menu_dy = (8.0 * (1.0 - menu_a)).round();
        crate::paint::shift(&mut p.q[menu_start..n], 0.0, menu_dy, menu_a);
        flush_icons(&mut batches, p.q, &mut icon_quads, menu_dy, menu_a);
        // Command palette / picker, centered over everything. It fades in, rising 8 px.
        let pal_start = p.q.len();
        let popup_mode = self.view.tab_popup();
        let pal_a = self.motion.overlay(
            |m| &mut m.palette,
            popup_mode.is_none() && self.view.palette().is_some(),
            now,
        );
        let popup_a = self.motion.tab_popup(popup_mode, now);
        self.popup_offset_y = if popup_mode.is_some() {
            (24.0 * (1.0 - popup_a)).round() as i32
        } else {
            0
        };
        if popup_mode.is_none()
            && let (Some(pal), Some(layout)) = (self.view.palette(), self.view.palette_layout())
        {
            let (cw, panel) = (m.w as i32, layout.panel);
            let items = pal.visible();
            p.rect(
                Rect {
                    x: panel.x - 1,
                    y: panel.y - 1,
                    w: panel.w + 2,
                    h: panel.h + 2,
                },
                accent,
                1.0,
            );
            // The page wears the terminal's own theme: the background and opacity of the active tab.
            p.rect(panel, active_bg, active_opacity);
            let title = match pal.mode {
                Mode::Palette => "› ",
                Mode::Picker => "Workspace › ",
                Mode::MoveTab => "Move tab to › ",
                Mode::RenameTab(_) | Mode::ConfirmTab(_) | Mode::TabMenu(..) => unreachable!(),
                Mode::Rename(_) => "Rename workspace › ",
            };
            p.text(
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                panel.x + pad_x,
                panel.y + 5,
                &format!("{title}{}{preedit}▏", pal.query),
                col.bar_fg,
                1.0,
            );
            for &(i, r) in &layout.rows {
                let Some(item) = items.get(i) else { continue };
                if i == pal.selected {
                    p.rect(r, col.tab_active_bg, 1.0);
                    p.rect(
                        Rect {
                            x: r.x,
                            y: r.y,
                            w: 2,
                            h: r.h,
                        },
                        accent,
                        1.0,
                    );
                }
                let ty = r.y + (r.h - m.h as i32) / 2;
                let group = format!("{} › ", item.group);
                let mut gw = p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    r.x + pad_x,
                    ty,
                    &group,
                    col.bar_fg_dim,
                    1.0,
                );
                let detail_w = crate::paint::text_width(self.fonts.get(0), &item.detail);
                if let Choice::Action(Action::NewTabProfile(n)) = &item.choice
                    && let Some(profile) = self
                        .spawn_ctx
                        .profiles
                        .get(usize::from(*n).saturating_sub(1))
                    && r.w - gw - detail_w - 3 * pad_x >= 4 * cw
                {
                    draw_profile_icon(
                        &mut p,
                        &mut self.atlas,
                        &mut icon_quads,
                        &profile.name,
                        r.x + pad_x + gw,
                        ty,
                    );
                    gw += 3 * cw;
                }
                let room = ((r.w - gw - detail_w - 3 * pad_x) / cw).max(0) as usize;
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    r.x + pad_x + gw,
                    ty,
                    &truncate_cells(&item.label, room),
                    col.bar_fg,
                    1.0,
                );
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    self.fonts.get(0),
                    r.x + r.w - pad_x - detail_w,
                    ty,
                    &item.detail,
                    col.bar_fg_dim,
                    1.0,
                );
            }
        }
        let n = p.q.len();
        let pal_dy = (8.0 * (1.0 - pal_a)).round();
        crate::paint::shift(&mut p.q[pal_start..n], 0.0, pal_dy, pal_a);
        flush_icons(&mut batches, p.q, &mut icon_quads, pal_dy, pal_a);
        // Notices.
        let notice = |p: &mut Painter,
                      gpu: &Gpu,
                      atlas: &mut GlyphAtlas,
                      fonts: &FontStack,
                      text: &str,
                      at_bottom: bool,
                      left: bool| {
            let w = crate::paint::text_width(fonts, text);
            let c = regions.content;
            let x = if left { c.x } else { (c.x + c.w - w).max(c.x) };
            let y = if at_bottom {
                c.y + c.h - m.h as i32
            } else {
                c.y
            };
            p.rect(
                Rect {
                    x,
                    y,
                    w,
                    h: m.h as i32,
                },
                fg,
                1.0,
            );
            p.text(gpu, atlas, fonts, x, y, text, bg, 1.0);
        };
        if self.server_stopped {
            notice(
                &mut p,
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                "[server stopped] Enter: reconnect",
                true,
                true,
            );
        }
        let toast_a = self
            .motion
            .overlay(|m| &mut m.toast, self.toast.is_some(), now);
        if let Some(t) = &self.toast {
            let start = p.q.len();
            notice(
                &mut p,
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                t,
                true,
                false,
            );
            let n = p.q.len();
            crate::paint::shift(&mut p.q[start..n], 0.0, 0.0, toast_a);
        }
        if let Some(t) = &self.stats {
            notice(
                &mut p,
                &self.gpu,
                &mut self.atlas,
                self.fonts.get(0),
                t,
                false,
                false,
            );
        }
        // Settings, chrome and caption buttons share the hover delay and popup placement.
        if self.view.tooltip_due(now) {
            let caption = self
                .view
                .caption_hover()
                .and_then(|c| self.caption_rects().into_iter().find(|(k, _)| *k == c))
                .map(|(c, r)| {
                    let name = match c {
                        Caption::Minimize => "Minimize",
                        Caption::Maximize if self.win.is_maximized() => "Restore",
                        Caption::Maximize => "Maximize",
                        Caption::Close => "Close",
                    };
                    (name.to_string(), r)
                });
            let button = self.view.hovered().and_then(|h| {
                if matches!(h, Hit::Settings(_)) {
                    return self.view.settings_tooltip(settings_layout.as_ref()?);
                }
                let text = chrome::tooltip_for(h, &self.config.keybinds)?;
                let r = match h {
                    Hit::NewTab => plus,
                    Hit::TabClose(t) => {
                        chrome::close_rect(tabs.iter().find(|(id, _)| *id == Some(*t))?.1, &sc)
                    }
                    Hit::NewWorkspace => self.view.workspace_rects().1,
                    Hit::Gear => self.view.gear_rect(),
                    _ => return None,
                };
                Some((text, r))
            });
            if let Some((text, r)) = caption.or(button)
                && let Some(popup) =
                    crate::tooltip::layout(&text, r, g.client, (m.w as i32, m.h as i32))
            {
                let tip = popup.rect;
                p.rect(
                    Rect {
                        x: tip.x - 1,
                        y: tip.y - 1,
                        w: tip.w + 2,
                        h: tip.h + 2,
                    },
                    col.divider,
                    1.0,
                );
                p.rect(tip, col.bar_bg, 1.0);
                for (i, line) in popup.lines.iter().enumerate() {
                    p.text(
                        &self.gpu,
                        &mut self.atlas,
                        self.fonts.get(0),
                        tip.x + popup.padding.0,
                        tip.y + popup.padding.1 + i as i32 * m.h as i32,
                        line,
                        col.bar_fg,
                        1.0,
                    );
                }
            }
        }
        self.motion.end(now);
        self.dirty |= self.motion.active(now);
        if !self.win.is_maximized() {
            let (width, height) = (self.size_px.0 as i32, self.size_px.1 as i32);
            for edge in [
                Rect {
                    x: 0,
                    y: 0,
                    w: width,
                    h: 1,
                },
                Rect {
                    x: 0,
                    y: height - 1,
                    w: width,
                    h: 1,
                },
                Rect {
                    x: 0,
                    y: 0,
                    w: 1,
                    h: height,
                },
                Rect {
                    x: width - 1,
                    y: 0,
                    w: 1,
                    h: height,
                },
            ] {
                p.rect(edge, (96, 96, 96), 1.0);
            }
        }
        batches.flush(&mut q);
        // Draw popups above the textured chrome buttons.
        let popup_button = |p: &mut Painter<'_>, r: Rect, radius: f32, selected: bool| {
            let fill = chrome::mix(col.bar_bg, col.bar_fg, if selected { 0.20 } else { 0.07 });
            p.rounded_box(r, fill, radius, 0.0);
            if selected {
                p.rounded_box(r, chrome::mix(accent, col.bar_fg, 0.45), radius, 1.0);
            }
        };
        if let Some(mode) = popup_mode
            && let (Some(pal), Some(layout)) = (self.view.palette(), self.view.palette_layout())
        {
            let mut p = Painter { q: &mut q };
            let panel = layout.panel;
            let menu = matches!(mode, Mode::TabMenu(..));
            let rename = matches!(mode, Mode::RenameTab(_));
            let cw = m.w.max(1) as i32;
            let row = m.h as i32 + 6;
            let radius = sc.tab_radius as f32 * if menu { 1.0 } else { 0.5 };
            let fonts = self.fonts.get(0);
            if !menu {
                p.rect(
                    Rect {
                        x: 0,
                        y: 0,
                        w: self.size_px.0 as i32,
                        h: self.size_px.1 as i32,
                    },
                    (0, 0, 0),
                    0.42 * popup_a,
                );
            }
            let panel_start = p.q.len();
            p.rounded_box(panel, col.bar_bg, radius, 0.0);
            p.rounded_box(panel, col.divider, radius, 1.0);
            if !menu {
                let title = if rename { "Rename tab" } else { "Close tab?" };
                let left = panel.x + cw;
                let top = panel.y + 8;
                let width = panel.w - 2 * cw;
                let cells = (width / cw).max(0) as usize;
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    fonts,
                    left,
                    top + 3,
                    &truncate_cells(title, cells),
                    col.bar_fg,
                    1.0,
                );
                if rename {
                    use unicode_width::UnicodeWidthStr;
                    let field = Rect {
                        x: left,
                        y: top + row,
                        w: width,
                        h: row + 4,
                    };
                    p.rounded_box(field, active_bg, radius, 0.0);
                    p.rounded_box(field, chrome::mix(accent, col.bar_fg, 0.5), radius, 1.0);
                    let value = format!("{}{preedit}", pal.query);
                    let mut visible = value.as_str();
                    while visible.width() > cells.saturating_sub(3) {
                        visible = &visible[visible.chars().next().unwrap().len_utf8()..];
                    }
                    let advance = p.text(
                        &self.gpu,
                        &mut self.atlas,
                        fonts,
                        left + cw,
                        field.y + 5,
                        visible,
                        col.bar_fg,
                        1.0,
                    );
                    p.rect(
                        Rect {
                            x: left + cw + advance,
                            y: field.y + 5,
                            w: 2,
                            h: m.h as i32,
                        },
                        col.bar_fg,
                        1.0,
                    );
                } else if let Mode::ConfirmTab(id) = mode {
                    let name = self.view.snapshot().tab_title(id);
                    for (line, text) in [name.as_str(), "Closing this tab ends running processes."]
                        .iter()
                        .enumerate()
                    {
                        p.text(
                            &self.gpu,
                            &mut self.atlas,
                            fonts,
                            left,
                            top + (line as i32 + 1) * row + 3,
                            &truncate_cells(text, cells),
                            col.bar_fg,
                            1.0,
                        );
                    }
                }
            }
            for (i, r) in layout.rows {
                let selected = pal.selected == i;
                if selected || !menu {
                    popup_button(&mut p, r, radius * 0.7, selected);
                }
                let label = if menu {
                    TAB_MENU[i].0
                } else if rename {
                    ["Rename", "Cancel"][i]
                } else {
                    ["Close tab", "Cancel"][i]
                };
                let label = truncate_cells(label, (r.w / cw - 1).max(0) as usize);
                let dx = if menu {
                    cw
                } else {
                    (r.w - text_width(fonts, &label)) / 2
                };
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    fonts,
                    r.x + dx,
                    r.y + 3,
                    &label,
                    col.bar_fg,
                    1.0,
                );
            }
            crate::paint::shift(
                &mut p.q[panel_start..],
                0.0,
                self.popup_offset_y as f32,
                popup_a,
            );
            batches.flush(&mut q);
        }
        if let Some(dialog) = &self.view.paste_dialog {
            let mut p = Painter { q: &mut q };
            let layout = dialog.layout(g.client, g.cell);
            let fonts = self.fonts.get(0);
            let (cw, ch) = (m.w.max(1) as i32, m.h.max(1) as i32);
            let radius = sc.tab_radius as f32 * 0.5;
            let (w, h) = g.client;
            p.rect(Rect { x: 0, y: 0, w, h }, (0, 0, 0), 0.42);
            p.rounded_box(layout.panel, col.bar_bg, radius, 0.0);
            p.rounded_box(layout.panel, col.divider, radius, 1.0);
            let field = layout.preview;
            let unit = if dialog.lines == 1 { "line" } else { "lines" };
            let title = format!("Paste {} {unit}?", dialog.lines);
            let cells = ((layout.close.x - field.x) / cw).max(0) as usize;
            p.text(
                &self.gpu,
                &mut self.atlas,
                fonts,
                field.x,
                layout.close.y + 3,
                &truncate_cells(&title, cells),
                col.bar_fg,
                1.0,
            );
            p.rounded_box(field, col.tab_active_bg, radius * 0.7, 0.0);
            let rows = (field.h / ch) as usize;
            let cells = (field.w / cw - 2).max(0) as usize;
            for (i, line) in dialog.preview.iter().take(rows).enumerate() {
                let mut label = truncate_cells(line, cells);
                if i + 1 == rows && rows < dialog.lines && !label.ends_with('…') {
                    label.push('…');
                    label = truncate_cells(&label, cells);
                }
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    fonts,
                    field.x + cw,
                    field.y + i as i32 * ch,
                    &label,
                    col.bar_fg,
                    1.0,
                );
            }
            for (button, r, label) in [
                (PasteButton::Close, layout.close, "×"),
                (PasteButton::Paste, layout.paste, "Paste"),
                (PasteButton::Cancel, layout.cancel, "Cancel"),
            ] {
                let hover = dialog.hovered == Some(button);
                if button != PasteButton::Close {
                    popup_button(&mut p, r, radius * 0.7, dialog.selected == button);
                }
                if hover {
                    let stroke = if dialog.pressed == Some(button) {
                        2.0
                    } else {
                        1.0
                    };
                    p.rounded_box(r, col.bar_fg, radius * 0.7, stroke);
                }
                let label = truncate_cells(label, (r.w / cw).max(0) as usize);
                p.text(
                    &self.gpu,
                    &mut self.atlas,
                    fonts,
                    r.x + (r.w - text_width(fonts, &label)) / 2,
                    r.y + (r.h - ch) / 2,
                    &label,
                    col.bar_fg,
                    1.0,
                );
            }
            batches.flush(&mut q);
        }
        let attempt = if self.atlas.generation != atlas_generation {
            RenderAttempt::AtlasReset
        } else {
            if let Some(rtv) = self.sc.rtv() {
                self.pipe.submit(
                    &self.gpu,
                    rtv,
                    self.size_px,
                    &self.atlas,
                    batches.as_slice(),
                    [0.0; 4],
                );
                self.present_token = false;
                if self.sc.present().is_ok()
                    && let Some(seen) = self.view.presented_tab(self.foreground)
                {
                    self.link.send(seen);
                }
                tracing::debug!(seq = ?self.last_seq, total_us = t0.elapsed().as_micros() as u64, "presented");
                crate::reload::presented(self);
            }
            RenderAttempt::Done
        };
        batches.recycle(q);
        self.batches = batches;
        attempt
    }
}

/// An attention chip; while `pulse` (0..=1) plays, a soft halo grows around it.
fn attention_dot(p: &mut Painter, r: Rect, accent: (u8, u8, u8), pulse: f32) {
    if pulse > 0.0 {
        let g = (r.w as f32 * 0.6 * pulse).round() as i32;
        p.rect(
            Rect {
                x: r.x - g,
                y: r.y - g,
                w: r.w + 2 * g,
                h: r.h + 2 * g,
            },
            accent,
            0.35 * pulse,
        );
    }
    p.rect(r, accent, 1.0);
}

/// `s` cut to `cells` terminal cells, ending in `…` when cut.
fn truncate_cells(s: &str, cells: usize) -> String {
    use unicode_width::UnicodeWidthStr;
    if s.width() <= cells {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        if (out.as_str().width() + 1 + unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0))
            > cells
        {
            break;
        }
        out.push(ch);
    }
    if cells > 0 {
        out.push('…');
    }
    out
}

pub fn clamp_font_size(pt: f32) -> f32 {
    pt.clamp(4.0, 72.0)
}

/// `bratan.exe -e <command...>` (Ghostty's flag): run that instead of the configured shell.
pub fn command_from_args(args: &[String]) -> Option<String> {
    let i = args.iter().position(|a| a == "-e")?;
    let rest = &args[i + 1..];
    if rest.is_empty() {
        return None;
    }
    Some(
        rest.iter()
            .map(|a| quote_windows_arg(a))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// Rebuild one argv entry for CreateProcessW. Backslashes are literal except
/// before a quote, including the closing quote we add around the argument.
fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for ch in arg.chars() {
        if ch == '"' {
            out.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        out.push(ch);
        slashes = if ch == '\\' { slashes + 1 } else { 0 };
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// Forward the server's messages to the UI thread and wake its message loop (coalesced). When the
/// server's pipe closes, flag `server_lost` and wake the loop once more.
fn start_forwarder(
    link: &ServerLink,
    tx: crossbeam_channel::Sender<ServerMsg>,
    woken: Arc<AtomicBool>,
    server_lost: Arc<AtomicBool>,
    hwnd: HWND,
) {
    let msgs = link.msgs.clone();
    let hwnd = hwnd.0 as usize;
    let wake = move || unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP, WPARAM(0), LPARAM(0));
    };
    let _ = std::thread::Builder::new()
        .name("bratan-wake".into())
        .spawn(move || {
            while let Ok(m) = msgs.recv() {
                if tx.send(m).is_err() {
                    return;
                }
                if !woken.swap(true, Ordering::AcqRel) {
                    wake();
                }
            }
            server_lost.store(true, Ordering::Release);
            wake();
        });
}

/// Connect to the server, starting it if needed. On a protocol mismatch, offer to restart it.
/// `None` means the user gave up (or was told why it can't work); the app should exit.
fn attach_with_restart(hwnd: HWND, pipe: &str) -> Option<ServerLink> {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("bratan.exe"));
    let ask = |text: &str, flags| unsafe {
        let w = wide(text);
        MessageBoxW(
            Some(hwnd),
            PCWSTR(w.as_ptr()),
            windows::core::w!("Bratan"),
            flags,
        )
    };
    // Any other failure offers Retry (spec §8); the error text names the log folder.
    let connect = || {
        retry_attach(
            || ServerLink::connect(pipe, &exe),
            |e| {
                tracing::error!("attach: {e}");
                ask(
                    &format!("{e}\n\nRetry starts the server again."),
                    MB_RETRYCANCEL | MB_ICONERROR,
                ) == IDRETRY
            },
        )
    };
    match connect() {
        Ok(l) => Some(l),
        Err(e @ AttachError::VersionMismatch { .. }) => {
            let q = format!("{e}\n\nRestart the server? Shells running in it will close.");
            if ask(&q, MB_YESNO | MB_ICONQUESTION) != IDYES {
                return None;
            }
            if let Err(err) = kill_server(pipe) {
                ask(
                    &format!("Could not stop the old server: {err}"),
                    MB_OK | MB_ICONERROR,
                );
                return None;
            }
            match connect() {
                Ok(l) => Some(l),
                Err(e @ AttachError::VersionMismatch { .. }) => {
                    ask(&e.to_string(), MB_OK | MB_ICONERROR);
                    None
                }
                Err(_) => None,
            }
        }
        Err(_) => None,
    }
}

/// The installed folder of the package family `family` (Windows Terminal's, for its icons).
fn package_dir(family: &str) -> Option<PathBuf> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Storage::Packaging::Appx::{
        GetPackagePathByFullName, GetPackagesByPackageFamily,
    };
    use windows::core::PWSTR;
    let fam = wide(family);
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        let _ = GetPackagesByPackageFamily(PCWSTR(fam.as_ptr()), &mut count, None, &mut len, None);
        if count == 0 || len == 0 {
            return None;
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buf = vec![0u16; len as usize];
        if GetPackagesByPackageFamily(
            PCWSTR(fam.as_ptr()),
            &mut count,
            Some(names.as_mut_ptr()),
            &mut len,
            Some(PWSTR(buf.as_mut_ptr())),
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let full = PCWSTR(names.first()?.0);
        let mut plen = 0u32;
        let _ = GetPackagePathByFullName(full, &mut plen, None);
        let mut path = vec![0u16; plen as usize];
        if plen == 0
            || GetPackagePathByFullName(full, &mut plen, Some(PWSTR(path.as_mut_ptr())))
                != ERROR_SUCCESS
        {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(
            &path[..(plen as usize).saturating_sub(1)],
        )))
    }
}

/// `p`, or the scaled variant a package ships instead (`x.scale-100.png` for `x.png`), if one exists.
fn existing_icon(p: PathBuf) -> Option<PathBuf> {
    if p.is_file() {
        return Some(p);
    }
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    ["scale-200", "scale-150", "scale-125", "scale-100"]
        .iter()
        .map(|s| p.with_file_name(format!("{stem}.{s}.png")))
        .find(|c| c.is_file())
}

/// Submit a layer's textures above its background and below the next overlay.
fn flush_icons(
    batches: &mut FrameBatches,
    q: &mut Vec<crate::grid::Quad>,
    icons: &mut Vec<IconQuad>,
    dy: f32,
    alpha: f32,
) {
    if !icons.is_empty() {
        batches.flush(q);
        for (srv, mut quad) in icons.drain(..) {
            quad.pos[1] += dy;
            quad.color[3] *= alpha;
            batches.textured(quad, srv);
        }
    }
}

/// A chrome icon's texture and its pixel size.
type Icon = (ID3D11ShaderResourceView, (u32, u32));

struct Chevrons {
    left: Option<Icon>,
    right: Option<Icon>,
    down: Option<Icon>,
    up: Option<Icon>,
}

impl Chevrons {
    fn new(gpu: &Gpu) -> Self {
        macro_rules! chevron {
            ($direction:literal) => {
                embedded_icon_texture(
                    gpu,
                    include_bytes!(concat!(env!("OUT_DIR"), "/chevron-", $direction, ".png")),
                )
            };
        }
        Self {
            left: chevron!("left"),
            right: chevron!("right"),
            down: chevron!("down"),
            up: chevron!("up"),
        }
    }
}

/// Decode and upload a built-in PNG icon.
fn embedded_icon_texture(gpu: &Gpu, bytes: &[u8]) -> Option<Icon> {
    let (w, h, mut rgba) = crate::profile_icons::decode_icon(bytes)?;
    // The image shader multiplies RGB by the tint. Only use the embedded icon's alpha.
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    for pixel in pixels {
        pixel[..3].fill(255);
    }
    Some((crate::images::texture(gpu, w, h, &rgba).ok()?, (w, h)))
}

/// Tint a centered square icon quad with a UI color.
fn tinted_icon_quad(r: Rect, size: i32, rgb: (u8, u8, u8)) -> crate::grid::Quad {
    let size = size.min(r.w).min(r.h).max(0);
    crate::grid::Quad {
        pos: [
            (r.x + (r.w - size) / 2) as f32,
            (r.y + (r.h - size) / 2) as f32,
        ],
        size: [size as f32, size as f32],
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [
            f32::from(rgb.0) / 255.0,
            f32::from(rgb.1) / 255.0,
            f32::from(rgb.2) / 255.0,
            1.0,
        ],
        kind: crate::images::KIND_IMAGE,
    }
}

/// Windows Terminal's or the detected profiles, plus the configured ones (wt-profiles spec §3);
/// `-e <command>` or `command =` becomes the default.
fn build_spawn_ctx(config: &Config, delegated: bool) -> SpawnCtx {
    let wt = if config.windows_terminal_profiles {
        bratan_config::wt::load()
    } else {
        None
    };
    let merged = crate::profiles::merge(wt.as_ref(), bratan_server::profile::detect, config);
    for w in &merged.warnings {
        tracing::warn!("{w}");
    }
    let mut profiles = merged.profiles;
    // WT's own icons (`ms-appx:///…`) live in its package folder; point them at the file there.
    let package = match &wt {
        Some(Ok(s)) => s.family.as_deref().and_then(package_dir),
        _ => None,
    };
    for p in &mut profiles {
        if let Some(i) = p.icon.as_deref().filter(|i| i.starts_with("ms-appx:")) {
            p.icon = bratan_config::wt::resolve_icon(i, package.as_deref())
                .and_then(existing_icon)
                .map(|f| f.display().to_string());
        }
    }
    let themes = themes_dir();
    let mut schemes = HashMap::new();
    for name in profiles.iter().filter_map(|p| p.scheme.clone()) {
        let found = match &wt {
            Some(Ok(s)) => s.scheme(&name, &themes),
            _ => bratan_config::wt::scheme_from_theme(&themes, &name),
        };
        match found {
            Some(s) => {
                schemes.insert(name, s);
            }
            None => tracing::warn!("colour scheme `{name}` not found; the profile uses the theme"),
        }
    }
    let mut config = config.clone();
    if delegated {
        // Startup workspaces belong to the persistent server. Keep them out of
        // the private server even if a reload races its first snapshot.
        config.workspaces.clear();
    }
    config.default_profile = merged.default;
    if let Some(cmd) =
        command_from_args(&std::env::args().collect::<Vec<_>>()).or_else(|| config.command.clone())
    {
        profiles.retain(|p| p.name != "command");
        profiles.push(bratan_server::profile::from_config("command", &cmd));
        config.default_profile = Some("command".into());
    }
    let scripts = bratan_server::shell::ensure_scripts().unwrap_or_else(|e| {
        tracing::warn!("shell integration scripts: {e}");
        PathBuf::new()
    });
    SpawnCtx {
        config,
        profiles,
        schemes,
        scripts,
        env: spawn_env(),
    }
}

/// Open a window, or with `quick` the hidden quick terminal (quick-terminal spec §3).
pub fn run(quick: bool) -> Result<()> {
    run_with_handoff(quick, None)
}

pub(crate) fn run_with_handoff(quick: bool, handoff: Option<crate::handoff::Session>) -> Result<()> {
    if let Err(e) = bratan_config::migration::settings() {
        tracing::warn!("could not import Wraith settings: {e}");
    }
    if let Err(e) = bratan_config::migration::window_state() {
        tracing::warn!("could not import Wraith window placement: {e}");
    }
    let path = bratan_config::default_path();
    let (config, diags) = bratan_config::load(&path, &themes_dir());
    let delegated = handoff.is_some();
    let pipe_name = if delegated {
        format!(r"\\.\pipe\bratan-handoff-{:?}", unsafe { windows::Win32::System::Com::CoCreateGuid()? })
    } else {
        bratan_ipc::pipe_name()
    };
    let mutex = match quick.then(|| crate::quick::take_instance(&pipe_name)) {
        Some(None) => {
            tracing::info!("quick terminal already running");
            return Ok(());
        }
        m => m.flatten(),
    };
    // COM for the taskbar and toasts; the app id groups windows and names toasts. Both before the window.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    crate::notify::set_app_id();
    let win = Window::create_ex("Bratan", 1000, 640, quick)?;
    let maximized = match &handoff {
        Some(console) => console.show == 3,
        None => !quick && win.restore_placement().unwrap_or(false),
    };
    let notifier = crate::notify::Notifier::new(win.hwnd());
    let gpu = Gpu::new()?;
    // Entry 0 is the chrome's font (ui-font-size), not the terminal's.
    let ui_size = clamp_font_size(config.ui_font_size);
    let ui_families = config.ui_families();
    let font = FontStack::new(&ui_families, ui_size, win.dpi(), &config.font_feature)?;
    let atlas = GlyphAtlas::new(&gpu, 2048)?;
    let pipe = Rc::new(Pipeline::new(&gpu)?);
    let (w, h) = win.client_size();
    let spawn_ctx = build_spawn_ctx(&config, delegated);
    if let Some(console) = handoff {
        if let Err(error) = console.pty.set_parent(win.hwnd())
            && console.pty.try_wait().is_none()
        {
            return Err(error);
        }
        let cell = font.metrics();
        let mut opts = spawn_ctx.spawn(spawn_ctx.profile(None), None, (80, 25), (cell.w, cell.h));
        opts.env.clear();
        opts.cwd = None;
        bratan_server::session::spawn_handoff_server(
            &pipe_name, console.pty, console.title, opts,
        )?;
    }
    let transparent = needs_transparency(&config, &spawn_ctx.profiles);
    let sc = match gpu.create_swapchain(win.hwnd(), w, h, transparent) {
        Ok(sc) => sc,
        Err(e) if transparent => {
            tracing::warn!("composition swap chain: {e}; drawing opaque");
            gpu.create_swapchain(win.hwnd(), w, h, false)?
        }
        Err(e) => return Err(e),
    };
    if sc.is_composition() && config.background_blur != 0 {
        crate::window::set_blur(win.hwnd(), config.background_blur);
    }
    let link = if delegated {
        ServerLink::connect_bound(&pipe_name).map_err(|e| {
            tracing::error!("attach to delegated console: {e}");
            windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
        })?
    } else {
        let Some(link) = attach_with_restart(win.hwnd(), &pipe_name) else {
            return Ok(());
        };
        link
    };

    let (tx, rx) = crossbeam_channel::unbounded();
    let woken = Arc::new(AtomicBool::new(false));
    let server_lost = Arc::new(AtomicBool::new(false));
    start_forwarder(
        &link,
        tx.clone(),
        woken.clone(),
        server_lost.clone(),
        win.hwnd(),
    );
    // The quick terminal attaches on its first summon (quick::show), so "Quick" appears only once used.
    // It says what it is now, so `server-exit-on-last-window` never counts it as a window.
    if quick {
        link.send(ClientMsg::QuickTerminal);
    } else {
        link.send(ClientMsg::AttachWindow { workspace: None });
        link.send(ClientMsg::ExitOnLastWindow(
            delegated || config.server_exit_on_last_window,
        ));
    }
    if !quick && !delegated && config.quick_terminal_hotkey.is_some() {
        crate::quick::ensure_running(&pipe_name);
    }
    let quick_state = mutex.map(|m| crate::quick::State::new(m, win.dpi()));

    let double_click = Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }));
    let matcher = KeybindMatcher::new(&config.keybinds);
    let m = font.metrics();
    let fonts = FontTable::new(
        FontKey {
            families: ui_families,
            size_pt: ui_size,
            features: config.font_feature.clone(),
        },
        font,
    );
    let s = win.dpi() as f32 / 96.0;
    let chrome = chrome::sizes_with_tab_width(win.dpi(), config.tab_width);
    let geom = Geometry {
        client: (w as i32, h as i32),
        cell: (m.w, m.h),
        pad: (
            (f32::from(config.window_padding_x) * s).round() as i32,
            (f32::from(config.window_padding_y) * s).round() as i32,
        ),
        bar_h: chrome.bar_h,
        sidebar_cols: None,
        caption_w: titlebar::caption_width(win.dpi()),
        chrome,
    };
    let mut view = WindowView::new(geom, double_click);
    view.set_tooltips(config.tooltips);
    view.set_dim_opacity(config.unfocused_split_opacity);
    view.set_sidebar(config.sidebar_visible, config.sidebar_width);
    let settings_icon =
        embedded_icon_texture(&gpu, include_bytes!("../../../assets/icons/settings.png"));
    let plus_icon = embedded_icon_texture(&gpu, include_bytes!("../../../assets/icons/plus.png"));
    let close_icon = embedded_icon_texture(&gpu, include_bytes!("../../../assets/icons/x.png"));
    let bell_icon =
        embedded_icon_texture(&gpu, include_bytes!(concat!(env!("OUT_DIR"), "/bell.png")));
    let chevrons = Chevrons::new(&gpu);
    let animations = config
        .animations
        .unwrap_or_else(crate::window::animations_enabled);
    let app = Rc::new(RefCell::new(App {
        win,
        gpu,
        sc,
        fonts,
        atlas,
        missing_fonts: HashSet::new(),
        pipe,
        grids: HashMap::new(),
        batches: FrameBatches::default(),
        images: ImageStore::default(),
        profile_icons: ProfileIcons::new(&spawn_ctx.profiles),
        settings_icon,
        plus_icon,
        close_icon,
        bell_icon,
        chevrons,
        link,
        view,
        spawn_ctx,
        pipe_name,
        server_lost,
        server_stopped: false,
        delegated,
        forward_tx: tx,
        events: rx,
        woken,
        config,
        keys: KeyTranslator::default(),
        ime: Ime::default(),
        matcher,
        rs: crate::reload::State::default(),
        // Set by WM_SETFOCUS: a window started minimized or behind others never had the focus.
        focused: false,
        foreground: false,
        dirty: true,
        last_seq: None,
        size_px: (w, h),
        blink_on: true,
        next_blink: Instant::now() + Duration::from_millis(600),
        started: Instant::now(),
        next_spin: Instant::now(),
        next_frame: Instant::now(),
        mouse_down: None,
        paste_keys: HashSet::new(),
        wheel_acc: 0,
        tab_wheel_acc: 0,
        title: String::new(),
        present_token: false,
        toast: None,
        stats: None,
        quit: false,
        caption_down: None,
        notifier,
        motion: Motion::new(animations),
        popup_offset_y: 0,
        closing: HashSet::new(),
        preview_base: None,
        quick: quick_state,
    }));
    app.borrow_mut().rebuild_looks();
    crate::reload::start(&mut app.borrow_mut(), &path, diags);
    // A composition swap chain with nothing presented is fully see-through: draw the first frame
    // (chrome and pane fills) before the window appears. The HWND path is left as it was.
    if app.borrow().sc.is_composition() {
        app.borrow_mut().render_now(true);
    }
    if quick {
        crate::quick::register(&mut app.borrow_mut());
    } else if maximized {
        let mut state = app.borrow_mut();
        let dpi = state.win.dpi();
        state.win.show_maximized();
        let size = state.win.client_size();
        let dpi_changed = state.win.dpi() != dpi;
        state.sync_window_size(size, dpi_changed);
    } else {
        app.borrow().win.show();
    }
    let a = app.clone();
    run_message_loop(
        move |hwnd, msg| {
            a.try_borrow_mut()
                .ok()
                .and_then(|mut a| a.on_msg(hwnd, msg))
        },
        move |signaled| app.borrow_mut().idle(signaled),
    );
    Ok(())
}

/// The environment for a new shell: this window's own (the long-lived server's would be stale,
/// e.g. missing PATH entries added since it started), plus TERM_PROGRAM.
pub fn spawn_env() -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| k != "TERM_PROGRAM")
        .collect();
    env.push(("TERM_PROGRAM".into(), "bratan".into()));
    env
}

/// `old` with every variable `fresh` defines replaced; names compare case-insensitively, as on Windows.
/// shortcut: a variable deleted from the registry stays until the window restarts; drop it if that matters.
pub fn merge_env(old: &[(String, String)], fresh: Vec<(String, String)>) -> Vec<(String, String)> {
    let fresh: Vec<_> = fresh
        .into_iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("TERM_PROGRAM"))
        .collect();
    let mut env: Vec<_> = old
        .iter()
        .filter(|(k, _)| !fresh.iter().any(|(f, _)| f.eq_ignore_ascii_case(k)))
        .cloned()
        .collect();
    env.extend(fresh);
    env
}

pub use bratan_server::pty::registry_env;
