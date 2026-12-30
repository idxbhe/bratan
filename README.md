<!-- LOGO -->
<h1>
<p align="center">
  <img src="assets/icon/bratan-256.png" alt="Bratan" width="128">
  <br>Bratan
</h1>
  <p align="center">
    A fast, native Windows terminal built on <code>libghostty-vt</code>.
    <br />
    Tabs, splits and workspaces, with shells that outlive the window and agents that ask for you.
    <br />
    <a href="https://idxbhe.github.io/xraith/">Website</a>
    ·
    <a href="#about">About</a>
    ·
    <a href="https://github.com/idxbhe/xraith/releases/latest">Download</a>
    ·
    <a href="#documentation">Documentation</a>
    ·
    <a href="#building">Building</a>
  </p>
</p>

## About

Bratan is a terminal emulator for Windows 10 1809+ and Windows 11 (x64).
It pairs Ghostty's terminal core, [`libghostty-vt`](https://docs.rs/libghostty-vt),
with a window written in Rust on raw Win32, Direct3D 11 and DirectWrite.
Bratan aims to replace Windows Terminal as a daily driver: as fast as
Alacritty, as faithful as Ghostty, and native to Windows.

- **Sessions that survive the window.** A background server owns every shell.
  Close the window, open it again, and your shells and screens are still there.
  Scrollback is kept across a server restart too.
- **Workspaces, tabs and splits.** Each workspace groups its own tabs. Panes
  split in any direction. The layout comes back after a restart.
- **Coding agents that get your attention.** Bratan recognises Claude Code,
  Codex, Gemini CLI, Aider, OpenCode, Copilot CLI, cursor-agent, Amp, Goose,
  pi and oh-my-pi. Paste a screenshot into one and it gets the image's path.
  Each one gets an icon on its tab. When an agent in a hidden tab needs you,
  Bratan shows a toast, flashes the taskbar and badges the tab within a second.
- **Inline images.** Photos and screenshots render in the terminal through the
  Kitty graphics protocol (`kitten icat`, `chafa`, `yazi`, and agents that show
  screenshots).
- **Always fast.** Keystrokes are written before output is parsed, frames only
  re-shape what changed, and memory stays bounded. Typing stays quick after
  millions of lines of output, even while another pane floods. Measured: a key's
  echo is ready in 0.4 ms (median) and output runs at 188 MB/s; see
  [benchmarks](docs/benchmarks.md) and `scripts\bench.ps1`.
- **Ghostty-style config.** Same file syntax and key names, the whole Ghostty
  theme set, keybind sequences, and hot reload.

## Download

Download **Bratan-Setup-&lt;version&gt;-x64.exe** from the
[latest release](https://github.com/idxbhe/xraith/releases/latest). Setup installs
for your Windows account in `%LOCALAPPDATA%\Programs\Bratan` without elevation.
It adds a Start Menu shortcut for notifications. Leave **Add Bratan, bratan-cli
and br to my PATH** checked to use those commands in a new terminal.

For a portable copy, extract the entire ZIP and run `bratan.exe` directly.
Keep the themes and ConPTY files next to it. The portable copy uses the same
Windows profile for settings and sessions. To install from the extracted ZIP
instead, run `.\install.ps1`. The PowerShell bootstrap also supports this workflow.

```powershell
irm https://idxbhe.github.io/xraith/install.ps1 | iex
```

Finish running commands before updating. Use `bratan-cli update`, or close Bratan,
run `bratan-cli ctl server-stop` from another terminal and run Setup again in the
same folder. The next launch restores saved tabs and history with fresh shells.
Remove the installed copy from **Windows Settings → Apps**. Settings and saved
sessions in `%APPDATA%\bratan` and `%LOCALAPPDATA%\bratan` survive removal.
For a ZIP script installation, `.\uninstall.ps1` also works.

Setup and the portable ZIP include `make-default-term.ps1` beside `bratan.exe`
for manual per-user COM registration. Setup leaves the script for you to run.
The script alone does not add Bratan to the Windows terminal picker or change
your default terminal.

No MSIX is required. Setup offers optional registration when it finds a compatible,
trusted `Bratan.Terminal.msix` beside it. Registration starts unchecked. Choose
the default separately in Windows and switch away from Bratan before removing it.
See [Windows terminal integration](docs/windows-default-terminal.md).

## Documentation

### Moving from Wraith

Finish any important work and stop the old server with the **old installation's**
`wr.exe ctl server-stop` before opening Bratan for the first time. This saves the
latest layout and scrollback. Bratan starts fresh shells in the saved panes.
Running processes and unsaved shell state cannot be transferred.

- The first launch, `bratan-cli config check` or `bratan-cli import-wt` copies
  missing files from `%APPDATA%\wraith` into `%APPDATA%\bratan` once. This includes
  profiles, relative includes and custom themes. Existing Bratan files win.
  Check absolute paths in your config before removing the old installation.
- Bratan copies window placement and imports the last saved layout and pane
  history from `%LOCALAPPDATA%\wraith` into `%LOCALAPPDATA%\bratan`. Normal and
  elevated sessions (`admin\`) migrate independently. An existing session or
  an explicit `BRATAN_LAYOUT_PATH` skips session import. The originals stay in place.
- Bratan uses its own server pipe and `BRATAN_*` environment variables. Its
  `br.exe` alias accepts the same commands as `bratan-cli.exe`. Change scripts
  that called Bratan as `wr` to use `br` and re-run `bratan-cli install-hooks`
  for each harness that still calls `wr.exe`.

### Configuration

Bratan reads `%APPDATA%\bratan\config`, written in Ghostty's syntax:

```ini
font-family = Cascadia Mono
font-size = 13
theme = Catppuccin Mocha
background-opacity = 0.95
keybind = ctrl+a>c=new_tab
workspace = api:C:\src\api
agent-tab-pulse = true
```

Saving the file applies it at once. A bad line keeps its default and shows a
toast naming the file and line. `bratan-cli config check` reports every error and
exits 1 if there are any.

A `theme` (or `background`/`foreground`/`palette` lines) in the config beats a colour scheme a
profile only inherited from Windows Terminal's `defaults`; `profile-theme` lines still win. The same
holds for `font-family` and `font-size`, which beat a font only inherited from Windows Terminal.
`font-size` is the terminal's font; `ui-font-size` (default 12) is the chrome's text (tab bar,
menus, palette, settings, sidebar), so the window's furniture keeps its size when the terminal font
changes.
In **Settings → Window**, set **Background blur** to `0` (off), `1` (Windows blur) or
`2` (Acrylic with a subtle dark tint). These are backdrop modes, not pixel radii.
Use `background-opacity` below 1. Existing `background-blur = true` and `false` map to 1 and 0.

Under **Settings → Window**, **Tab width** sets the maximum width before display scaling.
The default is `tab-width = 200`. Values are limited to 80–400 pixels. Tabs shrink
to 120 pixels, or to your configured maximum if it is smaller. When more tabs
are open than fit, use the mouse wheel over the tab bar to scroll horizontally.
Opening or selecting a tab brings it into view.
**Tab profile icons** shows the focused pane’s profile in both the tab bar
and the workspace sidebar. Set `tab-profile-icons = false` to hide these icons.

In the sidebar, each folder shows a workspace and its tab count. The colored
marker follows the active tab. A dot replaces the count when an agent needs
attention. Click an entry under **Agents** to jump to its pane.

Right-click a terminal tab to rename, duplicate, split or close it, even when another
tab is active. **Duplicate Tab** opens a fresh session using the focused pane’s
profile and working directory when available. **Split Tab** divides that pane
along its longer side and keeps the current tab selected.

A bell marks a tab with an unread terminal or agent notification. Repeated notifications
share one bell, even with profile icons off. Opening the tab in the foreground clears
the bell for all its splits. An agent waiting for a reply can still show its attention dot.

Programs can request a Windows notification with OSC 9 (message) or OSC 777
(title and message), even in a shell without a coding agent. A plain terminal
bell only marks the tab in that case. **Settings → Agents** controls both
desktop notifications and agent alerts, including quiet hours. By default,
Bratan shows a toast when the pane is hidden or the window is in the background.
Set `agent-notify-when = always` to include the visible pane.

To test in PowerShell, run this and switch to another window within three seconds.

```powershell
Start-Sleep -Seconds 3
[Console]::Write("$([char]27)]9;Bratan notification test$([char]7)")
```

By default the server keeps your shells after the last window closes.
`server-exit-on-last-window = true` stops the server (and closes every shell)
when its last normal window closes; the quick terminal does not count as one.

`Ctrl+,` (or the gear in the tab bar) opens Settings. The workspace sidebar
stays hidden while Settings is selected and returns to its previous state
when you switch back to a terminal. Click a category or use Tab and Shift+Tab
to move between Appearance, Behaviour, Colors, Window, Profiles, Quick terminal,
Animations and Agents. Use ↑ and ↓ to select a row. Click either arrow or the
value of an On/Off control to toggle it, or press ←, → or Space.

Rows marked `+` append a single entry without removing other entries.
Type or paste the value shown by the hint and press Enter.
Use Open config to edit or remove individual entries.

Rest the pointer on a setting or a window button for 800 ms to see its tooltip.
Turn off **Behaviour → Tooltips** or set `tooltips = false` to hide them everywhere.
Warning marks and links to included files remain visible.

**Behaviour → Paste Warning** is on by default. When a keyboard or right-click
paste contains line breaks or the end of a bracketed paste, Bratan shows the
line count and a short preview. **Paste** sends the full text once to the pane
where you started the paste. **Cancel**, Esc and closing the dialog discard it.
Cancel is selected initially. Use Tab or the arrow keys to select a button and
Enter to activate it. Turn the setting off (`paste-warning = false`) to paste
immediately. Bratan remembers the setting across restarts.

Under **Animations**, choose **Follow Windows**, **On**, or **Off**.
The corresponding config values are `animations = system`, `animations = true`, and `animations = false`.
Set `tab-transition-duration` to 0–0.5 seconds (default 0.15) to adjust the terminal
fade when switching tabs. Zero disables this fade without disabling other motion.

**Behaviour → Confirm tab close** defaults to `confirm-tab-close = when-running`.
Bratan checks every split for live child processes, directly launched programs and
commands reported by shell integration. Idle shells and finished programs close
without asking. Use `always` or `never` to override this. In-shell commands without
prompt integration and processes inside WSL may not be visible to Windows.

### Windows Terminal profiles

If Windows Terminal is installed, Bratan lists its profiles, in the same order
and with their colour schemes. Right-clicking the `+` button (or
`Ctrl+Shift+Space`) opens them, and `Ctrl+Shift+1…9` opens the first nine
directly. Alt+click splits the current pane instead of opening a tab. Profiles
only Windows Terminal can start, such as Azure Cloud Shell, are left out.

The new-tab menu, Settings → Profiles → Default profile and the command
palette share the same icons. Use `profile-icon` to override a Windows Terminal
icon with an emoji, a glyph or a PNG file. For example, this gives a custom
SSH profile its own image.

```
profile = Lab:ssh.exe lab
profile-icon = Lab:C:\Icons\lab.png
```

Bratan fits the image to the row without stretching it. If the image is
missing, unreadable, larger than 1 MiB or over 1024 pixels on either side,
Bratan uses the launch command and profile name to choose a
[bundled icon](assets/profile-icons/README.md). WSL uses the distribution
icon when available. Other unrecognised profiles get a coloured initial.
Reload the config after replacing an image at the same path.

To stop depending on Windows Terminal, run `bratan-cli import-wt` (or "Import Windows
Terminal profiles" in the palette). It copies the profiles into your config as
`profile`, `profile-dir`, `profile-theme` and `profile-icon` lines, and saves
schemes that only Windows Terminal has to `%APPDATA%\bratan\themes`. Set
`windows-terminal-profiles = false` to ignore Windows Terminal without importing.

### Quick terminal

``Win+` `` slides a terminal down from the top of the screen, from any app, and
the same key hides it again. It has its own workspace, so its shells keep
running while it is hidden. It hides when you click elsewhere, and closing it
only hides it. It is ready after Bratan has been started once in your session.

The keys are Ghostty's:

| Key | Default | Values |
| --- | --- | --- |
| `quick-terminal` (Bratan only; also in Settings) | `true` | `false` turns the quick terminal off |
| `keybind = global:<key>=toggle_quick_terminal` | `global:super+backquote=toggle_quick_terminal` | Any key; `global:super+backquote=unbind` turns it off |
| `quick-terminal-position` | `top` | `top`, `bottom` |
| `quick-terminal-size` | `40%` | `40%`, `300px`, or `50%,800px` (height, then width) |
| `quick-terminal-screen` | `main` | `main`, `mouse` (the monitor under the pointer) |
| `quick-terminal-autohide` | `true` | `true`, `false` |
| `quick-terminal-animation-duration` | `0.2` | Seconds, `0` to `1` |

Only one app can hold a global key. If another one already has it (Windows
Terminal takes ``Win+` `` while it runs), Bratan says so in a notification;
set another key and it is picked up on save.

### Keys

| Keys | Action |
| --- | --- |
| `Ctrl+Shift+T` / `Ctrl+Shift+W` | New tab / close pane |
| `Ctrl+Shift+Space` | Profile menu (also right-click `+`) |
| `Ctrl+Shift+1…9` | New tab with that profile |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Alt+Shift+Plus` / `Alt+Shift+Minus` | Split right / split down |
| `Alt+Arrow` | Move focus between panes |
| `Ctrl+Shift+P` | Command palette (every action, with its key) |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+O` | Workspace picker |
| `Ctrl+Shift+F` | Find in scrollback |
| `Ctrl+Shift+B` | Show or hide the sidebar |
| `Ctrl+Shift+N` | New window |
| `Ctrl+Shift+F12` | Frame-time and key-to-echo overlay |

### Coding agents

Bratan spots agents on its own by their process and terminal signals. Hooks
make detection exact. These commands show the change, ask before writing, and
keep a backup:

```powershell
bratan-cli install-hooks claude    # Claude Code (~/.claude/settings.json)
bratan-cli install-hooks codex     # Codex CLI (~/.codex/config.toml)
```

Any other tool or script can report its state with
`bratan-cli hook generic --state working|ask|turn-end|idle|detached`.

### The `bratan-cli` command

| Command | Does |
| --- | --- |
| `bratan-cli ctl list` | List panes with their workspace, state and title |
| `bratan-cli ctl send-text <pane> <text>` | Type into a pane |
| `bratan-cli ctl kill <pane>` / `bratan-cli ctl server-stop` | Close a pane / stop the server and its shells |
| `bratan-cli events --json` | Stream workspace, pane and agent changes as JSON lines |
| `bratan-cli config check [path]` | Check a config file |
| `bratan-cli update` | Install the latest GitHub release, restarting Bratan with your tabs and history (shells restart) |
| `bratan-cli import-wt` | Copy Windows Terminal's profiles and schemes into your config |

See the [original terminal design](docs/superpowers/specs/2026-11-01-wraith-terminal-design.md)
and the [Windows default terminal integration notes](docs/windows-default-terminal.md).

## Building

For a Windows x64 release, open **Actions → Release → Run workflow** on GitHub.
Leave the publish checkbox clear to download the ZIP and installer from the run.
Select it to [publish a GitHub Release](docs/packaging.md#publishing) from the
selected commit. GitHub runs the tests, compiles Bratan and packages both files.

### Local development

Bratan needs Rust stable with the MSVC toolchain, the x64 Windows SDK including MIDL, and Zig 0.17.x (which builds
the vendored `libghostty-vt`; `scripts\check-zig.ps1` checks the version).

```powershell
cargo build                # target\debug\bratan.exe, bratan-cli.exe and br.exe
cargo test --workspace --no-fail-fast -- --test-threads=1
scripts\dist.ps1 -Profile debug              # portable ZIP only
scripts\build-installer.ps1 -Profile debug   # ZIP and Setup, requires Inno Setup 7
```

See [Packaging and release checks](docs/packaging.md) for output paths and
the installation smoke test.

### Choosing a test suite

Run `.\scripts\test.ps1` in PowerShell for a quick check during UI work.
The script uses the existing debug build, runs tests sequentially, and stops
on a failed Cargo invocation. Use the same Rust and Zig environment as for
the build.

| Command | Coverage |
| --- | --- |
| `.\scripts\test.ps1 Quick` (default) | Client tab layout, view, motion, new tab menu, clipboard helpers, client and configuration settings |
| `.\scripts\test.ps1 Tabs` | Client tab suites, protocol and server models |
| `.\scripts\test.ps1 Settings` | Client settings and view, configuration settings, edits and parsing |
| `.\scripts\test.ps1 Paste` | Client clipboard helpers and paste tests using a real server pane |
| `.\scripts\test.ps1 Functional` | Workspace except the four latency tests |
| `.\scripts\test.ps1 Performance` | UI frame hold, input under load with and without search, and remote round trip |
| `.\scripts\test.ps1 Full` | All default workspace tests, including latency checks |

CI and the Release workflow run the full workspace tests automatically.
Run **Performance** on an idle machine with `CI` unset to apply
local thresholds. The four timing tests also check frame delivery and input
handling, so include them when changing those paths. Five WSL tests and two
Windows COM handoff tests require separate environments and remain ignored
by default. Installer and registration checks are separate PowerShell scripts.

## Roadmap and Status

Bratan is the author's daily driver and is still young.

|  #  | Milestone                                                              | Status |
| :-: | ---------------------------------------------------------------------- | :----: |
|  0  | `libghostty-vt` on Windows; ConPTY passes Kitty graphics and OSC intact |   ✅   |
|  1  | One-pane terminal: renderer, input and IME, selection, config, themes  |   ✅   |
|  2  | Server and client: shells survive the window                           |   ✅   |
|  3  | Workspaces, tabs, splits, sidebar, palette, layouts, inline images     |   ✅   |
|  4  | Coding-agent awareness: hooks, detection, toasts, taskbar              |   ✅   |
|  5  | Scrollback search and persistence, packaging                           |   ✅   |
|  6  | Hover feedback and motion polish                                       |   ✅   |
|  7  | `bratan-cli events`, `bratan-cli config check`, right-click menu, inline IME           |   ✅   |
|  –  | Settings GUI, `bratan-cli update`                                              |   ✅   |
|  –  | Windows Terminal profiles and the new-tab menu                         |   ✅   |
|  –  | Per-profile font, size, padding and opacity; real transparency         |   ✅   |
|  –  | Quick terminal: a drop-down window on a global hotkey                  |   ✅   |
|  –  | Auto-update, ARM64                                                     |   ❌   |
