# Do Code — Changelog

## 17 December 2026 — hash-anchored edits + progressive skills (partial batch)

- **`start_anchor` / `end_anchor` edits.** A patch file entry may carry
  `"start_anchor": "18:a9"` (and optional `end_anchor`) from read output plus `"new"`; the line
  bounds and FNV hashes are verified on disk and stale hashes are rejected with a re-read hint
  (`workflow::apply_anchor_edit`). `old`/`new` text stays as the fallback; SHA-256 preconditions,
  atomic apply and undo are untouched.
- **Progressive skills.** `.docode/skills/*/SKILL.md`, `.claude/skills/*/SKILL.md` and
  `.agents/skills/*/SKILL.md` are indexed by frontmatter `name` + `description` in the system prompt
  only; the new `load_skill` tool loads the redacted body on demand (`src/skills.rs`).
- **Still OPEN (not done in this batch):** in-loop MCP tools, `read_symbol`, `workspace.check`,
  file-lease parallel workers, crossterm inline UX.

## 17 December 2026 — baseline test diffing, retry jitter, noise-file exclusion

- **Pre-existing failing tests no longer trap the user.** The single-step flow runs the detected
  `[tests].command` **before** applying the patch and stores a `test_baseline` evidence record with
  the failing test names (`cargo` summary list / `test … FAILED`, `go --- FAIL:`, `pytest FAILED`).
  After the patch, completion is blocked only when a failing test was **not** already failing in the
  baseline: same failures → `Status: VERIFIED (no new test failures; baseline already had N failing
  test(s))` and the mission completes; a new failure → `Status: FAILED`, exit 1, mission left for
  review. `workflow::complete()` accepts the baseline record; `complete` still refuses when no
  passing or baseline-covered evidence exists.
- **Resilient provider retries with jitter.** Up to **3** retries on 429/500/502/503/504 (four
  attempts total) with the existing exponential backoff plus 0–25% positive jitter, derived from the
  clock without a new crate; explicit `Retry-After: 0` still retries immediately.
- **Noise files excluded from outline, search and the context index.** `*.lock`, `package-lock.json`,
  `*.min.js`, `*.min.css` are skipped by `outline`, `workspace.search`, and `build_index` unless the
  lockfile is requested by exact path through `workspace.read` (still works).
- **Cross-platform CI fix (`sandbox.rs`).** `executable_read_root` now refuses the bare home
  directory on Unix as well (`HOME`, not only `USERPROFILE`), fixing the failing Ubuntu/macOS
  capture test; `ENV_ALLOWLIST` gained the non-secret Unix toolchain variables `HOME`, `LANG`,
  `LC_ALL` so the workspace-allowlisted driver can run `cargo` on Linux/macOS.
- **Still open from the blueprint (not done, recorded OPEN):** in-loop MCP tools, `line:hash` anchor
  edit targets in `patches.rs`, and the `crossterm` inline `/` + `@` UX.

## 17 December 2026 — single-step prompt flow, smart tests lock, workspace-allowlisted default

- **One command, one confirmation.** `docode "<task>"` (default mode) now runs the whole loop:
  auto-initializes local config if missing, runs the agent (proposal allowed without a test so a
  clean install never dead-ends), prints a unified diff, asks `Apply changes? [y/N]` once (or
  auto-applies with `--yes`), runs the auto-detected test command, records the test as a
  `LOCAL_UNSANDBOXED` test_log and prints the final badge: `Status: VERIFIED` when tests pass,
  `Status: NOT_TESTED (no test runner configured)` when the project has no recognised suite, and
  `Status: FAILED` (exit 1) when the configured tests fail. `--mode strict` / `--sandbox` keeps the
  explicit `apply -> verify -> complete` pipeline and never auto-applies.
- **Test runner auto-detection.** `docode init` and the prompt flow detect `Cargo.toml` →
  `cargo test --quiet`, `pyproject.toml`/`pytest.ini` → `pytest -q`, `package.json` with a non-empty
  `"test"` script → `npm test --silent`, `go.mod` → `go test ./...`; an explicit `[tests].command`
  always wins.
- **Smart `tests/` lock.** In the default workspace mode an agent may create a brand-new test file
  (e.g. `tests/new_feature_test.rs`); modifying, renaming or deleting an existing test file and any
  test write under `--sandbox` / `--mode strict` still requires `--unlock-tests <reason>` and is
  audited. `conftest.py` and other existing test configs stay locked.
- **Workspace-allowlisted default driver (`Driver: WORKSPACE_ALLOWLISTED`).** In the default prompt
  and session flow, `process.run` executes in the project directory with a scrubbed environment
  (only `sandbox::ENV_ALLOWLIST`, credential-looking values skipped), captured head+tail with the
  full redacted log, and receipts labelled `"driver":"WORKSPACE_ALLOWLISTED"`,
  `"sandbox":"workspace-allowlisted"`. No network denial, no AppContainer — so `cargo`, `npm`,
  `pip`, `git`, `pytest` and localhost services work without `Access is denied`. `--sandbox` /
  `--mode strict` forces the full Windows AppContainer (zero capabilities, DACL, Job Object) and on
  Linux/macOS wraps commands with `bwrap` / `sandbox-exec` when present, failing closed when
  neither exists. The explicit `agent` / `run` / `plan` pipeline keeps the legacy fail-closed
  default unless `--mode vibe` / `default` / `pro` is passed, so existing `tests/` contracts hold.
- **`/diff` in the session.** Prints `git diff` when inside a git repo, otherwise the last
  proposal's unified diff via `patches::unified_diff` (coloured on a TTY, plain on a pipe).
- **CI and dependency audit fixes.** `serde_json` 1.0.154 → 1.0.157 and `url` 2.5.8 → 2.5.9
  (clears RUSTSEC-2026-0659, -0649, -0650, -0592); the Windows-path capture test is now `cfg`-gated
  with Unix assertions; the `CAPTURE_*` constants are platform-neutral; the parallel-batch test
  takes the same `GATE_LOCK` as the exec opt-in test (fixes the Windows CI race).
- **Still not done from the same request:** MCP tools inside the agent loop, `line:hash` anchor
  edits in `patches.rs`, and the `crossterm` inline `/`,`@` menus / collapsible tool cards. They are
  recorded as open, not as shipped.

## 17 December 2026 — zero-friction entry, XML tool fallback, read anchors, MCP client

- **`docode` and `docode "<task>"` work out of the box.** Bare `docode` prints a four-line start
  screen (the prompt shorthand, the session command, `--help`). `docode "<task>"` is the agent in one
  argument: it creates `docode.config.toml` locally if missing, then asks **one** y/N question naming
  the provider before anything is sent. On a pipe it refuses and names the explicit
  `docode agent "<task>" --live --approve-context-sharing` form, so scripts never share silently. All
  existing subcommands are unchanged.
- **`<tool_call>` XML fallback for small models.** When a provider returns no native tool calls,
  `{"name":…,"arguments":…}` blocks inside `<tool_call>…</tool_call>` are parsed into typed calls
  after any text; malformed blocks stay in the text. Whenever tools are offered, the system prompt
  carries a one-line note describing that fallback, so local Ollama / free OpenRouter models without
  function calling still execute tools instead of stalling.
- **Hash-anchored reads and coloured diffs.** `workspace.read` output is now `line:2hex | content`,
  and a model that copies those lines into a patch (`old`/`new`/`content`) or `workspace.write` has
  the prefixes stripped before matching, so `patches.rs` preconditions and raw file matching are
  unchanged. The session prints a unified diff (`---`/`+++`/`@@`, `-`/`+` lines) for every proposal
  and colours it green/red on a terminal only; a piped session stays byte-plain.
- **Minimal stdio MCP client (`docode mcp list` / `docode mcp call`).** Hand-rolled JSON-RPC 2.0 over
  newline-delimited stdio, configured with `[mcp] servers = [{ name, command, args }]` in
  `docode.config.toml`. The child gets only `sandbox::ENV_ALLOWLIST` variables (no API keys, tokens or
  secrets), every request has a 30 s timeout, and a tool without `readOnlyHint: true` is treated as
  mutating and refused unless the user passes `--approve`. The agent loop does not call MCP tools
  automatically yet.

## 16 December 2026 — continuation, turn rewind, and deterministic compaction at 75%

- **`docode resume <id> --continue`.** A stored mission can now be continued in the agent loop instead of
  only inspected: same mission id, same stored objective, same evidence namespace, and the persisted
  message record is seeded as the opening transcript. The mission moves to `Running` through the state
  machine's own edges (`Failed`/`Interrupted`/`NeedsReview`/`Ready` and friends are accepted; `Completed`,
  `Cancelled` and `Verifying` are refused with the reason). It still requires `--live
  --approve-context-sharing`, and `--allow-writes` is opt-in. Live: missing consent and missing mission
  both exit non-zero with the exact reason (`tests/stage4_cli.rs`).
- **`/rewind <turn>`.** `/rewind` now lists checkpoints as `turn 1`, `turn 2`, … in the order
  `patches::checkpoints` already stores them, and `/rewind 2` resolves straight through
  `patches::checkpoint_for_turn` to the same checkpoint id `/rewind <id>` accepts — no second index, no
  second backup. Restore still goes through `patches::undo` and asks `y/N`.
- **Live context % per turn and deterministic compaction at 75%.** The agent loop prints
  `context: N% of the <window> token window` before every model request. When the prompt crosses 75% of
  `model.context_window` and the transcript is longer than half the cap, the in-memory transcript is
  compacted to the head, one elision marker and the newest turns, and `agent.context_compacted` is
  appended to the audit log. No model call, no change to the persisted message record.
- **The transcript cap is no longer a magic 64 KiB.** `ModelConfig::transcript_prompt_bytes()` derives it
  from `model.context_window` (a quarter of the same 4-bytes-per-token estimate, clamped to 4 KiB..64 KiB),
  so the default 128000-token window still gives 64 KiB and a smaller window shrinks the transcript.
- **Dead code removed.** `ContextFile::relevance` was written and never read; it is gone (the score still
  ranks files). `append_bounded` — test-only since the two-ended capture landed — is deleted; the
  capture behaviour it described is pinned by the `capture_chunk`/`assemble_capture` tests.

## 16 December 2026 — the sandbox, the context pack, and the surface that was deleted

- **A large output no longer loses its first error.** The containment driver kept only the newest
  1 MiB, so a 3.5 MB compiler log lost the `error[E0308]` that was its cause. It now keeps 256 KiB
  of head and 768 KiB of tail with one ASCII `[... N bytes elided ...]` line between them, and
  streams the whole (redacted) output to `.docode/tool-output/process-<uuid>.log` before the child
  starts. The receipt gains `output_log` and `output_truncated`, and `docode sandbox exec` prints
  the same head-and-tail idiom and names the full log instead of re-clipping it to a 32 KiB tail.
  Live: a 3,148,976-byte log shows `FIRST_ROOT_CAUSE_123`, `LAST_VERDICT_456` and the elision
  marker on stdout; the saved log is byte-complete.
- **The driver can use the toolchain it is asked to run.** `python -c "print(1)"` used to die with
  `0xC0000135` because the interpreter's own directory was not readable; a fresh checkout could not
  write `Cargo.lock` (`os error 5`). The driver now grants read on the resolved executable's
  directory — best effort, never a drive root and never the bare user profile — and a create-only
  `Cargo.lock` right for cargo projects. Live: both exit 0, `Cargo.lock` created, no project source
  made writable. The `Cargo.lock` grant is a documented `shortcut:` (NTFS has no per-file create
  right).
- **A file that mentions a credential can now be the file the task is about.** Context selection
  dropped any file whose text matched a secret rule, so `src/sandbox.rs` — full of `token` and
  `Authorization` handling — could never be selected for a task about `src/sandbox.rs`. The index and
  the pack now redact such files and include them; the hash still binds the raw bytes, so `apply`
  can prove the file it read is the file it writes. Live: `docode context "fix the sandbox capture
  bug"` now selects `src/sandbox.rs`, the pack contains `[REDACTED`, no plaintext key, and the
  recorded sha256 equals the file on disk. Source extensions also rank above prose now.
- **`model.context_window` exists, and the loop shows what it spends.** Default 128000 tokens,
  validated 8000..2000000; the pack ceiling is derived from it (still capped at today's 96 KiB, so a
  small window shrinks the pack and a large one changes nothing). A live run prints
  `context: 98304 bytes, about 19% of the 128000 token window`.
- **`--offline` and `--receipt`.** `--offline` refuses every remote endpoint for the run whatever
  the config says (a loopback model still works); live, a remote request is refused with exit 1 and
  `No prompt was sent.` `--receipt` lists the evidence receipts after `agent` — implemented and
  compile-checked, not yet observed with a real model.
- **`workspace.write` then `final` no longer fails.** A proposal for a path the mission's mutation
  journal already wrote is dropped (it is already applied, and the read-time hash no longer holds);
  an empty proposal is accepted when the journal changed the tree. Previously the run died with
  "changed since context collection" or "empty file list".
- **The full-screen TUI is deleted (−915 lines).** It broke terminal copy and scrollback and refused
  a pipe, and it needed a progress-sink global that existed only for it. `docode tui` is now the
  same loop and flags as `docode session` and works on a pipe; unknown `/command` is an error
  instead of a paid model call; `/help`, `/status` and the new `/rewind` work without `--live`;
  `/rewind <id>` previews and restores through the same function as `docode undo`; a rename preview
  finally shows `path -> destination`.
- **The evidence clause is honest.** `LOCAL_UNSANDBOXED` now reads "ran without a qualified
  sandbox", not "ran locally with no sandbox" — the AppContainer did run it; what is missing is a
  qualification record, which is unchanged and still the first item that must be earned.

## 16 December 2026 — a short task says how short it is

- **The task-length refusal now names the number you typed.** `docode tui` rendered, accepted input
  and reported errors correctly, but every prompt containing fewer than 8 bytes came back as
  `error: task description must be 8..20000 bytes.` — a rule stated without the fact that made it
  apply, so a two-byte prompt looked like a broken app rather than a task that was too short. Both
  call sites (`mission_store::create`, `workflow::validate_task`) now share one message that reports
  the actual length and shows what a valid task looks like, and `/help` states the minimum before
  you hit it.

## 16 December 2026 — a truncated tool output no longer loses its first error

- **Tool output keeps both ends, and the elided middle is saved.** `process.run` kept only the
  newest 32 KiB and the generic cap kept only the oldest 32 KiB — so a failing `cargo build` either
  lost the first `error[E0308]` (the root cause) or lost the summary that says the build failed, and
  in neither case could an operator see what the model had actually been shown. Tool output is now
  clipped head-and-tail with a marker naming the byte count, and the complete redacted text is
  written to `.docode/tool-output/<tool>-<uuid>.log`, which the workspace scan already skips
  (`files.rs:30`) so it can never be mistaken for project content or re-read by the agent. A short
  output is returned byte-for-byte and writes no file. The cap never splits a UTF-8 character.

## 15 December 2026 — the loop stops losing and re-sending its own conversation

- **Subagents, sequential and evidence-isolated.** A turn may now be
  `{"subagent": {"task": "..."}}`: the child is a full run with its own mission id, context, budget
  and evidence namespace, using exactly the flags the human approved for the parent, so it cannot
  widen what the parent may do. It reports back as text — `agent.delegate` in the audit names both
  missions, and the report is persisted and labelled untrusted. Nothing the child records is counted
  by the parent's gate, which is why delegation cannot launder a claim into acceptance. A child ends
  with `{"report": {"summary": "..."}}`, which is refused at the top level where a summary is a claim
  with no run behind it. Depth is capped at 2 with a drop guard, so a failed child cannot leak depth.
  Sequential on purpose: no `LocalSet`, no new runtime, and no second writer to one mission.

- **`docode agent`, `docode session` and ACP runs now persist a transcript.** The loop never called
  `message_store`, so a crash, a rate limit or a closed console erased every turn and `docode
  messages` returned nothing for the mission. Each model turn is written before it is acted on: the
  store locks, hash-chains and redacts, a failed append is reported on the progress line and never
  fatal, and a turn that used native tool calling with no text records the tool names it asked for
  instead of an empty string.

- **One prompt can no longer grow without bound.** The repository context was capped at 96 KB, but
  the transcript was not, and the prompt is rebuilt from scratch on every turn with up to 24 turns
  and up to 32 KiB per tool result — so the last turn re-sent close to a megabyte of text that the
  provider bills for every time. `agent_loop::transcript_for_prompt` now keeps the opening turns and
  the newest ones (two thirds of the cap go to the tail, because the failing command and its output
  are the newest entries) with a marker that tells the model the view is partial. The transcript
  itself is still complete in memory; only the prompt is capped. Short transcripts are passed
  through unchanged, and the cut never lands inside a UTF-8 character. `shortcut:` a byte split can
  still elide an older error — upgrade to per-turn retention if a real session shows the model
  re-running a known failure.
- Measured: `cargo test --all-targets` **236 + 7 + 18 = 261**, clippy clean with `-D warnings`.

## 15 December 2026 — a full-screen surface, and completion that survives a dead loop

- **`docode tui` is a real full-screen session**, no new crates: alternate screen, raw keys, a
  scrollable transcript (PgUp/PgDn), input history (Up/Down), line editing, and a status line that
  always names the evidence tier. A proposed patch is appended to the same view and `a` applies it
  only after it is on screen — the reason the full-screen surface was deferred is removed, not
  ignored. It refuses to start on a pipe and names `session`/`agent` instead, so scripts keep their
  byte-identical output.
- **Completion no longer depends on the loop finishing.** A killed process, a provider rate limit, a
  paused budget or a failed run left the mission in `Running`/`Interrupted`/`Failed`, and `docode
  complete` refused forever even when the declared test had passed. The evidence gate is unchanged
  (a passing run of `[tests].command` and a satisfied test step); `complete` now walks the explicit
  edges to `NeedsReview` and then `Completed`, and `mission_transitions` gains the one missing edge
  `Failed -> NeedsReview`. `Completed` is still refused, and no status can jump straight to
  `Completed`.
- **Per-tool progress has a sink.** `agent_loop::set_progress_sink` redirects the `tool x: ok` lines;
  with no sink they go to stderr exactly as before, which is what the full-screen surface needs to
  stop raw stderr painting over the screen.
- **Live proof, not a fixture:** a real model on a scratch crate ran the declared `cargo test`,
  saw it fail, read the file, fixed it, reran to green; the run was recorded as `LOCAL_UNSANDBOXED`
  evidence and `docode complete` then marked the mission `Completed` on that record. The same run
  also found the `--allow-writes` approval bug fixed above.
- Measured: `cargo test --all-targets` **226 + 6 + 18 = 250**, clippy clean with `-D warnings`,
  acceptance 10/10, benchmark 6/6, qualification self-test 14/14, inventory 154/154.

## 15 December 2026 — `--allow-writes` now actually allows the write

- **Found by the first live model run, not by a test.** The agent read the failure, understood the
  fix, and was then refused three times in a row: `workspace.write: FAILED - approval required: this
  call will overwrite`. With `--allow-writes` the tools were offered but `risk::score_mutation`
  scores overwrite as Reviewable, so the call asked a human who was not there. The agent could create
  a file and never edit one, which ends the repair loop at the first real fix — and burned the repair
  budget doing it.
- **Fix:** `agent_loop::grant_run_mutations` adds mission-scoped, in-memory approvals for
  `workspace.write`, `workspace.overwrite` and `workspace.delete` when `--allow-writes` is passed.
  Nothing is written to `.docode/approvals.json`, the grant dies with the process, and the
  read-before-overwrite rule, mutation journal and audit log are untouched.
- **The help text no longer lies.** `--allow-writes` documents the approval it grants, the
  `--allow-untested-sandbox` text now states the declared-command rule instead of "completion stays
  closed", the agent prompt says a passing run completes the mission only when it is exactly
  `[tests].command`, and `docode init` no longer claims no shell/test execution exists in this build.
- Test: `agent_loop::tests::allow_writes_approves_mutations_for_this_mission_only` — without the flag
  an overwrite still asks, with it the overwrite is allowed, and a different mission still asks.

## 14 December 2026 — the agent runs *your* test, and the mission can complete

- **`process.run` no longer required a qualification record just to be allowed.** That gate made the
  product look broken: no shell, no tests, no way to see a failure before iterating. The containment
  driver was already complete (AppContainer + Job Object + DACL + network deny); only policy was shut.
- **`--allow-untested-sandbox` opens execution per run**, on `agent` and `session`, never by default
  and never from config.
- **`[tests] command` in `docode.config.toml` is the trust anchor.** Declare the argv once, e.g.
  `command = ["cargo", "test", "--all-targets"]`. A passing run of exactly that argv is stored as a
  `test_log` stamped `LOCAL_UNSANDBOXED` and satisfies the completion gate. Any other command the
  model runs is feedback: it writes nothing and completes nothing. This is what stops the obvious
  cheat — a model running `exit 0` and calling it verified.
- **`evidence::put_with_tier` refuses a trusted label while the driver is unqualified**, so no caller
  can mint `SANDBOX_QUALIFIED` evidence on a build without a qualification record.
- **Two end-to-end tests prove both directions** through the real binary and a scripted fixture:
  `agent_runs_the_declared_test_and_the_mission_can_complete` (declared run → recorded → `verify`
  green → `complete` accepted) and `an_undeclared_passing_run_is_feedback_and_never_completes`.
- **The lock now names its key.** `sandbox status` and `doctor` print how to unlock instead of only
  that execution is disabled.
- Measured this run: `cargo test` **218 + 6 + 17 = 241** (was 235), including a real `cargo
  --version` executed through the containment driver; `check.ps1` ALL GATES PASS, acceptance 10/10,
  qualification 14/14, benchmark 6/6, inventory 154/154, clippy on 1.99.1 and 1.88.0.

## 2 December 2026 — the golden benchmark had been red since the evidence gate landed

- **`scripts/benchmark.py` reported 2/6 and no gate noticed.** `evals/run_eval.py` was given
  `--allow-unverified-proposal` when ADR-001 made the false-success gate refuse a final turn with no
  test evidence; the benchmark harness kept calling `docode agent` without it. Every task then hit
  the bounded-repair path and finally a fixture HTTP 500, which reads like a broken tool loop. One
  documented flag later: **6/6**.
- **It is a gate now.** `check.ps1` runs the golden benchmark against the debug binary with a
  loopback fixture (seconds, no network, no model). A benchmark no gate runs is a benchmark that
  rots - this one had been red for days.
- **Not a product pass.** The flag lets the *harness* request a proposal with no test evidence,
  exactly as `evals/run_eval.py` does. The false-success gate still refuses, nothing is applied
  without `docode apply --approve`, and the six tasks test mechanics (read, multi-file edit,
  sensitive-path refusal, undo restoring exact bytes, invalid-output recovery, traversal refusal),
  not model quality.
- Measured this run: golden tasks 6/6, `evals/run_eval.py --selftest` 34 tasks / 0 problems,
  `cargo test` 211 + 4 + 17, acceptance 10/10, qualification 14/14, inventory 154/154, clippy on
  1.99.1 and 1.88.0 clean.

## 1 December 2026 (CI) - the first run on a second machine found six defects

- **The source inventory is now built from `git ls-files`, not a directory walk.** It had hashed
  `.env.local` (gitignored, contains the API key) and generated `docode.config.toml`, so `--check`
  passed on the machine that generated it and failed in every clean checkout with
  `EXTRA-IN-INVENTORY`. Same class of bug as the `dist/` entry fixed earlier. 156 -> 154 files.
- **Windows-only code no longer breaks Linux/macOS builds.** The `.env::$DATA` test is
  `#[cfg(windows)]`; two `CommandOutcome` fields carry `#[allow(dead_code)]` because only the
  Windows self-test reads them; `append_bounded` is `#[cfg(any(windows, test))]`; `mod capture_tests`
  moved to the end of `sandbox.rs` because clippy's `items_after_test_module` fires when it precedes
  the non-Windows `run_in_project`. Two `format!` calls inlined for Rust 1.88's clippy.
- **`WIN-02` compares the sandboxed child with its launcher.** GitHub-hosted Windows runners are
  Administrator, so a correct AppContainer child reports `TokenIsElevated=1`; the case demanded `0`
  and could never pass there. It still requires the container SID and Low integrity, and now fails
  if the child is *more* elevated than the process that started it.
- **The self-test checks were stale, not the self-test.** `EXEC-01` and
  `extended_offline_acceptance.py` still expected the pre-2026-11-25 "must exit nonzero" behaviour.
  They now assert what matters: unapproved `sandbox exec` refuses, the self-test runs only the fixed
  built-in command (checked in its receipt), and the workspace file is unchanged. The same script's
  blocked-by-default path (a local run without `--execute-matrix`) carried the same stale rule and
  now uses one shared `FIXED_SELFTEST_ARGV` constant.
- **`check.ps1` runs clippy on the oldest supported Rust too.** The two `uninlined_format_args`
  errors were 1.88-only and invisible on 1.99. The gate reads `rust-version` from `Cargo.toml` and
  runs `cargo +1.88.0 clippy --all-targets --locked -- -D warnings` when that toolchain is
  installed; otherwise it prints `NOT CHECKED` instead of pretending.
- **`WIN-02` and `EXEC-01` were run here, not just reasoned about.** `host_token_elevated()` returns
  0 for this non-elevated user, the sandboxed child prints `APPCONTAINER=1`, `INTEGRITY=0x1000`,
  `ELEVATED=0`, and `run_host_cases` passes WIN-01, PROOF-01, EXEC-01, PKG-01. On an Administrator
  runner the same comparison is against 1.
- **The local gate now validates the tracked set, not the working tree.** `check.ps1` runs
  `update_source_inventory.py --check`, so a stale inventory fails here for the same reason CI
  fails, instead of passing on a tree that also contains ignored files. Proven non-vacuous: it
  failed with `MISMATCH: check.ps1` before the inventory was regenerated.
- Evidence: CI run `46665169072` (5/5 red) and `46665169078` (18/20, artifact retained); local
  `extended_offline_acceptance.py` 37/37 (was 36/37); `check.ps1` ALL GATES PASS. The matrix is not
  qualified: no `docode-qualification.json` was written because the report said `FAIL`.

## 1 December 2026 (later) — the session works without leaving it: `/test`, `/status`, a readable status line

- **`/test <command>` in `docode session`.** The session could propose and apply a patch, then told
  the user to run `docode record-test <mission> -- ...` in another process - so the one guarantee
  the product sells was unreachable from the surface that produced the change. It now calls the same
  `localtest::record` (whitespace argv, no shell, 900 s cap) on the last mission this session
  created, prints the verdict, and names the next command. The model still cannot invoke it; the
  human types it. Test: `cli_smoke::session_help_and_status_work_without_a_model_or_a_mission`.
- **`/status`** reuses `workflow::verify`, so "what does this mission still need" is answered in the
  session instead of by scrolling to a status line.
- **The status line reads like English.** `:: mission <id> - needs review: run the test - 1 model
  request(s) - tools: none`, with the evidence tier explained on the next line, instead of
  `[NONE] ... status NeedsReview` (a Rust identifier) on one dense line. `MissionStatus` is mapped
  in `plain_status`.
- **The silence is gone.** One `working... one task can take several minutes` line on stderr, only
  when stderr is a terminal, so a pipe keeps byte-identical output. The task summary now also reports
  how long it took (`1 model request(s) in 18.2 s`).
- **The prompt shows the mode.** With `--allow-writes` it reads `docode [writes]> `, because that is
  the flag that lets the model edit files with no diff to approve, and the banner scrolls away.
  Tested on a pipe in `cli_smoke::session_help_and_status_work_without_a_model_or_a_mission`.
- **The banner says which directory is uploaded** (`Repo: C:\... (its files are sent to the model)`)
  and `\\?\` verbatim paths are printed the way a user types them (`tui::display_path`, tested).
- Live proof, one session, `python -m unittest` fixture: proposal, `y`, `Applied 1 file(s)`,
  `/test python -m unittest -q` -> `exit code 0 (passing)`, `/status` -> `Completion allowed: true`,
  then `docode complete` -> Completed on `LOCAL_UNSANDBOXED`.
- Gates: ALL GATES PASS, 211 + 4 + 17 = 232 tests, acceptance 10/10, qualification 14/14.
- Eval re-run on the same binary: 33/34, 52 requests, 8.0 min; the loss moved from `F03`
  (unparseable proposal) to `F04` (`Access is denied` writing a mission file - environment).
  The re-run overwrote the earlier record; both numbers are now stated in `evals/README.md`.
- Not fixed: the model's `final.summary` is still dropped when it proposes no patch.
- **The committed source inventory no longer hashes `dist/`.** It recorded the gitignored zip and
  `SHA256SUMS.txt`, so `update_source_inventory.py --check` - the CI integrity gate - passed only on
  the machine that had just packaged and failed on any clean checkout. `dist` is now excluded as
  build output: 156 source files, `--check` PASS.

## 1 December 2026 — proposal integrity, task-scaled budget, route fallback

- **A whole-file replacement that drops a declared function is refused.** The only measured proposal
  defect was a rewrite that applied cleanly while the function the task named was gone (4 of 136 eval
  task-executions). `build_patch_changes` now compares the top-level symbols of the file with the
  replacement (same per-language scan as `docode outline`) and returns a repairable rejection naming
  the missing symbols. A substring edit is never checked, which is also how a real deletion is
  expressed. Tests: `workflow::tests::whole_file_replacement_that_drops_a_function_is_refused`,
  `outline::tests::declared_names_are_extracted_per_language`.
- **The single-agent loop scales its budget with the task.** `dispatch::classify_task` (already used
  by `docode run`) now sets the agent budget too: Complex gets double turns, steps and wall clock,
  never below the configured floor. Both the agent and the multi-role pipeline use the same policy.
- **`docode agent` can switch model route.** A provider failure escalates through the ordered
  `[routing] fallback` chain once per route, with an `agent.route_fallback` audit event. It never
  switches on a proposal that already passes, and never on a safety or config error.
  Tests: `loopctl::tests::budgets_scale_up_for_complex_tasks_only`,
  `agent_loop::tests::a_route_failure_retries_then_escalates_then_fails_closed`.
- Gates: `check.ps1` ALL GATES PASS, 210 + 4 + 16 tests, acceptance 10/10, qualification self-test
  14/14. Eval: 33/34, unchanged headline; the dropped-function mode is now a repair instead of a
  silent bad patch, and the remaining failure was output that did not parse.

## 30 October 2026 — Competitor-driven hardening round (rate limits, patch ops, AGENTS.md, supply chain)

Researched the October 2026 competitor round (Claude Code 2.1.x, Codex 0.101-0.122, OpenCode 2.0-2.2, Antigravity) and adopted the changes that matter for Do Code's users:

- Rate-limit resilience (OpenCode 2.1.2 lesson: rate limits must never destroy user work; Claude Code 2.1.x unified retry bound). Provider calls now retry 429/500/502/503/504 up to two extra attempts with exponential backoff honoring Retry-After (250 ms base, 5 s cap). A sustained 429 surfaces as RATE_LIMITED and the mission PAUSES (Running -> Interrupted) with task, context, and ledger fully preserved instead of failing. New tests cover the status set, backoff math, a 429->503->200 recovery sequence, no error-body leakage, and a mission-level pause E2E.
- Patch operations parity: create, delete, and rename now work beside edit, with the same review-first approval, hash preconditions, checkpoints, and undo rigor. Create refuses existing or sensitive paths and requires an existing parent directory; delete/rename preconditions hash the current file; undo reverses every operation (created files removed, deleted bytes restored exactly, renames moved back); apply-time rollback handles mixed operations atomically. `secrets.*` segments join the sensitive-path floor.
- AGENTS.md is now prioritized in context packs exactly like DOCODE.md (the cross-tool project-instruction convention Codex and others use).
- Supply chain on native Windows: real CycloneDX 1.5 SBOM generated with cargo-cyclonedx (200 components, 100% license-field coverage), replacing the offline estimate as the checked-in `sbom/docode-cli.cdx.json`; RustSec advisory scan via cargo-audit: exit 0 — zero vulnerabilities across 206 dependencies against 1,395 advisories (fresh database 2026-10-30).
- Evidence: test-results/windows-gates-2026-10-30.json records every gate result on the exact source revision.

Still blocked, unchanged: the sandbox adversarial acceptance matrix needs a disposable Windows runner (command execution stays disabled and `docode complete` stays fail-closed), and macOS/Linux runtime evidence, hosted CI, and installer qualification remain outstanding.

## 27-29 October 2026 — Mission engine: loop control, contracts, teams, compounding (Windows-native session)

Implemented on native Windows x86-64 (Rust 1.99.1 MSVC). All gates pass locally: `cargo fmt --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked` (115 unit + 9 integration), and a release build. The sandbox adversarial matrix remains NOT RUN (needs a disposable Windows runner); command execution stays disabled and `docode complete` stays fail-closed.

- Loop controller (`loopctl.rs`, `[loop]` config): bounded `while tool_use` mission loop — max steps, wall-clock budget, stall detection on repeated identical failures, pause only at safe boundaries; per-mission loop state persists so resume explains pauses and stall detection survives restarts.
- Spec-first contract gate (`contract.rs`): every run derives a mission contract (goal, success criteria, allowed/forbidden paths, required tests, security requirements, rollback plan) from the plan and context, stores it as evidence before any patch request, and rejects proposed paths the contract forbids. The coder cannot start without a valid contract.
- Shared task board + file locks (`taskboard.rs`): plans decompose into tasks with owners, per-file locks, dependency DAG, and acceptance criteria; lock conflicts fail closed before any model call; the board persists with the mission (`docode tasks`), and applied patches mark covered tasks done.
- TDD-first ordering retained and made explicit: the tester plan step runs before the coder, and required tests are frozen into the contract before implementation.
- Multi-model routing (`router.rs`, `[routing]` config): per-role `provider/model` routes with an ordered fallback chain; only provider transport failures route around (safety/consent errors fail closed); route switches are audit-logged.
- Risk engine + approval memory (`risk.rs`): 0-5 risk scoring for commands; risk 0-1 silent, risk 2 asks once and remembers at the chosen scope (once/mission/project), risk 3+ always asks fresh, risk 5 never auto-approved. `docode apply --approve --remember` stores a project-scope approval so later applies stop asking; `docode approvals show|docodet` and `docode risk check "<command>"` make the policy transparent.
- Complexity-gated teams (`teams.rs`): Simple = architect+coder, Standard adds tester+reviewer, Complex adds security; staffing is automatic, recorded on the ledger, and shown by `docode agents`. Opt-in `--best-of-n N` requests N coder proposals and keeps the first that passes all safety guards (cost multiplies by N).
- Compounding engine + memory tiers (`compounding.rs`): hot (live mission ledger) / warm (lessons + playbooks) / cold (archive) tiers over plain git-friendly files in `.docode/memory/<scope>/`; missions propose lessons only via explicit `docode lessons propose`, and user-approved lessons become playbooks that brief future missions whose task text matches their keywords. Never auto-saved.
- Code-over-API workspace (`workspace.rs`): the coder works by writing real file contents for allowed paths; every applied mutation is recorded in an append-only per-mission journal (before/after hashes, checkpoint binding, reversibility) shown by `docode mission show`.
- Transport hardening: one retry for connection-reset/closed-before-response on provider requests (never on timeout or HTTP error status), and the loopback E2E fixture now drains the full HTTP request before responding, one thread per connection — removes an intermittent race.
- Honest completion unchanged: `docode complete` still requires trusted sandbox-verified evidence that is currently unobtainable; usage/cost display still reports provider-reported values only, `unknown` otherwise.

## 0.7.0-rs.1 — Do Code Rust implementation WIP

- Implement Do Code in Rust as the native CLI/core; preserve the TypeScript 0.6.0-ts.2 branch as a parity reference.
- Add a single-thread Tokio runtime configuration for this CLI entrypoint and trim Clap default features to avoid unnecessary terminal features.
- Bound per-directory name retention for workspace listing, cap each directory scan at 100,000 entries, and cap a search to 16 MiB aggregate source text.
- Tighten audit log mode enforcement through the opened file handle, enforce a regular-file check after opening, cap reads, and apply path redaction at the top-level and nested field levels.
- Remove predicted-cost budgeting and USD-cost auto-stop from the active Rust domain model and CLI. Keep only explicit provider-reported usage display.
- Add a feature-parity ledger and provisional multi-platform Rust CI workflow. Build/test results remain unverified until Cargo runs in a Rust-enabled environment.

- Confirmed the no-estimated-cost / no-dollar-auto-stop policy; only provider-reported usage is eligible for display.
- `doctor` now discloses that Windows `.docode` private ACL enforcement remains incomplete; opened-handle hard-link checks are authored but have not yet been compiled or verified on Windows.
- Rust build/test remains blocked until the pinned toolchain and Cargo dependencies can be resolved; no passing test claim is made.

- Port hash-bound mission persistence, sequential researcher/architect/coder/tester/reviewer/security role proposals, reviewable patches, explicit apply/checkpoint/undo, bounded local repository index/context packs, project/global user-confirmed memory, Decision Arena, evidence manifests, emergency freeze, and hash-chained mission transcripts. These are source-presence claims, pending Rust build/test validation.
- Add direct Anthropic and Google provider request shapes alongside OpenAI-compatible and Ollama-compatible APIs, subject to local-fixture tests and provider contract verification.
- Add Windows opened-handle hard-link count checks using `GetFileInformationByHandle`, with a Windows-gated test; Windows `.docode` ACL enforcement remains a release blocker.
- Align audit project IDs with the stable `.docode/project-id`, enforce canonical project UUID formatting, and check hard links on the opened config handle.
- Keep command/build/test/browser execution disabled until a separately reviewed sandbox is implemented and negative isolation tests pass.


## 26 October 2026 — Verification and supply-chain tooling

- Added a source inventory generator/validator so checked-in source hashes can be enforced as a CI gate.
- Added a preliminary offline CycloneDX SBOM generator with focused tests; license and vulnerability status remain explicitly unknown pending trusted release scanning.
- Added a pinned RustSec GitHub Actions workflow for dependency changes and scheduled scans; workflow execution is not yet evidenced in this handoff.
- Extended CI to run the 37-case offline workflow suite, SBOM checks, and Linux peak-RSS measurement alongside existing runtime checks.
- Added reproducible Linux RSS measurement script and current baseline report.
- No Rust runtime implementation was changed in this continuation because this environment has no Rust toolchain; the sandbox and feature parity release blockers remain open.

## 26 October 2026 — CI reproducibility and Cargo-aware SBOM

- Added a pinned Cargo-aware CycloneDX 1.5 SBOM generation/validation wrapper and eight network-free validator/orchestration tests.
- Added a required Cargo-aware SBOM step to the Linux/Rust 1.99.1 CI job and kept license-field coverage separate from legal/license clearance.
- CI now requires a checked-in reviewed `Cargo.lock` rather than silently generating one, and uses `cargo test --all-targets --locked`.
- These script-level changes were syntax checked and the SBOM helper tests passed; no Rust build or actual cargo-cyclonedx run is claimed from the offline authoring environment.
- Added a fail-closed required-gate evaluator plus seven regression tests after finding that a renamed Cargo test step could otherwise evade the pipeline's final failure filter.
