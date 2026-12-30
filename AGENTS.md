# Session quality, multi-agent work and automatic handoff at 78–80 turns (Codex CLI / AGENTS.md)

Follow these six rules when working with Codex CLI on free.pirten.com, from assigning tasks to running tests. For long tasks, write `HANDOFF.md` automatically at about 78–80 turns and ask the user to open a new session.

## Six rules for session quality and multi-agent work

1. **Develop and verify in the same session.** Each independent session should cover a real coding task from editing the code to running the tests. Include at least 2 user turns and at least 15 assistant replies and tool calls combined. Keep one-off questions, single-line lookups and small tasks that need no tools in the main session. Never add turns just to reach a threshold.
2. **Give each agent a distinct assignment.** When working in parallel, assign a separate module or subtask to each session and keep the scopes distinct. Avoid sending the same problem or identical prompt to multiple sessions. Duplicate tasks earn no pass reward.
3. **Keep the full context and stay with the same model.** Turn off automatic context compaction in the client. Avoid manual compaction (`/compact`) and switching to a model outside this site midway through a session.
4. **Use an official coding client.** Choose Codex CLI, Claude Code, OpenCode or Cline. Use `/v1/responses` if your client supports Responses. In newer versions of Codex, set `approvals_reviewer = "user"` at the top level of `~/.codex/config.toml`. This gives the user control of approvals and disables `codex-auto-review`, which is unavailable here.
5. **Protect keys, credentials and private code.** Keep real API keys, tokens, PEM private keys, sensitive personal information, code from private company repositories and confidential company or client materials out of prompts, terminal output, logs, unit tests and handoff files. Use the [isolation scripts](https://free.pirten.com/isolation?lang=en) to share only the current project directory.
6. **Hand off early and withdraw sessions carefully.** At about 78–80 turns or 180K–200K tokens of context, follow the steps below to write `HANDOFF.md` and remind the user to open a new session before the 100-call limit. Withdrawing a passed or pending session on the quality page counts as a failure and lowers the pass rate.

## Automatic handoff at 78–80 turns

Each session has a limit of 100 calls and 250K input tokens. Context compaction is disabled on this site. Use the following procedure for long tasks.

1. **Track progress and watch for limits.**
   - Keep track of the total assistant turns, tool calls and context size as you work.
   - During normal development, focus on implementing, verifying and debugging the change without interrupting the task early.

2. **Start the handoff as soon as either threshold is reached.**
   - The current session reaches **78–80 assistant turns and tool calls combined**.
   - The estimated input context approaches **180K–200K tokens**. Start earlier if the session includes long logs or large files.

3. **Write `HANDOFF.md` and stop.**
   - Finish the smallest change in progress, leaving the code in a state that builds or with a clearly identified issue. Avoid starting a large refactor near the limit.
   - Create or replace `HANDOFF.md` in the project root with these five sections.
     1. **Goal and acceptance criteria** — State the intended outcome and how to verify it in one sentence.
     2. **Completed changes** — List exact file paths, key functions or symbols, and what changed.
     3. **Checks and actual results** — Include the commands, passing checks, remaining failures and relevant excerpts from the original errors.
     4. **Remaining work and first action** — Give the next session one to three steps in order.
     5. **Constraints and lessons learned** — Record boundaries and approaches that have already failed.
   - After saving `HANDOFF.md`, tell the user:
     > This session is near the 80-turn handoff point. I saved the progress, changed files and next steps in `HANDOFF.md`. Open a new session and send `Read HANDOFF.md and continue the task.`

4. **Resume in the next session.**
   - When the user asks to continue, read `HANDOFF.md` and the key files it references. Start with the first remaining action and avoid repeating completed work.
   - After all acceptance checks pass, update or clean up `HANDOFF.md` as appropriate.

## Build & Compilation Rules
- **No Isolated Builds/Tests (Run Sequentially):** Never create separate or isolated `target/` directories, worktrees, or temp build clones for experiments, benchmarks, or multiple tests. Always reuse the standard project `target/` in-place and if multiple tests required, run **sequentially one by one**, never in parallel.
- **No `C:\` Drive Usage:** Never write, cache, or point `CARGO_TARGET_DIR` or temp files to `C:\` or system `$env:TEMP`. If temporary storage is needed, create and use `.temp` inside the project root (`TEMP`, `TMP`, `TMPDIR` = `./.temp`).
- **Wait on File Lock:** If `target/` or any build directory is locked by another process (e.g., `rust-analyzer`), **wait** for the lock to release—never bypass it by creating a new `CARGO_TARGET_DIR` in temp or changing target paths.
- **Rust Linker:** For any Rust project on Windows (`x86_64-pc-windows-msvc`), always configure Cargo to use `rust-lld` instead of the default MSVC `link.exe` (via `.cargo/config.toml` or `RUSTFLAGS`) to speed up linking.
- **Rust Debug Info:** In `Cargo.toml` (`[profile.dev]`) or via `CARGO_PROFILE_DEV_DEBUG`, always cap `debug` at `"line-tables-only"` or `0` (and `0` for external dependencies via `[profile.dev.package."*"]`) to minimize disk I/O, RAM usage, and linking time.
- **CPU Limit (Max 50%):** Cap parallel build jobs to half of total logical CPU cores.
- **Incremental First:** Always preserve build caches. Never run clean compile unless explicitly requested.
- **Debug/Dev Profile Only:** Always build in debug mode. Never run release / production builds unless explicitly requested by the user.

## Automatic Git commits
Commit completed work locally whenever it reaches a meaningful checkpoint. Use your judgment and commit without waiting for a reminder or confirmation.
