# Do Code — beta state and honest competitor position

**Date:** 2026-11-26 · **Repo:** `01_CURRENT_RUST_CODEBASE` · **Binary:** `docode` · **Version:** `0.7.0-rs.1`

**How this was produced.** Source read + local gates on this machine (Windows x64, Rust 1.99.1 MSVC). Competitor statements marked **[R]** come from this repo's committed research (`docs/research/*`, 2026-11-21, sources listed there, vendor claims unverified). **[D]** means public product documentation as of late 2026 that was **not** re-verified in this session (web search returned HTTP 402 here). **[C]** means verified in this repository by code or command output. Nothing in this file is a benchmark of Do Code against another product, because no such measurement exists.

**Freshly fetched evidence** (GitHub API, Hacker News, Anthropic engineering, Simon Willison, all 2026-11-26) is in `docs/research/2026-11-26-external-evidence.md`, with the resulting decisions.

---

## 1. What "beta" means here

A downloadable single binary that:

1. reads a repository through bounded, redacted tools,
2. runs one model-driven tool loop and proposes a reviewable patch,
3. never claims a change was tested unless a qualified sandbox ran that test,
4. shows honest limits when it cannot execute anything.

Beta is **proposal-grade** on an unqualified machine. It becomes a **verifying** coding agent only when a qualification record ships with the build. That single dependency is stated in every user-facing surface.

---

## 2. Verified state of the current tree [C]

| Capability | Status | Evidence |
|---|---|---|
| Single bounded agent loop, 24 turns, 96 KB context | HAVE | `src/agent_loop.rs` `MAX_TURNS`, `MAX_CONTEXT_BYTES` |
| Native tool calls + JSON-in-text fallback | HAVE | `agent_loop.rs` `turn.tool_calls` → `parse_model_turn` |
| Tools: `workspace.list/read/search`, `process.run` (gated) | 3 + 1 gated | `src/tools.rs` `tool_policy` |
| Advertised tool list equals policy | HAVE | `provider.rs` `tool_schemas(bool)`, `agent_loop.rs` `agent_system(bool)` |
| Bounded repair ≤2 on denials, invalid args, failed tools | HAVE | `agent_loop.rs` `REPAIR_LIMIT` (3 counters) |
| False-success gate (Final rejected without a passing test) | HAVE | `agent_loop.rs` `final_gate`, `FALSE_SUCCESS_LIMIT` |
| Exit-only backtracking | 2 | `false_success_rejections >= 2` |
| Substring edits (`old`/`new`), fail-closed on ambiguity | HAVE | `workflow.rs` `resolve_substring_edit` |
| Whole-file `content` fallback | HAVE (cap risk) | 16 of 35 `.rs` files exceed 16 KB, larger than one 4096-token response |
| Patch create/update/delete/rename + checkpoint + undo | HAVE | `src/patches.rs` |
| Approval memory refuses unverified proposals | HAVE | `src/main.rs` `requires_explicit_approval` |
| Completion gate reads only trusted evidence | HAVE | `workflow.rs` `completion_allowed` used by `verify()` and `complete()` |
| Hash-chained evidence + audit + transcript | HAVE | `src/evidence.rs`, `audit.rs`, `message_store.rs` |
| Risk engine 0–5 + approval memory | HAVE | `src/risk.rs` |
| Windows AppContainer + Job Object sandbox primitives | HAVE (unqualified) | `src/sandbox.rs`; `is_qualified()` reads a binary-bound record |
| Qualification record | **ABSENT** | `src/qualification.rs` fails closed |
| Measured eval / false-success number | **FIRST RUN** | `evals/results-2026-11-26.json`: 28/30 proposals, false-success 0 (structural) |
| Streaming | Scaffold only | `provider.rs` marked dead code |
| Resume, compaction, MCP, skills, hooks, subagents | ABSENT | ledger E-006/E-007/E-008, C-006, B-006 |
| Providers | 4 adapters | OpenAI-compatible, Anthropic, Google, Ollama (`src/provider.rs`) |
| Surfaces | CLI only | `src/main.rs` (~31 subcommands) |

Local gates on 2026-11-26: `fmt` clean, `clippy -D warnings` clean, **170 tests pass** (156 unit + 2 `agent_loop` + 12 `cli_smoke`), release build OK. First measured eval: 28/30 proposals correct (`evals/results-2026-11-26.json`), 58 model requests, 6.1 min.

---

## 3. Side by side — only what is evidenced

Legend: **+** we are ahead, **=** comparable, **−** we are behind, **?** unverified.

| Dimension | Do Code | Best competitor behaviour | Position |
|---|---|---|---|
| Agent loop shape | tool call → validate → policy → execute → feed back → final | identical shape in Claude Code / Codex / OpenCode / Cline [D] | = (commodity; nothing to win here) |
| Tool breadth | 4 tools | shell, edit, glob, grep, todo, web, MCP, task/subagent across the majors [D] | − |
| Editing | exact-substring replace, whole-file fallback, preimage-hashed proposal | anchored/unified diffs, fuzzy apply, atomic multi-file sets (Aider, Codex) [D] | −/= |
| Verification | evidence gate; test only through a qualified sandbox | runs tests/builds freely in a sandbox (Codex, Claude Code) [D] | + on honesty, − on capability |
| Permissions | deterministic 0–5 risk, explicit approval, checkpoint, undo | approval modes + allowlists (Cline, Claude Code, Codex) [D] | =/+ |
| Sandbox | Windows AppContainer + Job Object + DACL + env allowlist, receipts | OS sandbox on macOS/Linux (Codex seatbelt/landlock) [D]; Claude Code sandboxing [D] | + on Windows-native, − on cross-platform |
| Context | substring ranking, 96 KB cap, brace outline | graph-ranked repo map (Aider), LSP/symbol tooling, compaction [R] | − |
| Memory / session | project memory + hot/warm/cold files; no cross-tool import | CLAUDE.md/AGENTS.md/.clinerules compatibility, resumable sessions [R] | − |
| Extensibility | none | MCP, skills, hooks, plugins (OpenCode, Claude Code), ACP (Goose/Pi) [R] | − |
| Surfaces | CLI | CLI+TUI+IDE+desktop+web (OpenCode, Claude Code), IDE (Cursor, Cline) [D] | − |
| Distribution | single Rust binary, MSRV 1.88; no installer or signing | signed installers, package managers [D] | − |
| Provider neutrality | 4 adapters, no lock-in, local models | OpenCode/Cline/Goose are model-agnostic; Claude Code and Codex are not [R] | =/+ |
| Evidence trail | hash-chained manifests, audit log, tamper-evident patches | no incumbent headlines an offline-verifiable evidence chain [R] | **+ (only clear moat)** |
| Measured quality | 28/30 proposals on 30 fixed single-file tasks, 2026-11-26 | vendor and third-party benchmarks exist, all vendor-claimed [R] | − (a real number, but not comparable: n=30, one model, no verification) |

**Direct answer to "which loop is best":** the loop is not where products differ. Ours is the same three-state loop every serious agent uses. Ours differs in what surrounds the loop — the gates and the evidence — and that is the only part worth defending.

---

## 4. What actually kills this product (ranked)

1. **No qualification record ships** → `process.run` denied → the loop can never observe a passing test → `complete()` can never pass → beta is a patch-proposal tool. Blocker: the record must be produced by CI on a pushed commit and bound to the binary. Not closable from this laptop, and push is not authorized.
2. **The number is real but small.** 28/30 on 30 single-file fixtures, one model, one run, no verification. It answers "can it propose a correct tiny change?" — not "can it be trusted on a real repository". A larger fixed eval with multi-file repos is the next credibility step, and it cannot be run honestly until context/compaction exists.
3. **Tool and edit surface too small for real repos.** Four tools and no anchored diff means a model must read, edit and re-read through a 96 KB window. Substring edits removed the worst failure (whole-file truncation) but did not add reviewable diffs.
4. **No extensibility.** Users bring their workflows as MCP servers, skills and hooks. Without them, switching costs are high and the ecosystem cannot form.
5. **Context and session quality.** No compaction, no resume, no symbol map. Long tasks degrade and cannot be continued cleanly.
6. **Doc drift.** Fixed today for `README.md`, `FEATURE_LEDGER.md` and `BETA_INDEX.md`; the risk returns whenever a status changes and the doc does not.
7. **Setup friction.** Qualification, keys, and consent flags are honest but not one-click. Friction decides adoption more than features do.

---

## 5. What beta deliberately does not include

| Excluded | Why |
|---|---|
| MCP client | Ledger E-006, V1.1. One policy path must exist first, or every server is a supply-chain hole. |
| Skills / hooks / plugins | Ledger E-007/E-008. Instructions are cheap; a new permission surface is not. |
| Subagents, `--parallel` | Frozen founder rule; 15× token cost with weak measured payoff [R]. |
| Fetch / browser | Network egress is the largest unreviewed surface. Deferred pending an explicit boundary decision. |
| TUI / desktop | P3. CLI must be proven first; a second surface doubles the test matrix. |
| Hard cost stops | Frozen: no predicted USD, no budget kill. Provider-reported usage only. |
| Cross-platform sandbox | Windows first. Linux/macOS drivers are designed, not built. |

Each exclusion is a decision with a reason, not an omission.

---

## 6. Decisions locked on 2026-11-26

| Decision | Status | Reason |
|---|---|---|
| Advertised tools must equal the policy | ACCEPTED | A denied tool burns turns; a hidden tool makes verification unreachable. |
| `completion_allowed` reads only trusted evidence; review/security are advisory | ACCEPTED | Model opinions cannot gate truth. |
| Approval memory never covers an unverified patch | ACCEPTED | Remembered consent is not evidence. |
| A policy denial counts as a failed attempt | ACCEPTED | Otherwise a model spends the turn budget repeating it. |
| Exact substring edits with fail-closed ambiguity | ACCEPTED | Whole-file replacement hits the output cap on 16 source files. |
| Beta = proposal-grade until a qualification record ships | ACCEPTED | Honest limit, stated in every surface. |
| No feature enters beta without a named user complaint it removes | ACCEPTED | Rule 1, applied to release scope. |

---

## 7. What would reopen these decisions

- A shipped qualification record that fails on a second machine → sandbox design reopens.
- A measured false-success rate above 0 on the eval → gate design reopens.
- Two independent users blocked by the missing edit format → diff grammar moves ahead of MCP.
- A concrete task that needs network egress and cannot be done otherwise → the fetch boundary must be decided, not deferred again.

---

## 8. First live end-to-end run (observed, not claimed)

Executed 2026-11-26 against `https://api.tokenrouter.com/v1`, model `deepseek/deepseek-v4.1-flash-1017-free`, in a throwaway directory containing one 89-byte file with two TODO stubs. Command:

```
docode --root <tmp> agent --live --approve-context-sharing --allow-unverified-proposal \
  "Implement add() and sub() in mathx.py so they return a+b and a-b. Use exact substring edits (old/new)."
```

Observed:

- exit 0, 14.5 s wall, **3 model requests**, 1 `workspace.read` tool call, 1 file proposed;
- status `NeedsReview`, patch stamped **UNVERIFIED — no test was executed**;
- `docode apply <mission> --approve` → "Patch applied to 1 file(s)", checkpoint recorded, explicit "Tests/build/lint were NOT run";
- the applied file became `return a + b` / `return a - b`; importing it gave `add(2,3)=5`, `sub(2,3)=-1`;
- `docode complete <mission>` → **exit 1**, "trusted test evidence=0 … required steps passed=false";
- `docode verify <mission>` → `Completion allowed: false`, review/security listed as advisory;
- `docode undo <mission> <checkpoint> --approve` → "Restored 1 file(s)", file byte-identical to the original.

What this proves: the loop, the tool call, the substring edit, the proposal, the approval gate, the evidence gate and undo all work together on a real model.

What it does **not** prove: no test was executed (sandbox unqualified), so nothing about verification quality; n=1 on one tiny file with one free model; no large-repo or multi-file run.

Defect found by this run and fixed: the first live attempt died with "empty, duplicate or oversized file entry". The classification was one vague message and the mission aborted with no repair. Now each rejection names the file and the rule, and a malformed or contract-breaking proposal is fed back to the model for at most 2 bounded repair turns (`agent_loop.rs` `PROPOSAL_REPAIR_LIMIT`) instead of crashing the mission. Locked by `duplicate_path_is_rejected_with_a_repair_hint`. The repair turn itself has **not** been observed live yet.

---

## 9. First measured eval (2026-11-26, n=30)

Run: `python evals/run_eval.py --out evals/results-2026-11-26.json`. Binary `target/release/docode.exe`, 6,707,712 bytes, sha256 `8A9616BF…F0717550`. Model `deepseek/deepseek-v4.1-flash-1017-free` over the OpenAI-compatible adapter. 30 fixed tasks, one process at a time, 6.1 minutes wall.

| Result | Count |
|---|---:|
| Passed | **28 / 30 (93.3 %)** |
| Failed the acceptance check | 1 |
| Error before a proposal could be checked | 1 |
| False success (claimed "tested" with no evidence) | **0 — structurally** |
| Model requests | 58 total, max 5 for one task |
| Tokens (audit log) | 73,612 in / 15,582 out |
| Median / p95 task time | 11.0 s / 24.5 s |

By kind: bugfix 9/10, feature 9/10, regression 10/10.

**The instrument was tested first.** `python evals/run_eval.py --selftest` asserts that all 30 acceptance checks reject the buggy original and accept a known-good reference solution. Result: 30 tasks, 0 problems. Without that, the 93.3 % would mean nothing.

The two non-passes, verbatim from the results file:

- `B05` — **error, 1.1 s**: `Access is denied. (os error 5)` on the mission state file. Windows antivirus/indexer contention, not a model failure. The writer already retried for 1 s; a 30-sample run exhausted it once. Fixed by raising the bounded budget to 3 s (`storage.rs`), locked by a test that holds the file with share mode 0 for 1.5 s. The recorded run stays as run: it is not retroactively edited.
- `F05` — **fail**: the patch applied, but the resulting `app.py` did not define `to_roman`, so the check raised `KeyError`. In a later single re-run the same task produced a correct implementation. One sample of model variance, recorded as a failure.

**Second run, same day, after the session and `--parallel` change** (`evals/results-2026-11-26-session.json`): **29/30 (96.7 %), 0 errors**, 51 model requests, 6.9 minutes, binary 6,737,408 bytes sha256 `7F80FA59…3DBA0E93`. The one failure is `F10`: the patch applied, but the file did not define `valid_email`, so the check raised `KeyError` — the same failure mode as `F05` in the first run.

Across both runs: **57/60 (95.0 %)**, two different tasks failing, both by the same mode. Report that spread, not the better run: the second run also shows the state-file error of `B05` gone, which is consistent with the 3 s retry fix, but one run is not proof that it never recurs.

The recurring failure mode is specific: the model proposes a plausible file that does not contain the symbol the task names. A presence check before accepting a `Final` is the obvious next fix; it is not built, because inferring which identifier the user meant from prose is a guess that needs its own eval.

**What this number means.** Proposal correctness on small single-file fixtures, with the agent unable to run anything. It is the first number this project has ever had, and it is not comparable to any vendor benchmark: different tasks, different model, different harness, n=30.

**What it does not mean.** It does not measure verification, because the sandbox is unqualified and `process.run` is denied. False-success is 0 because the agent cannot express a success claim at all — the gate removes the sentence, not the mistake. It does not transfer to large repositories: fixtures are 2–10 lines, the agent's context cap is 96 KB, and 16 of this repo's own 35 Rust files exceed one 4096-token response.

---

## 10. Interactive session and bounded parallelism (2026-11-26, observed)

Before this change the product had no interactive surface: `agent` took a required positional task (`src/main.rs:292`) and nothing in `src/` read stdin or checked `is_terminal`, so one shell command was one task. `docode session` now runs the same loop per line, prints the proposed diff, and writes only after an explicit `y`.

Live run, temp repo, real provider, 2 model requests, output verbatim:

```
docode> Mission f71ef7ca… · status NeedsReview · 2 model request(s) · tools: workspace.read
PATCH PROPOSAL (UNVERIFIED - no test was executed)
... def add(a, b): return a + b
apply this patch? [y/N] Applied 1 file(s). Checkpoint: 4519d047…
Undo: docode undo f71ef7ca… 4519d047… --approve
No test was run, so this change remains unverified.
```

The resulting file was correct, the undo command was printed, and the UNVERIFIED label stayed on. The session runs over a pipe, so `tests/cli_smoke.rs::session_requires_consent_and_exits_on_quit` tests it without a model, and it still refuses to send anything without `--live --approve-context-sharing`.

`--parallel N` (1..=4, founder-approved) runs independent read-only tool calls from one model turn concurrently. It also fixes a real defect: a turn that returned several tool calls used to execute only the first and silently drop the rest. Process execution and writes stay serial. **No speedup is claimed** - the flag only applies when a model emits more than one call in a turn, which has not been measured.

---

## 11. Not tested here
- No competitor binary was executed; no head-to-head benchmark exists.
- Web search was unavailable (HTTP 402), so competitor facts are cited from committed research and public docs, not re-fetched.
- CI on the current commit is unconfirmed.
- Linux/macOS runtime behaviour is unverified on this machine.
- The 173-test result is from one Windows machine, run serially.
