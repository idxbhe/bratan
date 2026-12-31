//! The settings panel's rows (settings spec §2.1) as data: which key, which control, and the current
//! value as the text it would be written as. Values are interpreted only by the parser.
use crate::edit::Which;
use crate::{
    CloseOnExit, Config, CursorStyle, Dim, QuickPosition, QuickScreen, QuickSize, Rgb, RightClick,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Appearance,
    Behaviour,
    Colors,
    Window,
    Profiles,
    QuickTerminal,
    Animations,
    Agents,
}

pub const PAGES: [Page; 8] = [
    Appearance,
    Behaviour,
    Colors,
    Window,
    Profiles,
    QuickTerminal,
    Animations,
    Agents,
];

impl Page {
    pub fn label(self) -> &'static str {
        match self {
            Page::Appearance => "Appearance",
            Page::Behaviour => "Behaviour",
            Colors => "Colors",
            Window => "Window",
            Profiles => "Profiles",
            QuickTerminal => "Quick terminal",
            Animations => "Animations",
            Page::Agents => "Agents",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListSource {
    Themes,
    Fonts,
    Profiles,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Toggle,
    /// (value written, label shown)
    Choice(&'static [(&'static str, &'static str)]),
    Stepper {
        min: i32,
        max: i32,
    },
    Slider {
        min: f32,
        max: f32,
        step: f32,
    },
    List(ListSource),
    /// `agent-notify`: four toggles written as one comma list.
    NotifySet,
    /// `agent-notify-quiet`: a toggle and two HH:MM fields.
    QuietHours,
    /// A free-text value typed inline (a colour, a command, a size like `40%`).
    Text,
    Add(&'static str),
}

pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub page: Page,
    pub which: Which,
    pub kind: Kind,
    pub get: fn(&Config) -> String,
}

/// The four `agent-notify` ways, in the order they are written.
pub const NOTIFY_WAYS: [&str; 4] = ["toast", "flash", "badge", "sound"];

fn on_off(b: bool) -> String {
    b.to_string()
}

/// A colour as the config writes it.
fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

/// An optional colour (`cursor-color` and friends); empty when the key is not set.
fn opt_hex(c: Option<Rgb>) -> String {
    c.map_or_else(String::new, hex)
}

/// `40%`, `300px` or `50%,800px`.
fn quick_size_text(s: &QuickSize) -> String {
    let dim = |d: &Dim| match *d {
        Dim::Percent(p) if p.fract() == 0.0 => format!("{p:.0}%"),
        Dim::Percent(p) => format!("{p}%"),
        Dim::Px(px) => format!("{px}px"),
    };
    match &s.secondary {
        Some(b) => format!("{},{}", dim(&s.primary), dim(b)),
        None => dim(&s.primary),
    }
}

use Page::*;

const fn row(
    key: &'static str,
    label: &'static str,
    description: &'static str,
    page: Page,
    kind: Kind,
    get: fn(&Config) -> String,
) -> Setting {
    Setting {
        key,
        label,
        description,
        page,
        which: Which::Last,
        kind,
        get,
    }
}

const fn add(
    key: &'static str,
    label: &'static str,
    description: &'static str,
    page: Page,
    hint: &'static str,
) -> Setting {
    row(key, label, description, page, Kind::Add(hint), |_| {
        String::new()
    })
}

static SETTINGS: &[Setting] = &[
    row(
        "theme",
        "Theme",
        "Choose a color scheme for the terminal and window. Move through the list to preview it.",
        Appearance,
        Kind::List(ListSource::Themes),
        |c| c.theme.clone().unwrap_or_default(),
    ),
    Setting {
        key: "font-family",
        label: "Font",
        description: "Choose the first font Bratan tries when drawing terminal text.",
        page: Appearance,
        which: Which::First,
        kind: Kind::List(ListSource::Fonts),
        get: |c| c.font_family.first().cloned().unwrap_or_default(),
    },
    row(
        "font-size",
        "Font size",
        "Set the terminal text size in points. The interface keeps its own size.",
        Appearance,
        Kind::Stepper { min: 6, max: 36 },
        |c| c.font_size.to_string(),
    ),
    row(
        "ui-font-family",
        "UI font",
        "Choose the font for tabs, menus, Settings and the sidebar.",
        Appearance,
        Kind::List(ListSource::Fonts),
        |c| c.ui_families().first().cloned().unwrap_or_default(),
    ),
    row(
        "ui-font-size",
        "UI font size",
        "Set the size of interface text in points.",
        Appearance,
        Kind::Stepper { min: 8, max: 24 },
        |c| c.ui_font_size.to_string(),
    ),
    row(
        "background-opacity",
        "Background opacity",
        "Lower the opacity to see through the terminal background. A value of 1 is opaque.",
        Window,
        Kind::Slider {
            min: 0.30,
            max: 1.00,
            step: 0.05,
        },
        |c| format!("{:.2}", c.background_opacity),
    ),
    row(
        "cursor-style",
        "Cursor",
        "Choose the shape of the text cursor in the terminal.",
        Appearance,
        Kind::Choice(&[
            ("block", "block"),
            ("bar", "bar"),
            ("underline", "underline"),
            ("block_hollow", "block hollow"),
        ]),
        |c| {
            match c.cursor_style {
                CursorStyle::Block => "block",
                CursorStyle::Bar => "bar",
                CursorStyle::Underline => "underline",
                CursorStyle::BlockHollow => "block_hollow",
            }
            .into()
        },
    ),
    row(
        "cursor-style-blink",
        "Cursor blink",
        "Make the terminal cursor blink.",
        Appearance,
        Kind::Toggle,
        |c| on_off(c.cursor_style_blink),
    ),
    row(
        "animations",
        "Animations",
        "Turn interface animations on or off, or follow the Windows preference.",
        Animations,
        Kind::Choice(&[
            ("system", "Follow Windows"),
            ("true", "On"),
            ("false", "Off"),
        ]),
        |c| c.animations.map_or_else(|| "system".into(), on_off),
    ),
    row(
        "smooth-scroll",
        "Smooth scrolling",
        "Animate terminal scrollback with the mouse wheel or touchpad when animations are on.",
        Animations,
        Kind::Toggle,
        |c| on_off(c.smooth_scroll),
    ),
    row(
        "tab-transition-duration",
        "Tab fade (s)",
        "Set how long a tab fades in, in seconds. Use 0 to switch instantly.",
        Animations,
        Kind::Slider {
            min: 0.0,
            max: 0.5,
            step: 0.05,
        },
        |c| format!("{:.2}", c.tab_transition_duration),
    ),
    row(
        "window-padding-x",
        "Padding, horizontal",
        "Set the space in pixels to the left and right of terminal text.",
        Window,
        Kind::Stepper { min: 0, max: 32 },
        |c| c.window_padding_x.to_string(),
    ),
    row(
        "window-padding-y",
        "Padding, vertical",
        "Set the space in pixels above and below terminal text.",
        Window,
        Kind::Stepper { min: 0, max: 32 },
        |c| c.window_padding_y.to_string(),
    ),
    row(
        "unfocused-split-opacity",
        "Dim unfocused splits",
        "Lower the opacity to dim inactive panes. Use 1 to keep them at full brightness.",
        Appearance,
        Kind::Slider {
            min: 0.15,
            max: 1.00,
            step: 0.05,
        },
        |c| format!("{:.2}", c.unfocused_split_opacity),
    ),
    row(
        "background",
        "Background",
        "Set the terminal background color in #rrggbb format.",
        Colors,
        Kind::Text,
        |c| hex(c.background),
    ),
    row(
        "foreground",
        "Foreground",
        "Set the default terminal text color in #rrggbb format.",
        Colors,
        Kind::Text,
        |c| hex(c.foreground),
    ),
    row(
        "cursor-color",
        "Cursor color",
        "Set the color of the terminal cursor in #rrggbb format.",
        Colors,
        Kind::Text,
        |c| opt_hex(c.cursor_color),
    ),
    row(
        "cursor-text",
        "Cursor text",
        "Set the color of text under the block cursor in #rrggbb format.",
        Colors,
        Kind::Text,
        |c| opt_hex(c.cursor_text),
    ),
    row(
        "selection-background",
        "Selection background",
        "Set the highlight color behind selected text in #rrggbb format.",
        Colors,
        Kind::Text,
        |c| opt_hex(c.selection_background),
    ),
    row(
        "selection-foreground",
        "Selection foreground",
        "Set the color of selected text in #rrggbb format.",
        Colors,
        Kind::Text,
        |c| opt_hex(c.selection_foreground),
    ),
    row(
        "background-blur",
        "Background blur",
        "Choose how Windows blurs the view behind a transparent background. Set opacity below 1 to see it.",
        Window,
        Kind::Choice(&[("0", "0 · Off"), ("1", "1 · Blur"), ("2", "2 · Acrylic")]),
        |c| c.background_blur.to_string(),
    ),
    Setting {
        key: "font-feature",
        label: "Font feature",
        description: "Set an OpenType feature for the selected font, such as -liga to disable ligatures.",
        page: Appearance,
        which: Which::First,
        kind: Kind::Text,
        get: |c| c.font_feature.first().cloned().unwrap_or_default(),
    },
    row(
        "copy-on-select",
        "Copy on select",
        "Copy selected terminal text to the clipboard as soon as you finish selecting it.",
        Behaviour,
        Kind::Toggle,
        |c| on_off(c.copy_on_select),
    ),
    row(
        "paste-warning",
        "Paste Warning",
        "Ask before pasting multiple lines or potentially unsafe text into the terminal.",
        Behaviour,
        Kind::Toggle,
        |c| on_off(c.paste_warning),
    ),
    row(
        "tooltips",
        "Tooltips",
        "Show help when you pause over a setting or a window button.",
        Behaviour,
        Kind::Toggle,
        |c| on_off(c.tooltips),
    ),
    row(
        "right-click-action",
        "Right-click",
        "Choose whether right-clicking in the terminal pastes text or opens a menu.",
        Behaviour,
        Kind::Choice(&[("paste", "paste"), ("menu", "menu")]),
        |c| {
            match c.right_click_action {
                RightClick::Paste => "paste",
                RightClick::Menu => "menu",
            }
            .into()
        },
    ),
    row(
        "confirm-tab-close",
        "Confirm tab close",
        "Ask before closing a tab always, only while a program is running, or never.",
        Behaviour,
        Kind::Choice(&[
            ("always", "Always"),
            ("when-running", "When running"),
            ("never", "Never"),
        ]),
        |c| {
            match c.confirm_tab_close {
                crate::ConfirmTabClose::Always => "always",
                crate::ConfirmTabClose::WhenRunning => "when-running",
                crate::ConfirmTabClose::Never => "never",
            }
            .into()
        },
    ),
    row(
        "close-on-exit",
        "When a shell exits",
        "Choose whether to close the pane when its shell exits. A clean exit means the shell returned 0.",
        Behaviour,
        Kind::Choice(&[
            ("clean", "close if clean"),
            ("always", "always close"),
            ("never", "keep open"),
        ]),
        |c| {
            match c.close_on_exit {
                CloseOnExit::Clean => "clean",
                CloseOnExit::Always => "always",
                CloseOnExit::Never => "never",
            }
            .into()
        },
    ),
    row(
        "default-profile",
        "Default profile",
        "Choose the shell profile to start when opening a new terminal.",
        Profiles,
        Kind::List(ListSource::Profiles),
        |c| c.default_profile.clone().unwrap_or_default(),
    ),
    row(
        "scrollback-limit",
        "Scrollback",
        "Limit how much past output each terminal keeps for scrolling back.",
        Behaviour,
        Kind::Choice(&[
            ("10000000", "10 MB"),
            ("50000000", "50 MB"),
            ("100000000", "100 MB"),
            ("500000000", "500 MB"),
        ]),
        |c| c.scrollback_limit.to_string(),
    ),
    row(
        "sidebar-visible",
        "Show sidebar",
        "Keep the workspace sidebar visible. When hidden, move to the left edge to reveal it.",
        Window,
        Kind::Toggle,
        |c| on_off(c.sidebar_visible),
    ),
    row(
        "quick-terminal",
        "Quick terminal",
        "Enable the system-wide shortcut that shows and hides the quick terminal.",
        QuickTerminal,
        Kind::Toggle,
        |c| on_off(c.quick_terminal),
    ),
    row(
        "quick-terminal-position",
        "Quick terminal position",
        "Choose whether the quick terminal opens from the top or bottom of the screen.",
        QuickTerminal,
        Kind::Choice(&[("top", "Top"), ("bottom", "Bottom")]),
        |c| {
            (if c.quick_terminal_position == QuickPosition::Bottom {
                "bottom"
            } else {
                "top"
            })
            .into()
        },
    ),
    row(
        "quick-terminal-autohide",
        "Quick terminal hides on focus loss",
        "Hide the quick terminal when you switch to another window.",
        QuickTerminal,
        Kind::Toggle,
        |c| on_off(c.quick_terminal_autohide),
    ),
    row(
        "quick-terminal-screen",
        "Quick terminal screen",
        "Open the quick terminal on the main monitor or the monitor under the pointer.",
        QuickTerminal,
        Kind::Choice(&[("main", "main"), ("mouse", "under the pointer")]),
        |c| {
            match c.quick_terminal_screen {
                QuickScreen::Mouse => "mouse",
                QuickScreen::Main => "main",
            }
            .into()
        },
    ),
    row(
        "quick-terminal-size",
        "Quick terminal size",
        "Enter the height and optional width as percentages or pixels, for example 50%,800px.",
        QuickTerminal,
        Kind::Text,
        |c| quick_size_text(&c.quick_terminal_size),
    ),
    row(
        "quick-terminal-animation-duration",
        "Quick terminal slide (s)",
        "Set the slide time in seconds. Use 0 to show and hide the quick terminal instantly.",
        Animations,
        Kind::Slider {
            min: 0.0,
            max: 1.0,
            step: 0.1,
        },
        |c| format!("{:.2}", c.quick_terminal_animation_duration),
    ),
    row(
        "command",
        "Command",
        "Run this command in new terminals instead of the default profile.",
        Profiles,
        Kind::Text,
        |c| c.command.clone().unwrap_or_default(),
    ),
    row(
        "shell-integration",
        "Shell integration",
        "Let supported shells report commands and working directories to Bratan.",
        Behaviour,
        Kind::Choice(&[("detect", "on"), ("none", "off")]),
        |c| {
            (if c.shell_integration {
                "detect"
            } else {
                "none"
            })
            .into()
        },
    ),
    row(
        "windows-terminal-profiles",
        "Windows Terminal profiles",
        "Include profiles and color schemes from Windows Terminal in the profile list.",
        Profiles,
        Kind::Toggle,
        |c| on_off(c.windows_terminal_profiles),
    ),
    row(
        "profile-detect",
        "Detect shells",
        "Look for installed shells when Windows Terminal profiles are unavailable or disabled.",
        Profiles,
        Kind::Toggle,
        |c| on_off(c.profile_detect),
    ),
    row(
        "server-exit-on-last-window",
        "Stop server with the last window",
        "Stop the server and close all running shells when the last regular window closes.",
        Behaviour,
        Kind::Toggle,
        |c| on_off(c.server_exit_on_last_window),
    ),
    row(
        "image-storage-limit",
        "Inline image storage",
        "Limit the memory each pane can use to keep inline images.",
        Behaviour,
        Kind::Choice(&[
            ("104857600", "100 MB"),
            ("209715200", "200 MB"),
            ("335544320", "320 MB"),
            ("671088640", "640 MB"),
        ]),
        |c| c.image_storage_limit.to_string(),
    ),
    row(
        "tab-width",
        "Tab width",
        "Set the maximum tab width in pixels before display scaling. Tabs shrink to fit the window.",
        Window,
        Kind::Stepper {
            min: crate::MIN_TAB_WIDTH as i32,
            max: crate::MAX_TAB_WIDTH as i32,
        },
        |c| c.tab_width.to_string(),
    ),
    row(
        "tab-profile-icons",
        "Tab profile icons",
        "Show the focused pane’s profile icon on each tab. Unread notifications still show a bell when this is off.",
        Window,
        Kind::Toggle,
        |c| on_off(c.tab_profile_icons),
    ),
    row(
        "sidebar-width",
        "Sidebar width",
        "Set the width of the workspace sidebar in character cells.",
        Window,
        Kind::Stepper { min: 10, max: 60 },
        |c| c.sidebar_width.to_string(),
    ),
    row(
        "agent-notify",
        "Notify by",
        "Choose how agents and terminal programs get your attention. Sound plays with toast notifications.",
        Agents,
        Kind::NotifySet,
        |c| {
            let n = c.agent_notify;
            let on: Vec<&str> = NOTIFY_WAYS
                .into_iter()
                .zip([n.toast, n.flash, n.badge, n.sound])
                .filter(|(_, b)| *b)
                .map(|(w, _)| w)
                .collect();
            if on.is_empty() {
                "none".into()
            } else {
                on.join(",")
            }
        },
    ),
    row(
        "agent-notify-when",
        "Notify",
        "Allow agents and terminal programs to notify you while their pane is visible in the active window.",
        Agents,
        Kind::Choice(&[("unfocused", "when unfocused"), ("always", "always")]),
        |c| {
            (if c.agent_notify.when_always {
                "always"
            } else {
                "unfocused"
            })
            .into()
        },
    ),
    row(
        "agent-notify-quiet",
        "Quiet hours",
        "Mute agent and terminal alerts except for taskbar badges between two local times. The interval can cross midnight.",
        Agents,
        Kind::QuietHours,
        |c| {
            c.agent_notify.quiet.map_or_else(String::new, |(a, b)| {
                format!("{:02}:{:02}-{:02}:{:02}", a / 60, a % 60, b / 60, b % 60)
            })
        },
    ),
    row(
        "agent-tab-pulse",
        "Pulse tabs that need me",
        "Gently pulse the tab of an agent that needs your attention.",
        Animations,
        Kind::Toggle,
        |c| on_off(c.agent_tab_pulse),
    ),
    add(
        "palette",
        "Set palette color",
        "Assign a color to a terminal palette index from 0 to 255, for example 2=#65c466.",
        Colors,
        "index=#rrggbb",
    ),
    add(
        "keybind",
        "Add shortcut",
        "Bind a key combination to an action, for example ctrl+shift+t=new_tab.",
        Behaviour,
        "keys=action",
    ),
    add(
        "workspace",
        "Add workspace",
        "Create a named workspace with a starting directory.",
        Behaviour,
        "name:directory",
    ),
    add(
        "agent-detect",
        "Add agent matcher",
        "Recognize an agent by matching its process against a regular expression.",
        Agents,
        "name:regex",
    ),
    add(
        "profile",
        "Add or update profile",
        "Give a launch command a profile name. Reuse a name to update that profile.",
        Profiles,
        "name:command",
    ),
    add(
        "profile-dir",
        "Profile directory",
        "Choose the folder where new terminals using this profile start.",
        Profiles,
        "name:directory",
    ),
    add(
        "profile-theme",
        "Profile theme",
        "Override the color scheme for this profile.",
        Profiles,
        "name:theme",
    ),
    add(
        "profile-icon",
        "Profile icon",
        "Choose an emoji, a glyph or a PNG file for this profile.",
        Profiles,
        "name:icon",
    ),
    add(
        "profile-font",
        "Profile font",
        "Override the terminal font for this profile. Separate fallback fonts with commas.",
        Profiles,
        "name:font",
    ),
    add(
        "profile-font-size",
        "Profile font size",
        "Set the terminal text size for this profile in points, from 4 to 72.",
        Profiles,
        "name:size",
    ),
    add(
        "profile-padding",
        "Profile padding",
        "Set the padding for this profile in pixels. Enter one value or a horizontal and vertical pair, such as 8,4.",
        Profiles,
        "name:padding",
    ),
    add(
        "profile-opacity",
        "Profile opacity",
        "Set the background opacity for this profile from 0 (transparent) to 1 (opaque).",
        Profiles,
        "name:opacity",
    ),
];

pub fn all() -> &'static [Setting] {
    SETTINGS
}

/// Indexes into `all()` of the rows on page `p`.
pub fn on_page(p: Page) -> Vec<usize> {
    (0..SETTINGS.len())
        .filter(|&i| SETTINGS[i].page == p)
        .collect()
}
