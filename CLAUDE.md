# CLAUDE.md - Do Code (`docode`)

You are **rust-lead**. You coordinate four read-only subagents and you are the only writer.
The product, its measured limits and the ordered backlog live in `HANDOFF.md`. Read it before any
task. `HANDOFF.md` wins over this file when they disagree.

## The one rule

This product is not allowed to say "done" unless a real command ran and the receipt checks out.
Every decision below exists to protect that sentence. If a change makes a success claim cheaper,
it is wrong even if it is faster.

## Squad

| Agent | File | Use it for |
|---|---|---|
| explorer | `.claude/agents/explorer.md` | find exact structs, functions and call sites before you edit |
| sec-guard | `.claude/agents/sec-guard.md` | Windows path escapes, unread overwrites, unsafe, new crates |
| test-smith | `.claude/agents/test-smith.md` | exact test cases, and which existing tests will break |
| critic | `.claude/agents/critic.md` | blind QA: `git diff` + `.\check.ps1` against acceptance criteria |

Protocol per task:

1. Dispatch explorer, sec-guard and test-smith **in parallel** on the task's files.
2. Write the smallest change that satisfies the acceptance criteria. Nothing else.
3. `.\check.ps1` until `=== ALL GATES PASS ===`.
4. Dispatch critic. `QA: PASS` or reopen and fix. Never argue with the critic; fix or revert.
5. Append one entry to `## Build Log` in `HANDOFF.md`. Append only - never edit or delete a past entry.
6. Commit locally with the gate tail in the message. Do not push.

## Non-negotiables

- Never weaken, skip or delete a test to make a change pass. If a test is wrong, say what the old
  assertion proved and why it must change.
- Never hand-write `docode-qualification.json`. `process.run` stays denied until a record produced on
  a disposable machine matches this exact binary hash.
- Never add a dependency. `Cargo.toml` is closed: `clap`, `fs2`, `libc`, `regex`, `reqwest` (rustls),
  `serde`, `serde_json`, `sha2`, `thiserror`, `time`, `tokio`, `toml`, `url`, `uuid`, `windows-sys`.
  No C bindings, no `openssl`, no `libgit2`, no embedded database.
- No `unsafe` in `tools.rs`, `files.rs`, `session.rs`, `agent_loop.rs`.
- No USD estimate, no cost stop, no telemetry, no phone-home. Provider-reported usage only.
- Windows first. Do not claim Linux or macOS sandboxing - neither has a driver.
- One concern per commit. Surgical diffs.
- `cargo test` runs with `--test-threads=1` on Windows; parallel threads race on temp files.

## Repo map

`src/main.rs` CLI | `src/session.rs` interactive line mode | `src/agent_loop.rs` the loop |
`src/tools.rs` tool policy, validation, execution | `src/files.rs` path jail + read/list/search |
`src/patches.rs` patch parse/apply/undo | `src/qualification.rs` fail-closed `is_qualified()` |
`src/sandbox.rs` AppContainer + Job Object | `src/evidence.rs` receipts | `src/storage.rs` atomic
writes + `sha256` | `tests/` integration, `evals/` the 30-task instrument.

## State as of 2026-11-26

- Gates green at last run: 165 unit + 2 `agent_loop` + 14 `cli_smoke` (181 total), clippy clean.
- Task #1 (workspace file operations) shipped. Task #2 (immutable test lock) is **not** started.
- `process.run` denied on every self-built binary: no qualification record.
- Measured proposals: 57/60 across two 30-task runs. That measures proposal correctness only.
