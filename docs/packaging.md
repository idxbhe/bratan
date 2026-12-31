# Packaging Bratan for Windows x64

## Local release

Use the Rust and Windows SDK prerequisites in the [build guide](development.md#building).
Run `scripts\check-zig.ps1 -Want` for the exact Zig version. The installer also
requires Inno Setup 7. The default compiler is `C:\Program Files\Inno Setup 7\ISCC.exe`.
For a different location, set the `ISCC` environment variable to the full path
of `ISCC.exe` or pass `-Iscc` when running `scripts\build-installer.ps1` directly.

Run `.\dist.bat` from the repository root to build the release binaries once
and package both formats. The version comes from `Cargo.toml`. The command
leaves these files in `dist\` without publishing or creating a Git tag.

- `Bratan-Setup-<version>-x64.exe` installs Bratan for the current user.
- `bratan-<version>-x64.zip` is portable. Extract the entire archive to run it.
- `SHA256SUMS.txt` lists the SHA-256 checksums of both files.

See [Publishing](#publishing) for the GitHub release workflow.

## Local checks

Run these commands one at a time from the repository root. Use a test account
with no Bratan installation. The smoke test temporarily registers a real
per-user installation and PATH entry. It redirects the app, both shortcuts,
profile and server pipe to a unique fixture under `.temp` and removes the
installation on exit. The fixture retains the Setup logs.

```powershell
.\dist.bat debug
powershell.exe -NoProfile -File scripts\test-terminal-registration.ps1
powershell.exe -NoProfile -File scripts\test-installer.ps1
```

Debug packages, checksums and staged files go in `dist\debug`.
Use `scripts\build-installer.ps1 -Profile debug -NoBuild` to package
binaries already in `target\debug`.
`scripts\dist.ps1 -Profile debug` builds just the portable ZIP without ISCC.

The smoke test launches Bratan through its shortcut, asks the CLI to list
panes and stop the server, then checks the saved layout and config across
upgrade, removal and reinstall. It also compares every file against the ZIP,
checks PATH opt-out and launches the extracted GUI. By default the upgrade
reinstalls the same version over a changed file. For a version transition,
pass `-PreviousSetup` with an earlier Setup executable. Run separately from
latency tests.

## Installation and upgrades

Setup uses the current user's Apps entry `Bratan_is1`. Keep the AppId stable.
Run upgrades in the original directory. Setup can take over an existing
PowerShell installation there. It transfers the recorded PATH and terminal
ownership to `HKCU\Software\Bratan\Installer` before removing the older
`Bratan` entry. Inno recreates its own Apps entry on upgrade. The online installer used
by `bratan-cli update` chooses the Setup asset for a Setup-managed copy.

Setup selects both **Create a desktop shortcut** and **Create a Start Menu
shortcut** by default. The desktop shortcut uses the current user's Desktop, including redirected
folders. Upgrades remember both choices. Deselecting a shortcut or uninstalling
removes the link only if it points to this installation. Without the Start Menu
shortcut, toast notifications may be unavailable. Setup records that choice in
`bratan.no-start-menu` beside the executable so launch respects it. Explicit
`bratan.exe --register` still creates the Start Menu shortcut.

The PATH checkbox starts enabled and follows the previous Setup choice on
upgrade. Unchecking it removes an entry added by the installer. If a matching
directory was already on PATH, Setup leaves it there. For unattended installs
use `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART` with `/TASKS="path,startmenuicon,desktopicon"`
for CLI access and both shortcuts. List only the tasks you want, or pass
`/TASKS=""` for none. Open a new terminal afterwards.

Normal builds contain no MSIX. Place a separately signed `Bratan.Terminal.msix`
beside Setup to offer the optional `terminal` task. The system and signature
checks run before the option appears. Select it explicitly for registration or
package updates. Installing without that option keeps an existing registration.
Setup exit code 10 means files were installed but Windows integration failed.
Correct the reported problem and rerun Setup. See the
[signed acceptance procedure](windows-default-terminal.md) before distributing
that optional package.

## Publishing

1. For a new release, set `[workspace.package].version` in `Cargo.toml` to
   an unused `X.Y.Z`. Update the Bratan workspace versions in `Cargo.lock`
   and push both files with the source changes.
2. Open **Actions → Release → Run workflow** on GitHub and select the branch.
3. To download a build for review, leave **Publish a GitHub Release** unchecked.
   To publish, check it. Click **Run workflow**.

The [workflow](../.github/workflows/release.yml) checks out the selected commit
on a GitHub-hosted Windows runner, tests the workspace and builds the release
binaries using the lockfile. It verifies the Inno Setup download by SHA-256
and packages the binaries from that run. The workflow's **Artifacts** section
contains `bratan-<version>-windows-x64` with these files.

- `bratan-<version>-x64.zip`
- `Bratan-Setup-<version>-x64.exe`
- `SHA256SUMS.txt`

When publishing, a separate job verifies both checksums and creates
`v<version>` at the built commit if the tag is missing. It refuses to move
an existing tag or overwrite a release. Pushing a `vX.Y.Z` tag also starts
the build and publishes automatically if the version matches `Cargo.toml`.

The ZIP and Setup share the `packaging\payload.psd1` staging tree. Update
that manifest when adding runtime files. Review the
[artwork credits](../assets/profile-icons/README.md) and
`packaging\THIRD-PARTY-NOTICES.txt` before publishing.
