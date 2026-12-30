# Developing Bratan on Windows

Bratan uses Ghostty's terminal core, Win32, Direct3D 11 and DirectWrite.
See [packaging and publishing](packaging.md) to build a local Windows release,
test the installer or publish on GitHub.

## Building

Install Rust stable with the x64 MSVC toolchain and the Windows SDK including
MIDL. Run `scripts\check-zig.ps1 -Want` to find the Zig version required by the
vendored `libghostty-vt` build. Install that version and check it with
`scripts\check-zig.ps1`.

```powershell
cargo build                # target\debug\bratan.exe, bratan-cli.exe and br.exe
cargo test --workspace --no-fail-fast -- --test-threads=1
scripts\dist.ps1 -Profile debug              # portable ZIP only
.\dist.bat debug                            # debug ZIP and Setup in dist\debug
.\dist.bat                                  # release ZIP and Setup in dist
```

See [Packaging and release checks](packaging.md) for output paths and
the installation smoke test.

## Choosing a test suite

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

## Further reading

- [Benchmarks](benchmarks.md)
- [Input latency](input-latency.md)
- [Windows default terminal integration](windows-default-terminal.md) (Indonesian)
- [Project archive and original design](archive/README.md)
