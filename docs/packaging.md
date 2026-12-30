# Packaging Bratan for Windows x64

Use the [Release workflow](#publishing) to build on GitHub. The local tools
below are only needed to develop and test the packaging scripts.

## Local checks

Use the Rust and Windows SDK prerequisites in the [build guide](development.md#building).
Run `scripts\check-zig.ps1 -Want` for the exact Zig version. The installer also
requires Inno Setup 7. The default compiler is `C:\Program Files\Inno Setup 7\ISCC.exe`.
Pass `-Iscc` to use a different installation of version 7.

Run these commands one at a time from the repository root. Use a test account
with no Bratan installation. The smoke test temporarily registers a real
per-user installation and PATH entry. It redirects the app, Start Menu link,
profile and server pipe to a unique fixture under `.temp` and removes the
installation on exit. The fixture retains the Setup logs.

```powershell
scripts\build-installer.ps1 -Profile debug
powershell.exe -NoProfile -File scripts\test-terminal-registration.ps1
powershell.exe -NoProfile -File scripts\test-installer.ps1
```

The debug ZIP and its extracted staging directory go in `dist\debug`.
Setup always goes in `dist\Bratan-Setup-<version>-x64.exe`. A debug installer
has the same filename as a release installer. Keep it out of published assets.
Use `-NoBuild` to package binaries already in `target\<profile>`.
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

The PATH checkbox starts enabled and follows the previous Setup choice on
upgrade. Unchecking it removes an entry added by the installer. If a matching
directory was already on PATH, Setup leaves it there. For unattended installs
use `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART` with `/TASKS="path"` for CLI
access or `/TASKS=""` for neither integration. Open a new terminal afterwards.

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
