# Decision log — append only

**Rule:** every change to `/docs/backlog/FEATURE_LEDGER.md`, `/docs/PDR.md`, or a release gate gets an entry here. Format: date | decision | reason | evidence | approver.

## 2026-11-21
- **Froze the PDR** (`6017bef`). Reason: stop re-deciding the vision every conversation. Evidence: founder confirmed the goal repeatedly; PDR.md locked. Approver: founder.
- **Adopted Rule 1 as supreme** (`PDR.md:10-14`): keep only what beats alternatives; delete the rest. Reason: prevents feature bloat and unproven claims. Approver: founder.
- **Committed research deliverables** (`c36b9d7`): wishlist/pain points, dream-feature feasibility, competitor ranking, big-company gap, Do Code gap map, sources. Reason: 4 parallel agents + body-dev, primary sources.
- **Fact-checked external bundle** (`5262006`): rejected Bastion, Doc2Harness, IETF EQR, fabricated benchmarks/model names, jcode/picocli misattribution. Reason: those claims would break the no-lies rule. Evidence: GitHub API searches.
- **Founder accepted the publish rule**: V1.0 publishes when the core loop is proven by a benchmark (false-success = 0, real tests run) — not when every competitor feature is matched. Reason: "full-only" before proof is unachievable solo. Approver: founder ("yes").
- **Defined V1.0 release gate** (6 pass/fail items in FEATURE_LEDGER.md). Reason: founder wants a full first release; "full" is now a testable gate, not an unbounded feature list. Approver: founder.
- **Ranked next 3 modules**: (1) repair loop + receipts, (2) cost-tier config, (3) repo outline. Reason: impact × feasibility; missing primitive is executed evidence. Evidence: `docs/research/docode-implementation-checklist.md`.
- **Deleted under Rule 1**: crypto audit trail, 1000-micro-decision coherence, self-pruning branding, heavy AST/LSP, supervisor swarm now, diff-storytelling build, spec framework, cost-router build, cost-based stopping, plugin marketplace early, Bastion/Doc2Harness/EQR dependencies. Reason: no demand, competitor owns it, impossible, or violates honesty.
- **Created this feature ledger** (`docs/backlog/`). Reason: founder asked that ALL features/updates be listed permanently so nothing is forgotten.
- **Sequencing locked**: Windows first → engineer → breadth; Linux only after Windows qualifies; macOS after Linux. Reason: only real technical edge is Windows native; no parallel OS work.

## 2026-11-22
- **Implemented the 9 missing Windows-applicable sandbox cases** (FS-03, FS-04, FS-05, PROC-02, LOG-01, LIFE-01, WIN-02, WIN-03, PKG-01; EXEC-01 moved into the executed matrix). Reason: the spec has 26 cases, 20 apply to Windows; the runner only had 10, so qualification was impossible. Evidence: `scripts/sandbox_adversarial_windows.py`, `src/probe.rs`; local run 20/20 PASS → `WINDOWS_QUALIFIED`.
- **Qualification is now evidence-driven, not a hard-coded `false`** (`src/qualification.rs`). It flips only for a complete record bound to the exact binary hash with status `QUALIFIED` and all 20 applicable cases passed; `WINDOWS_SUBSET_PASS` never qualifies. Reason: the previous constant could never be earned and proved nothing. Evidence: `src/qualification.rs` unit tests; record present → "available (qualified)", removed → "NOT qualified".
- **Capture keeps the newest 1 MiB, not the oldest** (`src/sandbox.rs:append_bounded`). Reason: a truncated build log must show the failure tail; the old code showed the first megabyte and discarded the actual end. Found by the new LOG-01 case.
- **FS-05 measures data reads, not handle opens.** Reason: Windows' own DACL lets an AppContainer open `KsecDD`; failing the matrix on a handle it cannot read from would be measuring Windows, not our sandbox.
- **CI gate now requires `WINDOWS_QUALIFIED`** and retains the qualification record as an artifact. Reason: `WINDOWS_SUBSET_PASS` was explicitly not a qualification. Evidence: `.github/workflows/sandbox-matrix-windows.yml`.

## 2026-11-22 (process execution)
- **Enabled `process.run` behind the qualified sandbox** with receipts. Reason: the evidence gate needs real test runs; execution was `Deny`. Evidence: `src/tools.rs` (policy gated on `is_qualified()`), `src/sandbox.rs::run_in_project`, receipt JSON with argv/cwd/exit_code/timed_out/output_sha256/timestamp.
- **Sandbox now grants the project read-only and `target/`+caches writable** (Codex/Claude Code run in place; we are stricter). Reason: tests need the source tree; copying would kill incremental builds. Evidence: `src/sandbox.rs::SandboxAccess`, `grant_container_access`; matrix 20/20 still PASS.
- **Grant is idempotent** (no duplicate ACEs). Reason: repeated runs were bloating the project root DACL and slowing `SetNamedSecurityInfoW` to 30s+. Evidence: `src/sandbox.rs::grant_container_access` ACE walk + `EqualSid`.
- **`sandbox exec` now uses `run_in_project`**, so the matrix exercises the real execution path.
- **Capture keeps the newest 1 MiB** (not the oldest) so truncated logs show the failure tail.


## 2026-11-24
- **Created beta planning documents** (docs/research/docode-beta-research.md, docs/product/docode-beta-product-brief.md, docs/architecture/docode-beta-design.md, docs/plans/docode-beta-implementation-plan.md, docs/release/docode-beta-evaluation-and-launch.md, docs/BETA_INDEX.md). Reason: Phase A-J planning deliverables requested.
- **Selected beta positioning:** The auditable coding agent - tamper-evident evidence chain + Windows-native sandbox + single Rust binary.
- **Rejected alternatives:** best general-purpose agent, fastest agent, cheapest agent, non-coder agent (deferred), verification layer only (rejected as primary).
- **Beta scope:** 11 P0, 8 P1, 22 P2, 8 P3 (out of scope).
- **Release gates:** 9 criteria + 4 numerical thresholds (to be set after baseline).
- **Launch strategy:** GitHub + Reddit + HN + X + Discord. Demo GIF + benchmark report + honest limitations.
- **Unproven:** tool loop feasibility, niche demand, Windows-only sufficiency, evidence ledger value, daily shipping, for-all achievability, NLnet success, external user acquisition.


## 2026-11-25
- **Reliability review of 64d70c9 (native tool calling): PARTIAL, finding accepted and fixed.** Finding 1 (Medium): text was suppressed whenever tool_calls key existed, including empty arrays, discarding JSON-text fallback answers. Fixed by extract_openai_text() suppressing text only for non-empty tool_calls; added regression test empty_tool_calls_preserves_text_content. Tests 145 pass, clippy clean.
- **Finding 2 (Low) deferred:** agent_loop uses .first() so only first native tool call per turn executes; multi-call models unreliable. Reason deferred: no security impact, no live-model evidence of multi-call responses, and no new dependency; revisit when a live provider demonstrates multi-call output. Recorded, not silently suppressed.
- **Review dissent preserved:** reviewer could not run tests or reproduce Finding 1 at runtime (task constraint); code defect is FACT, provider prevalence is HYPOTHESIS. No live permission/execution verification was claimed.


- **Immutable Test Lock: REJECTED for beta (2026-11-25).** Reason: MissionContract has no mode/kind field (contract.rs:15-17); a blanket block on tests/* edits would prevent legitimate test-writing tasks (eval E-005/E-006). Needs a task-mode signal first. Reopen trigger: a contract mode field exists AND a repro shows the agent cheating by editing tests.
- **P0 runtime blocker recorded (2026-11-25, NOT silently bypassed):** without a shipped qualification record next to the binary, is_qualified() is false (qualification.rs:131-133), process.run is denied (tools.rs:68), so tests_run never becomes true and the false-success gate always rejects Final - the agent cannot complete a mission in a normal build. Fix path: ship binary + qualification record together (release), not weaken the gate. No code change made.


- **Streaming (SSE) parser: FOUNDATION ONLY (2026-11-25).** parse_sse_chunks() + 3 tests added (98ebf84); user ACCEPTED keeping it unwired. Live path keeps stream:false. Streaming UX NOT delivered. Reopen when a UX output-channel + provider behavior change is authorized and independently reviewed.
- **agent_loop test proposal/apply coverage loss: DEFERRED (2026-11-25).** Review REVIEW-FIX-CI-001 found the rewritten fixture no longer asserts `agent.patch_proposed` or the follow-up `docode apply`; tests/cli_smoke.rs:313-412 covers apply/undo via `docode run`, not `agent_loop::agent`. Reason deferred: those assertions were already unreachable at baseline (the old test failed at tests/agent_loop.rs:177 before reaching them), so no new regression was introduced. Reopen trigger: a qualified-sandbox fixture makes a passing process.run reachable, restoring the proposal path in the agent loop itself.

- **FIX-CI-001 VERIFIED (2026-11-25).** Root cause: stale `tests/agent_loop.rs` expected a patch proposal after a policy-denied `process.run`; the false-success gate correctly rejects that, and the exhausted fixture surfaced a synthetic HTTP 500. Fixed test-only: fixture asserts fail-closed behavior, supplies a second `final`, and charges a canned response only after a complete `content-length` body is read. `check.ps1` now runs `--test agent_loop`. Independent re-review REVIEW-FIX-CI-001-FOLLOWUP = VERIFIED with 3 concurrent gate runs + 10 targeted runs clean. No `src/**`, safety gate, tool policy, or qualification check changed. `docs/STATUS.md` CI-green claim corrected; `AGENTS.md` test command aligned to `--all-targets`.
- **Residual risk accepted:** the original flake was 1 in ~12 runs; 16 clean post-fix runs shrink but do not disprove a rarer recurrence. Reopen only with a fresh CI artifact showing an `agent_loop` HTTP 500.

## Update procedure
Append a line here with: `YYYY-MM-DD | decision | reason | evidence (commit/file:line) | approver`. Never edit history. If a decision is reversed, append a new line that supersedes it by ID/date.
