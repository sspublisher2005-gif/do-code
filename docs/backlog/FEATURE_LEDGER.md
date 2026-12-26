# Do Code — Feature Ledger (single source of truth)

**Status:** LIVING DOCUMENT. Every feature idea goes here first. Nothing is "forgotten" — if it is not in this ledger, it does not exist as a plan.
**Created:** 2026-11-21 · **Governed by:** Rule 1 in `/docs/PDR.md` — keep only what beats alternatives; delete the rest.
**Evidence base:** `/docs/research/*` (4 agents, committed c36b9d7), fact-check (5262006), PDR (6017bef).

## Status definitions
- **HAVE** — implemented in code (cite file:line).
- **FOUNDATION** — partial scaffolding; named capability absent.
- **V1.0** — required before first publication (the "full version" gate).
- **V1.1+** — planned after V1.0 passes.
- **FUTURE** — parked; see `/docs/backlog/FUTURE_PARKING.md` for unpark conditions.
- **WATCH** — external technology to monitor, not build.
- **DELETED** — rejected under Rule 1; reason recorded, do not resurrect without new evidence.

## V1.0 RELEASE GATE — "full" means ALL of these pass, not all features exist
1. 26-case Windows sandbox matrix PASS with retained hash + runner fingerprint; `is_qualified()` evidence-driven.
2. `process.run` executes only inside qualified sandbox, with receipts.
3. Bounded repair loop ≤2; false-success rate = 0 on 30-task eval.
4. Invariant ledger, hard-to-fool verifier, glob-aware deny boundary, invocation-level policy, anti-slop gate.
5. One-command signed install + uninstall/rollback.
6. Published eval table with method, date, and limitations.
If any fails → do not publish. This is the honest version of "full".

## Stable V1.0 scope — 2026-12-21

**Target:** first stable release, not beta. Stable means the V1.0 release gate above passes **and** the stable blockers below ship. No "stable" label before the gate passes; no scope expansion from the beta list.

**Stable blockers to ship:**
- Truthful harness: persistent session transcript with `sessions` / `--continue` / `--resume`; typed terminal reasons (`unknown`/refusal/overflow/throttle/budget); no retry after partial output; non-success on budget exhaustion/refusal; invariant ledger outside compaction; compaction validation that refuses dropping last-round user/tool/assistant content and never replaces history on failure; truthful per-turn receipt; stable prompt/tool snapshot and provider-reported usage only.
- Provider honesty: classify context overflow vs throttle/quota/payload-too-large/structured refusal before compaction or retry; a refusal is never a completed answer.
- Sandbox/proof: green Windows AppContainer+Job Object qualification bound to the exact release binary; `process.run` only inside a qualified sandbox; Windows case-insensitive/UNC path boundary hardening; MCP credential-argument refusal; default driver stays honestly labelled `filesystem_jail:false` / `network_jail:false` unless qualified.
- Benchmark/release: 10-task real-model benchmark with failing baseline and recorded metrics; false-success = 0; published eval table with method/date/limits; signed/checksummed install + uninstall/rollback.
- Small UX truths: show the assistant's answer when no patch is proposed; show blocked/needs-user state without inventing completion.

**Explicitly NOT in stable V1.0 (keep parked unless a new measured need appears):**
- Plugin/hook ecosystem, hook marketplace, general skills runtime, project hooks.
- Native memory store, embeddings/vector DB, external/remote memory.
- LSP / tree-sitter repo map (C-010 / V8-001 remain parked).
- Parallel swarms, rate-limit governor, daemons, worktree teams, JS code mode, serverless/cloud.
- Server mode/multi-user auth, desktop/web surfaces, browser tool, model OAuth/cost tables.
- Model-written auto-compaction (V8-007) unless the benchmark proves deterministic compaction loses required facts.
- Containers/WSL2/devcontainer default; Linux/macOS sandbox claims before Windows qualifies.
- Copying proprietary Antigravity/Claude Code internals or UI/prompt text.

---

## A. Security & trust (moat candidates)

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| A-001 | Fail-closed completion gate (`complete()` refuses without verified test_log) | HAVE | — | `workflow.rs` `completion_allowed` + `verify()`/`complete()`; model review/security opinions are advisory, not gate inputs |
| A-002 | SHA-256 content-addressed, project-bound evidence manifests | HAVE | — | `evidence.rs:39-112,191-212` |
| A-003 | Mission state machine + illegal-transition rejection | HAVE | — | `workflow.rs:98-99,318-319,1033-1077` |
| A-004 | Append-only audit log on every material event | HAVE | — | `audit::append` call sites; `docs/PDR.md:56` |
| A-005 | Windows AppContainer + JobObject + DACL + env allowlist | HAVE (unqualified) | — | `sandbox.rs`; `sandbox self-test` PASS with receipt 2026-11-25; `is_qualified()=false` |
| A-006 | Windows AppContainer + Job Object adversarial matrix (20 applicable cases) + evidence-driven `is_qualified()` | HAVE | V1.0 | GitHub Actions run `51836054578` on commit `85ada99`: both `windows-2022` and `windows-2025` jobs succeeded, each emitted a `QUALIFIED`, `disposable-vm`, 20/20 record bound to its packaged CI-built `docode.exe` (`88df673f…`, `2249441a…`, independently re-hashed and matched), and uploaded `docode-qualified-85ada99…` artifacts; earlier run `51824992591` on `908c355` also passed 20/20 on both runners; workflow gate rejects non-`WINDOWS_QUALIFIED` runs; later commits need their own run; Linux/macOS wrappers remain unqualified; local laptop-safe report remains `BLOCKED`. Evidence: `.github/workflows/sandbox-matrix-windows.yml`, `src/qualification.rs`, run `51836054578` artifacts |
| A-007 | `process.run` inside qualified sandbox | HAVE (gated) | — | `tools.rs` policy denies unless `is_qualified()`; advertised to the model only when qualified (`provider.rs` `tool_schemas(bool)`); receipt stored as verified `test_log` |
| A-008 | Execution receipts {argv, cwd, exit, output hash, patch hash, timestamp} | HAVE | V1.0 | Sandbox receipts (`run_captured_command` / `run_contained_in_project` in `sandbox.rs`) carry `argv`, `cwd` (validated working directory), `exit_code`/`timed_out`, `output_sha256`/`output_bytes`/`output_log`, `patch_hash` (null until a patch is stored), and `timestamp`; test `workspace_allowlisted_driver_labels_receipt_and_captures_both_streams` asserts the receipt keys. Test evidence is bound to the stored patch: `patches::stored_patch_sha256` adds `patchHash` metadata in `localtest::record`, `verify_flow` baseline/post runs, and agent `test_log` records; tests `stored_patch_hash_is_none_without_patch_and_binds_with_one`, `tool_output_is_redacted_before_it_reaches_the_model`; terminal E2E verifies receipt/evidence flow |
| A-009 | Invocation-level `(command,args,cwd)` policy | HAVE | V1.0 | `risk::evaluate_invocation(argv, cwd, declared_test)` decides each process request before spawn: declared test command allowed, Safe/Normal local commands allowed, destructive/credential-shaped commands denied, shells (`cmd`/`powershell`/`pwsh`/`bash`/`sh`/`wscript`/`cscript`/`mshta`), network fetches and installs require approval (refused as `approval_required` because `process.run` cannot ask interactively), and cwd must be a workspace-relative existing non-sensitive directory without symlinks; `tools.rs` enforces it for `process.run`; `sandbox::run_in_project_in` runs and records the validated cwd in the receipt; tests `invocation_policy_decides_command_args_and_cwd_before_running`, `invocation_policy_refuses_destructive_and_shell_calls_before_spawn`, `run_in_project_in_accepts_only_workspace_relative_existing_directories` |
| A-010 | Glob-expanded deny-by-default path boundary (Windows), including case-insensitive drive/UNC/machine/workspace matching | HAVE | V1.0 | Path jail is deny-by-default and resolves symlink/alias/ADS variants; protected-path, credential-argument and test-lock comparisons use Unicode case folding with mixed-case tests; `files::expand_glob` expands `*`/`?`/`**` only for `workspace.list` and `docode files list`, deny-by-default over the already-filtered workspace listing, Unicode case-insensitive matching, re-checking the sensitive floor; absolute/drive/UNC/`..`/`:`/`[...]` patterns refused; literal file tools refuse glob syntax (`glob patterns are only accepted by workspace.list`); tests `glob_expansion_is_deny_by_default_and_case_insensitive` + terminal E2E `files list "**/*.py"` / `**/.env*` / `../*` |
| A-011 | Secret redaction **before** model sees tool output | HAVE | V1.0 | Every tool output passes `redaction::redact` + `safe_terminal` at the single exit of `tools::execute_with` before `ToolResult` reaches the model; MCP `call_text` redacts; context building/render redacts selected file contents and task text; skills and `message_store` redact stored transcripts; `process.run` logs are redacted after close; tests `tool_output_is_redacted_before_it_reaches_the_model`, `files::tests::search_previews_redact_credentials_before_terminal_display`, `context::tests::t03_sensitive_path_task_selects_no_secret_file_and_no_secret_value`, `message_store::tests::transcript_appends_redacted_messages_and_validates_hash_chain`, `redaction` unit tests; pattern-based (known key/token shapes), not semantic secret detection |
| A-012 | Invariant ledger outside compaction | HAVE | V1.0 | `agent_loop.rs` `InvariantLedger` stores task + `ANTI_SLOP_RULES` + untrusted-data rule outside the transcript, is built once per run, and is verified against the rebuilt prompt after every compaction; a failed check refuses compaction and leaves history intact; `agent.context_compacted` audit records `invariants=verified` + digest; test `invariant_ledger_stays_outside_compaction_and_is_verified` |
| A-013 | Anti-slop gate on patch write (no `todo!`/placeholder) | HAVE | V1.0 | `workflow.rs` `placeholder_count`/`reject_new_placeholders` refuses newly introduced `todo!()`, `unimplemented!()`, `TODO: implement`, `FIXME: implement`, `raise NotImplementedError` in edits/creates while allowing existing markers unrelated to the edit; test `placeholder_code_introduced_by_a_patch_is_rejected` |
| A-014 | Hard-to-fool verifier; rules agent cannot edit | HAVE | V1.0 | `testlock.rs` `is_verification_config`/`require_mutable` refuses every agent tool/rename/patch mutation of `docode.config.toml` (even with `--unlock-tests`), so the declared test command cannot be weakened by the agent; existing test files stay locked; `workflow::VerificationReport::test_files_changed_by_agent` lists test files changed by the mission, printed by `verify` as “agent changes are not independent verification” and included in `--json verify`; tests `verification_config_cannot_be_edited_by_the_agent`, `changed_test_files_are_reported_as_not_independent_verification`; real E2E/property tests remain the project's own suite |
| A-015 | Zero-telemetry proof + SBOM + signed binary | PARTIAL | V1.0 | SBOM regenerated (`sbom/docode-cli.cdx.json`, generator tests 5/5); zero-telemetry source scan added (`scripts/verify_zero_telemetry.py`, run by `check.ps1`): no telemetry-like crates in Cargo.toml, network primitives only in `provider.rs`/`probe.rs`, hardcoded URLs only provider defaults/loopback/doc comment; signed binary still missing (no code-signing certificate or public release; `docs/INSTALL.md` still calls the build unsigned) |
| A-016 | Approval gates + checkpoints + tamper-evident audit | HAVE | — | `patches.rs` checkpoints; `evidence.rs` |
| A-017 | Cryptographic/SCITT action receipts | DELETED | — | no demand signal; our SHA-256 manifests suffice |
| A-018 | "Crypto audit trail" as a marketed feature | DELETED | — | no primary source users want it |
| A-019 | Evidence tier on every record and report (`SANDBOX_QUALIFIED` / `LOCAL_UNSANDBOXED` / `NONE`), and a mission can only complete on a passing test record from one of those two tiers, never on model opinion | PARTIAL | beta | Shipped 2026-11-27: `evidence::EvidenceTier`, stamped as `metadata.evidenceTier`, printed by `agent`, `session`, `verify`, and named again in the `complete` confirmation. **Correction 2026-12-01:** the stricter rule "only `SANDBOX_QUALIFIED` satisfies `completion_allowed`" is NOT what ships - `workflow.rs:1319` accepts either tier, because `record-test` lets a human run the test when no sandbox is qualified, and no machine is qualified today. Tests: `workflow::tests::a_passing_local_run_satisfies_the_gate_and_is_never_trusted`, `...::a_failing_or_unlabelled_local_run_never_satisfies_the_gate`. The old citation `a_local_unsandboxed_test_can_never_complete_a_mission` no longer exists. Until the strict rule ships, "Completed" means "a real test run is recorded and its tier is printed", not "it ran in a sandbox" |
| A-020 | Fixture sandbox spot check + single fail-closed qualification writer | HAVE | beta | 2026-11-28: `scripts/sandbox_spotcheck.ps1` (8/8: source read-only, outside read denied, network denied, source hash + `Cargo.lock` unchanged, writes only where granted, rustc reachable, and a real `cargo test --locked --offline` compiles, links and passes inside the sandbox); `sandbox_adversarial_windows.py --self-test` 12/12 (19/20 and failing/duplicate/unknown reports refuse, 20/20 writes a binary-bound record); `scripts/qualify.ps1` deleted. Found and fixed: inherited read ACE silently blocked the `target/` write grant; toolchain unreadable; linker/toolset not discoverable without a Developer Prompt. Still not a qualification |
| A-021 | Mutating tools journal before/after hashes and pass the risk/approval gate | HAVE | beta | 2026-11-28: `tools::MutationContext`; every create/overwrite/delete/rename writes to `MutationJournal` (rename records both paths); `risk::score_mutation` makes delete/overwrite Reviewable, and Ask is fail-closed in a tool call (refused with `approval_required` until `docode approvals allow <action>`). Tests: `mutations_are_journaled_with_before_and_after_hashes`, `mutating_tools_ask_before_deleting_or_overwriting`, `cli_smoke::approvals_allow_persists_a_project_approval`. Closes Task #1 rows g and h |
| A-022 | MCP credential-argument refusal: apply credential-argument checks to MCP server commands/args before spawn | HAVE | V1.0 | `src/mcp.rs` `reject_credential_arguments` runs before spawn using `sandbox::credential_argument` (case-folded) with bounded/redacted error; test `mcp::tests::mcp_credential_arguments_are_refused_before_spawn` |
| A-023 | Exact-digest approval + workspace trust for any project-supplied hooks/MCP config | PLANNED | V1.1 | Codewhale `crates/engine/src/hooks/authority.rs:26-83` (SHA-256 digest, symlink refusal, trust gate); not part of V1.0 because Do Code has no project hook system. |

## B. Core loop & execution

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| B-001 | Bounded agent loop: 24 turns / 40 steps / 3 stalls / 30 min, doubled for tasks the classifier calls Complex (48 / 80 / 3 / 60) and never reduced below the configured floor | HAVE | — | `agent_loop.rs:20-21,307-322`; `loopctl.rs:16-33,66-105`; `LoopPolicy::scaled_for` + `loopctl::tests::budgets_scale_up_for_complex_tasks_only`. Policy choice, not a measured need: no fixture yet requires the extra room |
| B-002 | Typed tools: validate → policy → audit | HAVE | — | `tools.rs`; integration test in `tests/agent_loop.rs` |
| B-003 | Parallel independent tool calls; sequential edit/verify | HAVE | V1.0 | `--parallel N` (1..=4, default 1) runs independent read-only tool calls from one model turn concurrently via `tools::execute_batch`; process execution, mutations and patch apply stay serial; tests `tools::tests::parallel_reads_keep_call_order_and_match_serial_results`, `tools::tests::parallel_batch_does_not_run_process_calls_concurrently`, `tools::tests::is_read_only_tool` coverage; G-011 (founder-approved 2026-11-26) is the shipped form |
| B-004 | Bounded repair loop ≤2 with fail→fix→rerun | HAVE | — | `agent_loop.rs` `REPAIR_LIMIT=2`; policy denials, invalid arguments and failed tools all count; unit + integration tests. Since 2026-12-01 a whole-file replacement that drops a declared function is a repairable rejection, not an applied patch (`workflow::tests::whole_file_replacement_that_drops_a_function_is_refused`) |
| B-005 | Freeform patch grammar (Codex `apply_patch.lark` spec) | PLANNED | V1.1 | Apache-2.0 spec; keep our preimage hashes |
| B-006 | Compaction safety: checkpoint separate from replacement history; validate that last-round user messages, tool calls/results, and assistant output survive; exactly one checkpoint; failed/invalid compaction never replaces history | HAVE | V1.0 | `agent_loop.rs` `COMPACTION_MARKER` / `validate_compacted_transcript` / `CompactionDecision`: one marker, last-two-turn survival, marker stripping on repeat compaction, refusal audits `agent.context_compaction_refused` and prints “history was not replaced”; tests `compaction_validation_requires_one_marker_and_last_round_survival`, `repeated_compaction_keeps_exactly_one_checkpoint_marker`; deterministic 75% cap kept, no model call |
| B-007 | Frozen prompt prefix + tool snapshot + tool output token limits; cache-friendly stable prefix | HAVE | V1.0 | `agent_loop.rs` freezes `system_prompt` after MCP index and builds the tool schema snapshot once before the loop; dynamic context/transcript remain in the user message; provider usage remains provider-reported only; existing output clipping caps retained |
| B-008 | Resume at transaction boundary, no duplicate side effects; persistent session transcript supports it | HAVE | V1.0 | `resume <id> --continue` reuses the mission id/evidence namespace and seeds the persisted message transcript as opening context (`agent_loop.rs::continue_mission`/`transcript_from_messages`); integration test `tests/agent_loop.rs::resume_continue_reuses_the_mission_and_its_persisted_transcript` proves no second mission is created, stored file side effects are not duplicated, and the prior turn appears in the continued prompt; interactive session persistence via C-023 |
| B-009 | Immutable keep/revert evaluator | HAVE | V1.0 | `evals/run_eval.py` takes a harness-owned byte snapshot of the fixture before the agent runs; a passing check keeps the applied change (`kept: true`), a failing or erroring check restores the original fixture bytes (`reverted: true`); acceptance checks and `reference.py` live in the harness process outside the evaluated workspace, so the agent cannot edit them; selftest (`python evals/run_eval.py --selftest`) covers 34 tasks plus a keep/revert instrument check (0 problems) |
| B-010 | Spec-first TDD (test before implementation) | HAVE | V1.0/V1.1 | `contract::MissionContract::derive` builds the goal, allowed/forbidden paths, required tests and rollback plan from the task, context and tester test plan before the coder runs; `validate()` now requires at least one required test/acceptance check (`contract_without_required_tests_is_rejected`); the contract is stored as `contract` evidence and carried into the task board acceptance before implementation; the test step stays `Blocked(TEST_PLAN_ONLY_NOT_EXECUTED)` until a passing `test_log` exists. Scope: spec-first requirements and execution evidence are gated; it is not an interactive red-green micro-cycle, and single-agent missions rely on the final test/evidence gate rather than a stored contract |
| B-011 | Mutation gate (cargo-mutants style) | FUTURE | — | Rule 1: eval first, delete if it doesn't catch fake tests |
| B-012 | Self-host: Do Code builds another coding agent | FUTURE | — | keep only as proof of engine strength |
| B-013 | 1000-micro-decision coherence | DELETED | — | METR: not possible as framed |
| B-014 | `docode agent --allow-unverified-proposal` (default off): accepts a proposal with no executed test, stamped UNVERIFIED in stdout, evidence `produced_by`, audit event, and implement `failure_code`; `complete`/`verify` unchanged; `apply --remember` refused without a verified test_log | HAVE | beta | ADR-001; `agent_loop.rs:44,420,453,480`; `main.rs:816-827`; `tests/agent_loop.rs` (T1–T5 + guard) |
| B-015 | Advertised tool list equals the policy (no wasted turns on denied tools, no hidden executable tool) | HAVE | — | `provider.rs` `tool_schemas(bool)`; `agent_loop.rs` `agent_system(bool)`; tests `process_run_is_advertised_exactly_when_policy_allows_it`, `prompt_advertises_process_run_only_when_qualified` |
| B-016 | Typed terminal reasons: explicit `unknown` when completion evidence is missing; refusal/overflow/throttle/budget are distinct non-success stops; budget exhaustion never becomes success; JSON/error paths carry the reason; no retry after partial streaming output | HAVE | V1.0 | `agent_loop::TerminalReason` + `classify_terminal_error`, outcome reasons and `main.rs`/`session.rs` error reasons; unit test `terminal_reasons_classify_failures_and_only_resolved_is_success`; streaming `INTERRUPTED` after output; D-005 |
| B-017 | Truthful per-turn receipt: tools run, files changed, test evidence tier, what was not verified, provider usage only when reported | HAVE | V1.0 | `src/receipts.rs` `docode receipts <mission> [--format md|json]` / `--last`: prompt, files from patch/journal, commands from test_log evidence (exit/timed_out, approval “not recorded”), tool failures from audit tail, VERIFIED/NOT_TESTED/FAILED verdict, evidence tier, provider usage only if reported, explicit “not recorded”, claim labels, “shell-command side effects are not covered by undo”; never invents facts |
| B-018 | Provider error classification before compaction/retry: context overflow → compact / classified; throttle/quota/payload-too-large/auth/structured refusal → not compaction and never success; permanent errors do not escalate to another route | HAVE | V1.0 | `provider::ProviderErrorClass`, `classify_provider_error`, `refusal_reason`, `is_permanent_provider_error`; tests `provider_error_classes_distinguish_permanent_and_transient_failures`, `context_overflow_is_classified_without_echoing_body_or_retrying`, `structured_refusal_is_a_non_success_provider_error`; route test updated |
| B-019 | Separate validation/policy/approval counters from real tool-execution failures; guard repeated identical failing tool calls | HAVE | V1.0 | `agent_loop.rs::FailureBudgets` counts invalid-argument rejections, policy denials, approval refusals and real execution failures separately (each with its own `REPAIR_LIMIT` message); an identical failing tool call (same tool, args and failure output/fingerprint) stops on its second occurrence instead of re-running; MCP/process/subagent failures route through the execution budget and successful tools reset it; unit test `failure_budgets_separate_refusals_and_guard_identical_failures`; integration tests `an_identical_failing_tool_call_stops_instead_of_repeating`, `three_rejected_tool_calls_exhaust_the_rejected_repair_budget`, and rejection-vs-execution budget test; implemented at founder instruction before the 10-task benchmark (benchmark still absent, no benchmark claim made) |

## C. Context, memory, planning

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| C-001 | Bounded repo index + deterministic ranking | HAVE | — | `context.rs:21-29,199-320,237-308` |
| C-002 | Spec-first contract gate | HAVE | — | `contract.rs:28-80`; stored as evidence `workflow.rs:560-586` |
| C-003 | Task board per-file locks + dependency DAG | HAVE | — | `taskboard.rs` (per PDR) |
| C-004 | Complexity classification + per-role routing | HAVE | — | `workflow.rs:399,419,618`; `router.rs:16-23,63-82`; since 2026-12-01 the same classifier also sets the single-agent budget (`agent_loop.rs` `classify_task` -> `LoopPolicy::scaled_for`) |
| C-005 | Compact brace-matched repo outline (top-level symbols + ranges) | DONE | V1.0 (Module 3) | src/outline.rs; docode outline CLI |
| C-006 | Context hygiene: clear re-fetchable tool results, file-backed state | PLANNED | V1.1 | Anthropic "context rot"; issues #17428/#27242 |
| C-007 | Narrow in-repo memory + staleness lint (no auto-delete) | FOUNDATION | V1.1 | `memory.rs:20-40,188-201,258-266,336-352,602` |
| C-008 | Portable session/memory + config import (CLAUDE.md/AGENTS.md) | PLANNED | V1.1 | power-user churn; portability gap 26/30 |
| C-009 | `program.md`-style project contract | PLANNED | V1.1 | Karpathy autoresearch; 21/30, 10/10 feasibility |
| C-010 | Real LSP / tree-sitter repo map (as the default context builder) | DELETED | — | Aider owns the repo map since 2023. Counter-evidence is one user report (claude-code#45132, 99 reactions) that a Serena MCP server was an order of magnitude slower than grep — anecdote, not our benchmark. Kept instead: brace outline (`outline.rs`). Cost: cross-module rename is less precise. Reopen only if the outline measurably loses on a real task (`FUTURE_PARKING.md:54`) |
| C-011 | Self-pruning memory (branding) | DELETED | — | Mem0 is ADD-only; use C-007 instead |
| C-012 | Supervisor + worker context separation | FUTURE | — | 15× tokens; weak coding payoff (Anthropic) |
| C-013 | 1M-token context window | FUTURE | — | model-dependent; we don't control models |

## D. Providers & models

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| D-001 | Multi-provider router + ordered fallback | HAVE | — | `router.rs`, `provider.rs`; both the multi-role pipeline (`workflow.rs:989`) and the single agent loop (`agent_loop.rs` `route_action`: retry an empty reply, then escalate once per configured route) walk the chain |
| D-002 | Cost honesty: "unknown" unless provider-reported, never zero | HAVE | — | `workflow.rs:1229-1280`; our rule |
| D-003 | Cost-tier config Cheap/Standard/Strong (configure, not build) | DONE | V1.0 (Module 2) | src/router.rs (tiers, role_tiers) |
| D-004 | Local models (Ollama / LM Studio) | FOUNDATION | V1.1 | table stakes: OpenCode/Codex/Crush all have it; Rule 1 conditional |
| D-005 | TTY-only SSE streaming; piped/plain output stays byte-identical; non-TTY keeps `stream:false`; no silent re-request after output shown; failure before output falls back once with a stderr note | HAVE | V1.0 | `provider.rs` `openai_stream_enabled` / `read_streaming_response`: OpenAI-compatible/ollama on TTY sends `stream:true`, prints redacted deltas, uses `parse_sse_chunks`, returns `INTERRUPTED` if stream fails/stalls after output, falls back once non-streaming before output; test `streaming_is_enabled_only_for_openai_compatible_on_a_tty` |
| D-006 | Structured JSON output | FOUNDATION | — | agent loop parses single JSON object |
| D-007 | Cost-based mission stopping | DELETED | — | violates honesty rule; no hard stops |

## E. Tools & extensions

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| E-001 | workspace.list / read / search | HAVE | — | `tools.rs`; bounded, redacted |
| E-002 | process.run (qualified sandbox only) | DONE | V1.0 | see A-007 |
| E-003 | Git status/diff/log tools (read-only) | FUTURE | — | avoid arbitrary shell |
| E-004 | HTTP/fetch tool | FUTURE | — | needs network policy |
| E-005 | Browser tool | FUTURE | — | isolated runtime only |
| E-006 | MCP stdio client under one policy path | PLANNED | V1.1 | a client means spawning a server process; `process.run` is denied until the sandbox is qualified, so it would be dead code today |
| E-007 | `SKILL.md` loader (on-demand) | HAVE | V1.0 | `src/skills.rs` discovers `.docode/skills`, `.claude/skills`, `.agents/skills`; `agent_loop.rs` includes the index (`:840-845`) and advertises `load_skill` (`:975-978`); `tools.rs:321,574` loads a bounded redacted body on demand. |
| E-008 | Typed lifecycle hooks (pre/post tool, apply, verify) | PLANNED | V1.1 | same sandbox as user tools; never elevate |
| E-009 | Versioned plugin manifest | FUTURE | — | only after 3 internal consumers |
| E-010 | Plugin marketplace | DELETED (early) | — | signing/rollback absent |
| E-011 | ACP adapter (Agent Client Protocol) | HAVE | V1.0 | `src/acp.rs`; v1 JSON-RPC on stdio: initialize, authenticate, session/new, session/prompt, session/update; `session/load` refused; test `acp_speaks_json_rpc_on_a_pipe_and_keeps_stdout_clean` |
| E-012 | WASM tool modules | WATCH | — | sandboxed analysis, monitor only |

## F. Multi-agent & worktrees

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| F-001 | Sequential specialist roles (honestly named, NOT agents) | HAVE | — | `workflow.rs`; `teams.rs` says sequential perspectives |
| F-002 | Git worktree isolation per task | FUTURE | — | Emdash sub-second start; not needed for V1.0 |
| F-003 | Conflict-notify (file-touch index → typed notices, no locks) | PLANNED | V1.1+ | jcode MIT spec; 27/30 ranked — after sandbox qualifies |
| F-004 | DM/broadcast agent channels | FUTURE | — | jcode spec; cross-swarm DM only |
| F-005 | Self-dev loop (build/test/reload own binary) | FUTURE | — | jcode spec; proof-of-engine only |
| F-006 | Sub-second task start | FUTURE | — | requires daemon; trade-off vs lightweight |

## G. UX & surfaces

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| G-001 | CLI command surface (~29 commands) | HAVE | — | `src/main.rs` |
| G-002 | JSON / non-interactive CI mode | HAVE | V1.0 | Global `--json` prints one machine-readable JSON object for `init`, `doctor`, `files` (list/read/search), `index`, `context`, `agents`, `outline`, `audit`, `config show`, `mission` (list/show/messages), `evidence` (list/show), `tasks`, `contract`, `approvals` (show/allow/remove), `risk`, `sessions`, `receipts --format json`, `agent`, `apply`, `verify`, `resume` (inspect and `--continue`), `complete`, `record-test`, `undo`; text output without the flag is unchanged; test `cli_smoke::json_mode_emits_one_parseable_object_for_inspection_commands`; interactive `session`/`acp` keep their own protocols and hidden ops utilities (`freeze`, `sandbox`, `mcp`, `memory`, `pilot`, `decisions`, `lessons`, `receipt-verify`) remain human/ops text |
| G-003 | Guided mode for non-coders (3–5 clarify questions, plain English) | PLANNED | V1.1 | HN 47650080; setup simplicity is the switch condition |
| G-004 | Expert power mode | FOUNDATION | V1.0 | CLI flags; progressive disclosure |
| G-005 | Team/enterprise policy mode | FUTURE | — | SOC2/SSO 12–18 months |
| G-006 | TUI | HAVE | V1.0 | `src/tui.rs`: line mode with ANSI colour, `/theme dark\|contrast`, all model text redacted; piped stdin/stdout keeps the plain text byte-for-byte. The banner names the repository whose files are sent to the model; a one-line `working...` note on stderr (only when stderr is a terminal) removes the multi-minute silence; the status line reads `mission <id> - needs review: run the test - 3 model requests in 41.0 s`, and `--allow-writes` shows as `docode [writes]> ` because that flag allows un-diffed edits. Verbatim `\\?\` paths are shown the way a user types them. The full-screen alternate-buffer TUI was deleted (2026-12-16); `docode tui` is a line-mode alias of `docode session` and works on a pipe. |
| G-012 | In-session test record and mission status (`/test`, `/status`) | HAVE | V1.0 | `src/session.rs`; `/test <command>` calls the same `localtest::record` as `docode record-test` (whitespace argv, no shell, 900 s timeout) on the last mission, so the product's only claim is reachable without leaving the surface that made the change; `/status` reuses `workflow::verify`. Tests: `cli_smoke::session_help_and_status_work_without_a_model_or_a_mission` |
| G-010 | Adaptive communication layers 1/2/3 (plain  plan  full diff/logs) | PLANNED | V1.1 | `docs/PDR.md` user requirement |
| G-011 | `--parallel N` (1..=4) for independent read-only tool calls | HAVE | V1.0 | Founder-approved 2026-11-26, supersedes the earlier freeze. `tools::execute_batch`; process runs and writes stay serial; a turn may now return several tool calls instead of silently using only the first |
| G-007 | Desktop (Tauri / Iced) | FUTURE | — | after stable API |
| G-008 | Autonomy slider (design rule + config) | PLANNED | V1.1 | Karpathy: HIGH confidence; not marketed as separate feature |
| G-009 | Visual/GUI diff verification | PRINCIPLE ONLY | — | Karpathy needs it; CodeRabbit owns implementation — no custom build |
| G-013 | Show the assistant's answer when no patch is proposed | HAVE | V1.0 | `main.rs` shorthand/agent/JSON, `session.rs`, `acp.rs` print the bounded, redacted model answer when no patch is proposed; test `features81_cli::no_patch_agent_output_shows_the_model_answer_in_text_and_json` |

## H. Product, release, platform

| ID | Feature | Status | Target | Evidence / decision |
|---|---|---|---|---|
| H-001 | One-command signed install + uninstall/rollback | PARTIAL | V1.0 gate | `scripts/package.ps1` + `scripts/install.ps1`: unsigned zip, SHA-256 checked (refuses a mismatch), installs to `%LOCALAPPDATA%`, `-Uninstall`, never edits PATH. Signing still missing |
| H-002 | 30-task eval + published number (false-success=0) | PARTIAL | V1.0 gate | `evals/run_eval.py` + `results-2026-11-26.json`: 28/30 proposals, instrument self-tested. False-success is **structural** (no qualified sandbox) and is labelled as such; not yet earned |
| H-003 | Terminal-Bench as optional eval harness | FUTURE | — | real repo; vendor scores UNVERIFIED |
| H-004 | Reproducible build + SBOM | PARTIAL | V1.0 | SBOM exists; reproduction not proven |
| H-005 | Docs: 60-second quick start + honest limits | PARTIAL | V1.0 | README exists; needs rewrite |
| H-006 | Published comparison table with method/date/limitations | HAVE | — | `docs/BETA_STATE_2026-11-26.md` §3; labels [R]/[D]/[C], dated, no head-to-head benchmark claimed |
| H-007 | First-user feedback loop | PLANNED | after V1.0 | feedback before features |
| H-008 | Cross-platform CI (8 legs) | HAVE | — | Rust 1.88/1.99 × 4 OS legs |
| H-009 | Linux sandbox (bwrap + Landlock + seccomp) | FUTURE | — | only after Windows qualifies |
| H-010 | macOS sandbox | FUTURE | — | only after Linux qualifies |
| H-011 | Enterprise SOC2/SSO/audit compliance | FUTURE | — | 12–18 months; validate 10 interviews first |

## 2026-12-16 build — what changed, with evidence

| ID | Change | Status | Evidence |
|---|---|---|---|
| A-011 | Sandbox capture keeps 256 KiB head + 768 KiB tail with one elision marker, and streams the untruncated, redacted log to `.docode/tool-output/process-<uuid>.log`; the receipt carries `output_log`/`output_truncated`; `sandbox exec` prints the same head+tail idiom and names the full log | HAVE | `sandbox.rs:36-108,541-666,1133-1205`; live: 3.15 MB log stdout has FIRST+LAST+`bytes elided`, saved log 3,148,976 B |
| A-012 | Driver grants READ on the resolved executable's directory (best effort, never a drive root or bare `%USERPROFILE%`) and a create-only `Cargo.lock` right for cargo projects | HAVE | `sandbox.rs:93-108,552-605`; live: `python -c "print(1)"` exit 0, fresh `cargo test` exit 0 with `Cargo.lock` created |
| A-013 | The evidence meaning clause no longer claims "no sandbox" when the AppContainer ran it | HAVE | `evidence.rs:340-342` |
| B-011 | `workspace.write` then `final` no longer fails: proposals for paths the mission journal already wrote are dropped, and an empty proposal is accepted when the journal changed the tree | HAVE | `agent_loop.rs` `files_not_in_journal` + Final branch; unit test `a_journaled_path_is_not_proposed_again` |
| B-012 | Context ranking: source extensions +10 so the edit target beats prose; a file that mentions a credential is indexed and packed redacted instead of dropped | HAVE | `context.rs:93-108,288-315`; live: `docode context "fix the sandbox capture bug"` selects `src/sandbox.rs` (was selectable never), pack has `[REDACTED`, no plain key, sha = disk sha |
| B-013 | `model.context_window` (default 128000, validated 8000..2000000) derives the pack ceiling; the loop prints `context: N bytes, about P% of the window` | HAVE | `config.rs:45-70,200-215`; `context.rs` `pack_percent`; live banner `19% of the 128000 token window` |
| B-014 | `--offline` refuses every remote endpoint for the run, whatever the config says | HAVE | `config.rs` `force_local_only`/`is_local_only`, `provider.rs:148,555`; live exit 1 "local-only mode (config or --offline)" |
| B-015 | `--receipt` lists the mission's evidence receipts after `agent` | HAVE (compile + unit coverage only) | `main.rs` Agent arm; needs a live model run to observe |
| C-001 | Full-screen alternate-buffer TUI deleted (−915 lines); `docode tui` is `docode session` and works on a pipe | DELETED (Rule 1) | `src/tui_full.rs` gone; live: piped `tui` exit 0 |
| C-002 | Unknown `/command` is an error, never a paid model call; `/help`, `/status`, `/rewind` work without `--live`; `/rewind` restores through `patches::undo` | HAVE | `session.rs:173-243`; live: `/compact` and `/rewinder` rejected, `/rewind` → `no mission yet`, exit 0 |
| C-003 | Rename preview prints `path -> destination` | HAVE | `patches.rs:355-362` + unit test |
| C-004 | `docode-cdx.json` (235 KB, regenerable) deleted from the tree | DELETED | `scripts/generate_sbom.py` regenerates it; no reference in any script or doc |
| C-005 | `docode resume <id> --continue` re-enters the loop on the same mission, with the persisted message record as opening transcript | HAVE | `agent_loop.rs` `continue_mission`/`resumable_status`/`transcript_from_messages`; `main.rs` `Command::Resume`; unit tests + `tests/stage4_cli.rs` (missing consent / missing mission) |
| C-006 | `/rewind <turn>` resolves to the existing `patches::checkpoints` order (`checkpoint_for_turn`), listing shows turn numbers | HAVE | `patches.rs` `checkpoint_for_turn` + test `rewind_turns_follow_the_existing_checkpoint_order`; `session.rs` /rewind handler; CLI test `session_rewind_turn_without_a_mission_says_so` |
| C-007 | Transcript cap derived from `model.context_window`; live per-turn context %; deterministic compaction at 75% with audit entry | HAVE | `config.rs` `transcript_prompt_bytes`; `agent_loop.rs` `compact_transcript_for_window` + prompt loop; tests `compaction_triggers_only_at_seventy_five_percent`, `the_cap_never_splits_a_utf8_character` |
| C-008 | Dead code removed: `ContextFile::relevance` field; test-only `append_bounded` helper | DELETED | `context.rs` struct; `sandbox.rs`; capture tests still pin head+tail behaviour |
| C-009 | Zero-friction entry: bare `docode` start screen; `docode "<task>"` in a terminal sends the typed prompt to the configured provider and asks only before applying a patch; on a pipe it refuses unless `--yes` (names the target and the explicit agent flags) and auto-creates local config | HAVE | `main.rs` `run_prompt_shorthand`, `Cli.prompt`; CLI tests `bare_docode_offers_the_prompt_shorthand_and_keeps_the_session_line`, `a_bare_prompt_without_a_terminal_never_sends_and_names_the_explicit_form` |
| C-010 | XML `<tool_call>` fallback + no-tools prompt hint | HAVE | `provider.rs` `xml_tool_calls`, `TOOL_CALL_FALLBACK_HINT`; unit tests + CLI test `xml_tool_call_text_from_the_provider_executes_the_tool` |
| C-011 | `line:2hex \| content` read anchors, stripped back before patch/write matching; unified diff coloured green/red in the session on a TTY, plain on a pipe | HAVE | `tools.rs` `annotate_read`/`strip_read_anchors`; `workflow.rs` build_patch_changes; `patches.rs` `unified_diff`; `tui.rs` `diff`; `session.rs`; unit + CLI test `session_prints_a_plain_unified_diff_on_a_pipe` |
| C-012 | Minimal stdio MCP client (`docode mcp list`/`call`), `[mcp]` config, env allowlist inherited from `sandbox.rs`, mutating tools need `--approve` | HAVE (not exposed to the agent loop) | `mcp.rs`; `sandbox.rs` `ENV_ALLOWLIST`; `config.rs`; CLI test `mcp_lists_tools_strips_credentials_and_gates_mutating_calls` |
| C-013 | Single-step `docode "<task>"` flow: auto-init, agent, colored unified diff, one `Apply changes? [y/N]` (or `--yes`), detected tests, `Status: VERIFIED` / `Status: NOT_TESTED` / `Status: FAILED`; strict mode keeps the explicit pipeline | HAVE | `main.rs` `run_prompt_shorthand`; `config.rs` `detect_test_command`; `tests/default_flow_cli.rs` (6 CLI tests) |
| C-014 | Smart `tests/` lock: new test files allowed in default workspace mode; existing test files and strict mode stay locked unless `--unlock-tests <reason>` | HAVE | `testlock.rs` `new_test_file_permitted` + `require_mutable`; CLI test `default_session_allows_a_new_test_file_but_blocks_editing_an_existing_one` |
| C-015 | Workspace-allowlisted default driver `Driver: WORKSPACE_ALLOWLISTED` (project dir, `ENV_ALLOWLIST`, head+tail capture, redacted log); `--sandbox` / `--mode strict` forces AppContainer on Windows and bwrap/sandbox-exec on Linux/macOS (fail-closed if missing) | HAVE | `sandbox.rs` `run_captured_command`, `enable_workspace_exec`, `set_strict_mode`, `run_in_project`; unit test `workspace_allowlisted_driver_labels_receipt_and_captures_both_streams`; CLI `strict_sandbox_mode_never_auto_applies_the_prompt_flow` |
| C-016 | `/diff` in session: `git diff` in a git repo, else last proposal's unified diff | HAVE | `session.rs`; CLI test `slash_diff_shows_the_last_proposal_diff` |
| C-017 | CI + audit repair: lockfile bumps (serde_json 1.0.157, url 2.5.9, form_urlencoded 1.2.3); cross-platform capture test; platform-neutral CAPTURE consts; GATE_LOCK in parallel-batch test | HAVE | `Cargo.lock`; `sandbox.rs`; `tools.rs` |
| C-018 | In-loop MCP tools are wired: configured servers' tools are exposed as `<server>_<tool>` or the `mcp_call` meta-tool with per-call approval; strict mode refuses MCP children. Still open from the earlier request: `line:hash` anchor edits in `patches.rs`; crossterm inline `/` + `@` menus and collapsible tool cards | PARTIAL | V1.1 | In-loop MCP: `src/agent_loop.rs:856-881`; line-hash/menus not implemented, no placeholder code added |
| C-019 | Baseline test diffing: `test_baseline` evidence recorded before the patch; `complete()` blocks only on new failing tests | HAVE | `workflow.rs` `extract_failing_tests` / `introduces_new_failures` / `baseline_absorbs_failures` / `baseline_absorbs`, `complete()`; `main.rs` prompt flow; unit + CLI tests `pre_existing_failing_test_does_not_block_completion`, `a_newly_broken_test_still_blocks_completion` |
| C-020 | Provider retry: 3 retries (4 attempts) with 0–25% jitter on transient statuses | HAVE | `provider.rs` `MAX_PROVIDER_RETRIES = 3`, `jittered_delay_ms`; unit test `backoff_jitter_stays_between_base_and_quarter_more` |
| C-021 | Noise-file exclusion: `*.lock`, `package-lock.json`, `*.min.js`, `*.min.css` skipped in outline, search and context index; exact-path read still allowed | HAVE | `outline.rs` `is_noise_path`, `files.rs` search filter, `context.rs` index; unit test `noise_files_are_classified_and_skipped_by_outline_and_search` |
| C-022 | Cross-platform CI fix: `executable_read_root` refuses Unix `HOME` too; `ENV_ALLOWLIST` gains non-secret `HOME`, `LANG`, `LC_ALL` for Linux/macOS toolchains | HAVE (pushed, awaiting CI) | `sandbox.rs` `executable_read_root`, `ENV_ALLOWLIST` |
| C-023 | Persistent session transcript + `sessions` list / `--continue` / `--resume`; unreadable/foreign sessions reported honestly | HAVE | V1.0 | `src/session_store.rs` writes bounded redacted `.docode/sessions/<uuid>.json` atomically bound to workspace SHA-256; `sessions` lists ids/updated/messages and reports unreadable/foreign files; `session --resume <id>` / `--continue` load the newest workspace session (keep live history cap 10), no silent auto-resume; tests `session_store` roundtrip + `ergonomics_cli::sessions_persist_list_resume_and_continue_after_restart` |

Known gap kept on purpose: the LSP/MCP/line-hash-edit/daemon items stay in their existing rows and the v0.8 table — none of them is claimed as done here.

### v0.8 — named, deferred, NOT built (2026-12-16)

These were in the 3-day plan's "not now" list. They are recorded here as deferred, not done, with the reason and the condition that unparks each.

| ID | Item | Status | Why not in this build / unpark condition |
|---|---|---|---|
| V8-001 | LSP / compiler diagnostic gate (push compiler errors into the loop) | DEFERRED | A language server is a per-language daemon and user install; `process.run` already feeds raw `cargo test` output back and a compiler is deterministic. Unpark: a measured run where the loop fails without diagnostics. |
| V8-002 | MCP stdio client + skills loader | PARTIAL | A minimal stdio client now exists (`docode mcp list`/`call`, C-012) with the sandbox env allowlist and a mutating-tool `--approve` gate; wiring MCP tools into the agent loop as model-callable tools and the skills loader are still deferred. |
| V8-003 | Line-hash anchored edits | DEFERRED | Changes the patch envelope every stored proposal and `apply` depends on; needs a migration plan. Unpark: a measured edit-mismatch failure rate on real repos. |
| V8-004 | AST / tree-sitter repo map | DEFERRED | Adds a parser per language and a dependency; the current map is brace-matched outline + ranked pack. See C-010. Unpark: outline misroutes measured on a multi-language repo. |
| V8-005 | Daemon warm state / worktree swarm | DEFERRED | A daemon contradicts the lightweight single-binary rule; worktree swarm is parallel writes, and the loop is serial writes by design. Unpark: a measured task where serial repair is the bottleneck. |
| V8-006 | XML tool-call fallback | DEFERRED | `provider.rs:359` already recovers JSON in text; no measured provider failing it. Unpark: a real provider run that returns neither native tools nor parseable JSON. |
| V8-007 | Auto-compaction model call | DEFERRED | Prompt caps are deterministic today (pack + transcript cap); a model call to compact spends tokens and can lose facts. Unpark: a run where the deterministic cap loses required context. |
| V8-008 | Price tables / multi-provider OAuth / session import | DEFERRED | No measured cost failure; OAuth and session import are new auth and schema surfaces per provider. Unpark: a user request naming the provider and the import source. |
| V8-009 | Plugin/hook ecosystem (general hooks runtime, hook marketplace, outbox) | DEFERRED | REA pass 2026-12-21: OpenCode typed hook domains and Codewhale hook authority/outbox are platform references, not V1.0 scope; Codewhale requires trust + exact-digest approval. Unpark: measured demand + A-023 config authority shipped. |
| V8-010 | Native memory store (tombstones, immutable revisions, SQLite) | DEFERRED | Codewhale memory needs schema/policy/secret filtering and warns the DB is unencrypted and injected into prompts (`docs/MEMORY.md:160-199`); current C-007 stays FOUNDATION. Unpark: measured recall loss and accepted boundaries. |
| V8-011 | Server mode / multi-user auth / remote surfaces | DEFERRED | OpenCode auth is optional when no password is configured (`packages/server/src/auth.ts:30-49`); outside the proof-carrying wedge. Unpark: explicit loopback editor/API need with fail-closed auth. |

What that means for the release: none of V8-001..V8-008 is claimed as shipped, and "better than jcode / CodeWhale / OpenCode" stays unwritten until a measured head-to-head exists.

## Rules for maintaining this ledger
1. New idea → add a row with ID, status, target, evidence. Never start coding from chat alone.
2. Status changes → append to `/docs/backlog/DECISION_LOG.md` with date and reason.
3. Anything rejected → move to `FUTURE_PARKING.md` with the unpark condition; never silently drop.
4. Before each milestone, re-read this file and `/docs/PDR.md` Rule 1.
5. No feature enters V1.0 unless it is in the V1.0 release gate list above.
