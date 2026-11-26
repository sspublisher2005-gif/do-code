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
| Measured eval / false-success number | **ABSENT** | `docs/evals/README.md` is a design, not a result |
| Streaming | Scaffold only | `provider.rs` marked dead code |
| Resume, compaction, MCP, skills, hooks, subagents | ABSENT | ledger E-006/E-007/E-008, C-006, B-006 |
| Providers | 4 adapters | OpenAI-compatible, Anthropic, Google, Ollama (`src/provider.rs`) |
| Surfaces | CLI only | `src/main.rs` (~31 subcommands) |

Local gates on 2026-11-26: `fmt` clean, `clippy -D warnings` clean, **168 tests pass** (155 unit + 2 `agent_loop` + 11 `cli_smoke`), release build OK.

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
| Measured quality | none | vendor and third-party benchmarks exist, all vendor-claimed [R] | − (no number at all) |

**Direct answer to "which loop is best":** the loop is not where products differ. Ours is the same three-state loop every serious agent uses. Ours differs in what surrounds the loop — the gates and the evidence — and that is the only part worth defending.

---

## 4. What actually kills this product (ranked)

1. **No qualification record ships** → `process.run` denied → the loop can never observe a passing test → `complete()` can never pass → beta is a patch-proposal tool. Blocker: the record must be produced by CI on a pushed commit and bound to the binary. Not closable from this laptop, and push is not authorized.
2. **No measured number.** "Evidence-first" is a claim until a published eval reports N tasks, method, date, and false-success count. This is the difference between a principled tool and a marketing line.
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

## 9. Not tested here
- No competitor binary was executed; no head-to-head benchmark exists.
- Web search was unavailable (HTTP 402), so competitor facts are cited from committed research and public docs, not re-fetched.
- CI on the current commit is unconfirmed.
- Linux/macOS runtime behaviour is unverified on this machine.
- The 166-test result is from one Windows machine, run serially.
