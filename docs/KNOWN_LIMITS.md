# Known limits (beta, 2026-11-26; corrected 2026-12-19; updated 2026-12-26)

> **2026-12-26 update:** latest Windows qualification is run `51836054578` on commit `85ada99`:
> both `windows-2022` and `windows-2025` jobs passed the sandbox matrix with `QUALIFIED`,
> `disposable-vm`, **20/20 cases**, and packaged zips whose `docode.exe` hashes match their
> records (`88df673f…` and `2249441a…`, independently re-verified; artifacts
> `docode-qualified-85ada99…`). Earlier run `51824992591` on `908c355` also passed 20/20 on both
> runners (`28c6d8a5…`, `5ba0dcfb…`). Each record qualifies **that CI-built binary at that commit**;
> any later commit needs its own workflow run, and a local debug build remains unqualified unless a
> record matching its exact hash sits next to it. The same push's Rust cross-platform CI run
> `51836054590`: ubuntu + all Windows jobs passed (6/6); the two `macos-latest` jobs were
> **cancelled by GitHub runner capacity** (`The job was not acquired by Runner of type hosted`), not
> by a test failure, and were rerun. Still open: a trusted signed binary (no code-signing
> certificate) and Linux/macOS qualification. The 10-task real-model rerun passed 10/10
> (`evals/README.md`), n=1 free model on tiny fixtures — not a claim of being best.

> **2026-12-25 update:** `process.run` now applies an invocation-level
> `(command, argv, cwd)` policy before spawn: the declared test command is allowed,
> destructive/credential-shaped commands are denied, shells (`cmd`, `powershell`,
> `bash`, `sh`, ...), network fetches and package installs are refused as
> `approval_required` because the tool cannot ask interactively, and `cwd` must be a
> workspace-relative existing non-sensitive directory (recorded in the receipt). The
> command classification is pattern-based (`risk::score_command` plus argv/cwd checks),
> not a full shell parser; interpreters other than the named shells are not detected.
> `workspace.list` and `docode files list` expand `*`, `?` and `**` deny-by-default
> and case-insensitively; `[...]` classes and absolute/drive/UNC/`..` patterns are
> refused; literal file paths refuse glob syntax. Validation, policy and approval
> refusals have separate budgets from real tool-execution failures, and an identical
> failing call stops on its second failure. A zero-telemetry source scan runs in
> `check.ps1`. Execution receipts carry argv/cwd/exit/output hash/patch_hash/timestamp
> and test evidence adds a `patchHash` binding when a patch is stored. Tool outputs,
> MCP text, context packs, skills and stored transcripts are redacted before the model
> sees them (pattern-based key/token rules). Independent read-only tool calls can run
> with `--parallel N` (1..=4, default 1); edits/processes stay serial. The multi-role
> pipeline requires a stored spec contract with at least one required test/acceptance
> check before implementation, and `evals/run_eval.py` keeps passing changes / reverts
> failing ones against a harness-owned snapshot. `--json` now covers the non-interactive
> pipeline and inspection commands (see `--help`), while interactive `session`/`acp`
> keep their own protocols. Still open: Windows sandbox qualification (the laptop-safe
> adversarial run reports `BLOCKED`, 18 cases pending a disposable runner) and the signed
> binary; the 10-task real-model benchmark status is recorded in `evals/README.md`.

> **2026-12-24 update:** several beta limits below are now closed locally. `docode sessions` /
> `session --resume <id>` / `--continue` persist the line-mode session transcript (atomic, redacted,
> bounded, workspace-hash bound; unreadable/foreign files are reported). `docode receipts` prints a
> truthful per-turn receipt from persisted records only. Compaction keeps a frozen system prompt and
> an invariant ledger (task + honesty/untrusted-data rules) outside the transcript and refuses to
> replace history if they would be dropped. The agent cannot edit `docode.config.toml` (the declared
> test command) through any tool or patch, and `verify` names test files the mission changed as not
> independent verification. Patches that introduce placeholder code are refused. OpenAI-compatible /
> Ollama replies stream only on a TTY; a failure after output is `INTERRUPTED` with no retry.
> Still open: Windows sandbox qualification, the 10-task real-model benchmark, a signed release
> (items 2, 3, 6 below), and the non-stable feature rows in `FEATURE_LEDGER.md`.

> **2026-12-19 correction:** items 1 and 4 below are partly superseded. The default prompt/session
> flow now runs auto-detected/configured tests through the `WORKSPACE_ALLOWLISTED` driver
> (env-allowlisted local process, **not** an OS jail) and prints `VERIFIED` / `NOT_TESTED` /
> `FAILED`; `--sandbox` / `--mode strict` selects the containment driver. Chat-first answers,
> global config, the Honest Dashboard inline HUD + confirm modal, in-loop MCP tools with per-call
> y/N approval (and strict-mode refusal), and `/commit` + `/undo` exist. Streaming and the real-repo
> benchmark are still open; `process.run` remains denied without a qualification record.

This file exists so nobody - including the maintainer - can describe the build as more than it is.
Each line is checkable.

## What cannot work yet

1. **The agent cannot run your tests on a build you compiled and did not qualify.**
   `process.run` requires `docode-qualification.json` next to the binary, bound to that exact
   SHA-256. A local build has no such record (the CI-qualified artifact exists only for CI commit
   `908c355`, 20/20 on both runners; download its `docode-qualified-*` zip and keep
   `docode.exe` and the record together to use it), so without `--allow-untested-sandbox`
   (item 21) the model cannot execute a command on an unqualified local build.
   You can run them: `docode record-test <mission> -- <command>` executes the command you type and
   stores the result stamped `LOCAL_UNSANDBOXED`. That is execution evidence, not isolation evidence:
   the command ran on your machine with your permissions, and the report says so. Only exit code 0
   opens the completion gate. It records what you ran, not whether that command actually exercises
   your change: typing a command that passes without touching the change is a human error the tool
   cannot detect.
2. **Windows qualification exists for CI-built commit `908c355`; Linux/macOS remain unqualified.**
   Workflow run `51824992591` ran the 20-case AppContainer + Job Object matrix on disposable
   `windows-2022` and `windows-2025` GitHub runners: both produced `status=QUALIFIED`,
   `runner_kind=disposable-vm`, 20/20 passed, and a packaged zip + record bound to the packaged
   `docode.exe` (`28c6d8a5…` and `5ba0dcfb…`). Older 2026-12-01 runs were 18/20 (`EXEC-01`,
   `WIN-02` test expectations were corrected). Any commit after `908c355` needs a fresh workflow
   run for its own binary; local `cargo build` binaries remain unqualified. Linux and macOS
   strict-mode wrappers exist (`bwrap`; `sandbox-exec`, which denies network only) but are
   NOT qualified and untested in this build — a wrapper exists, no sandboxing claim.
3. **Proposal quality is measured on 34 fixtures (30 single-file, 4 two-file), one free model, n=1 per
   run.** Latest run: 33/34, 52 model requests, 8.0 minutes
   (`evals/results-2026-12-01-integrity.json`). The second 33/34 on the same binary lost a different
   task: `F04` died after 3.4 s with `Access is denied (os error 5)` writing the mission state file -
   an environment fault, not a model failure - while the earlier run of the same suite lost `F03`,
   whose proposal did not parse. Two failure modes remain: a whole-file rewrite that drops the named
   function (now refused at proposal time, so it costs a repair turn instead of a silent bad patch)
   and output that does not parse, which nothing catches before `apply` because the agent cannot run
   a parser or a test on this build. The result does not transfer to real repos: 16 of this repo's 35
   Rust files exceed one 4096-token model reply, and the fixtures never ask for a change across three
   or more files.
4. **No LSP; in-loop MCP exists but ACP gaps remain.** `docode mcp list` /
   `docode mcp call` speak stdio JSON-RPC to servers configured under `[mcp]` in `docode.config.toml`, with the
   sandbox env allowlist and a `--approve` gate for mutating tools. Configured MCP tools are exposed to the
   agent loop with per-call approval (strict mode refuses MCP children); workspace skills are indexed
   and loaded on demand by `load_skill`. There is no
   full-screen surface: `docode tui`
   is now the same line-mode loop as `docode session` (kept as an alias so scripts keep working), and the
   alternate-screen implementation was deleted because it broke terminal copy and scrollback and refused a
   pipe. The line-mode session transcript is persisted across processes (`.docode/sessions/<id>.json`,
   atomic, redacted, bounded, bound to the workspace hash): `docode sessions` lists it, and
   `session --resume <id>` / `--continue` reload the last 10 exchanges; unreadable or foreign records
   are reported, never silently skipped. A model reply cut off mid-stream is reported as
   `INTERRUPTED`, not resumed, and an in-flight agent turn is not checkpointed mid-turn. `docode acp` speaks Agent Client Protocol v1
   on stdio, so an editor can drive a mission; stdout
   carries protocol messages only. Not implemented in ACP v1: `session/load` (history replay),
   streaming `tool_call` updates (one text message per task instead), MCP servers from the client
   (it would spawn a process, and `process.run` is denied until the sandbox is qualified), and
   `session/cancel` mid-turn (turns are processed synchronously, so a prompt always ends with a
   stop reason). LSP is not built, and the reason is narrower than "not wanted": a language server
   per language means a user install, a second runtime and a child process, and the default repo map
   is instead a brace-matched outline (`src/outline.rs`). What that costs is named in
   `FEATURE_LEDGER.md:86` and `FUTURE_PARKING.md:54`: a cross-module rename or "who calls this" is
   less precise than a real language server. The capability is parked, not rejected forever.
   `docode session` stays line mode on purpose: the diff it prints is the one a user
   must read before approving a patch. `docode tui` keeps that rule — the patch is appended to the
   transcript and `a` applies only after it is on screen. On a real terminal `session` adds colour, a
   `/theme dark|contrast`
   command and one status line; piped input or output gets the plain text unchanged.
   In-session `/test <command>` and `/status` are thin fronts for `localtest::record` and
   `workflow::verify`: the command is split on whitespace (no shell, so `sh -c "..."` must be
   passed as `sh -c ...`), it is stopped after 900 s, it attaches to the **last mission this
   session created** (a failed turn does not change that), and it has exactly `record-test`'s
   trust level - the human typed it, so it is evidence of execution, never of isolation.
   When the model answers without proposing a patch, the shorthand/agent/session surfaces print the
   model's bounded, redacted answer (and `--json` carries `answer`); an answer does not claim any test
   ran.
5. **No cost cap in USD.** Deliberate: only provider-reported usage is shown, never a guessed price.
   Adding `--max-usd` reverses a founder decision and must be recorded as one.
6. **The binary is unsigned.** SmartScreen warns. There is no public release.
7. **No telemetry, ever.** Nothing is uploaded except the request you explicitly approve.

## What is approximate, not exact

8. **`tools.rs` read ledger is per process, not per mission.** A file read in an earlier task of the
   same session counts as seen in a later one. Writes are still jailed and still require
   `--allow-writes`.
9. **Rename checks the target then moves (TOCTOU).** A concurrent process could create the target
   between the check and the move, and `fs::rename` replaces on Windows.
10. **Hardlinks inside the repo are not detected on Windows.** A repo containing a hardlink to a file
    outside it could be written through. The write still requires that the file was read first.
11. **`workspace.delete` is file-only.** Directories are refused rather than recursed.
12. **The test lock is a product rule, not an OS lock.** Every test-path mutation through
    `workspace.write/delete/rename` or `patch apply` is refused unless the run passed
    `--unlock-tests <reason>`. It cannot stop a human, another program, a hardlink to a test outside
    the repo, or a future qualified `process.run` - a shell can rewrite any file. `docode run` has no
    unlock flag, so it can never apply a patch that touches tests. `docode.config.toml` (the declared
    `[tests].command` and policy) is never mutable by the agent through file tools or patch apply,
    even with `--unlock-tests`; the human edits it, not the run. A new test file created by the agent
    (allowed in the default workspace mode) is listed by `verify` under test files changed during the
    mission and marked as not independent verification.
13. **Windows 8.3 short names are refused, but never exercised end to end.** `file:stream` alternate
    data streams are refused as of 2026-11-27. Since 2026-12-01 a component Windows could rewrite to
    another name (8.3 shape, trailing dot or space) is resolved against a listing of its parent and
    must exist spelled that way, so `DOCD~1` cannot stand in for `.docode` on an 8.3-enabled volume
    and a file really named `notes~1.txt` still reads. **UNVERIFIED:** no genuine 8.3 alias was
    produced on this machine - 8.3 generation is disabled on both C: and D: (`dir /x` shows no short
    name; `fsutil 8dot3name query` needs admin) - so the refusal of a real alias is reasoned, not
    observed. Containment never depended on this: the parent is canonicalised.
14. **`docode receipt-verify` proves the record is what was written, not that the test proved the
    change.** It re-hashes the manifest, its log and the recorded exit code, so an edited log or a
    replayed receipt fails. Judging whether the command actually exercised the change stays a human
    call. The binary binding only works when the receipt names one: records written before
    2026-11-30 carry no `binarySha256`, and `--binary` is only a comparison, never proof of origin.

## Real-repo loop: measured 2026-11-30 (one repo, one mission, not a benchmark)

The first agent mission on an unfamiliar codebase (`pytest-dev/iniconfig`, MIT) exposed four defects
in Do Code itself. All four were reproduced, fixed, and pinned by a test.

- **`limits.max_read_bytes` was not authoritative.** `workspace.read` used the model's own
  `max_bytes` (it asked for 700), so a normal 2 KB source file was refused with
  `file exceeds configured 700-byte read limit` and the loop died after three failures. The
  operator's limit is now the only cap and the model no longer gets that knob
  (`tools::tests::a_model_supplied_read_size_cannot_override_the_configured_limit`).
- **Agent mode ignored `model.max_output_tokens`.** It always sent `max_tokens: 4096`. With a
  reasoning model the whole budget went to reasoning tokens, the response carried no text, and the
  run died with `provider response did not contain a supported text field` and no cause. The
  configured value is now sent (`agent_sends_the_configured_output_budget`) and the error names
  `finish_reason` and the message fields (`a_response_without_text_says_why`).
- **A search on a file path gave a dead-end message.** `requested path is not a directory` did not
  tell the model what to do; it now says to use `workspace.read`.
- **The default provider timeout (30 s) is too short for a slow hosted model.** The same request
  succeeded at 120 s. No default changed; `model.timeout_ms` is the knob.

The mission itself: issue #83 bug 1 (malformed section headers silently folded into the previous
value). The model proposed a patch of 9 insertions and 8 deletions; the human applied it and ran
`docode record-test` with the project's own suite. The identical command reported **3 failed,
93 passed** on the unpatched file and **96 passed** after, and `docode complete` accepted it on
`LOCAL_UNSANDBOXED` evidence. One repo, one task: this shows the loop closes, not that it generalises.

**That comparison needs `PYTHONPATH=src`.** The same `python -m pytest -q --ignore=testing/test_fuzz.py`
without it reports **36 failed, 60 passed** on the patched tree, because pytest imports the installed
`iniconfig 2.3.1` from `site-packages` and never sees the edited `src/`. Re-measured 2026-11-30: parent
commit with `PYTHONPATH=src` gives 3 failed / 93 passed, the patched commit gives 96 passed, and the
unpatched import path gives 36 failed. A run that does not say which tree it imported is not evidence.
The same `record-test` invocation with the same evidence file also proves the new
`docode receipt-verify`: PASS with the matching `--binary`, FAIL on an appended byte, FAIL on a
tampered log, FAIL on exit code 2.

## Proposal integrity: measured 2026-12-01

- **A whole-file replacement that drops a declared symbol is refused, not applied.** The only measured
  proposal defect (4 of 136 eval task-executions) was a rewrite that landed cleanly while the function
  the task named was gone. `build_patch_changes` compares the symbols of the current file with the
  replacement, using the same per-language scan as `docode outline`; a missing name is a repairable
  rejection that names what went missing. It is a line heuristic: a legitimate rename or removal must
  be sent as a substring edit (`old`/`new`), it ignores languages the outline scan does not know, and
  it says nothing about whether the remaining code is correct - only a test record does that.
- **The agent budget depends on a keyword classifier.** Complex gets double turns, steps and wall
  clock (`src/dispatch.rs`, `LoopPolicy::scaled_for`), never less than the configured floor. The
  classifier is a word-count and context-size heuristic, so a subtle four-file task can still be
  filed Standard and keep today's ceiling. No fixture here needs the larger budget, so this is
  policy, not a measured need.
- **Route fallback has never switched on this machine.** Only one model endpoint is reachable, so
  `agent.route_fallback` is proven by a decision-level test, not observed in a live mission.

## Sandbox: measured 2026-11-28 (fixture spot check, not a qualification)

- **A write grant could be silently dropped.** `target/` inherits the recursive read-only ACE granted
  to the project root, and `grant_container_access` used to skip any path where the container SID
  already appeared — so `target/` never became writable and every sandboxed build failed with
  `Access is denied`. Fixed: the skip now requires an **explicit** allow ACE covering the requested
  mask. Evidence: `scripts/sandbox_spotcheck.ps1` check S3 failed before, passes after.
- **`cargo test` without `--locked` fails inside the sandbox.** Cargo rewrites `Cargo.lock` in the
  project root, which is read-only by design (observed: `failed to write ...\Cargo.lock, os error 5`).
  The supported form is `cargo test --locked --offline` with a committed `Cargo.lock`; `--locked`
  turns the conflict into a loud error instead of a source mutation.
- **A sandboxed build links only when the toolchain is discoverable.** Inside the AppContainer
  `rustc` finds neither `link.exe` nor the MSVC/Windows SDK libraries, so the sandbox now discovers
  the toolset from the Visual Studio install layout, `VCToolsInstallDir`, or PATH, and exports the
  linker directory on `PATH` and the library directories in `LIB` for the child. Measured: a
  sandboxed `cargo test --locked --offline` compiled, linked, and passed on a fixture from a shell
  with no MSVC on PATH and no `LIB` set (spot check S8, 2026-11-28). If Visual Studio with the C++
  workload is absent, the link still fails - that is a missing toolchain, not a sandbox denial.
  Fallback: a Developer Prompt's own `LIB`/`PATH` are passed through untouched.
- **Network is deny-all with no allowlist**, so `cargo fetch` cannot work; only vendored or offline
  builds are possible in the sandbox today.
- **The project's own `.env` is readable inside the sandbox** (observed with a fake secret). The
  sensitive-path denial applies to the agent's file tools, not to a shell inside the sandbox: the
  project root is granted read, and a test that reads `.env` succeeds.
- **`~/.cargo` is not granted read**; only `registry` and `git` are writable. A private cargo
  `config.toml` in that directory is therefore invisible to a sandboxed build.

## Mutation approval: measured 2026-11-28

- **An approval is per action kind, not per file.** `docode approvals allow workspace.delete` lets a
  later tool call delete any file the file tools can reach in that project, and
  `workspace.overwrite` lets it replace any file it has read. This is deliberate - a per-file
  approval cannot be granted from inside a non-interactive tool call - but it is coarser than the
  patch path, where `docode apply` approves one mission's diff. Narrow it by removing the approval
  (`docode approvals remove workspace.delete`) and going through a patch proposal instead.
- **`--allow-writes` is itself that approval, for one run.** Before 2026-12-14 the flag offered the
  write tools but left every overwrite and delete asking, and an agent has nobody to ask: it could
  create a file but never edit one, which broke the repair loop at the first real fix. The flag now
  grants `workspace.write/overwrite/delete` for that mission in memory only. Nothing is written to
  `.docode/approvals.json`, the grant dies with the process, and the read-before-overwrite rule,
  journal and audit are unchanged.
- **A tool mutation has no checkpoint.** The journal records `reversible: false`; `docode undo`
  restores patch checkpoints, not tool writes. The before-hash is in the journal, but restoring the
  bytes is a manual act.
- **Mutations reach the journal only when the caller supplies a mission.** `agent` and `session` do;
  a direct `tools::execute*` call in code or a test passes no context and writes nothing. The patch
  path keeps its own journal.

## What was never tested here

14. A clean Windows machine with no Rust and no Visual Studio Build Tools. The install path is
    scripted and the scripts were run, but not on a fresh host. Partial substitute measured
    2026-11-30 (`CLEAN_ENV_SAME_ACCOUNT`): the zip was unpacked and run with `USERPROFILE`,
    `LOCALAPPDATA` and `APPDATA` pointed at empty directories and a PATH containing only
    `System32`/`SystemRoot` - no cargo, no MSVC. `--version`, `init`, `doctor`, the ACP consent
    refusal and `receipt-verify` on a copied bundle all behaved correctly. The DLL failure mode is
    closed by measurement rather than by that run: `dumpbin /dependents` shows no
    `VCRUNTIME140.dll` and no `api-ms-win-crt-*`. A different physical machine is still untested.
15. Any OS other than Windows for the sandbox path.
16. A repository larger than a few hundred files, or a task that needs more than one file changed.
17. Long sessions, USB drives, network shares, OneDrive-synced folders, or antivirus that holds
    `.docode/` open.
18. Real users. There are none yet.
19. **`check.ps1` is not the CI matrix.** It runs one OS (Windows) and whichever toolchain is
    installed. The 2026-12-01 CI run found five classes of defect it cannot see: a Windows-only test
    executed on Linux/macOS, `dead_code` that only appears when the Windows driver is cfg-stripped,
    clippy's `items_after_test_module` (silent on Windows because the following item is cfg'd out),
    a Rust 1.88-only `uninlined_format_args` lint, and a source inventory built from the working tree
    instead of the checkout. `scripts/update_source_inventory.py` now reads `git ls-files` and
    `check.ps1` runs it, so a dirty tree can no longer pass locally; the other four are fixed, but
    only CI can prove the non-Windows half. `check.ps1` also runs clippy on the `rust-version` from
    `Cargo.toml` now, so the 1.88-only lint cannot come back unnoticed.
20. **The black-box suite passes only when nothing was skipped.** `scripts/verify_cli.py` exits
    nonzero when a security case is skipped, on purpose. On this non-admin Windows account symlink
    creation is denied (`WinError 1314`), so it reports 23 passed / 1 skipped and exit 1 here, while
    CI runs as Administrator and records 24 passed / 0 skipped. The skipped case is "symlink escape
    rejection where OS permissions allow"; it is not counted as a pass. The golden-task benchmark
    (6 scripted tasks, loopback fixture, no model) is what `check.ps1` runs on every change.
21. **`--allow-untested-sandbox` runs commands in containment nobody vetted.** It exists so the agent
    can run your test, see the failure and iterate before a qualification record exists. Three rules
    keep it honest. First, the command that can become evidence is exactly the argv you declare in
    `docode.config.toml` under `[tests].command`; any other command the model runs is feedback and
    writes nothing. Second, the run really happens inside the Windows containment driver
    (AppContainer, Job Object, network deny, timeout), but that driver has not passed the adversarial
    matrix on this binary, so the record is stamped `LOCAL_UNSANDBOXED` and never `SANDBOX_QUALIFIED`.
    Third, `evidence::put_with_tier` refuses a trusted label while `is_qualified()` is false. Without a
    declared command the agent still cannot complete a mission; with one, it can - and the tier says
    plainly that the driver, not the test, is what remains unproven. The record covers the working
    tree at the moment of the run, exactly like item 14: if you apply the proposed patch afterwards,
    the evidence predates it and does not cover the applied tree.

## Truthful per-turn receipts: limits (2026-12-24)

- **`docode receipts [mission] [--last] [--format md|json]` reads persisted local records only.** It
  reports the mission objective, files from the stored patch/journal, `test_log` evidence commands
  with exit code / timed-out when recorded, tool failures from the audit tail, the verification
  verdict (`VERIFIED` / `NOT_TESTED` / `FAILED`) and evidence tier, and provider-reported usage only.
  Missing facts print `not recorded` instead of being inferred. `approval` in each command record is
  `not recorded` today because `test_log` evidence does not persist it.
- **Receipts are not a safety certification and do not cover shell side effects.** A receipt is
  labelled `local_record_only` and `not_safety_certification`; `docode undo` restores patch
  checkpoints only, and anything a shell command changed is not covered by undo.

## The one sentence this build can defend

On this machine, the binary refuses to claim a change works unless a trusted command ran and the
receipt checks out - and it proves that refusal with tests. Everything above is the distance between
that and "a coding agent you can rely on".
