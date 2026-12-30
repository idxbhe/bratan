//! The settings panel (settings spec §2, §5): pages, rows, lists and the quiet-hours fields. Pure
//! state like the palette; the window draws it, routes keys and clicks here, and turns the `Edit`s it
//! returns into config writes or previews.
use std::cell::Cell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bratan_config::Config;
use bratan_config::edit::{Origin, Which};
use bratan_config::settings::{Kind, ListSource, NOTIFY_WAYS, PAGES, Page, Setting, all, on_page};
use bratan_proto::model::Rect;
use bratan_proto::{KeyAction, KeyCode, KeyEvent, Mods};

use crate::palette::fuzzy;

/// What the panel asks the window to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Set {
        key: &'static str,
        value: String,
        which: Which,
    },
    Append {
        key: &'static str,
        value: String,
    },
    Unset {
        key: &'static str,
    },
    /// Show this value without saving it (moving through the theme or font list).
    Preview {
        key: &'static str,
        value: String,
        which: Which,
    },
    /// Put back the config from before the preview.
    Revert,
    Close,
    /// Open the config file (`None`), or the included file a read-only row is set in.
    OpenFile(Option<PathBuf>),
    DefaultTerminal,
}

/// The choices for the list rows, gathered when the panel opens.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub themes: Vec<String>,
    pub fonts: Vec<String>,
    pub profiles: Vec<String>,
}

/// Per row of `all()`: where its value comes from, and the parser's complaint about its line.
#[derive(Clone, Debug, PartialEq)]
pub struct RowState {
    pub origin: Origin,
    pub warning: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsHit {
    Page(Page),
    Row(usize),
    Dec(usize),
    Inc(usize),
    /// One of the four `agent-notify` toggles.
    Way(usize, u8),
    /// Quiet hours start (0) or end (1).
    Time(usize, u8),
    Reset(usize),
    /// An index into the open list's `items()`.
    ListItem(usize),
    /// The dropdown's padding, scrollbar or empty result.
    List,
    OpenFile,
    DefaultTerminal,
    /// Inside the panel, on nothing.
    Panel,
}

impl SettingsHit {
    pub fn in_list(self) -> bool {
        matches!(self, Self::List | Self::ListItem(_))
    }

    pub fn row(self) -> Option<usize> {
        match self {
            Self::Row(index)
            | Self::Dec(index)
            | Self::Inc(index)
            | Self::Way(index, _)
            | Self::Time(index, _)
            | Self::Reset(index) => Some(index),
            _ => None,
        }
    }
}

pub struct ListState {
    pub row: usize,
    pub query: String,
    /// Highlight for keyboard navigation. A preview must not move the saved-value marker.
    pub selected: usize,
    pub current: String,
    previewed: bool,
    choices: Vec<String>,
    matches: Vec<usize>,
    /// Last laid-out (first, visible count). A resize or font preview can change both.
    viewport: Cell<(usize, usize)>,
    wheel_acc: i32,
    scrollbar_until: Option<Instant>,
}

impl ListState {
    /// Rank on edits only. Hover, scrolling and animation frames reuse these indices.
    fn filter(&mut self) {
        self.selected = 0;
        self.viewport.set((0, 0));
        self.wheel_acc = 0;
        self.scrollbar_until = None;
        if self.query.is_empty() {
            self.matches = (0..self.choices.len()).collect();
            return;
        }
        let mut scored: Vec<_> = self
            .choices
            .iter()
            .enumerate()
            .filter_map(|(i, c)| fuzzy(&self.query, c).map(|s| (-s, i)))
            .collect();
        scored.sort_unstable();
        self.matches = scored.into_iter().map(|(_, i)| i).collect();
    }

    pub fn item(&self, index: usize) -> Option<&str> {
        self.matches.get(index).map(|&i| self.choices[i].as_str())
    }

    pub fn items(&self) -> Vec<&str> {
        self.matches
            .iter()
            .map(|&i| self.choices[i].as_str())
            .collect()
    }

    fn show_scrollbar(&mut self, now: Instant) {
        let (_, shown) = self.viewport.get();
        if shown > 0 && shown < self.matches.len() {
            self.scrollbar_until = Some(now + Duration::from_millis(1000));
        }
    }

    pub fn scrollbar_until(&self) -> Option<Instant> {
        self.scrollbar_until
    }

    fn wheel(&mut self, delta: i16, now: Instant) {
        let (first, shown) = self.viewport.get();
        if shown == 0 || shown == self.matches.len() {
            return;
        }
        self.show_scrollbar(now);
        let rows = -crate::app::wheel_notches(&mut self.wheel_acc, delta);
        let first = first
            .saturating_add_signed(rows as isize)
            .min(self.matches.len() - shown);
        self.viewport.set((first, shown));
        // Keep Enter on a visible item without issuing a preview or writing the setting.
        self.selected = self.selected.clamp(first, first + shown - 1);
    }
}

pub struct TimeEdit {
    pub row: usize,
    /// 0: start, 1: end.
    pub field: u8,
    pub start: String,
    pub end: String,
    /// The last Enter found the times bad or equal.
    pub invalid: bool,
}

/// A `Kind::Text` row being typed into.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEdit {
    pub row: usize,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsLayout {
    pub panel: Rect,
    pub divider: Rect,
    pub pages: Vec<(Page, Rect)>,
    /// Rows shown, as indexes into `all()`.
    pub rows: Vec<(usize, Rect)>,
    pub list: Option<DropdownLayout>,
    pub open_file: Rect,
    pub default_terminal: Option<Rect>,
    /// (track, thumb) when the page has more rows than fit: the list scrolls with the focus.
    pub scrollbar: Option<(Rect, Rect)>,
    /// Every clickable part, front first.
    pub targets: Vec<(SettingsHit, Rect)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropdownLayout {
    pub bounds: Rect,
    pub upward: bool,
    pub items: Vec<(usize, Rect)>,
    pub thumb: Option<Rect>,
}

/// The same bounds drive painting, hit testing and the dropdown anchor.
#[derive(Clone, Copy, Debug)]
pub struct RowParts {
    pub label: Rect,
    pub warning: Option<Rect>,
    pub control: Rect,
    pub value: Rect,
    pub arrows: Option<(Rect, Rect)>,
    pub dropdown: Option<Rect>,
    pub reset: Rect,
}

/// Items an open list shows at once.
const LIST_SHOWN: usize = 10;

pub const INDICATOR_WIDTH: i32 = 2;

/// Reserve the selection mark and a cell of space even on unselected items.
pub fn label_rect(r: Rect, cw: i32) -> Rect {
    let inset = (INDICATOR_WIDTH + cw).min(r.w);
    Rect {
        x: r.x + inset,
        w: r.w - inset,
        ..r
    }
}

fn has_arrows(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Toggle | Kind::Choice(_) | Kind::Stepper { .. } | Kind::Slider { .. }
    )
}

pub struct SettingsView {
    pub page: Page,
    pub default_terminal: crate::default_terminal::Status,
    /// An index into `all()`.
    pub focus: usize,
    list: Option<ListState>,
    /// Kept only for the exit animation. Input and hit testing use `list` exclusively.
    closing: Option<ListState>,
    /// Distance toward the anchor in the last frame, shared by drawing and hit testing.
    pub list_offset: i32,
    time: Option<TimeEdit>,
    text: Option<TextEdit>,
    sources: Sources,
    rows: Vec<RowState>,
}

fn parse_hm(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60 && s.len() == 5).then_some(h * 60 + m)
}

impl SettingsView {
    pub fn new(sources: Sources, rows: Vec<RowState>) -> SettingsView {
        let page = Page::Appearance;
        SettingsView {
            page,
            default_terminal: crate::default_terminal::Status::read(),
            focus: on_page(page)[0],
            list: None,
            closing: None,
            list_offset: 0,
            time: None,
            text: None,
            sources,
            rows,
        }
    }

    pub fn set_rows(&mut self, rows: Vec<RowState>) {
        self.rows = rows;
    }

    /// Keep the default-profile choices in sync with the window's icon lookup on reload.
    pub fn set_profiles(&mut self, profiles: Vec<String>) {
        if self.sources.profiles == profiles {
            return;
        }
        if let Some(list) = &mut self.list
            && matches!(all()[list.row].kind, Kind::List(ListSource::Profiles))
        {
            let selected = list.item(list.selected).map(str::to_owned);
            list.choices.clone_from(&profiles);
            list.filter();
            list.selected = list
                .matches
                .iter()
                .position(|&i| Some(list.choices[i].as_str()) == selected.as_deref())
                .unwrap_or(0);
        }
        self.sources.profiles = profiles;
    }

    pub fn rows(&self) -> &[RowState] {
        &self.rows
    }

    /// Include the diagnostic and source even when the pointer rests on a subcontrol.
    pub fn tooltip(&self, hit: SettingsHit) -> Option<String> {
        if hit == SettingsHit::DefaultTerminal {
            return Some(self.default_terminal.help().into());
        }
        let i = hit.row()?;
        let row = self.rows.get(i)?;
        let mut text = String::new();
        if let Some(warning) = &row.warning {
            text.push_str(&format!("⚠ {warning}\n"));
        }
        if let Origin::Included { file, line } = &row.origin {
            text.push_str(&format!(
                "Set in {} (line {line}). Click to open.\n",
                file.display()
            ));
        }
        text.push_str(all()[i].description);
        Some(text)
    }

    pub fn list(&self) -> Option<&ListState> {
        self.list.as_ref()
    }

    pub fn closing_list(&self) -> Option<&ListState> {
        self.closing.as_ref()
    }

    pub fn finish_close(&mut self) {
        self.closing = None;
    }

    pub fn list_wheel(&mut self, delta: i16, now: Instant) {
        if let Some(list) = &mut self.list {
            list.wheel(delta, now);
        }
    }

    pub fn list_hover(&mut self, hit: SettingsHit, now: Instant) {
        if let Some(list) = &mut self.list {
            list.show_scrollbar(now);
            if let SettingsHit::ListItem(index) = hit {
                list.selected = index;
            }
        }
    }

    pub fn hide_scrollbar(&mut self, now: Instant) -> bool {
        if let Some(list) = &mut self.list
            && list.scrollbar_until.is_some_and(|t| now >= t)
        {
            list.scrollbar_until = None;
            return true;
        }
        false
    }

    pub fn time(&self) -> Option<&TimeEdit> {
        self.time.as_ref()
    }

    pub fn text_edit(&self) -> Option<&TextEdit> {
        self.text.as_ref()
    }

    pub fn read_only(&self, i: usize) -> bool {
        matches!(
            self.rows.get(i).map(|r| &r.origin),
            Some(Origin::Included { .. })
        )
    }

    fn set_page(&mut self, p: Page) {
        self.page = p;
        self.focus = on_page(p)[0];
        self.list = None;
        self.time = None;
        self.text = None;
    }

    fn move_focus(&mut self, by: i32) {
        let rows = on_page(self.page);
        let at = rows.iter().position(|&r| r == self.focus).unwrap_or(0);
        self.focus = rows[at.saturating_add_signed(by as isize).min(rows.len() - 1)];
    }

    /// The wheel over the panel moves the focus, as it moves the palette's selection.
    pub fn scroll(&mut self, rows: i32) {
        self.move_focus(rows);
    }

    pub fn key(&mut self, ev: &KeyEvent, cfg: &Config) -> Option<Edit> {
        if ev.action == KeyAction::Release {
            return None;
        }
        if self.list.is_some() {
            return self.list_key(ev);
        }
        if self.time.is_some() {
            return self.time_key(ev);
        }
        if self.text.is_some() {
            return self.text_key(ev, cfg);
        }
        let shift = ev.mods.has(Mods::SHIFT);
        match ev.code {
            KeyCode::Tab => {
                let at = PAGES.iter().position(|&p| p == self.page).unwrap_or(0);
                self.set_page(PAGES[(at + if shift { PAGES.len() - 1 } else { 1 }) % PAGES.len()]);
                None
            }
            KeyCode::ArrowUp => {
                self.move_focus(-1);
                None
            }
            KeyCode::ArrowDown => {
                self.move_focus(1);
                None
            }
            KeyCode::Escape => Some(Edit::Close),
            _ if self.read_only(self.focus) => None,
            KeyCode::ArrowLeft => self.step(self.focus, -1, cfg),
            KeyCode::ArrowRight => self.step(self.focus, 1, cfg),
            KeyCode::Delete if !matches!(all()[self.focus].kind, Kind::Add(_)) => {
                Some(Edit::Unset {
                    key: all()[self.focus].key,
                })
            }
            KeyCode::Space => match all()[self.focus].kind {
                Kind::Toggle => self.step(self.focus, 1, cfg),
                Kind::NotifySet => self.flip_way(self.focus, 0, cfg),
                Kind::QuietHours => self.quiet_switch(self.focus, cfg),
                _ => None,
            },
            KeyCode::Enter | KeyCode::NumpadEnter => match all()[self.focus].kind {
                Kind::List(src) => {
                    self.open_list(self.focus, src, cfg);
                    None
                }
                Kind::QuietHours => {
                    self.open_time(self.focus, 0, cfg);
                    None
                }
                Kind::Text | Kind::Add(_) => {
                    self.open_text(self.focus, cfg);
                    None
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn list_key(&mut self, ev: &KeyEvent) -> Option<Edit> {
        let l = self.list.as_mut()?;
        match ev.code {
            KeyCode::Escape => self.drop_list(),
            KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::Home | KeyCode::End => {
                let n = l.matches.len();
                let last = n.saturating_sub(1);
                let next = match ev.code {
                    KeyCode::Home => 0,
                    KeyCode::End => last,
                    KeyCode::ArrowUp => l.selected.saturating_sub(1),
                    _ => (l.selected + 1).min(last),
                };
                l.show_scrollbar(Instant::now());
                if n == 0 || next == l.selected {
                    return None;
                }
                l.selected = next;
                let s = &all()[l.row];
                if !matches!(s.kind, Kind::List(ListSource::Themes | ListSource::Fonts)) {
                    return None;
                }
                l.previewed = true;
                Some(Edit::Preview {
                    key: s.key,
                    value: l.item(next)?.to_owned(),
                    which: s.which,
                })
            }
            KeyCode::Backspace => {
                if l.query.pop().is_some() {
                    l.filter();
                }
                None
            }
            KeyCode::Enter | KeyCode::NumpadEnter => self.commit_list(),
            _ => ev
                .text
                .clone()
                .filter(|_| !ev.mods.has(Mods::CTRL | Mods::ALT))
                .and_then(|t| self.text(&t)),
        }
    }

    fn commit_list(&mut self) -> Option<Edit> {
        let l = self.closing.insert(self.list.take()?);
        let s = &all()[l.row];
        match l.item(l.selected) {
            Some(v) => Some(Edit::Set {
                key: s.key,
                value: v.to_string(),
                which: s.which,
            }),
            None => l.previewed.then_some(Edit::Revert),
        }
    }

    /// Close the list without choosing; a preview it showed is taken back.
    pub fn drop_list(&mut self) -> Option<Edit> {
        let l = self.closing.insert(self.list.take()?);
        l.previewed.then_some(Edit::Revert)
    }

    fn time_key(&mut self, ev: &KeyEvent) -> Option<Edit> {
        let t = self.time.as_mut()?;
        match ev.code {
            KeyCode::Escape => self.time = None,
            KeyCode::Backspace => {
                (if t.field == 0 {
                    &mut t.start
                } else {
                    &mut t.end
                })
                .pop();
            }
            KeyCode::Enter | KeyCode::NumpadEnter if t.field == 0 => t.field = 1,
            KeyCode::Enter | KeyCode::NumpadEnter => match (parse_hm(&t.start), parse_hm(&t.end)) {
                (Some(a), Some(b)) if a != b => {
                    let t = self.time.take()?;
                    return Some(Edit::Set {
                        key: all()[t.row].key,
                        value: format!("{}-{}", t.start, t.end),
                        which: Which::Last,
                    });
                }
                _ => t.invalid = true,
            },
            _ => {
                return ev
                    .text
                    .clone()
                    .filter(|_| !ev.mods.has(Mods::CTRL | Mods::ALT))
                    .and_then(|s| self.text(&s));
            }
        }
        None
    }

    fn text_key(&mut self, ev: &KeyEvent, _cfg: &Config) -> Option<Edit> {
        let t = self.text.as_mut()?;
        match ev.code {
            KeyCode::Escape => {
                self.text = None;
            }
            KeyCode::Backspace => {
                t.value.pop();
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let t = self.text.take()?;
                if matches!(all()[t.row].kind, Kind::Add(_)) {
                    let value = t.value.trim();
                    return (!value.is_empty()).then(|| Edit::Append {
                        key: all()[t.row].key,
                        value: value.to_owned(),
                    });
                }
                return Some(Edit::Set {
                    key: all()[t.row].key,
                    value: t.value,
                    which: all()[t.row].which,
                });
            }
            _ => {
                return ev
                    .text
                    .clone()
                    .filter(|_| !ev.mods.has(Mods::CTRL | Mods::ALT))
                    .and_then(|s| self.text(&s));
            }
        }
        None
    }

    fn open_text(&mut self, row: usize, cfg: &Config) {
        let cur = (all()[row].get)(cfg);
        self.text = Some(TextEdit { row, value: cur });
    }

    /// Typed or IME text: filters an open list, edits the focused time field or a text row.
    pub fn text(&mut self, t: &str) -> Option<Edit> {
        if let Some(l) = &mut self.list {
            let before = l.query.len();
            l.query.extend(t.chars().filter(|c| !c.is_control()));
            if before != l.query.len() {
                l.filter();
            }
        } else if let Some(e) = &mut self.time {
            let f = if e.field == 0 {
                &mut e.start
            } else {
                &mut e.end
            };
            for c in t.chars().filter(|c| c.is_ascii_digit() || *c == ':') {
                if f.len() < 5 {
                    f.push(c);
                }
            }
        } else if let Some(e) = &mut self.text {
            e.value.extend(t.chars().filter(|c| !c.is_control()));
        }
        None
    }

    pub fn click(&mut self, hit: &SettingsHit, cfg: &Config) -> Option<Edit> {
        // Dismiss on an outside press without also activating a covered control.
        if self.list.is_some() && !hit.in_list() {
            return self.drop_list();
        }
        if let Some(i) = hit.row() {
            self.focus = i;
            if !matches!(hit, SettingsHit::Time(..)) {
                self.time = None;
            }
            if !matches!(hit, SettingsHit::Row(j) if *j == i && matches!(all()[*j].kind, Kind::Text | Kind::Add(_)))
            {
                self.text = None;
            }
            if self.read_only(i) {
                return match (&self.rows[i].origin, hit) {
                    (Origin::Included { file, .. }, SettingsHit::Row(_)) => {
                        Some(Edit::OpenFile(Some(file.clone())))
                    }
                    _ => None,
                };
            }
        }
        match *hit {
            SettingsHit::Page(p) => {
                self.set_page(p);
                None
            }
            SettingsHit::Row(i) => match all()[i].kind {
                Kind::Toggle | Kind::Choice(_) => self.step(i, 1, cfg),
                Kind::List(src) => {
                    self.open_list(i, src, cfg);
                    None
                }
                Kind::QuietHours => self.quiet_switch(i, cfg),
                Kind::Text | Kind::Add(_) => {
                    self.open_text(i, cfg);
                    None
                }
                _ => None,
            },
            SettingsHit::Dec(i) => self.step(i, -1, cfg),
            SettingsHit::Inc(i) => self.step(i, 1, cfg),
            SettingsHit::Way(i, w) => self.flip_way(i, w, cfg),
            SettingsHit::Time(i, f) => {
                match &mut self.time {
                    Some(t) if t.row == i => t.field = f,
                    _ => self.open_time(i, f, cfg),
                }
                None
            }
            SettingsHit::Reset(i) if matches!(all()[i].kind, Kind::Add(_)) => None,
            SettingsHit::Reset(i) => Some(Edit::Unset { key: all()[i].key }),
            SettingsHit::ListItem(k) => {
                let list = self.list.as_mut()?;
                list.item(k)?;
                list.selected = k;
                self.commit_list()
            }
            SettingsHit::OpenFile => Some(Edit::OpenFile(None)),
            SettingsHit::DefaultTerminal => Some(Edit::DefaultTerminal),
            SettingsHit::Panel | SettingsHit::List => None,
        }
    }

    fn open_list(&mut self, row: usize, src: ListSource, cfg: &Config) {
        let choices = match src {
            ListSource::Themes => &self.sources.themes,
            ListSource::Fonts => &self.sources.fonts,
            ListSource::Profiles => &self.sources.profiles,
        }
        .clone();
        let cur = (all()[row].get)(cfg);
        let selected = choices.iter().position(|c| *c == cur).unwrap_or(0);
        self.closing = None;
        self.list_offset = 0;
        self.list = Some(ListState {
            row,
            query: String::new(),
            selected,
            current: cur,
            previewed: false,
            matches: (0..choices.len()).collect(),
            choices,
            viewport: Cell::new((0, 0)),
            wheel_acc: 0,
            scrollbar_until: None,
        });
    }

    fn open_time(&mut self, row: usize, field: u8, cfg: &Config) {
        let cur = (all()[row].get)(cfg);
        let (start, end) = cur
            .split_once('-')
            .map_or(("22:00", "07:00"), |(a, b)| (a, b));
        self.time = Some(TimeEdit {
            row,
            field,
            start: start.into(),
            end: end.into(),
            invalid: false,
        });
    }

    /// Space or a click on quiet hours: on switches it off; off opens the time fields.
    fn quiet_switch(&mut self, row: usize, cfg: &Config) -> Option<Edit> {
        if (all()[row].get)(cfg).is_empty() {
            self.open_time(row, 0, cfg);
            None
        } else {
            Some(Edit::Unset {
                key: all()[row].key,
            })
        }
    }

    fn flip_way(&mut self, row: usize, way: u8, cfg: &Config) -> Option<Edit> {
        let s = &all()[row];
        let cur = (s.get)(cfg);
        let on: Vec<&str> = NOTIFY_WAYS
            .iter()
            .enumerate()
            .filter(|&(k, w)| cur.split(',').any(|c| c == *w) != (k == usize::from(way)))
            .map(|(_, w)| *w)
            .collect();
        let value = if on.is_empty() {
            "none".to_string()
        } else {
            on.join(",")
        };
        Some(Edit::Set {
            key: s.key,
            value,
            which: s.which,
        })
    }

    /// ←/→ (or a click): step a stepper or slider within range, move a choice (wrapping), flip a toggle.
    fn step(&mut self, row: usize, by: i32, cfg: &Config) -> Option<Edit> {
        let s: &Setting = &all()[row];
        let cur = (s.get)(cfg);
        let value = match s.kind {
            Kind::Toggle => (cur != "true").to_string(),
            Kind::Choice(cs) => {
                let n = cs.len() as i32;
                let at = cs
                    .iter()
                    .position(|(v, _)| *v == cur)
                    .map_or(if by > 0 { -1 } else { 0 }, |p| p as i32);
                cs[(at + by).rem_euclid(n) as usize].0.to_string()
            }
            Kind::Stepper { min, max } => {
                let v = cur.parse::<f32>().map_or(min, |f| f.round() as i32);
                v.saturating_add(by).clamp(min, max).to_string()
            }
            Kind::Slider { min, max, step } => {
                let v = cur.parse::<f32>().unwrap_or(max);
                format!(
                    "{:.2}",
                    (((v / step).round() + by as f32) * step).clamp(min, max)
                )
            }
            _ => return None,
        };
        Some(Edit::Set {
            key: s.key,
            value,
            which: s.which,
        })
    }

    pub fn row_parts(&self, i: usize, r: Rect, cw: i32) -> RowParts {
        let has_warning = self.rows.get(i).is_some_and(|row| row.warning.is_some());
        // Keep the warning visible even when there is only space for part of the label.
        let mark = if has_warning { cw.min(r.w) } else { 0 };
        let reset_w = (2 * cw).min((r.w - mark) / 4);
        let reset = Rect {
            x: r.x + r.w - reset_w,
            w: reset_w,
            ..r
        };
        let control_w = (24 * cw).min(r.w / 2).min(r.w - mark - reset_w);
        let control = Rect {
            x: reset.x - control_w,
            w: control_w,
            ..r
        };
        let gap = cw.min(control.x - r.x - mark);
        let end = control.x - gap - mark;
        let mut value = control;
        let mut arrows = None;
        let mut dropdown = None;
        if !self.read_only(i) {
            let kind = all()[i].kind;
            let mut button = (3 * cw).min(control.h).min(control.w / 3);
            if kind == Kind::Toggle {
                // Preserve the full "○ off" label where two one-cell arrows still fit.
                button = button.min(((control.w - 5 * cw) / 2).max(cw));
            }
            let right = Rect {
                x: control.x + control.w - button,
                w: button,
                ..control
            };
            match kind {
                k if has_arrows(k) => {
                    arrows = Some((
                        Rect {
                            w: button,
                            ..control
                        },
                        right,
                    ));
                    value.x += button;
                    value.w -= 2 * button;
                }
                Kind::List(_) => {
                    dropdown = Some(right);
                    let pad = cw.min(control.w - button);
                    value.x += pad;
                    value.w -= button + pad;
                }
                _ => {}
            }
        }
        RowParts {
            label: label_rect(Rect { w: end - r.x, ..r }, cw),
            warning: has_warning.then_some(Rect {
                x: end,
                w: mark,
                ..r
            }),
            control,
            value,
            arrows,
            dropdown,
            reset,
        }
    }

    pub fn dropdown_layout(
        &self,
        list: &ListState,
        rows: &[(usize, Rect)],
        panel: Rect,
        cw: i32,
    ) -> Option<DropdownLayout> {
        let &(_, row) = rows.iter().find(|(i, _)| *i == list.row)?;
        let control = self.row_parts(list.row, row, cw).control;
        let below = (panel.y + panel.h - row.y - row.h).max(0) / row.h;
        let above = (row.y - panel.y - 8).max(0) / row.h;
        let upward = above > below;
        let capacity = LIST_SHOWN.min(above.max(below) as usize);
        if capacity == 0 || control.w == 0 {
            return None;
        }
        let count = list.matches.len();
        let shown = capacity.min(count);
        // Both opening directions display results in reading order. Follow the cursor
        // only when it escapes the viewport, including after a resize.
        let first = list
            .viewport
            .get()
            .0
            .min(count - shown)
            .min(list.selected)
            .max((list.selected + 1).saturating_sub(shown.max(1)));
        list.viewport.set((first, shown));
        let height = shown.max(1) as i32 * row.h;
        let bounds = Rect {
            y: if upward {
                row.y - height + self.list_offset
            } else {
                row.y + row.h - self.list_offset
            },
            h: height,
            ..control
        };
        let thumb = (count > shown && bounds.w >= 8).then(|| {
            let track = bounds.h - 8;
            let h = (track * shown as i32 / count as i32).clamp(6.min(track), track);
            let y = (track - h) * first as i32 / (count - shown) as i32;
            Rect {
                x: bounds.x + bounds.w - 6,
                y: bounds.y + 4 + y,
                w: 3,
                h,
            }
        });
        let inset = 2.min(bounds.w / 2);
        let gutter = if thumb.is_some() { 8 } else { inset };
        let items = (0..shown)
            .map(|i| {
                (
                    first + i,
                    Rect {
                        x: bounds.x + inset,
                        y: bounds.y + i as i32 * row.h,
                        w: (bounds.w - inset - gutter).max(0),
                        h: row.h,
                    },
                )
            })
            .collect();
        Some(DropdownLayout {
            bounds,
            upward,
            items,
            thumb,
        })
    }

    /// Fills the content area (`content`) like a page of its own: the pages on the left, the rows on
    /// the right, the footer below.
    pub fn layout(&self, content: Rect, cell: (i32, i32)) -> SettingsLayout {
        let (cw, ch) = cell;
        let row_h = ch + 10;
        let page_rows = on_page(self.page);
        // In cells, so the labels keep their room as the font grows.
        let panel = content;
        let bottom = panel.y + panel.h;
        // Leave at least three fifths of a narrow window for the controls.
        let pw = (26 * cw).min(panel.w * 2 / 5);
        let divider = Rect {
            x: panel.x + (pw - 1).max(0),
            w: pw.min(1),
            ..panel
        };
        let page_h = row_h.min(((panel.h - 8).max(0) / PAGES.len() as i32).max(ch));
        let pages: Vec<(Page, Rect)> = PAGES
            .iter()
            .enumerate()
            .map(|(k, &p)| {
                (
                    p,
                    Rect {
                        x: panel.x + 4.min(pw / 2),
                        y: panel.y + 8 + k as i32 * page_h,
                        w: (pw - 8).max(0),
                        h: page_h,
                    },
                )
            })
            .filter(|(_, r)| r.y + r.h <= bottom)
            .collect();
        // Leave up to two cells between the divider and the start of the row targets.
        let inset = (2 * cw).min((panel.w - pw) / 12);
        let rx = panel.x + pw + inset;
        let rw = (panel.w - pw - inset - 8).max(0);
        let room = (panel.h - 16) / row_h;
        let show_terminal = self.page == Page::Behaviour && room >= 3;
        let shown = ((room - 1 - i32::from(show_terminal)).max(1) as usize).min(page_rows.len());
        let at = page_rows.iter().position(|&r| r == self.focus).unwrap_or(0);
        let first = at.saturating_sub(shown - 1);
        let rows: Vec<(usize, Rect)> = page_rows[first..first + shown]
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                (
                    i,
                    Rect {
                        x: rx,
                        y: panel.y + 8 + k as i32 * row_h,
                        w: rw,
                        h: row_h,
                    },
                )
            })
            .filter(|(_, r)| r.y + r.h <= bottom)
            .collect();
        let open_file = Rect {
            x: rx,
            y: (bottom - 8 - row_h).max(panel.y),
            w: (20 * cw).min(rw),
            h: row_h.min(panel.h),
        };
        // A slim scrollbar on the right when the page is longer than the space for its rows.
        let total = page_rows.len();
        let track = Rect {
            x: panel.x + panel.w - 5,
            y: panel.y + 8,
            w: 3,
            h: (panel.h - 16).max(0),
        };
        let scrollbar = (total > shown).then(|| {
            let th = ((shown as f32 / total as f32) * track.h as f32).max(8.0) as i32;
            let room = (total - shown) as f32;
            let ty =
                track.y + ((first as f32 / room) * (track.h - th).max(0) as f32).round() as i32;
            (
                track,
                Rect {
                    y: ty,
                    h: th,
                    ..track
                },
            )
        });

        let list = self
            .list()
            .and_then(|l| self.dropdown_layout(l, &rows, panel, cw));

        // Every visible row has a hit target. Editable rows also have a reset and may have
        // separate controls. The page tabs, dropdown items and footer have their own targets.
        let extra_targets: usize = rows
            .iter()
            .filter(|&&(i, _)| !self.read_only(i))
            .map(|&(i, _)| match all()[i].kind {
                Kind::Add(_) => 0,
                kind if has_arrows(kind) || kind == Kind::QuietHours => 3,
                Kind::NotifySet => 1 + NOTIFY_WAYS.len(),
                _ => 1,
            })
            .sum();
        let list_targets = list.as_ref().map_or(0, |drop| drop.items.len() + 1);
        let mut targets = Vec::with_capacity(
            pages.len()
                + rows.len()
                + extra_targets
                + list_targets
                + 1
                + usize::from(show_terminal),
        );
        if let Some(drop) = &list {
            targets.extend(
                drop.items
                    .iter()
                    .map(|&(k, r)| (SettingsHit::ListItem(k), r)),
            );
            targets.push((SettingsHit::List, drop.bounds));
        }
        targets.extend(pages.iter().map(|&(p, r)| (SettingsHit::Page(p), r)));
        for &(i, r) in &rows {
            if !self.read_only(i) {
                let parts = self.row_parts(i, r, cw);
                let ctl = parts.control;
                if let Some((left, right)) = parts.arrows {
                    targets.push((SettingsHit::Dec(i), left));
                    targets.push((SettingsHit::Inc(i), right));
                }
                match all()[i].kind {
                    Kind::NotifySet => {
                        let ways = NOTIFY_WAYS.len() as i32;
                        let q = ctl.w / ways;
                        targets.extend((0..ways).map(|k| {
                            (
                                SettingsHit::Way(i, k as u8),
                                Rect {
                                    x: ctl.x + k * q,
                                    w: q,
                                    ..ctl
                                },
                            )
                        }));
                    }
                    Kind::QuietHours => {
                        let half = ctl.w / 2;
                        targets.push((SettingsHit::Time(i, 0), Rect { w: half, ..ctl }));
                        targets.push((
                            SettingsHit::Time(i, 1),
                            Rect {
                                x: ctl.x + half,
                                w: half,
                                ..ctl
                            },
                        ));
                    }
                    _ => {}
                }
                if !matches!(all()[i].kind, Kind::Add(_)) {
                    targets.push((SettingsHit::Reset(i), parts.reset));
                }
            }
            targets.push((SettingsHit::Row(i), r));
        }
        targets.push((SettingsHit::OpenFile, open_file));
        let default_terminal = show_terminal.then_some(Rect {
            y: open_file.y - row_h,
            w: rw,
            ..open_file
        });
        if let Some(rect) = default_terminal {
            targets.push((SettingsHit::DefaultTerminal, rect));
        }
        SettingsLayout {
            panel,
            divider,
            pages,
            rows,
            list,
            open_file,
            default_terminal,
            scrollbar,
            targets,
        }
    }

    pub fn hit(l: &SettingsLayout, x: i32, y: i32) -> Option<SettingsHit> {
        if let Some((h, _)) = l.targets.iter().find(|(_, r)| r.contains(x, y)) {
            return Some(*h);
        }
        l.panel.contains(x, y).then_some(SettingsHit::Panel)
    }
}

/// The value label. Navigation icons have their own space in `RowParts`.
pub fn control_text(s: &Setting, cur: &str, time: Option<&TimeEdit>) -> String {
    match s.kind {
        Kind::Toggle => (if cur == "true" { "● on" } else { "○ off" }).into(),
        Kind::Choice(cs) => cs
            .iter()
            .find(|(v, _)| *v == cur)
            .map_or(cur, |(_, l)| l)
            .into(),
        Kind::Stepper { .. } | Kind::Slider { .. } | Kind::Text => cur.into(),
        Kind::Add(hint) => format!("+ {hint}"),
        Kind::List(_) => if cur.is_empty() { "(default)" } else { cur }.into(),
        Kind::NotifySet => NOTIFY_WAYS
            .iter()
            .map(|w| {
                format!(
                    "{}{w}",
                    if cur.split(',').any(|c| c == *w) {
                        '■'
                    } else {
                        '□'
                    }
                )
            })
            .collect(),
        Kind::QuietHours => match time {
            Some(t) => {
                let caret = |f: u8| if t.field == f { "▏" } else { "" };
                format!(
                    "{}{} – {}{}{}",
                    t.start,
                    caret(0),
                    t.end,
                    caret(1),
                    if t.invalid { " ⚠" } else { "" }
                )
            }
            None if cur.is_empty() => "○ off".into(),
            None => cur.replace('-', " – "),
        },
    }
}
