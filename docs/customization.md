# Customize Bratan

Press `Ctrl+,` to open Settings. Use `Tab` and `Shift+Tab` to move between
categories, the up and down arrows to select a row, and `Space` to toggle a
switch. Hover over a setting to see what it does.

Choose **Open config file** to edit `%APPDATA%\bratan\config`. It uses
Ghostty-style `key = value` lines. Bratan reloads the file on save. Run
`br config check` to find errors or `br config check .\my-config` to check
a separate file. Press `Ctrl+Shift+,` to reload manually.

## Profiles

Open the profile menu with `Ctrl+Shift+Space`. Bratan reads compatible
Windows Terminal profiles in their original order. Profiles that only Windows
Terminal can start, such as Azure Cloud Shell, are left out.

To keep your own copy, run `br import-wt`. This adds profile definitions to
Bratan's config and saves additional color schemes in `%APPDATA%\bratan\themes`.
To stop reading Windows Terminal profiles, turn off **Profiles → Windows
Terminal profiles**. **Detect shells** looks for installed shells when Windows
Terminal profiles are disabled or unavailable.

You can also define a profile yourself. This example opens an SSH connection
using an existing SSH host named `lab`. Replace `lab` with your host name.

```ini
profile = Lab:ssh.exe lab
profile-theme = Lab:Catppuccin Mocha
profile-font-size = Lab:14
profile-padding = Lab:8,4
profile-opacity = Lab:0.95
```

Use the same profile name before the colon in each override. A profile can
also have a starting folder (`profile-dir`), font (`profile-font`) or icon
(`profile-icon`). For a custom PNG, use a line like
`profile-icon = Lab:C:\Icons\lab.png`. Keep it within 1024 × 1024 pixels
and 1 MiB. Reload the config after replacing an image at the same path.

Bratan uses your global theme and font settings in preference to defaults
inherited from Windows Terminal. Explicit per-profile settings take priority.

## Workspaces and shortcuts

Add a project to the workspace picker with a name, a folder and an optional
layout. Replace the example path with a folder on your computer, then press
`Ctrl+Shift+O` and select **website**.

```ini
workspace = website:C:\Projects\website:cols
```

Choose `single` for one pane, `cols` for side-by-side panes, `rows` for stacked
panes or `grid` for a grid. You can also use the command palette to move a tab
to another workspace.

For a two-step shortcut, separate the keys with `>`. This example makes
`Ctrl+A` followed by `C` open a tab. It takes over `Ctrl+A` as a prefix, so
choose another combination if your shell uses it.

```ini
keybind = ctrl+a>c=new_tab
```

## Quick terminal

If another app uses **Win + backtick**, assign a different shortcut.
This example uses `Ctrl+Alt+T` and opens the terminal on the monitor under
the pointer.

```ini
keybind = global:ctrl+alt+t=toggle_quick_terminal
quick-terminal-screen = mouse
quick-terminal-size = 50%,800px
```

| Setting | Default | Options |
| --- | --- | --- |
| `quick-terminal` | `true` | Set to `false` to disable it. |
| `quick-terminal-position` | `top` | `top` or `bottom` |
| `quick-terminal-size` | `40%` | Height and optional width in percentages or pixels |
| `quick-terminal-screen` | `main` | `main` or `mouse` |
| `quick-terminal-autohide` | `true` | Set to `false` to keep it visible when switching apps. |
| `quick-terminal-animation-duration` | `0.2` | Seconds from `0` to `1` |

## Appearance and tabs

- **Appearance** sets terminal and interface text sizes separately. Use
  `font-size` for terminal text and `ui-font-size` for tabs, menus and the sidebar.
- **Window → Background blur** supports `0` (off), `1` (Windows blur) and
  `2` (Acrylic). Lower `background-opacity` below `1` to see the effect.
- **Window → Tab width** sets a maximum of 80–400 pixels before display
  scaling. The default is 200. Scroll the mouse wheel over the tab bar to
  reach tabs that no longer fit.
- **Window → Tab profile icons** shows the focused pane's profile on each
  tab and in the sidebar. Turning it off keeps notification bells visible.
- **Animations** can follow Windows or stay on or off. Set
  `tab-transition-duration = 0` to disable just the tab fade.
- **Animations → Smooth scrolling** eases wheel and touchpad steps through
  terminal history. It defaults to on when animations are enabled. Set
  `smooth-scroll = false` to move immediately. Programs that handle their own
  mouse input keep their own scrolling behavior.

**Duplicate Tab** starts a fresh shell with the focused pane's profile and,
when available, its working directory. **Split Tab** divides the focused
pane along its longer side.

## Paste and close confirmations

Under **Behaviour**, choose whether right-click pastes text or opens a menu.
**Paste Warning** shows the line count and a preview for multiline pastes.
Press `Esc` to cancel or choose **Paste** to send all of the text.

**Confirm tab close** defaults to `when-running`. Bratan checks every split
for running programs. Some commands inside a shell or WSL may be invisible
to Windows. Set `confirm-tab-close = always` to ask every time or `never`
to skip confirmation.

## Agent notifications

Bratan recognizes Claude Code, Codex, Gemini CLI, Aider, OpenCode, Copilot CLI,
Cursor Agent, Amp, Goose, pi and oh-my-pi. Detection works without hooks.
[Optional hooks](../README.md#coding-agents) give Claude Code and Codex a
direct way to report when they need input or finish a turn.

In **Settings → Agents**, use **Notify by** to choose desktop notifications,
taskbar flashes, badges and sound. Change **Notify** to **always** to include
the pane you're looking at. Quiet hours can span midnight.

```ini
agent-notify = toast,flash,badge
agent-notify-when = unfocused
agent-notify-quiet = 22:00-08:30
```

Opening a tab in the foreground clears its unread bell across all splits.
An agent still waiting for a reply keeps its attention dot. Terminal programs
can also request desktop notifications through OSC 9 or OSC 777.

## Command-line tools

`br` and `bratan-cli` accept the same commands. Use `br ctl list` to find
the pane ID before sending text or closing a pane.

| Command | Purpose |
| --- | --- |
| `br --version` | Show the installed CLI version. |
| `br ctl list` | Show pane IDs, attachment status, workspace and title. |
| `br ctl send-text <pane> <text>` | Type text into a pane. |
| `br ctl kill <pane>` | Close the pane and end its running programs. |
| `br ctl server-stop` | Save the session and stop all shells. |
| `br events --json` | Stream workspace, pane and agent events as JSON lines. |
| `br config check [path]` | Report config errors by file and line. |
| `br import-wt` | Copy Windows Terminal profiles and schemes into Bratan. |

[Back to the Bratan guide](../README.md)
