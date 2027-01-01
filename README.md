<p align="center">
  <img src="assets/icon/bratan-256.png" alt="" width="104">
</p>

<h1 align="center">Bratan</h1>

<p align="center">
  A Windows terminal that keeps your shells running when you close the window.
</p>

<p align="center">
  <a href="#install-on-windows">Install</a> ·
  <a href="#get-started">Get started</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#settings">Settings</a> ·
  <a href="#troubleshooting">Troubleshooting</a>
</p>

Use PowerShell, Command Prompt, Git Bash and WSL side by side. Give each project
a workspace, split a tab to watch a command while you work, and jump back to a
coding agent when it needs your input. Tools such as `kitten icat` can display
images directly in a pane using the Kitty graphics protocol.

Bratan is a fork of [Wraith](https://github.com/tigwyk/wraith). Thank you
to tigwyk and the Wraith contributors for building the original terminal.

## Install on Windows

Bratan runs on **Windows 10 version 1809 or later and Windows 11, x64**.
If you used Wraith, read [Moving from Wraith](#moving-from-wraith) before
opening Bratan for the first time.

Open [GitHub Releases](https://github.com/idxbhe/bratan/releases) and look
under **Assets** for the latest Bratan build.

| Choose | Download | What to do |
| --- | --- | --- |
| **Setup** (recommended) | `Bratan-Setup-<version>-x64.exe` | Run the installer, then open **Bratan** from Start. No administrator access is required. |
| **Portable** | `bratan-<version>-x64.zip` | Extract the entire ZIP and run `bratan.exe`. Keep the other files and folders beside it. |

If neither file is listed, there is no packaged Windows build for that
version. GitHub's **Source code** archives don't contain the app.

Leave **Add Bratan, bratan-cli and br to my PATH** checked in Setup to use
the `br` commands below in a new terminal. With the portable copy, open
PowerShell in the extracted folder and use `.\br.exe` in place of `br`.

## Get started

1. **Choose a shell.** Right-click the **+** button or press `Ctrl+Shift+Space`.
   Bratan lists compatible Windows Terminal profiles and can detect installed
   shells. Pick a profile to open a new tab.
2. **Work side by side.** Press `Alt+Shift+Plus` to split right or
   `Alt+Shift+Minus` to split down. To open a different shell in a split,
   hold `Alt` while clicking its profile in the menu.
3. **Group tabs by project.** Click **New workspace** in the sidebar.
   Use `Ctrl+Shift+O` to switch workspaces. Right-click a tab to rename,
   duplicate, split or close it.
4. **Find a command.** Press `Ctrl+Shift+P` and type part of an action's
   name. The command palette shows its current shortcut.

### What happens when you close Bratan?

| Action | What happens |
| --- | --- |
| Close the window | By default, your shells and commands keep running in the background. Reopen Bratan to reconnect. |
| Close a pane or tab | The shells in that pane or tab stop. Bratan asks for confirmation when it detects running programs in a tab. |
| Stop the server or update Bratan | Running processes end. Bratan restores the saved layout and scrollback with fresh shells on the next launch. |

To end all shells when you close the last regular window, turn on
**Settings → Behaviour → Stop server with the last window**.

### Quick terminal

After signing in to Windows, start Bratan once. Press <kbd>Win</kbd> +
<kbd>&#96;</kbd> (backtick) from any app to show a drop-down terminal.
Press the shortcut again or click elsewhere to hide it. Its shells stay
open in a separate workspace. Change its position, size and monitor in
**Settings → Quick terminal**.

## Keyboard shortcuts

| Action | Default shortcut |
| --- | --- |
| Open Settings | `Ctrl+,` |
| Open the command palette | `Ctrl+Shift+P` |
| Open a new tab or window | `Ctrl+Shift+T` or `Ctrl+Shift+N` |
| Open the profile menu | `Ctrl+Shift+Space` |
| Open one of the first nine profiles | `Ctrl+Shift+1` through `Ctrl+Shift+9` |
| Switch to the next or previous tab | `Ctrl+Tab` or `Ctrl+Shift+Tab` |
| Split right or down | `Alt+Shift+Plus` or `Alt+Shift+Minus` |
| Move between panes | `Alt+Arrow` |
| Close the active pane | `Ctrl+Shift+W` |
| Switch workspaces | `Ctrl+Shift+O` |
| Show or hide the sidebar | `Ctrl+Shift+B` |
| Search terminal history | `Ctrl+Shift+F` |
| Copy or paste | `Ctrl+Shift+C` or `Ctrl+Shift+V` |
| Increase, decrease or reset text size | `Ctrl+=`, `Ctrl+-` or `Ctrl+0` |

To select more than one screen of text, hold the left mouse button and turn
the wheel, or drag past the top or bottom of the pane to scroll automatically.
If the program handles mouse input, hold `Shift` when you start dragging.

## Settings

Press `Ctrl+,` or click the gear in the tab bar.

- **Appearance** lets you preview themes and set separate text sizes for the
  terminal and the interface.
- **Profiles → Default profile** selects the shell for new tabs. To keep a
  copy of your Windows Terminal profiles and color schemes, run `br import-wt`.
- **Behaviour** controls copy on select, right-click pasting and close
  confirmations. **Paste Warning** previews multiline text before sending it.
- **Window** controls tab width, transparency and blur. Set background
  opacity below 1 to see the blur.

Prefer a text file? Click **Open config file** in Settings to edit
`%APPDATA%\bratan\config`. Bratan reloads it when you save. This example
changes the theme, increases the font size and enables automatic copying
when you select text.

```ini
theme = Catppuccin Mocha
font-size = 13
copy-on-select = true
```

See the [customization guide](docs/customization.md) for profile overrides,
keyboard shortcuts, workspace layouts and notification settings.

## Coding agents

Start Claude Code, Codex, Gemini CLI, Aider, OpenCode or another
[supported agent](docs/customization.md#agent-notifications) in a pane.
Click its entry under **Agents** in the sidebar to return to that pane.
A dot marks an agent waiting for input. A bell marks an unread notification.

- **Paste a screenshot** with `Ctrl+Shift+V` in a detected agent pane.
  Bratan saves the image as a temporary PNG and pastes the file path.
- **Choose alerts** in **Settings → Agents**. By default, desktop alerts
  appear when the pane is hidden or the window is in the background.
  You can also set quiet hours.
- **Enable optional hooks** for more precise status updates. Run the command
  for the tool you use. Bratan previews the change and asks before writing.

```powershell
br install-hooks claude
br install-hooks codex
```

To remove a hook, run `br uninstall-hooks claude` or `br uninstall-hooks codex`.

## Update or uninstall

**Save your work and let running commands finish first.** Open PowerShell
outside Bratan and run `br ctl server-stop` to save the layout and stop all
Bratan shells. Close any remaining Bratan windows.

- **Update an installed copy** by running the new installer from
  [Releases](https://github.com/idxbhe/bratan/releases) and choosing the
  original installation folder.
- **Update a portable copy** by extracting the new ZIP into a fresh folder.
  Both copies use your Windows account's settings and saved sessions.
- **Uninstall** through **Windows Settings → Apps** or delete the extracted
  portable folder. Settings in `%APPDATA%\bratan` and saved sessions in
  `%LOCALAPPDATA%\bratan` remain on disk.

## Troubleshooting

| Problem | What to try |
| --- | --- |
| Windows can't find `br` | Open a new terminal after Setup. You can also run `.\br.exe` from the installation folder, normally `%LOCALAPPDATA%\Programs\Bratan`. |
| A config change didn't work | Run `br config check` to see the file, line number and error. |
| The quick terminal doesn't open | Another app may own the shortcut. [Assign a different key](docs/customization.md#quick-terminal). |
| A command is still running after you closed the window | Reopen Bratan to return to the session or run `br ctl list` to see the panes. |
| A shell is missing from the profile menu | Check **Settings → Profiles → Windows Terminal profiles** and **Detect shells**. |
| Bratan isn't listed as a Windows default terminal | Standard installation leaves your Windows default unchanged. The Windows picker requires a separate signed integration package. |

## Moving from Wraith

Finish your work and run `wr.exe ctl server-stop` from the old installation
before starting Bratan. On first use, Bratan copies missing settings, profiles
and themes and imports the saved layout and history. Existing Bratan files
take priority. The original files stay in place.

Your shells start fresh. Check absolute paths in your config, replace `wr`
with `br` in scripts, and reinstall any agent hooks that still call `wr.exe`.

---

[Documentation](docs/README.md) ·
[Command-line reference](docs/customization.md#command-line-tools) ·
[Developer guide](docs/development.md)
