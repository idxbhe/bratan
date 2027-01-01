//! The window's model of what it shows (spec §4): a mirror of the server's snapshot, the pixel
//! rectangle of every visible pane, which panes it has subscribed to, and what each action means in
//! protocol messages. Pure state, no window or GPU, so it is tested directly.
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bratan_config::{Action, CloseOnExit, Config, Scheme, SplitTarget};
use bratan_proto::model::{
    AgentInfo, AgentState, Axis, Dir, Divider, ModelCmd, ModelSnapshot, Rect, Tab, TabId,
    WorkspaceId, focus_neighbor,
};
use bratan_proto::pane::{PaneCmd, SearchCmd, SpawnOpts};
use bratan_proto::wire::{ClientMsg, PaneId};
use bratan_proto::{KeyAction, KeyCode, KeyEvent, MouseButton};
use bratan_server::profile::{Profile, process_cwd, resolve, spawn_command};

use crate::chrome::{self, Chrome, Hit, HitCtx, Regions};
use crate::font_table::FontId;
use crate::motion::Dot;
use crate::new_tab_menu::{MenuLayout, NewTabMenu};
use crate::palette::{
    Choice, Mode, Palette, SHOWN, TAB_MENU, TabMenuAction, move_tab_items, palette_items,
    picker_items, profile_items,
};
use crate::paste::{PasteButton, PasteDialog};
use crate::selection::Selection;
use crate::settings::{SettingsLayout, SettingsView};
use crate::titlebar::Caption;

mod pointer;

/// Pixel space of the window: its client size, the font's cell, pane padding and chrome heights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub client: (i32, i32),
    pub cell: (u32, u32),
    pub pad: (i32, i32),
    pub bar_h: i32,
    pub sidebar_cols: Option<u16>,
    /// Width the caption buttons take at the right end of the tab bar.
    pub caption_w: i32,
    /// The tab bar's fixed sizes (font independent, DPI scaled).
    pub chrome: Chrome,
}

type Rgb8 = (u8, u8, u8);

/// How a pane is drawn and sized (spec §3.3): its font, cell, padding and background opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub font: FontId,
    pub cell: (u32, u32),
    pub pad: (i32, i32),
    pub opacity: f32,
}

/// What a new pane needs: its profile's command line, colors and environment.
pub struct SpawnCtx {
    pub config: Config,
    pub profiles: Vec<Profile>,
    /// The colour schemes the profiles name, by name.
    pub schemes: HashMap<String, Scheme>,
    /// Folder of the shell integration scripts.
    pub scripts: PathBuf,
    pub env: Vec<(String, String)>,
}

impl SpawnCtx {
    pub fn profile(&self, name: Option<&str>) -> &Profile {
        resolve(
            &self.profiles,
            name.filter(|n| !n.is_empty())
                .or(self.config.default_profile.as_deref()),
        )
    }

    fn resolve_colors(&self, profile: &str) -> (Rgb8, Rgb8, Option<&Scheme>) {
        let scheme = self
            .profiles
            .iter()
            .find(|p| p.name == profile)
            .and_then(|p| self.schemes.get(p.scheme.as_deref()?));
        let (fg, bg) = scheme.map_or((self.config.foreground, self.config.background), |s| {
            (s.fg, s.bg)
        });
        ((fg.0, fg.1, fg.2), (bg.0, bg.1, bg.2), scheme)
    }

    /// The window chrome needs only the active profile's foreground and background.
    pub fn chrome_colors(&self, profile: &str) -> (Rgb8, Rgb8) {
        let (fg, bg, _) = self.resolve_colors(profile);
        (fg, bg)
    }

    /// Terminal panes also need all 256 colours, with scheme overrides for the first 16.
    pub fn colors(&self, profile: &str) -> (Rgb8, Rgb8, Vec<Rgb8>) {
        let (fg, bg, scheme) = self.resolve_colors(profile);
        let mut palette = self.config.palette;
        if let Some(s) = scheme {
            palette[..16].copy_from_slice(&s.palette);
        }
        (fg, bg, palette.iter().map(|p| (p.0, p.1, p.2)).collect())
    }

    pub fn set_colors(&self, profile: &str) -> PaneCmd {
        let (fg, bg, palette) = self.colors(profile);
        PaneCmd::SetColors { fg, bg, palette }
    }

    pub fn spawn(
        &self,
        p: &Profile,
        cwd: Option<&str>,
        cells: (u16, u16),
        cell_px: (u32, u32),
    ) -> SpawnOpts {
        let c = &self.config;
        let (default_fg, default_bg, palette) = self.colors(&p.name);
        SpawnOpts {
            cmdline: spawn_command(p, cwd, &self.scripts, c.shell_integration),
            cwd: process_cwd(p, cwd),
            // Re-read the registry per pane, as Windows Terminal does: installers often skip the WM_SETTINGCHANGE broadcast.
            env: crate::app::registry_env().map_or_else(
                || self.env.clone(),
                |fresh| crate::app::merge_env(&self.env, fresh),
            ),
            cols: cells.0,
            rows: cells.1,
            cell_w_px: cell_px.0,
            cell_h_px: cell_px.1,
            scrollback_lines: c.scrollback_lines(cells.0),
            default_fg,
            default_bg,
            palette,
            image_storage_limit: c.image_storage_limit,
            agent_detect: c.agent_detect.clone(),
        }
    }
}

enum TabSource<'a> {
    Workspace,
    Profile(&'a Profile),
    Duplicate(PaneId),
}

/// Where a new tab of `p` starts: its `dir`, with a leading `~` meaning the Windows profile folder for
/// native shells (WSL resolves `~` itself).
fn profile_dir(p: &Profile) -> Option<String> {
    let d = p.dir.as_deref()?;
    match (&p.kind, d.strip_prefix('~')) {
        (bratan_server::profile::ShellKind::Wsl { .. }, _) | (_, None) => Some(d.to_string()),
        (_, Some(rest)) => std::env::var("USERPROFILE")
            .ok()
            .map(|h| format!("{h}{}", rest.replace('/', "\\"))),
    }
}

/// Things an action asks the window (not the server) to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ui {
    Palette,
    Picker,
    MoveTab,
    NewWindow,
    Settings,
    NewTabMenu,
    CloseTab(TabId),
}

/// What a shell exit does (see `WindowView::on_exit`).
#[derive(Debug, PartialEq)]
pub enum ExitOut {
    Keep,
    ClosePane(Vec<ClientMsg>),
    CloseWindow(Vec<ClientMsg>),
}

/// What an action produced: messages for the server, a close awaiting the user's confirmation, or a UI request.
#[derive(Debug, Default, PartialEq)]
pub struct Out {
    pub msgs: Vec<ClientMsg>,
    pub confirm_close: Option<PaneId>,
    pub confirm_close_workspace: Option<WorkspaceId>,
    pub ui: Option<Ui>,
    /// An action picked from the palette: `App::action` runs it, passing what it doesn't handle back to the view.
    pub app: Option<Action>,
}

impl Out {
    fn msgs(msgs: Vec<ClientMsg>) -> Out {
        Out {
            msgs,
            ..Out::default()
        }
    }

    fn model(cmd: ModelCmd) -> Out {
        Out::msgs(vec![ClientMsg::Model(cmd)])
    }
}

pub struct PaneView {
    pub rect: Rect,
    pub cells: (u16, u16),
    pub mouse_tracking: bool,
    pub sel: Selection,
}

struct Drag {
    tab: TabId,
    divider: Divider,
}

/// One workspace row of the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    pub id: WorkspaceId,
    pub name: String,
    pub color: u32,
    /// An agent in the workspace needs the user (rolled up from its panes).
    pub attention: bool,
    pub current: bool,
    /// Another window shows it.
    pub elsewhere: bool,
}

/// Sidebar rows: workspaces, their tabs, and the trailing "new workspace" row.
type SidebarLayout = (Vec<(WorkspaceId, Rect)>, Vec<(TabId, Rect)>, Rect);

/// The find bar: which pane it searches and what was typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Find {
    pub pane: PaneId,
    pub query: String,
}

/// Where the open palette is drawn: its panel and each shown row (index into `Palette::visible()`).
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteLayout {
    pub panel: Rect,
    pub rows: Vec<(usize, Rect)>,
}

/// One row of the sidebar's Agents list.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentRow {
    pub pane: PaneId,
    pub workspace: WorkspaceId,
    pub tab: TabId,
    pub agent: AgentInfo,
}

/// How long the hover-revealed sidebar lingers after the pointer leaves it (spec §4.2).
const HOVER_GRACE: Duration = Duration::from_millis(300);
/// How long the pointer rests on a setting or button before its tooltip shows.
const TOOLTIP_DELAY: Duration = Duration::from_millis(800);
/// Width of the left-edge strip that reveals a hidden sidebar.
const HOVER_STRIP: i32 = 8;

#[derive(Default)]
struct Hover {
    revealed: bool,
    on_resize_edge: bool,
    leave_at: Option<Instant>,
}

/// A zoom delta to 0.01 pt, so fractional steps return exactly to 0 (and to one font, not near-duplicates).
pub fn round_zoom(delta: f32) -> f32 {
    let d = (delta * 100.0).round() / 100.0;
    if d.abs() < 0.005 { 0.0 } else { d }
}

/// Where a tab dragged over the sidebar would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDrop {
    /// A workspace's row: at the end of its tabs.
    Workspace(WorkspaceId),
    /// A tab's row: just before that tab.
    Before(TabId),
}

struct TabDrag {
    tab: Option<TabId>,
    original_settings: Option<usize>,
    grab: Option<(i32, i32)>,
    left: Option<i32>,
    /// Its place in the bar when the drag began, restored when the drag leaves the bar or is cancelled.
    origin: usize,
    over: Option<TabDrop>,
}

pub struct WindowView {
    geom: Geometry,
    snap: ModelSnapshot,
    workspace: Option<WorkspaceId>,
    /// Each successful FocusPane produces one ordered snapshot. Keep the latest
    /// local target visible while earlier requests for this tab are in flight.
    pending_focus: VecDeque<PaneId>,
    pub panes: HashMap<PaneId, PaneView>,
    subscribed: Vec<PaneId>,
    terminal_visible: bool,
    /// The size last sent for each pane: hidden panes keep it (spec §4.1).
    sent_size: HashMap<PaneId, (u16, u16, u32, u32)>,
    colored: HashSet<PaneId>,
    requested_tab_for: Option<WorkspaceId>,
    dim_opacity: f32,
    double_click: Duration,
    /// The last press on a sidebar workspace row, for double-click to rename.
    last_ws_press: Option<(WorkspaceId, Instant)>,
    drag: Option<Drag>,
    pane_drag: Option<pointer::PaneDrag>,
    /// The tab being dragged: along the tab bar (reorder) or over the sidebar (move tab).
    tab_drag: Option<TabDrag>,
    /// First visible slot in the combined terminal and Settings order.
    first_tab: usize,
    /// Preserve manual scrolling across snapshots that only change pane metadata.
    last_tab_layout: Option<(Option<TabId>, usize, usize)>,
    sidebar_cols: u16,
    hover: Hover,
    configured_done: bool,
    palette: Option<Palette>,
    /// Left and right presses consumed by the palette, even if the press closed it.
    palette_buttons: [bool; 2],
    pub(crate) paste_dialog: Option<PasteDialog>,
    /// The settings page, kept open as its own tab; `settings_active` says whether that tab is the one
    /// being shown (false while another tab is selected).
    settings: Option<SettingsView>,
    settings_active: bool,
    settings_index: Option<usize>,
    menu: Option<NewTabMenu>,
    /// The open find bar (scrollback search), if any.
    find: Option<Find>,
    /// The pointer's last position in the client area, and what is under it.
    pointer: Option<(i32, i32)>,
    hovered: Option<Hit>,
    /// The chrome target a held left button went down on.
    pressed: Option<Hit>,
    caption_hover: Option<Caption>,
    tooltips: bool,
    /// A single deadline for client controls and non-client caption buttons.
    tip_at: Option<Instant>,
    tip_shown: bool,
    /// The window look; follows `geom` until `set_looks` is called.
    window_look: Look,
    looks_set: bool,
    profile_looks: HashMap<String, Look>,
    /// Per-pane zoom delta (points) and the look the app built for it (spec §3.4).
    zooms: HashMap<PaneId, (f32, Look)>,
}

impl WindowView {
    pub fn new(geom: Geometry, double_click: Duration) -> WindowView {
        WindowView {
            geom,
            snap: ModelSnapshot::default(),
            workspace: None,
            pending_focus: VecDeque::new(),
            panes: HashMap::new(),
            subscribed: Vec::new(),
            terminal_visible: true,
            sent_size: HashMap::new(),
            colored: HashSet::new(),
            requested_tab_for: None,
            dim_opacity: 1.0,
            double_click,
            last_ws_press: None,
            drag: None,
            pane_drag: None,
            tab_drag: None,
            first_tab: 0,
            last_tab_layout: None,
            sidebar_cols: geom.sidebar_cols.unwrap_or(24),
            hover: Hover::default(),
            configured_done: false,
            palette: None,
            palette_buttons: [false; 2],
            paste_dialog: None,
            settings: None,
            settings_active: false,
            settings_index: None,
            menu: None,
            find: None,
            pointer: None,
            hovered: None,
            pressed: None,
            caption_hover: None,
            tooltips: true,
            tip_at: None,
            tip_shown: false,
            window_look: Look {
                font: 0,
                cell: geom.cell,
                pad: geom.pad,
                opacity: 1.0,
            },
            looks_set: false,
            profile_looks: HashMap::new(),
            zooms: HashMap::new(),
        }
    }

    /// The settings page while its tab is the one being shown.
    pub fn settings(&self) -> Option<&SettingsView> {
        self.settings_active
            .then_some(self.settings.as_ref())
            .flatten()
    }

    pub fn settings_mut(&mut self) -> Option<&mut SettingsView> {
        self.settings_active
            .then_some(self.settings.as_mut())
            .flatten()
    }

    pub fn scroll_settings(&mut self, rows: i32) {
        if let Some(settings) = self.settings_mut() {
            settings.scroll(rows);
            // Resolve any new row under the still pointer before cancelling its timer.
            self.rehover();
            self.cancel_tooltip();
        }
    }

    /// Whether the settings tab exists at all (it may be open but not the selected tab).
    pub fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    /// The page's state even while another tab is selected (for refreshing its rows after a reload).
    pub fn settings_mut_any(&mut self) -> Option<&mut SettingsView> {
        self.settings.as_mut()
    }

    /// Open the settings tab, or bring it back to the front when it is already open.
    pub fn open_settings(&mut self, s: SettingsView) -> Vec<ClientMsg> {
        self.menu = None;
        self.settings = Some(s);
        self.show_settings()
    }

    /// Selecting Settings covers every terminal, including the Find bar.
    pub fn show_settings(&mut self) -> Vec<ClientMsg> {
        if self.settings.is_none() {
            return Vec::new();
        }
        self.settings_active = true;
        self.hover = Hover::default();
        self.sync_tab_scroll();
        self.rehover();
        self.close_find().into_iter().collect()
    }

    /// Another tab took the window; the settings tab stays open, waiting to be picked again.
    pub fn hide_settings(&mut self) {
        self.settings_active = false;
        self.sync_tab_scroll();
        self.rehover();
    }

    /// The close button of the settings tab: the page goes away.
    pub fn close_settings(&mut self) {
        self.settings_index = None;
        self.settings = None;
        self.hide_settings();
    }

    /// Settings uses the entire width below the tab bar.
    pub fn settings_layout(&self) -> Option<SettingsLayout> {
        self.settings().map(|s| {
            s.layout(
                self.regions().content,
                (self.geom.cell.0 as i32, self.geom.cell.1 as i32),
            )
        })
    }

    /// Use the pointer's horizontal position on wide rows, clearing the whole row vertically.
    pub fn settings_tooltip(&self, layout: &SettingsLayout) -> Option<(String, Rect)> {
        if !self.tooltips {
            return None;
        }
        let Hit::Settings(hit) = self.hovered()? else {
            return None;
        };
        let settings = self.settings()?;
        let i = hit.row()?;
        let (x, _) = self.pointer?;
        let (_, row) = layout.rows.iter().find(|(index, _)| *index == i)?;
        Some((settings.tooltip(*hit)?, Rect { x, w: 1, ..*row }))
    }

    pub fn menu(&self) -> Option<&NewTabMenu> {
        self.menu.as_ref()
    }

    pub fn menu_mut(&mut self) -> Option<&mut NewTabMenu> {
        self.menu.as_mut()
    }

    /// Open the new-tab menu over everything else; the palette and settings close.
    pub fn open_menu(&mut self, ctx: &SpawnCtx) {
        self.palette = None;
        self.settings = None;
        self.menu = Some(NewTabMenu::new(
            &ctx.profiles,
            &ctx.profile(None).name,
            &ctx.config.keybinds,
        ));
        self.rehover();
    }

    pub fn close_menu(&mut self) {
        self.menu = None;
        self.rehover();
    }

    pub fn menu_layout(&self) -> Option<MenuLayout> {
        let (_, plus) = self.tab_layout();
        self.menu.as_ref().map(|m| {
            m.layout(
                plus,
                self.geom.client,
                (self.geom.cell.0 as i32, self.geom.cell.1 as i32),
                self.geom.bar_h,
            )
        })
    }

    fn paste_target_live(&self, pane: PaneId) -> bool {
        self.snap.pane(pane).is_some_and(|p| p.exit.is_none())
            && self
                .workspace_tabs()
                .iter()
                .any(|&id| self.snap.tab(id).is_some_and(|tab| tab.root.contains(pane)))
    }

    pub fn begin_paste(&mut self, pane: PaneId, text: String) -> bool {
        // A second event already in flight must never replace the displayed request.
        if self.paste_dialog.is_some() || !self.paste_target_live(pane) {
            return false;
        }
        self.cancel_tooltip();
        self.paste_dialog = Some(PasteDialog::new(pane, text));
        true
    }

    pub fn finish_paste(&mut self, button: PasteButton) -> Option<ClientMsg> {
        self.paste_dialog.take()?.respond(button)
    }

    pub fn palette(&self) -> Option<&Palette> {
        self.palette.as_ref()
    }

    pub fn open_palette(&mut self, mode: Mode, ctx: &SpawnCtx) {
        let items = match mode {
            Mode::Palette => {
                let mut items = palette_items(&ctx.config.keybinds);
                let names: Vec<String> = ctx.profiles.iter().map(|p| p.name.clone()).collect();
                let at = items
                    .iter()
                    .rposition(|i| i.group == "Tabs")
                    .map_or(items.len(), |i| i + 1);
                items.splice(at..at, profile_items(&names, &ctx.config.keybinds));
                items
            }
            Mode::Picker => picker_items(&self.snap, &ctx.config.workspaces),
            Mode::MoveTab => self
                .workspace
                .map(|w| move_tab_items(&self.snap, w))
                .unwrap_or_default(),
            Mode::Rename(_) | Mode::RenameTab(_) | Mode::ConfirmTab(_) | Mode::TabMenu(..) => {
                Vec::new()
            }
        };
        self.menu = None;
        let mut palette = Palette::new(mode, items);
        if matches!(mode, Mode::ConfirmTab(_)) {
            palette.selected = 1; // Cancel by default.
        }
        self.palette = Some(palette);
    }

    /// Ask for a new name for `ws`, starting from its current one.
    pub fn open_rename(&mut self, ws: WorkspaceId) {
        let Some(name) = self.snap.workspace(ws).map(|w| w.name.clone()) else {
            return;
        };
        self.menu = None;
        let mut p = Palette::new(Mode::Rename(ws), Vec::new());
        p.query = name;
        self.palette = Some(p);
    }

    /// A press on a workspace row: true when it is the second of a double click there.
    pub fn workspace_double_click(&mut self, id: WorkspaceId, now: Instant) -> bool {
        let dbl = self
            .last_ws_press
            .is_some_and(|(w, t)| w == id && now.duration_since(t) <= self.double_click);
        self.last_ws_press = (!dbl).then_some((id, now));
        dbl
    }

    /// IME or pasted text typed into the open palette.
    pub fn palette_text(&mut self, text: &str) {
        if let Some(p) = &mut self.palette {
            p.type_text(text);
        }
    }

    pub fn find(&self) -> Option<&Find> {
        self.find.as_ref()
    }

    /// Close Find and return the server command needed to remove its highlight.
    fn close_find(&mut self) -> Option<ClientMsg> {
        let pane = self.find.take()?.pane;
        self.snap.pane(pane).map(|_| ClientMsg::Cmd {
            pane,
            cmd: PaneCmd::Search(SearchCmd::Close),
        })
    }

    /// Committed text after menus, the palette and Settings have declined it.
    pub fn ime_text(&mut self, text: String) -> Out {
        self.find_text(&text)
            .unwrap_or_else(|| Out::msgs(self.input(PaneCmd::Text(text)).into_iter().collect()))
    }

    /// IME or pasted text typed into the open find bar.
    pub fn find_text(&mut self, text: &str) -> Option<Out> {
        let f = self.find.as_mut()?;
        f.query.extend(text.chars().filter(|c| !c.is_control()));
        Some(Out::msgs(vec![ClientMsg::Cmd {
            pane: f.pane,
            cmd: PaneCmd::Search(SearchCmd::Set(f.query.clone())),
        }]))
    }

    /// A key while the find bar may be open: typing searches, Enter/Shift+Enter step through
    /// matches, Esc closes. `None`: not open, the key is not consumed.
    pub fn find_key(&mut self, ev: &KeyEvent) -> Option<Out> {
        use bratan_proto::Mods;
        let f = self.find.as_mut()?;
        if ev.action == KeyAction::Release {
            return Some(Out::default());
        }
        let pane = f.pane;
        let cmd = match ev.code {
            KeyCode::Escape => {
                self.find = None;
                SearchCmd::Close
            }
            KeyCode::Enter | KeyCode::NumpadEnter if ev.mods.has(Mods::SHIFT) => SearchCmd::Prev,
            KeyCode::Enter | KeyCode::NumpadEnter => SearchCmd::Next,
            KeyCode::Backspace => {
                f.query.pop();
                SearchCmd::Set(f.query.clone())
            }
            _ => match ev
                .text
                .as_deref()
                .filter(|_| !ev.mods.has(Mods::CTRL | Mods::ALT))
            {
                Some(t) => return self.find_text(t),
                None => return Some(Out::default()),
            },
        };
        Some(Out::msgs(vec![ClientMsg::Cmd {
            pane,
            cmd: PaneCmd::Search(cmd),
        }]))
    }

    /// Right-clicking a terminal tab keeps the selection unchanged, even over its close button.
    pub fn open_tab_menu(&mut self, hit: &Hit, x: i32, y: i32, ctx: &SpawnCtx) -> bool {
        let (Hit::Tab(id) | Hit::TabClose(id) | Hit::SidebarTab(id)) = *hit else {
            return false;
        };
        if self.local_tab(id).is_none() {
            return false;
        }
        self.open_palette(Mode::TabMenu(id, x, y), ctx);
        true
    }

    fn local_tab(&self, id: TabId) -> Option<&Tab> {
        self.snap
            .tab(id)
            .filter(|t| Some(t.workspace) == self.workspace)
    }

    pub fn tab_popup(&self) -> Option<Mode> {
        let mode = self.palette.as_ref()?.mode;
        mode.tab_popup_len().map(|_| mode)
    }

    pub fn popup_select(&mut self, index: usize) {
        if let Some(p) = self.palette.as_mut() {
            p.select(index);
        }
    }

    pub fn dismiss_popup(&mut self) {
        self.palette = None;
    }

    /// A key while the palette may be open. `None`: not open, the key is not consumed.
    pub fn palette_key(&mut self, ev: &KeyEvent, ctx: &SpawnCtx) -> Option<Out> {
        use bratan_proto::Mods;
        let p = self.palette.as_mut()?;
        if ev.action == KeyAction::Release {
            return Some(Out::default());
        }
        if let Some(count) = p.mode.tab_popup_len() {
            match ev.code {
                KeyCode::Escape => self.palette = None,
                KeyCode::Tab | KeyCode::ArrowDown | KeyCode::ArrowUp => {
                    let back = ev.code == KeyCode::ArrowUp
                        || (ev.code == KeyCode::Tab && ev.mods.has(Mods::SHIFT));
                    p.selected = (p.selected + if back { count - 1 } else { 1 }) % count;
                }
                KeyCode::Enter | KeyCode::NumpadEnter if ev.action == KeyAction::Press => {
                    return Some(self.accept_palette(ctx));
                }
                KeyCode::Backspace if matches!(p.mode, Mode::RenameTab(_)) => p.backspace(),
                _ if matches!(p.mode, Mode::RenameTab(_)) => {
                    if let Some(t) = &ev.text {
                        p.type_text(t);
                    }
                }
                _ => {}
            }
            return Some(Out::default());
        }
        match ev.code {
            KeyCode::Escape => self.palette = None,
            KeyCode::ArrowUp => p.up(),
            KeyCode::ArrowDown => p.down(),
            KeyCode::Backspace => p.backspace(),
            KeyCode::Enter | KeyCode::NumpadEnter => return Some(self.accept_palette(ctx)),
            _ => {
                if let Some(t) = ev
                    .text
                    .as_deref()
                    .filter(|_| !ev.mods.has(Mods::CTRL | Mods::ALT))
                {
                    p.type_text(t);
                }
            }
        }
        Some(Out::default())
    }

    /// Run the selected row and close the palette.
    pub fn accept_palette(&mut self, ctx: &SpawnCtx) -> Out {
        let Some(p) = self.palette.take() else {
            return Out::default();
        };
        if let Mode::TabMenu(id, ..) = p.mode {
            let (Some(tab), Some(&(_, action))) = (self.local_tab(id), TAB_MENU.get(p.selected))
            else {
                return Out::default();
            };
            return match action {
                TabMenuAction::Rename => {
                    self.open_palette(Mode::RenameTab(id), ctx);
                    Out::default()
                }
                TabMenuAction::Duplicate => {
                    let msg =
                        self.new_tab_msg(tab.workspace, ctx, TabSource::Duplicate(tab.focused));
                    self.hide_settings();
                    Out::msgs(vec![msg])
                }
                TabMenuAction::Split => self.split_msg(tab, None, None, ctx),
                TabMenuAction::Close => Out {
                    ui: Some(Ui::CloseTab(id)),
                    ..Out::default()
                },
            };
        }
        if let Mode::ConfirmTab(id) = p.mode {
            return if p.selected == 0 && self.snap.tab(id).is_some() {
                Out::model(ModelCmd::CloseTab(id))
            } else {
                Out::default()
            };
        }
        if let Mode::RenameTab(id) = p.mode {
            if p.selected == 1 {
                return Out::default();
            }
            let Some(tab) = self.snap.tab(id) else {
                return Out::default();
            };
            let name = p.query.trim();
            if name == self.snap.tab_title(id) || (name.is_empty() && tab.title_override.is_none())
            {
                return Out::default();
            }
            return Out::model(ModelCmd::RenameTab(
                id,
                (!name.is_empty()).then(|| name.to_owned()),
            ));
        }
        if let Mode::Rename(ws) = p.mode {
            let name = p.query.trim();
            let unchanged = self.snap.workspace(ws).is_some_and(|w| w.name == name);
            return if name.is_empty() || unchanged {
                Out::default()
            } else {
                Out::model(ModelCmd::RenameWorkspace(ws, name.to_string()))
            };
        }
        p.accept()
            .map_or_else(Out::default, |c| self.run_choice(c, p.mode, ctx))
    }

    /// The wheel over the open palette: `rows` down (negative: up).
    pub fn scroll_palette(&mut self, rows: i32) {
        if let Some(p) = &mut self.palette {
            p.scroll(rows);
        }
    }

    /// Centered under the tab bar, at most `SHOWN` rows: the query line, then the rows.
    pub fn palette_layout(&self) -> Option<PaletteLayout> {
        let p = self.palette.as_ref()?;
        let (cw, row_h) = (self.geom.cell.0 as i32, self.geom.cell.1 as i32 + 6);
        if let Some(count) = p.mode.tab_popup_len() {
            let (width, height) = self.geom.client;
            let menu = matches!(p.mode, Mode::TabMenu(..));
            let w = (cw * if menu { 20 } else { 46 }).min(width).max(0);
            let h = ((if menu { count as i32 } else { 4 }) * row_h + 16)
                .min(height)
                .max(0);
            let (x, y) = match p.mode {
                Mode::TabMenu(_, x, y) => (
                    x.clamp(0, (width - w).max(0)),
                    y.clamp(0, (height - h).max(0)),
                ),
                _ => ((width - w) / 2, (height - h) / 2),
            };
            let panel = Rect { x, y, w, h };
            let rows = (0..count as i32)
                .map(|i| {
                    let r = if menu {
                        Rect {
                            x: x + 6,
                            y: y + 8 + i * row_h,
                            w: w - 12,
                            h: row_h,
                        }
                    } else {
                        let bw = (12 * cw).min((w - 24) / 2);
                        Rect {
                            x: x + w - 8 - bw - i * (bw + 8),
                            y: y + h - row_h - 8,
                            w: bw,
                            h: row_h,
                        }
                    };
                    (i as usize, r)
                })
                .collect();
            return Some(PaletteLayout { panel, rows });
        }
        let client_w = self.geom.client.0;
        let n = p.visible().len().saturating_sub(p.top).min(SHOWN);
        let w = (60 * cw).min(client_w - 2 * cw).max(10 * cw);
        let panel = Rect {
            x: (client_w - w) / 2,
            y: self.geom.bar_h + 12,
            w,
            h: (n as i32 + 1) * row_h + 10,
        };
        let rows = (0..n)
            .map(|k| {
                (
                    p.top + k,
                    Rect {
                        x: panel.x,
                        y: panel.y + 5 + (k as i32 + 1) * row_h,
                        w: panel.w,
                        h: row_h,
                    },
                )
            })
            .collect();
        Some(PaletteLayout { panel, rows })
    }

    /// The release can land on a mouse-tracking pane after the palette disappears.
    pub fn palette_button(
        &mut self,
        hit: &Hit,
        button: MouseButton,
        down: bool,
        ctx: &SpawnCtx,
    ) -> Option<Out> {
        let held = match button {
            MouseButton::Left => &mut self.palette_buttons[0],
            MouseButton::Right => &mut self.palette_buttons[1],
            _ => return None,
        };
        if !down {
            return std::mem::take(held).then(Out::default);
        }
        // A new press supersedes a release lost outside the window.
        *held = self.palette.is_some();
        if button == MouseButton::Right && matches!(hit, Hit::PaletteRow(_)) {
            return self.palette.as_ref().map(|_| Out::default());
        }
        self.palette_click(hit, ctx)
    }

    pub(crate) fn palette_drag(&self, left: bool, right: bool) -> bool {
        (left && self.palette_buttons[0]) || (right && self.palette_buttons[1])
    }

    /// A press while the palette may be open: a row runs, the panel keeps it open, anywhere else
    /// closes it (and the press goes no further). `None`: not open.
    pub fn palette_click(&mut self, hit: &Hit, ctx: &SpawnCtx) -> Option<Out> {
        self.palette.as_ref()?;
        match hit {
            Hit::PaletteRow(i) => {
                if let Some(p) = &mut self.palette {
                    p.select(*i);
                }
                Some(self.accept_palette(ctx))
            }
            Hit::Palette => Some(Out::default()),
            _ => {
                self.palette = None;
                Some(Out::default())
            }
        }
    }

    fn open_new_workspace(
        &self,
        ctx: &SpawnCtx,
        name: Option<String>,
        dir: Option<String>,
        layout: String,
    ) -> Out {
        let prof = ctx.profile(None);
        let cwd = dir.clone().or_else(|| std::env::var("USERPROFILE").ok());
        let est = self.est_size(&prof.name);
        Out::model(ModelCmd::NewWorkspace {
            attach: true,
            name,
            root_dir: dir,
            profile: prof.name.clone(),
            layout,
            spawn: ctx.spawn(prof, cwd.as_deref(), est.0, est.1),
        })
    }

    fn run_choice(&mut self, choice: Choice, mode: Mode, ctx: &SpawnCtx) -> Out {
        match choice {
            Choice::Action(a) => Out {
                app: Some(a),
                ..Out::default()
            },
            Choice::Workspace(id) if mode == Mode::MoveTab => match self.active_tab().map(|t| t.id)
            {
                Some(tab) => Out::model(ModelCmd::MoveTab {
                    tab,
                    to: id,
                    index: None,
                }),
                None => Out::default(),
            },
            Choice::Workspace(id) => Out::msgs(self.workspace_click(id)),
            Choice::ConfiguredWorkspace(i) => match ctx.config.workspaces.get(i) {
                Some(def) => self.open_new_workspace(
                    ctx,
                    Some(def.name.clone()),
                    def.dir.clone(),
                    def.layout.clone(),
                ),
                None => Out::default(),
            },
            Choice::Directory(path) => {
                let name = path
                    .trim_end_matches(['\\', '/'])
                    .rsplit(['\\', '/'])
                    .next()
                    .map(str::to_string);
                self.open_new_workspace(ctx, name, Some(path), "single".into())
            }
        }
    }

    /// Dock the sidebar (or hide it); panes are resized to the space left.
    pub fn set_sidebar(&mut self, visible: bool, cols: u16) -> Vec<ClientMsg> {
        self.sidebar_cols = cols;
        self.geom.sidebar_cols = visible.then_some(cols);
        self.hover = Hover::default();
        self.relayout()
    }

    pub fn sidebar_visible(&self) -> bool {
        self.regions().sidebar.is_some()
    }

    fn can_reveal_sidebar(&self) -> bool {
        !self.settings_active && self.geom.sidebar_cols.is_none()
    }

    fn sidebar_px(&self) -> i32 {
        (i32::from(self.sidebar_cols) * self.geom.cell.0 as i32)
            .clamp(0, self.geom.client.0.max(0) / 2)
    }

    /// The hover-revealed sidebar: drawn over the panes, never resizing them.
    pub fn floating_sidebar(&self) -> Option<Rect> {
        (self.can_reveal_sidebar() && self.hover.revealed).then(|| Rect {
            x: 0,
            y: 0,
            w: self.sidebar_px(),
            h: self.geom.client.1.max(0),
        })
    }

    /// The sidebar being shown, docked or floating.
    pub fn sidebar_rect(&self) -> Option<Rect> {
        self.regions().sidebar.or_else(|| self.floating_sidebar())
    }

    pub fn pointer_moved(&mut self, x: i32, _y: i32, now: Instant) {
        if !self.can_reveal_sidebar() {
            return;
        }
        self.hover.on_resize_edge = false;
        if x < HOVER_STRIP {
            self.hover.revealed = true;
            self.hover.leave_at = None;
        } else if self.hover.revealed {
            self.hover.leave_at = if x < self.sidebar_px() {
                None
            } else {
                self.hover.leave_at.or(Some(now))
            };
        }
    }

    /// Windows treats the left strip of a restored window as a resize border.
    /// Client and non-client leave events can arrive after the next move.
    pub fn set_left_edge_hover(&mut self, over: bool, now: Instant) -> bool {
        if over && self.can_reveal_sidebar() {
            let changed = !self.hover.revealed;
            self.hover.revealed = true;
            self.hover.on_resize_edge = true;
            self.hover.leave_at = None;
            return changed;
        }
        if self.hover.on_resize_edge {
            self.hover.on_resize_edge = false;
            self.hover.leave_at = Some(now);
        }
        false
    }

    /// A changed target or a dismissed tooltip needs a redraw.
    pub fn hover_at(&mut self, x: i32, y: i32) -> bool {
        let moved = self.pointer != Some((x, y));
        self.pointer = Some((x, y));
        let changed = self.rehover();
        // Only physical movement can move the list highlight. A redraw under a still
        // pointer must not undo keyboard navigation or restart the scrollbar timer.
        if moved
            && let Some(Hit::Settings(hit)) = self.hovered
            && hit.in_list()
            && let Some(settings) = self.settings_mut()
        {
            settings.list_hover(hit, Instant::now());
            return true;
        }
        if moved && !changed {
            // A row can be much wider than a button. Wait for the pointer to stop on it.
            let shown = self.tip_shown;
            self.restart_tooltip();
            return shown;
        }
        // The palette follows a moving pointer, as menus do (never a still one the panel opened under).
        if changed && let (Some(Hit::PaletteRow(i)), Some(p)) = (&self.hovered, &mut self.palette) {
            p.select(*i);
        }
        if changed
            && let (Some(Hit::Menu(crate::new_tab_menu::MenuHit::Row(i))), Some(m)) =
                (&self.hovered, &mut self.menu)
        {
            m.hover(*i);
        }
        changed
    }

    /// Recompute the hover target after the model or the geometry changed under a still pointer.
    pub(crate) fn rehover(&mut self) -> bool {
        let hit = self
            .floating_tab()
            .map(|(tab, _)| tab.map_or(Hit::SettingsTab, Hit::Tab))
            .or_else(|| self.pointer.map(|(x, y)| self.hit(x, y)));
        let changed = hit != self.hovered;
        self.hovered = hit;
        if changed {
            self.restart_tooltip();
        }
        changed
    }

    pub fn caption_hover(&self) -> Option<Caption> {
        self.caption_hover
    }

    pub fn set_caption_hover(&mut self, caption: Option<Caption>) -> bool {
        if self.caption_hover == caption {
            return false;
        }
        self.caption_hover = caption;
        self.restart_tooltip();
        true
    }

    /// A reload with the same preference keeps the current wait or visible tooltip.
    pub fn set_tooltips(&mut self, enabled: bool) {
        if self.tooltips != enabled {
            self.tooltips = enabled;
            self.restart_tooltip();
        }
    }

    pub(crate) fn cancel_tooltip(&mut self) {
        self.tip_at = None;
        self.tip_shown = false;
    }

    fn restart_tooltip(&mut self) {
        self.cancel_tooltip();
        if !self.tooltips {
            return;
        }
        let eligible = match &self.hovered {
            Some(Hit::Settings(hit)) => {
                hit.row().is_some() && self.settings().is_some_and(|s| s.list().is_none())
            }
            Some(hit) => chrome::tooltip_action(hit).is_some(),
            None => false,
        };
        if self.caption_hover.is_some() || eligible {
            self.tip_at = Some(Instant::now() + TOOLTIP_DELAY);
        }
    }

    /// The pointer has rested long enough for a tooltip.
    pub fn tooltip_due(&self, now: Instant) -> bool {
        self.tip_at.is_some_and(|t| now >= t)
    }

    pub fn hovered(&self) -> Option<&Hit> {
        self.hovered.as_ref()
    }

    pub fn pressed(&self) -> Option<&Hit> {
        self.pressed.as_ref()
    }

    pub fn press(&mut self, hit: Hit) {
        self.pressed = Some(hit);
    }

    /// The button came up, or capture or focus was lost.
    pub fn release(&mut self) {
        self.pressed = None;
    }

    pub fn pointer_left(&mut self, now: Instant) {
        self.pointer = None;
        self.hovered = None;
        if self.caption_hover.is_none() {
            self.cancel_tooltip();
        }
        // A button released outside the window sends us nothing else.
        self.pressed = None;
        if self.hover.revealed && !self.hover.on_resize_edge {
            self.hover.leave_at.get_or_insert(now);
        }
    }

    /// Hide the floating sidebar once its grace is over; true when that changed what is drawn.
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.settings_mut().is_some_and(|s| s.hide_scrollbar(now)) {
            return true;
        }
        if !self.tip_shown && self.tooltip_due(now) {
            self.tip_shown = true;
            return true;
        }
        match self.hover.leave_at {
            Some(t) if self.hover.revealed && now >= t + HOVER_GRACE => {
                self.hover = Hover::default();
                true
            }
            _ => false,
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let tip = self.tip_at.filter(|_| !self.tip_shown);
        let grace = self
            .hover
            .leave_at
            .filter(|_| self.hover.revealed)
            .map(|t| t + HOVER_GRACE);
        let scrollbar = self
            .settings()
            .and_then(SettingsView::list)
            .and_then(|l| l.scrollbar_until());
        tip.into_iter()
            .chain(grace)
            .chain(scrollbar)
            .chain(self.selection_deadline())
            .min()
    }

    /// A tab's badge prioritizes attention over every other agent state. Any waiting
    /// pane therefore lights its tab and workspace, even when the sidebar is hidden.
    pub fn attention_dots(&self) -> HashSet<Dot> {
        let mut lit = HashSet::new();
        for pane in &self.snap.panes {
            if pane.agent.as_ref().is_some_and(|a| a.attention)
                && let Some(tab) = self.snap.tabs.iter().find(|t| t.root.contains(pane.id))
            {
                lit.insert(Dot::Agent(pane.id));
                lit.insert(Dot::Tab(tab.id));
                lit.insert(Dot::Workspace(tab.workspace));
            }
        }
        lit
    }

    pub fn sidebar_rows(&self) -> Vec<SidebarRow> {
        self.snap
            .workspaces
            .iter()
            .map(|w| SidebarRow {
                id: w.id,
                name: w.name.clone(),
                color: w.color,
                attention: w
                    .tabs
                    .iter()
                    .filter_map(|&t| self.snap.tab(t))
                    .flat_map(|t| t.root.leaves())
                    .any(|p| {
                        self.snap
                            .pane(p)
                            .and_then(|m| m.agent.as_ref())
                            .is_some_and(|a| a.attention)
                    }),
                current: Some(w.id) == self.workspace,
                elsewhere: w.attached && Some(w.id) != self.workspace,
            })
            .collect()
    }

    /// Every pane with an agent: waiting ones first (oldest first), then working, then idle.
    pub fn agent_rows(&self) -> Vec<AgentRow> {
        let mut rows: Vec<AgentRow> = self
            .snap
            .panes
            .iter()
            .filter_map(|p| {
                let a = p.agent.as_ref()?;
                let tab = self.snap.tabs.iter().find(|t| t.root.contains(p.id))?;
                Some(AgentRow {
                    pane: p.id,
                    workspace: tab.workspace,
                    tab: tab.id,
                    agent: a.clone(),
                })
            })
            .collect();
        let rank = |s: AgentState| match s {
            AgentState::Asking | AgentState::Done => 0,
            AgentState::Working => 1,
            AgentState::Idle => 2,
        };
        rows.sort_by_key(|r| (rank(r.agent.state), r.agent.since, r.pane));
        rows
    }

    /// Rows of the sidebar's Agents list, below the workspaces (after a header row).
    pub fn agent_rects(&self) -> Vec<(PaneId, Rect)> {
        if self.sidebar_rect().is_none() {
            return Vec::new();
        }
        self.agent_rects_for(&self.agent_rows())
    }

    /// Position a previously collected agent list without rebuilding or sorting it.
    pub fn agent_rects_for(&self, rows: &[AgentRow]) -> Vec<(PaneId, Rect)> {
        let (_, new_ws) = self.workspace_rects();
        self.agent_rects_below(new_ws, rows)
    }

    pub(crate) fn agent_rects_below(&self, new_ws: Rect, rows: &[AgentRow]) -> Vec<(PaneId, Rect)> {
        if new_ws.h == 0 {
            return Vec::new();
        }
        let row_h = new_ws.h;
        let y0 = new_ws.y + 2 * row_h + 3 * self.geom.chrome.tab_gap / 2;
        rows.iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    r.pane,
                    Rect {
                        x: new_ws.x,
                        y: y0 + i as i32 * row_h,
                        w: new_ws.w,
                        h: row_h,
                    },
                )
            })
            .collect()
    }

    pub fn tab_profile(&self, tab: TabId) -> Option<&str> {
        let focus = self.snap.tab(tab)?.focused;
        Some(&self.snap.pane(focus)?.profile)
    }

    pub fn tab_unread(&self, tab: TabId) -> bool {
        self.snap.tab(tab).is_some_and(|t| {
            self.snap
                .panes
                .iter()
                .any(|p| p.unread && t.root.contains(p.id))
        })
    }

    /// A selected terminal behind Settings or in a background window is still unread.
    pub fn presented_tab(&self, foreground: bool) -> Option<ClientMsg> {
        if !foreground || self.settings().is_some() {
            return None;
        }
        let id = self.active_tab()?.id;
        self.tab_unread(id).then_some(ClientMsg::TabSeen(id))
    }

    /// The agent a tab's badge shows: the one most in need of the user.
    pub fn tab_agent(&self, tab: TabId) -> Option<&AgentInfo> {
        let t = self.snap.tab(tab)?;
        let urgency = |a: &AgentInfo| {
            (
                a.attention,
                matches!(a.state, AgentState::Asking),
                matches!(a.state, AgentState::Working),
            )
        };
        t.root
            .leaves()
            .into_iter()
            .filter_map(|p| self.snap.pane(p)?.agent.as_ref())
            .max_by_key(|a| urgency(a))
    }

    /// Show `pane`: its workspace in this window, its tab selected, the pane focused (one ordered batch).
    pub fn focus_pane(&self, pane: PaneId) -> Vec<ClientMsg> {
        let Some(tab) = self.snap.tabs.iter().find(|t| t.root.contains(pane)) else {
            return Vec::new();
        };
        let mut msgs = Vec::new();
        let here = self.workspace == Some(tab.workspace);
        if !here {
            msgs.push(ClientMsg::AttachWindow {
                workspace: Some(tab.workspace),
            });
        }
        if !here || self.active_tab().map(|t| t.id) != Some(tab.id) {
            msgs.push(ClientMsg::Model(ModelCmd::SelectTab(tab.id)));
        }
        msgs.push(ClientMsg::Model(ModelCmd::FocusPane(pane)));
        msgs
    }

    /// Row rectangles of the sidebar and its trailing "new workspace" row.
    pub fn workspace_rects(&self) -> (Vec<(WorkspaceId, Rect)>, Rect) {
        let (ws, _, new) = self.sidebar_layout();
        (ws, new)
    }

    /// Each workspace's tabs, listed (indented) under its row.
    pub fn sidebar_tab_rects(&self) -> Vec<(TabId, Rect)> {
        self.sidebar_layout().1
    }

    /// The sidebar tree: a workspace row, then a row per tab of it; then "new workspace".
    pub(crate) fn sidebar_layout(&self) -> SidebarLayout {
        let Some(s) = self.sidebar_rect() else {
            return (Vec::new(), Vec::new(), Rect::default());
        };
        let chrome = self.geom.chrome;
        let row_h = chrome.bar_h.max(self.geom.cell.1 as i32 + chrome.pad);
        let indent = (3 * chrome.pad).min(s.w);
        let (mut y, mut ws, mut tabs) = (s.y + row_h, Vec::new(), Vec::new());
        for w in &self.snap.workspaces {
            y += chrome.tab_gap;
            ws.push((
                w.id,
                Rect {
                    x: s.x,
                    y,
                    w: s.w,
                    h: row_h,
                },
            ));
            y += row_h;
            for &t in w.tabs.iter().filter(|&&t| self.snap.tab(t).is_some()) {
                tabs.push((
                    t,
                    Rect {
                        x: s.x + indent,
                        y,
                        w: s.w - indent,
                        h: row_h,
                    },
                ));
                y += row_h;
            }
        }
        (
            ws,
            tabs,
            Rect {
                x: s.x,
                y: y + chrome.tab_gap,
                w: s.w,
                h: row_h,
            },
        )
    }

    /// A click on a tab in the sidebar: show it here (its workspace too, if another).
    pub fn tab_click(&self, tab: TabId) -> Vec<ClientMsg> {
        let Some(t) = self.snap.tab(tab) else {
            return Vec::new();
        };
        let here = self.workspace == Some(t.workspace);
        let mut msgs = Vec::new();
        if !here {
            msgs.push(ClientMsg::AttachWindow {
                workspace: Some(t.workspace),
            });
        }
        if !here || self.active_tab().map(|a| a.id) != Some(tab) {
            msgs.push(ClientMsg::Model(ModelCmd::SelectTab(tab)));
        }
        msgs
    }

    /// A click on a workspace row: show it here (taking it from another window if needed).
    pub fn workspace_click(&self, id: WorkspaceId) -> Vec<ClientMsg> {
        if self.workspace == Some(id) {
            Vec::new()
        } else {
            vec![ClientMsg::AttachWindow {
                workspace: Some(id),
            }]
        }
    }

    /// Another window took our workspace: ask for a free one (or a new one); the window stays open.
    pub fn on_workspace_taken(&mut self, ws: WorkspaceId) -> Vec<ClientMsg> {
        if self.workspace != Some(ws) {
            return Vec::new();
        }
        self.workspace = None;
        self.pending_focus.clear();
        // Settings can still be drawn before the next workspace snapshot.
        self.first_tab = 0;
        self.last_tab_layout = None;
        self.paste_dialog = None;
        self.find = None;
        self.requested_tab_for = None;
        self.subscribed.clear();
        self.panes.clear();
        self.zooms.clear();
        self.drag = None;
        vec![ClientMsg::AttachWindow { workspace: None }]
    }

    /// The user confirmed closing a workspace (or it had nothing running).
    pub fn close_workspace(&self, ws: WorkspaceId) -> Vec<ClientMsg> {
        vec![ClientMsg::Model(ModelCmd::CloseWorkspace(ws))]
    }

    pub fn snapshot(&self) -> &ModelSnapshot {
        &self.snap
    }

    pub fn workspace(&self) -> Option<WorkspaceId> {
        self.workspace
    }

    /// The server gave this window a workspace; nothing is subscribed on its side yet.
    pub fn set_workspace(&mut self, ws: WorkspaceId) {
        self.pending_focus.clear();
        self.paste_dialog = None;
        self.find = None;
        self.colored.clear();
        // Another owner may have resized these panes since our last attachment.
        self.sent_size.clear();
        self.workspace = Some(ws);
        self.first_tab = 0;
        self.last_tab_layout = None;
        self.sync_tab_scroll();
        self.requested_tab_for = None;
        self.subscribed.clear();
        self.panes.clear();
        self.zooms.clear();
        self.drag = None;
    }

    /// A new connection: the server knows nothing about this window.
    pub fn on_reconnect(&mut self) {
        self.snap = ModelSnapshot::default();
        self.pending_focus.clear();
        self.terminal_visible = true;
        self.paste_dialog = None;
        self.find = None;
        self.workspace = None;
        self.first_tab = 0;
        self.last_tab_layout = None;
        self.requested_tab_for = None;
        self.subscribed.clear();
        self.sent_size.clear();
        self.zooms.clear();
        self.colored.clear();
        self.panes.clear();
        self.pane_drag = None;
        self.drag = None;
        self.configured_done = false;
    }

    pub fn set_dim_opacity(&mut self, opacity: f32) {
        self.dim_opacity = opacity;
    }

    pub fn geometry(&self) -> Geometry {
        self.geom
    }

    pub fn regions(&self) -> Regions {
        self.regions_for(if self.settings_active {
            None
        } else {
            self.geom.sidebar_cols
        })
    }

    // Background snapshots and resizes must use the grid the terminal will have
    // when selected again, even while Settings covers the workspace sidebar.
    fn terminal_content(&self) -> Rect {
        self.regions_for(self.geom.sidebar_cols).content
    }

    fn regions_for(&self, sidebar_cols: Option<u16>) -> Regions {
        let g = &self.geom;
        chrome::regions(
            g.client,
            (g.cell.0 as i32, g.cell.1 as i32),
            sidebar_cols,
            g.bar_h,
        )
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        let ws = self.snap.workspace(self.workspace?)?;
        self.snap.tab(ws.active_tab?)
    }

    pub fn focused(&self) -> Option<PaneId> {
        self.active_tab().map(|t| t.focused)
    }

    /// Overlays take precedence over both terminal and Settings tab shortcuts.
    pub(crate) fn has_key_overlay(&self) -> bool {
        self.paste_dialog.is_some()
            || self.palette.is_some()
            || self.menu.is_some()
            || self.find.is_some()
    }

    pub fn select_local(&mut self, tab: TabId) -> Vec<ClientMsg> {
        self.settings_active = false;
        let Some(workspace) = self
            .snap
            .workspaces
            .iter_mut()
            .find(|ws| Some(ws.id) == self.workspace && ws.tabs.contains(&tab))
        else {
            return Vec::new();
        };
        if workspace.active_tab != Some(tab) {
            self.pending_focus.clear();
            workspace.active_tab = Some(tab);
        }
        self.relayout()
    }

    /// Smallest pane: 2x1 cells plus padding (spec §4.1), of the largest look in this tab.
    fn min_px(&self, tab: &Tab) -> (i32, i32) {
        let looks = tab.root.leaves().into_iter().map(|p| self.look(p));
        looks.fold((0, 0), |(w, h), l| {
            (
                w.max(2 * l.cell.0 as i32 + 2 * l.pad.0),
                h.max(l.cell.1 as i32 + 2 * l.pad.1),
            )
        })
    }

    /// Window look plus one per profile name (zoom 0); relayout follows.
    pub fn set_looks(&mut self, window: Look, by_profile: HashMap<String, Look>) -> Vec<ClientMsg> {
        self.window_look = window;
        self.looks_set = true;
        self.profile_looks = by_profile;
        self.relayout()
    }

    /// A zoomed pane's delta (points, through `round_zoom`) and the look the app built for it; delta 0
    /// clears both.
    pub fn set_zoom(&mut self, pane: PaneId, delta: f32, look: Look) -> Vec<ClientMsg> {
        let delta = round_zoom(delta);
        if delta == 0.0 {
            self.zooms.remove(&pane);
        } else {
            self.zooms.insert(pane, (delta, look));
        }
        self.relayout()
    }

    pub fn zoom(&self, pane: PaneId) -> f32 {
        self.zooms.get(&pane).map_or(0.0, |z| z.0)
    }

    /// The pane's zoom override, else its profile's look, else the window look.
    pub fn look(&self, pane: PaneId) -> Look {
        match self.zooms.get(&pane) {
            Some(z) => z.1,
            None => self.profile_look(self.snap.pane(pane).map_or("", |m| m.profile.as_str())),
        }
    }

    pub fn profile_look(&self, profile: &str) -> Look {
        self.profile_looks
            .get(profile)
            .copied()
            .unwrap_or(self.window_look)
    }

    /// (pane, profile, delta) of every zoomed pane, for rebuilding their looks.
    pub fn zoomed_panes(&self) -> Vec<(PaneId, String, f32)> {
        let mut v: Vec<_> = self
            .zooms
            .iter()
            .map(|(&p, z)| {
                (
                    p,
                    self.snap
                        .pane(p)
                        .map_or_else(String::new, |m| m.profile.clone()),
                    z.0,
                )
            })
            .collect();
        v.sort_by_key(|z| z.0);
        v
    }

    /// Every font a look refers to (window, each profile, each zoom): what the font table must keep.
    pub fn used_fonts(&self) -> HashSet<FontId> {
        let zooms = self.zooms.values().map(|z| &z.1);
        [&self.window_look]
            .into_iter()
            .chain(self.profile_looks.values())
            .chain(zooms)
            .map(|l| l.font)
            .collect()
    }

    /// Pixel rectangle of every pane of the active tab (only the zoomed pane when zoomed).
    pub fn visible(&self) -> Vec<(PaneId, Rect)> {
        self.active_tab()
            .map_or_else(Vec::new, |t| self.pane_rects(t))
    }

    /// When returning from Settings via a cached tab, wait for its subscription
    /// before acknowledging results. The old tab may never have been shown.
    pub fn visibility_change(&mut self) -> Option<ClientMsg> {
        let visible = !self.settings_active
            && self
                .focused()
                .is_none_or(|id| self.subscribed.contains(&id));
        if visible == self.terminal_visible {
            return None;
        }
        self.terminal_visible = visible;
        Some(ClientMsg::TerminalVisible(visible))
    }

    fn pane_rects(&self, tab: &Tab) -> Vec<(PaneId, Rect)> {
        let content = self.terminal_content();
        // An older server may still report the previous zoom after FocusPane.
        if tab.zoomed.is_some() && tab.root.contains(tab.focused) {
            vec![(tab.focused, content)]
        } else {
            tab.root.layout(content, 1, self.min_px(tab))
        }
    }

    pub fn dividers(&self) -> Vec<Divider> {
        match self.active_tab() {
            Some(t) if t.zoomed.is_none() => {
                t.root.dividers(self.terminal_content(), 1, self.min_px(t))
            }
            _ => Vec::new(),
        }
    }

    fn cells_for(r: Rect, l: &Look) -> (u16, u16) {
        let cols = ((r.w - 2 * l.pad.0) / l.cell.0.max(1) as i32).clamp(2, i32::from(u16::MAX));
        let rows = ((r.h - 2 * l.pad.1) / l.cell.1.max(1) as i32).clamp(1, i32::from(u16::MAX));
        (cols as u16, rows as u16)
    }

    /// Recompute pane rectangles; resize the shells whose cell grid changed.
    fn relayout(&mut self) -> Vec<ClientMsg> {
        self.sync_tab_scroll();
        self.rehover();
        // Cached tabs change locally before the next snapshot. Both paths relayout,
        // even when minimized and shell resizes have to wait.
        let mut msgs = Vec::new();
        if let Some(f) = &self.find
            && !self.active_tab().is_some_and(|t| {
                t.root.contains(f.pane) && (t.zoomed.is_none() || t.focused == f.pane)
            })
        {
            msgs.extend(self.close_find());
        }
        let content = self.terminal_content();
        if content.w <= 0 || content.h <= 0 {
            return msgs; // minimized: leave every shell at its size
        }
        let rects = self.visible();
        if let Some(pane) = self.drag_pane()
            && !rects.iter().any(|(p, _)| *p == pane)
        {
            let release = self.cancel_drag();
            if self.snap.pane(pane).is_some_and(|p| p.exit.is_none()) {
                msgs.extend(release);
            }
        }
        self.panes
            .retain(|id, _| rects.iter().any(|(p, _)| p == id));
        for (id, rect) in rects {
            let look = self.look(id);
            let (cw, ch) = look.cell;
            let cells = Self::cells_for(rect, &look);
            let dbl = self.double_click;
            let v = self.panes.entry(id).or_insert_with(|| PaneView {
                rect,
                cells,
                mouse_tracking: false,
                sel: Selection::new(dbl),
            });
            v.rect = rect;
            v.cells = cells;
            let want = (cells.0, cells.1, cw, ch);
            if self.sent_size.get(&id) != Some(&want) {
                self.sent_size.insert(id, want);
                msgs.push(ClientMsg::Cmd {
                    pane: id,
                    cmd: PaneCmd::Resize {
                        cols: cells.0,
                        rows: cells.1,
                        cell_w_px: cw,
                        cell_h_px: ch,
                    },
                });
            }
        }
        msgs
    }

    pub fn refresh_colors(&mut self, ctx: &SpawnCtx) -> Vec<ClientMsg> {
        self.colored.clear();
        self.sync_subscription(ctx, Vec::new())
    }

    /// Colors for newly visible panes (once each), then the subscription for what is visible now.
    fn sync_subscription(&mut self, ctx: &SpawnCtx, resizes: Vec<ClientMsg>) -> Vec<ClientMsg> {
        let mut visible: Vec<PaneId> = self.visible().iter().map(|(p, _)| *p).collect();
        visible.sort_unstable();
        let mut msgs = Vec::new();
        for &p in &visible {
            if self.colored.insert(p) {
                let profile = self.snap.pane(p).map_or("", |m| m.profile.as_str());
                msgs.push(ClientMsg::Cmd {
                    pane: p,
                    cmd: ctx.set_colors(profile),
                });
            }
        }
        msgs.extend(resizes);
        // On reconnect a new server assumes the terminal is visible. Cover
        // it before subscribing, or that first subscription will mark it seen.
        if self.settings_active {
            msgs.extend(self.visibility_change());
        }
        if visible != self.subscribed {
            self.subscribed = visible.clone();
            msgs.push(ClientMsg::Subscribe { panes: visible });
        }
        msgs
    }

    pub fn set_geometry(&mut self, g: Geometry) -> Vec<ClientMsg> {
        self.geom = g;
        if !self.looks_set {
            (self.window_look.cell, self.window_look.pad) = (g.cell, g.pad);
        }
        self.relayout()
    }

    pub fn on_snapshot(&mut self, snap: ModelSnapshot, ctx: &SpawnCtx) -> Vec<ClientMsg> {
        // A model restored from disk starts again at revision zero.
        if snap.rev == 0 && self.snap.rev != 0 {
            self.pending_focus.clear();
        } else if snap.rev < self.snap.rev {
            return Vec::new();
        }
        self.snap = snap;
        if !self.pending_focus.is_empty() {
            let active = self
                .workspace
                .and_then(|w| self.snap.workspace(w)?.active_tab);
            if let Some(tab) = self.snap.tabs.iter_mut().find(|t| Some(t.id) == active) {
                self.pending_focus.retain(|p| tab.root.contains(*p));
                if self.pending_focus.front() == Some(&tab.focused) {
                    self.pending_focus.pop_front();
                }
                if let Some(&target) = self.pending_focus.back() {
                    tab.focused = target;
                    tab.zoomed = tab.zoomed.map(|_| target);
                }
            } else {
                self.pending_focus.clear();
            }
        }
        if let Some(dialog) = &self.paste_dialog
            && !self.paste_target_live(dialog.pane)
        {
            self.paste_dialog = None;
        }
        let live: HashSet<PaneId> = self.snap.panes.iter().map(|p| p.id).collect();
        self.sent_size.retain(|p, _| live.contains(p));
        self.zooms.retain(|p, _| live.contains(p));
        self.colored.retain(|p| live.contains(p));
        let mut msgs = Vec::new();
        if !self.configured_done {
            self.configured_done = true;
            for def in &ctx.config.workspaces {
                if !self.snap.workspaces.iter().any(|w| w.name == def.name) {
                    let prof = ctx.profile(None);
                    let est = self.est_size(&prof.name);
                    msgs.push(ClientMsg::Model(ModelCmd::NewWorkspace {
                        attach: false,
                        name: Some(def.name.clone()),
                        root_dir: def.dir.clone(),
                        profile: prof.name.clone(),
                        layout: def.layout.clone(),
                        spawn: ctx.spawn(prof, def.dir.as_deref(), est.0, est.1),
                    }));
                }
            }
        }
        if let Some(ws) = self.workspace.and_then(|w| self.snap.workspace(w))
            && ws.tabs.is_empty()
        {
            if self.requested_tab_for != Some(ws.id) {
                self.requested_tab_for = Some(ws.id);
                msgs.push(self.new_tab_msg(ws.id, ctx, TabSource::Workspace));
            }
        } else {
            self.requested_tab_for = None;
        }
        let resizes = self.relayout();
        msgs.extend(self.sync_subscription(ctx, resizes));
        msgs
    }

    /// Estimated cells and cell size of a new full-content pane of `profile`.
    fn est_size(&self, profile: &str) -> ((u16, u16), (u32, u32)) {
        let l = self.profile_look(profile);
        (Self::cells_for(self.terminal_content(), &l), l.cell)
    }

    /// Split this tab's focused pane. Menus split along the longer side unless a direction is given.
    fn split_msg(&self, t: &Tab, dir: Option<Dir>, prof: Option<&Profile>, ctx: &SpawnCtx) -> Out {
        let meta = self.snap.pane(t.focused);
        let prof = prof.unwrap_or_else(|| ctx.profile(meta.map(|m| m.profile.as_str())));
        let cwd = meta.and_then(|m| m.cwd.as_deref());
        // Only the active tab has cached pane views.
        let r = self
            .pane_rects(t)
            .into_iter()
            .find(|(id, _)| *id == t.focused)
            .map_or_else(|| self.terminal_content(), |(_, rect)| rect);
        let dir = dir.unwrap_or(if r.w >= r.h { Dir::Right } else { Dir::Down });
        let (axis, new_first) = match dir {
            Dir::Right => (Axis::Horizontal, false),
            Dir::Left => (Axis::Horizontal, true),
            Dir::Down => (Axis::Vertical, false),
            Dir::Up => (Axis::Vertical, true),
        };
        // Half the focused pane's pixels, in the new profile's cells (cells_for keeps at least 2x1).
        let half = if axis == Axis::Horizontal {
            Rect { w: r.w / 2, ..r }
        } else {
            Rect { h: r.h / 2, ..r }
        };
        let look = self.profile_look(&prof.name);
        let cells = Self::cells_for(half, &look);
        Out::model(ModelCmd::Split {
            pane: t.focused,
            axis,
            new_first,
            profile: prof.name.clone(),
            spawn: ctx.spawn(prof, cwd, cells, look.cell),
        })
    }

    /// Split the focused pane with profile `i`, along its longer side (the menu's Alt+click).
    pub fn split_profile(&self, i: usize, ctx: &SpawnCtx) -> Out {
        let (Some(tab), Some(p)) = (self.active_tab(), ctx.profiles.get(i)) else {
            return Out::default();
        };
        self.split_msg(tab, None, Some(p), ctx)
    }

    /// Duplicates prefer the source directory and never inherit an unrelated active pane's cwd.
    fn new_tab_msg(&self, ws: WorkspaceId, ctx: &SpawnCtx, source: TabSource<'_>) -> ClientMsg {
        let w = self.snap.workspace(ws);
        let workspace_profile = || ctx.profile(w.map(|w| w.profile.as_str()));
        let prof = match source {
            TabSource::Workspace => workspace_profile(),
            TabSource::Profile(p) => p,
            TabSource::Duplicate(id) => self
                .snap
                .pane(id)
                .map_or_else(workspace_profile, |p| ctx.profile(Some(&p.profile))),
        };
        let defaults = || profile_dir(prof).or_else(|| w.and_then(|w| w.root_dir.clone()));
        let cwd = match source {
            TabSource::Duplicate(id) => self
                .snap
                .pane(id)
                .and_then(|p| p.cwd.clone())
                .filter(|dir| !dir.is_empty())
                .or_else(defaults),
            _ => defaults().or_else(|| self.snap.pane(self.focused()?)?.cwd.clone()),
        }
        .or_else(|| std::env::var("USERPROFILE").ok());
        let est = self.est_size(&prof.name);
        ClientMsg::Model(ModelCmd::NewTab {
            workspace: ws,
            profile: prof.name.clone(),
            spawn: ctx.spawn(prof, cwd.as_deref(), est.0, est.1),
        })
    }

    pub fn action(&mut self, a: Action, ctx: &SpawnCtx) -> Out {
        if a == Action::OpenSettings {
            return Out {
                ui: Some(Ui::Settings),
                ..Out::default()
            };
        }
        if a == Action::OpenNewTabMenu {
            return Out {
                ui: Some(Ui::NewTabMenu),
                ..Out::default()
            };
        }
        if a == Action::ToggleSidebar {
            let visible = self.geom.sidebar_cols.is_none();
            return Out::msgs(self.set_sidebar(visible, self.sidebar_cols));
        }
        let Some(ws) = self.workspace else {
            return Out::default();
        };
        let tab = self.active_tab().cloned();
        let tabs = self
            .snap
            .workspace(ws)
            .map(|w| w.tabs.clone())
            .unwrap_or_default();
        let active_idx = tab
            .as_ref()
            .and_then(|t| tabs.iter().position(|&x| x == t.id));
        let settings = self.settings_position(tabs.len());
        let count = tabs.len() + usize::from(settings.is_some());
        let current = if self.settings_active {
            settings.unwrap_or(0)
        } else {
            let index = active_idx.unwrap_or(0);
            index + usize::from(settings.is_some_and(|slot| slot <= index))
        };
        let mut select = |index: usize| {
            if Some(index) == settings {
                Out::msgs(self.show_settings())
            } else {
                self.hide_settings();
                let index = index - usize::from(settings.is_some_and(|slot| slot < index));
                Out::model(ModelCmd::SelectTab(tabs[index]))
            }
        };
        match a {
            Action::NewTab => Out::msgs(vec![self.new_tab_msg(ws, ctx, TabSource::Workspace)]),
            Action::NewTabProfile(n) => match ctx.profiles.get(usize::from(n).saturating_sub(1)) {
                Some(p) => Out::msgs(vec![self.new_tab_msg(ws, ctx, TabSource::Profile(p))]),
                None => Out::default(),
            },
            Action::CloseTab => tab.map_or_else(Out::default, |target| {
                self.request_tab_close(target.id, ctx)
            }),
            Action::NextTab | Action::PreviousTab if count > 1 => select(if a == Action::NextTab {
                (current + 1) % count
            } else {
                (current + count - 1) % count
            }),
            Action::GotoTab(n) if (1..=count).contains(&usize::from(n)) => {
                select(usize::from(n) - 1)
            }
            Action::NewSplit(dir) => tab
                .as_ref()
                .map_or_else(Out::default, |t| self.split_msg(t, Some(dir), None, ctx)),
            Action::GotoSplit(target) => {
                let Some(t) = tab else { return Out::default() };
                let rects = self.visible();
                let next = match target {
                    SplitTarget::Dir(d) => focus_neighbor(&rects, t.focused, d),
                    SplitTarget::Next | SplitTarget::Previous => {
                        let ids: Vec<PaneId> = t.root.leaves();
                        let i = ids.iter().position(|&p| p == t.focused).unwrap_or(0);
                        let n = ids.len();
                        Some(
                            ids[if target == SplitTarget::Next {
                                (i + 1) % n
                            } else {
                                (i + n - 1) % n
                            }],
                        )
                    }
                };
                next.filter(|&p| p != t.focused)
                    .map_or_else(Out::default, |p| Out::model(ModelCmd::FocusPane(p)))
            }
            Action::ToggleSplitZoom => {
                tab.map_or_else(Out::default, |t| Out::model(ModelCmd::ToggleZoom(t.id)))
            }
            Action::ResizeSplit(dir, amount) => tab.map_or_else(Out::default, |t| {
                Out::model(ModelCmd::NudgeSplit {
                    pane: t.focused,
                    dir,
                    delta: f32::from(amount) / 200.0,
                })
            }),
            Action::EqualizeSplits => {
                tab.map_or_else(Out::default, |t| Out::model(ModelCmd::Equalize(t.id)))
            }
            Action::CloseSurface => {
                let Some(t) = tab else { return Out::default() };
                if matches!(t.root, bratan_proto::model::PaneNode::Leaf(_)) {
                    return self.request_tab_close(t.id, ctx);
                }
                if self.pane_exit(t.focused).is_some() {
                    Out::msgs(self.close_pane(t.focused))
                } else {
                    Out {
                        confirm_close: Some(t.focused),
                        ..Out::default()
                    }
                }
            }
            Action::NewWorkspace => self.open_new_workspace(ctx, None, None, "single".into()),
            Action::CloseWorkspace => {
                let running = self
                    .snap
                    .tabs
                    .iter()
                    .filter(|t| t.workspace == ws)
                    .flat_map(|t| t.root.leaves())
                    .any(|p| self.pane_exit(p).is_none());
                if running {
                    Out {
                        confirm_close_workspace: Some(ws),
                        ..Out::default()
                    }
                } else {
                    Out::msgs(self.close_workspace(ws))
                }
            }
            Action::NextWorkspace | Action::PreviousWorkspace if self.snap.workspaces.len() > 1 => {
                // The quick terminal's workspace is not on the way (quick-terminal spec §4).
                let ids: Vec<WorkspaceId> = self
                    .snap
                    .workspaces
                    .iter()
                    .filter(|w| !w.quick || w.id == ws)
                    .map(|w| w.id)
                    .collect();
                let i = ids.iter().position(|&w| w == ws).unwrap_or(0);
                let n = ids.len();
                let to = ids[if a == Action::NextWorkspace {
                    (i + 1) % n
                } else {
                    (i + n - 1) % n
                }];
                Out::msgs(vec![ClientMsg::AttachWindow {
                    workspace: Some(to),
                }])
            }
            Action::CommandPalette => Out {
                ui: Some(Ui::Palette),
                ..Out::default()
            },
            Action::Find => {
                if !self.settings_active
                    && let Some(pane) = self.focused()
                {
                    self.find = Some(Find {
                        pane,
                        query: String::new(),
                    });
                }
                Out::default()
            }
            Action::WorkspacePicker => Out {
                ui: Some(Ui::Picker),
                ..Out::default()
            },
            Action::RenameWorkspace => {
                self.open_rename(ws);
                Out::default()
            }
            Action::MoveTabToWorkspace => Out {
                ui: Some(Ui::MoveTab),
                ..Out::default()
            },
            Action::NewWindow => Out {
                ui: Some(Ui::NewWindow),
                ..Out::default()
            },
            _ => Out::default(),
        }
    }

    pub fn request_tab_close(&mut self, tab: TabId, ctx: &SpawnCtx) -> Out {
        use bratan_config::ConfirmTabClose;
        match ctx.config.confirm_tab_close {
            ConfirmTabClose::Always => {
                self.open_palette(Mode::ConfirmTab(tab), ctx);
                Out::default()
            }
            ConfirmTabClose::WhenRunning => Out::msgs(vec![ClientMsg::CloseTabIfIdle(tab)]),
            ConfirmTabClose::Never => Out::model(ModelCmd::CloseTab(tab)),
        }
    }

    /// The user confirmed ending a running shell (or it had already exited).
    pub fn close_pane(&self, pane: PaneId) -> Vec<ClientMsg> {
        vec![ClientMsg::Model(ModelCmd::ClosePane(pane))]
    }

    /// What a shell exit does under `mode`: nothing, close the pane, or, when it was the last pane
    /// of this window's workspace, close the window too (else the empty workspace would get a new shell).
    pub fn on_exit(&self, pane: PaneId, code: u32, mode: CloseOnExit) -> ExitOut {
        let close = match mode {
            CloseOnExit::Never => false,
            CloseOnExit::Clean => code == 0,
            CloseOnExit::Always => true,
        };
        if !close {
            return ExitOut::Keep;
        }
        let msgs = self.close_pane(pane);
        let ws = self.workspace.and_then(|w| self.snap.workspace(w));
        let panes: usize = ws.map_or(0, |w| {
            w.tabs
                .iter()
                .filter_map(|&t| self.snap.tab(t))
                .map(|t| t.root.leaves().len())
                .sum()
        });
        let mine = ws.is_some_and(|w| {
            w.tabs
                .iter()
                .filter_map(|&t| self.snap.tab(t))
                .any(|t| t.root.contains(pane))
        });
        if mine && panes == 1 {
            ExitOut::CloseWindow(msgs)
        } else {
            ExitOut::ClosePane(msgs)
        }
    }

    /// Another workspace no window shows: when ours closes, the server moves us there instead.
    pub fn has_free_workspace(&self) -> bool {
        self.snap
            .workspaces
            .iter()
            .any(|w| Some(w.id) != self.workspace && !w.attached && !w.quick)
    }

    pub fn pane_exit(&self, pane: PaneId) -> Option<u32> {
        self.snap.pane(pane).and_then(|p| p.exit)
    }

    /// Enter on an exited focused pane restarts its shell (spec §8).
    pub fn restart_key(&self, ev: &KeyEvent) -> Option<ClientMsg> {
        let pane = self.focused()?;
        (ev.code == KeyCode::Enter
            && ev.action != KeyAction::Release
            && self.pane_exit(pane).is_some())
        .then_some(ClientMsg::Cmd {
            pane,
            cmd: PaneCmd::Restart,
        })
    }

    /// Remember the panes these messages close, so their exit events are not mistaken for the shell
    /// exiting on its own: that would close the window when one pane is left.
    pub fn mark_closing(&self, closing: &mut HashSet<PaneId>, msgs: &[ClientMsg]) {
        let snap = self.snapshot();
        for m in msgs {
            if let ClientMsg::Model(cmd) = m {
                match cmd {
                    ModelCmd::ClosePane(p) => {
                        closing.insert(*p);
                    }
                    ModelCmd::CloseTab(t) => {
                        if let Some(tab) = snap.tab(*t) {
                            closing.extend(tab.root.leaves());
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Input for the focused pane.
    pub fn input(&self, cmd: PaneCmd) -> Option<ClientMsg> {
        Some(ClientMsg::Cmd {
            pane: self.focused()?,
            cmd,
        })
    }

    /// How much an unfocused pane is dimmed (0 = not at all); a lone pane never is.
    pub fn dim_alpha(&self, pane: PaneId) -> f32 {
        let Some(t) = self.active_tab() else {
            return 0.0;
        };
        if t.focused == pane || self.visible().len() < 2 {
            0.0
        } else {
            1.0 - self.dim_opacity
        }
    }

    pub fn gear_rect(&self) -> Rect {
        chrome::gear_rect(
            self.regions().tabbar,
            self.geom.caption_w,
            &self.geom.chrome,
        )
    }

    fn settings_position(&self, count: usize) -> Option<usize> {
        self.settings_open()
            .then(|| self.settings_index.unwrap_or(count).min(count))
    }

    fn workspace_tabs(&self) -> &[TabId] {
        self.workspace
            .and_then(|w| self.snap.workspace(w))
            .map_or(&[], |w| w.tabs.as_slice())
    }

    fn tab_count(&self) -> usize {
        self.workspace_tabs().len() + usize::from(self.settings_open())
    }

    fn tab_rects(&self) -> (Vec<Rect>, Rect) {
        chrome::tab_rects(
            self.tab_count(),
            self.regions().tabbar,
            &self.geom.chrome,
            self.geom.caption_w + self.gear_rect().w,
        )
    }

    fn sync_tab_scroll(&mut self) {
        let visible = self.tab_rects().0.len();
        let count = self.tab_count();
        let active = if self.settings_active {
            None
        } else {
            self.active_tab().map(|t| t.id)
        };
        let layout = (active, count, visible);
        if self.last_tab_layout.replace(layout) == Some(layout) {
            return;
        }
        self.first_tab = self.first_tab.min(count.saturating_sub(visible));
        if visible == 0 || count == visible {
            return;
        }
        let tabs = self.workspace_tabs();
        let settings = self.settings_position(tabs.len());
        let selected = if self.settings_active {
            settings
        } else {
            tabs.iter()
                .position(|&id| Some(id) == active)
                .map(|i| i + usize::from(settings.is_some_and(|s| s <= i)))
        };
        if let Some(i) = selected {
            self.first_tab = self.first_tab.clamp((i + 1).saturating_sub(visible), i);
        }
    }

    /// Positive steps reveal tabs to the right without changing the selection.
    pub fn scroll_tabs(&mut self, steps: i32) -> bool {
        let max = self.tab_count().saturating_sub(self.tab_rects().0.len());
        let first = self
            .first_tab
            .saturating_add_signed(steps as isize)
            .min(max);
        if first == self.first_tab || self.dragging_tab() {
            return false;
        }
        self.first_tab = first;
        self.rehover();
        true
    }

    pub fn bar_slots(&self) -> (Vec<(Option<TabId>, Rect)>, Rect) {
        let tabs = self.workspace_tabs();
        let settings = self.settings_position(tabs.len());
        let (rects, plus) = self.tab_rects();
        let slots = rects
            .into_iter()
            .enumerate()
            .map(|(offset, rect)| {
                let i = self.first_tab + offset;
                let id = (settings != Some(i))
                    .then(|| tabs[i - usize::from(settings.is_some_and(|s| s < i))]);
                (id, rect)
            })
            .collect();
        (slots, plus)
    }

    pub fn tab_slots(&self) -> (Vec<(TabId, Rect)>, Option<Rect>, Rect) {
        let (slots, plus) = self.bar_slots();
        let settings = slots.iter().find(|(id, _)| id.is_none()).map(|slot| slot.1);
        let tabs = slots
            .into_iter()
            .filter_map(|(id, rect)| Some((id?, rect)))
            .collect();
        (tabs, settings, plus)
    }

    pub fn tab_layout(&self) -> (Vec<(TabId, Rect)>, Rect) {
        let (tabs, _, plus) = self.tab_slots();
        (tabs, plus)
    }

    /// The settings page's tab in the tab bar while the page is open.
    pub fn settings_tab_rect(&self) -> Option<Rect> {
        self.tab_slots().1
    }

    pub fn hit(&self, x: i32, y: i32) -> Hit {
        // The palette opens over the panel, so it is checked first.
        if let Some(l) = self.palette_layout()
            && l.panel.contains(x, y)
        {
            return l
                .rows
                .iter()
                .find(|(_, r)| r.contains(x, y))
                .map_or(Hit::Palette, |(i, _)| Hit::PaletteRow(*i));
        }
        if let Some(h) = self.menu_layout().and_then(|l| NewTabMenu::hit(&l, x, y)) {
            return Hit::Menu(h);
        }
        if let Some(h) = self
            .settings_layout()
            .and_then(|l| SettingsView::hit(&l, x, y))
        {
            return Hit::Settings(h);
        }
        let mut regions = self.regions();
        regions.sidebar = self.sidebar_rect();
        let (tabs, settings_tab, new_tab) = self.tab_slots();
        let (workspaces, sidebar_tabs, new_workspace) = self.sidebar_layout();
        let agents = if regions.sidebar.is_some() {
            self.agent_rects_below(new_workspace, &self.agent_rows())
        } else {
            Vec::new()
        };
        let panes = self.visible();
        let dividers = self.dividers();
        let c = HitCtx {
            regions: &regions,
            tabs: &tabs,
            new_tab,
            workspaces: &workspaces,
            new_workspace,
            agents: &agents,
            sidebar_tabs: &sidebar_tabs,
            panes: &panes,
            dividers: &dividers,
            settings_tab,
            gear: self.gear_rect(),
            chrome: &self.geom.chrome,
        };
        chrome::hit(&c, x, y)
    }

    /// Only advance the local input target after the request enters the outbound queue.
    pub fn send_focus(
        &mut self,
        pane: PaneId,
        ctx: &SpawnCtx,
        mut send: impl FnMut(ClientMsg) -> bool,
    ) {
        if self.snap.pane(pane).is_none() || !send(ClientMsg::Model(ModelCmd::FocusPane(pane))) {
            return;
        }
        // A different workspace or uncached tab still needs its server snapshot.
        let Some(tab) = self.active_tab().filter(|t| t.root.contains(pane)) else {
            return;
        };
        let zoomed = tab.zoomed.is_some();
        self.focus_local(pane);
        self.pending_focus.push_back(pane);
        if zoomed {
            let resizes = self.relayout();
            for msg in self.sync_subscription(ctx, resizes) {
                send(msg);
            }
        }
    }

    /// Mirror the server's focus and zoom together.
    pub fn focus_local(&mut self, pane: PaneId) {
        if let Some(t) = self.snap.tabs.iter_mut().find(|t| t.root.contains(pane)) {
            t.focused = pane;
            t.zoomed = t.zoomed.map(|_| pane);
        }
    }

    /// A press inside `pane`: focus it if it is not already.
    pub fn pane_click(&self, pane: PaneId) -> Vec<ClientMsg> {
        if self.focused() == Some(pane) {
            Vec::new()
        } else {
            vec![ClientMsg::Model(ModelCmd::FocusPane(pane))]
        }
    }

    pub fn start_divider_drag(&mut self, index: usize) {
        let (Some(tab), Some(divider)) = (
            self.active_tab().map(|t| t.id),
            self.dividers().into_iter().nth(index),
        ) else {
            return;
        };
        self.drag = Some(Drag { tab, divider });
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn end_drag(&mut self) {
        self.drag = None;
        self.tab_drag = None;
    }

    pub fn start_tab_drag(&mut self, tab: TabId) {
        let origin = self
            .workspace
            .and_then(|w| self.snap.workspace(w))
            .and_then(|w| w.tabs.iter().position(|&t| t == tab));
        self.tab_drag = origin.map(|origin| TabDrag {
            tab: Some(tab),
            original_settings: self.settings_index,
            grab: None,
            left: None,
            origin,
            over: None,
        });
    }

    /// A press on a tab listed in the sidebar; only this workspace's tabs are ours to move.
    pub fn start_sidebar_tab_drag(&mut self, tab: TabId) {
        if self
            .snap
            .tab(tab)
            .is_some_and(|t| Some(t.workspace) == self.workspace)
        {
            self.start_tab_drag(tab);
        }
    }

    pub fn grab_tab(&mut self, tab: TabId, x: i32) {
        self.start_tab_drag(tab);
        let (slots, _) = self.tab_layout();
        if let Some(drag) = &mut self.tab_drag
            && let Some((_, rect)) = slots.iter().find(|(id, _)| *id == tab)
        {
            drag.grab = Some((x, x - rect.x));
        }
    }

    pub fn grab_settings(&mut self, x: i32) -> Vec<ClientMsg> {
        if let Some(slot) = self.settings_tab_rect() {
            let msgs = self.show_settings();
            self.tab_drag = Some(TabDrag {
                tab: None,
                original_settings: self.settings_index,
                origin: 0,
                grab: Some((x, x - slot.x)),
                left: None,
                over: None,
            });
            return msgs;
        }
        Vec::new()
    }

    pub fn floating_tab(&self) -> Option<(Option<TabId>, i32)> {
        let drag = self.tab_drag.as_ref()?;
        Some((drag.tab, drag.left?))
    }

    pub fn dragging_tab(&self) -> bool {
        self.tab_drag.is_some()
    }

    /// The pointer moved during a tab drag. Over the sidebar it picks a drop target (undoing any
    /// reorder made on the way); elsewhere the tab takes the bar slot under `x`, shown at once and
    /// sent to the server.
    pub fn drag_tab(&mut self, x: i32, y: i32) -> Vec<ClientMsg> {
        let Some(tab) = self.tab_drag.as_ref().map(|d| d.tab) else {
            return Vec::new();
        };
        self.pointer = Some((x, y));
        let quick = self
            .workspace
            .and_then(|w| self.snap.workspace(w))
            .is_some_and(|w| w.quick);
        if let Some(tab) = tab
            && !quick
            && self.sidebar_rect().is_some_and(|s| s.contains(x, y))
        {
            let over = self.sidebar_target(tab, x, y);
            let msgs = self.restore_tab_order();
            if let Some(d) = &mut self.tab_drag {
                d.over = over;
                d.left = None;
            }
            self.rehover();
            return msgs;
        }
        if let Some(d) = &mut self.tab_drag {
            d.over = None;
        }
        let (rects, _) = self.bar_slots();
        let mut center = x;
        if let Some(drag) = &mut self.tab_drag
            && let Some((start, offset)) = drag.grab
            && let (Some((_, first)), Some((_, last))) = (rects.first(), rects.last())
        {
            if drag.left.is_none() && (x - start).abs() < self.geom.chrome.tab_gap.max(3) {
                return Vec::new();
            }
            let left = (x - offset).clamp(first.x, last.x);
            drag.left = Some(left);
            center = left + first.w / 2;
        }
        if rects.is_empty() {
            return Vec::new();
        }
        let to = self.first_tab
            + rects
                .iter()
                .position(|(_, r)| center < r.x + r.w)
                .unwrap_or(rects.len().saturating_sub(1));
        let msgs = if let Some(tab) = tab {
            let tabs = self.workspace_tabs();
            if let Some(settings) = self.settings_position(tabs.len())
                && let Some(from) = tabs.iter().position(|&id| id == tab)
            {
                let before = settings - usize::from(from < settings);
                let next = before + usize::from(to <= before);
                if next != settings {
                    self.settings_index = Some(next);
                }
                self.place_tab(tab, to - usize::from(next < to))
            } else {
                self.place_tab(tab, to)
            }
        } else {
            self.settings_index = Some(to);
            Vec::new()
        };
        self.rehover();
        msgs
    }

    /// The drop target under the pointer and whether it takes the tab (for the highlight and cursor).
    pub fn tab_drop(&self) -> Option<(TabDrop, bool)> {
        let d = self.tab_drag.as_ref()?;
        let tab = d.tab?;
        d.over.map(|o| (o, self.accepts(tab, o)))
    }

    /// The button went up: move the tab to the target under the pointer, if it takes it.
    pub fn drop_tab(&mut self) -> Vec<ClientMsg> {
        let Some(d) = self.tab_drag.take() else {
            return Vec::new();
        };
        self.rehover();
        let Some(tab) = d.tab else { return Vec::new() };
        let Some(over) = d.over.filter(|&o| self.accepts(tab, o)) else {
            return Vec::new();
        };
        let (to, index) = match over {
            TabDrop::Workspace(w) => (w, None),
            TabDrop::Before(t) => {
                let Some(to) = self.snap.tab(t).map(|t| t.workspace) else {
                    return Vec::new();
                };
                let tabs = self
                    .snap
                    .workspace(to)
                    .map(|w| w.tabs.as_slice())
                    .unwrap_or_default();
                let at = tabs.iter().position(|&x| x == t).unwrap_or(tabs.len());
                // Within one workspace the server takes the tab out first, so later slots shift down.
                let from = tabs.iter().position(|&x| x == tab);
                (
                    to,
                    Some(if from.is_some_and(|f| f < at) {
                        at - 1
                    } else {
                        at
                    }),
                )
            }
        };
        vec![ClientMsg::Model(ModelCmd::MoveTab { tab, to, index })]
    }

    /// Esc during a tab drag: put the tab back where it started.
    pub fn cancel_tab_drag(&mut self) -> Vec<ClientMsg> {
        let msgs = self.restore_tab_order();
        self.tab_drag = None;
        self.rehover();
        msgs
    }

    fn sidebar_target(&self, tab: TabId, x: i32, y: i32) -> Option<TabDrop> {
        let (rows, tabs, _) = self.sidebar_layout();
        if let Some((w, _)) = rows.iter().find(|(_, r)| r.contains(x, y)) {
            return Some(TabDrop::Workspace(*w));
        }
        tabs.iter()
            .find(|(t, r)| *t != tab && r.contains(x, y))
            .map(|(t, _)| TabDrop::Before(*t))
    }

    /// Refused: the quick terminal's workspace, one another window shows, and our own row when the
    /// tab is its only one (it would have nowhere to go back to).
    fn accepts(&self, tab: TabId, drop: TabDrop) -> bool {
        let dest = match drop {
            TabDrop::Workspace(w) => Some(w),
            TabDrop::Before(t) => self.snap.tab(t).map(|t| t.workspace),
        };
        let Some(w) = dest.and_then(|d| self.snap.workspace(d)) else {
            return false;
        };
        let here = Some(w.id) == self.workspace;
        !w.quick && (here || !w.attached) && !(here && w.tabs == [tab])
    }

    fn restore_tab_order(&mut self) -> Vec<ClientMsg> {
        match self.tab_drag.as_ref() {
            Some(d) => {
                self.settings_index = d.original_settings;
                let origin = d.origin;
                d.tab
                    .map_or_else(Vec::new, |tab| self.place_tab(tab, origin))
            }
            None => Vec::new(),
        }
    }

    /// Put `tab` at bar slot `to` here at once and tell the server; nothing if it is already there.
    fn place_tab(&mut self, tab: TabId, to: usize) -> Vec<ClientMsg> {
        let Some(ws) = self.workspace else {
            return Vec::new();
        };
        let Some(w) = self.snap.workspaces.iter_mut().find(|w| w.id == ws) else {
            return Vec::new();
        };
        let Some(from) = w.tabs.iter().position(|&t| t == tab) else {
            return Vec::new();
        };
        let to = to.min(w.tabs.len() - 1);
        if to == from {
            return Vec::new();
        }
        w.tabs.remove(from);
        w.tabs.insert(to, tab);
        vec![ClientMsg::Model(ModelCmd::MoveTab {
            tab,
            to: ws,
            index: Some(to),
        })]
    }

    /// Move the grabbed divider to the pointer; the panes follow immediately and the server is told.
    pub fn drag_divider(&mut self, x: i32, y: i32) -> Vec<ClientMsg> {
        let Some(d) = &self.drag else {
            return Vec::new();
        };
        let Some(t) = self.active_tab().filter(|t| t.id == d.tab) else {
            return Vec::new();
        };
        let Some(ratio) = t.root.divider_ratio(&d.divider, x, y, self.min_px(t)) else {
            return Vec::new();
        };
        let (tab, path) = (d.tab, d.divider.path.clone());
        let t = self.snap.tabs.iter_mut().find(|t| t.id == tab).unwrap();
        t.root.set_ratio(&path, ratio);
        let mut msgs = vec![ClientMsg::Model(ModelCmd::SetRatio { tab, path, ratio })];
        msgs.extend(self.relayout());
        msgs
    }
}
