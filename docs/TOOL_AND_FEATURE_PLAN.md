# Do Code — Tool & Feature Plan

**Date:** 2026-11-25
**Purpose:** one place that answers "which tools will we have, why these, why not the alternatives, and in what order".
**Rule:** everything here comes from an existing decision or ledger row. New ideas go to `docs/backlog/FEATURE_LEDGER.md` first, not into code.

---

## 0. What "No" means today

These are hard answers, verified in code on 2026-11-25. They are not opinions.

| Question | Answer | Evidence |
|---|---|---|
| Can it search the web? | **No.** There is no network tool. | `src/tools.rs:63-71` — policy allows only the four names below |
| Can it fetch a URL? | **No.** | same |
| Can it open a browser? | **No.** | same |
| Can it use MCP servers? | **No.** | ledger E-006 = planned V1.1 |
| Can it load skills / plugins / hooks? | **No.** | E-007, E-008, E-009 planned; E-010 marketplace deleted |
| Can it run shell commands? | **Only if the sandbox is qualified.** On this machine it is denied. | `tools.rs:68`; `sandbox status` says "NOT qualified" |
| Can it use subagents / parallel agents? | **No.** | ledger F-002/F-003 future; C-012 future |
| Can it edit with diffs? | **No.** Whole-file replacement only. | `agent_loop.rs:23` `final.files[].content` |
| Can it search the repo? | **Yes** — local text search, bounded. | `workspace.search`, `files.rs` |
| Does the model even know `process.run` exists? | **No.** The system prompt lists only three tools. | `agent_loop.rs:23` — **bug: must be fixed before qualification is useful** |

So: Do Code today is a **read-the-repo, propose-a-whole-file-change, prove-nothing-was-tested** agent. Everything below is the plan to make that a real coding agent without breaking the one claim that makes it different.

---

## 1. The rule that decides every row

> A step, feature, or component stays only if it makes users succeed **better than the alternatives** — competitor tools, or no tool. (`docs/PDR.md:10-14`)

Consequences used throughout:
- "Competitor has it" is **not** a reason to build it. Only "competitor has it **and** users need it **and** we can do it safely" is.
- If a tool can be a config choice instead of a build, it is config.
- Every tool must have a denial test before it ships. No tool is trusted because it is convenient.

---

## 2. The tool surface — what the model can call

### 2.1 Today

| Tool | Purpose | Boundary | Status |
|---|---|---|---|
| `workspace.list` | list files | bounded, sensitive paths excluded | **HAVE** |
| `workspace.read` | read one text file | byte cap, redaction | **HAVE** |
| `workspace.search` | find text in the repo | 500-byte query, bounded matches, no regex injection | **HAVE** |
| `process.run` | run a command inside the AppContainer | qualification gate + job object + network deny + receipt | **HAVE, denied locally** |

### 2.2 Planned, in build order

Each row: what / why this / why not the alternative / boundary / acceptance test / ID.

#### 1. Advertise `process.run` only when qualified — **fix, not a feature**

- **What:** build the system prompt from the live policy; if `is_qualified()`, list `process.run` with its argument shape and "tests only" guidance.
- **Why:** right now the permission exists but the model is never told. The agent cannot run tests even after release packaging, so the repair loop can never engage.
- **Why not a fixed prompt listing everything:** the model would waste turns calling a denied tool and learn nothing. The prompt must match the actual matrix.
- **Acceptance:** unit test: unqualified prompt contains 3 tools; qualified prompt contains `process.run` with the receipt/exit-code contract. No permission change.
- **Status:** bug found 2026-11-25, not yet fixed.

#### 2. Bounded repair loop (≤2 attempts) — **B-004, V1.0 gate**

- **What:** run tests → read failure → propose fix → rerun, max 2 repairs, then report honestly blocked.
- **Why:** the number-one reason users switch is "it claims success without running tests". A loop that sees a real failure and fixes it is the core value.
- **Why not unlimited retries:** cost and thrash. Anthropic/Codex converge on a small bound; 2 is enough for small tasks and keeps the evidence trail readable.
- **Why not a model-judged "is it fixed":** the model's opinion is not evidence. The exit code is.
- **Boundary:** loop only inside the qualified sandbox; every attempt produces a receipt; a failed attempt is contrary evidence and blocks `complete`.
- **Acceptance:** fixture where the first run fails and the second passes; loop stops at 2; stuck case returns BLOCKED, not success.
- **Depends on:** #1 and a qualification record.

#### 3. Git read-only tools — **E-003**

- **What:** `git.status`, `git.diff`, `git.log` (read-only, bounded).
- **Why:** the agent needs to see what changed before proposing; users need a diff view without granting a shell.
- **Why not run `git` through `process.run`:** that hands the model an arbitrary binary with write capability (`git checkout`, `git reset`, hooks). Read-only subcommands are a much smaller surface.
- **Why not a full git library dependency:** adds a large dependency tree for three commands; shelling out read-only with fixed argv is smaller and auditable.
- **Boundary:** fixed argv, no user-supplied flags, output capped, no `.git/hooks` execution.
- **Acceptance:** `git reset --hard` cannot be expressed; output is capped; a repo with a planted hook does not execute it.

#### 4. `fetch` — URL retrieval — **E-004**

- **What:** one HTTP GET with a size cap, timeout, redirect refusal, and a host allowlist.
- **Why:** reading docs for a library is the most common real need, and it is deterministic (you know the URL).
- **Why not a search API first:** search needs a provider key, a cost model, and a ranking decision. Fetch needs none of that.
- **Why not a browser:** a browser is a runtime, a download, and a new attack surface. Fetch covers most documentation needs.
- **Why not "the model has knowledge":** that is how agents confidently cite APIs that changed.
- **Boundary:** https only; deny private/link-local/metadata addresses; cap bytes; strip credentials from the URL; log the host, never the query string; content is untrusted data.
- **Acceptance:** `http://` refused, `169.254.169.254` refused, 10 MB body truncated, redirect to a non-allowlisted host refused, secret-looking query redacted.

#### 5. Diff edits — **T-007 (beta) → B-005 (V1.1)**

- **What:** apply unified diffs / search-replace with preimage hashes; whole-file replacement stays as a fallback.
- **Why:** whole-file replacement breaks on truncation, produces unreviewable diffs, and burns output tokens on large files.
- **Why not Codex's full grammar immediately:** the grammar is a bigger surface; ship diff apply first, then adopt the documented grammar shape with our own hashes.
- **Why not "let the model rewrite the file":** it is exactly the failure mode (truncation, silent deletion) that the beta plan lists as P0.
- **Boundary:** preimage SHA-256 must match; every hunk recorded; partial apply refused.
- **Acceptance:** 5-line diff in a 500-line file changes 5 lines; stale preimage refuses; truncation refuses with a clear reason.

#### 6. MCP client — **E-006**

- **What:** stdio MCP client; each server has an allowlist, timeout, and no secret exposure; every tool call goes through the same policy + audit path as built-ins.
- **Why:** MCP is how the rest of the ecosystem arrives — databases, issue trackers, browsers, docs. Without it Do Code is an island.
- **Why not a plugin marketplace:** signing and rollback do not exist; a marketplace without them is a supply-chain hole. Deleted early (E-010).
- **Why not let MCP servers declare their own permissions:** the jcode hook-injection incident (public, 2026) is the explicit "never". Instructions never become permissions.
- **Boundary:** server allowlist by name + hash; tool names namespaced; output capped; a denied server cannot start.
- **Acceptance:** a fake server that requests filesystem access gets only what policy allows; a hanging server times out; its tool output is treated as untrusted.
- **Depends on:** #2 and #4 (network policy is shared).

#### 7. Skills — **E-007**

- **What:** load `SKILL.md` on demand as instructions.
- **Why:** the open standard is cheap to support and lets users carry their own workflows.
- **Why not plugins with code:** skills are text; code plugins are a permission surface.
- **Boundary:** instructions only; a skill cannot grant a tool, widen a path, or disable a check.
- **Acceptance:** a skill that says "run this command" does not change policy; the loader refuses path traversal.

#### 8. Hooks — **E-008**

- **What:** typed pre/post events (tool, apply, verify) running with the same sandbox and policy as user tools.
- **Why:** CI integration and formatting need a deterministic hook point.
- **Why not arbitrary shell hooks:** they are the classic escalation path. Only typed hooks, never elevated.
- **Acceptance:** a hook cannot run when the sandbox is unqualified; a failing hook blocks the step, not the audit.

### 2.3 Explicitly not planned

| Thing | Decision | Reason |
|---|---|---|
| Browser automation | **E-005 future, not forced** | needs an isolated runtime; founder froze forced browser testing |
| Web search API | **not planned until a key/policy exists** | fetch covers docs; search needs a provider decision |
| Parallel tool calls | **B-003 planned V1.0, after repair loop** | vendor claims 16% fewer round trips, unverified; measure first |
| Subagents / swarm | **C-012, F-003 future** | 15× tokens, weak coding payoff; conflict-notify only after sandbox qualifies |
| Plugin marketplace | **E-010 deleted** | no signing/rollback |
| Tree-sitter / LSP repo map | **C-010 deleted** | Aider owns it; Serena measured 10× slower than grep |
| Embeddings context | **deleted** | cost/latency, no evidence of benefit at this repo size |
| WASM tools | **E-012 watch** | monitor only |
| 1M-token context | **C-013 future** | model-dependent |

---

## 3. Editing model — how changes happen

1. Model returns whole files (today) or diffs (after #5).
2. `patches.rs` records preimage SHA-256 + new content hash.
3. `docode apply` previews; nothing is written without `--approve`.
4. A checkpoint is created; `undo --approve` restores exactly.
5. Approval memory is project-scoped and **refuses to be created by an unverified proposal** (2026-11-25 guard).

Why this instead of "the agent writes files directly": every write is reversible and attributable. That is the differentiator, not a limitation to remove.

---

## 4. Human CLI surface

31 subcommands plus `help`. Grouped:

- **Setup:** `init`, `doctor`, `config`, `model`
- **Inspect:** `files`, `audit`, `index`, `context`, `outline`, `evidence`, `tasks`, `contract`
- **Run:** `plan`, `run`, `agent`, `pilot`, `decisions`
- **Change:** `apply`, `undo`, `freeze`, `unfreeze`
- **Prove:** `verify`, `complete`, `resume`, `mission`
- **Govern:** `risk`, `approvals`, `sandbox`, `memory`, `lessons`, `agents`

Planned additions are **not** new commands unless a user problem requires one. `--json` output (G-002) is the exception: CI and the eval need it.

---

## 5. Trust boundaries — what never ships

These are the "why not" that matters more than any feature:

1. **No host-shell fallback.** If the sandbox is unavailable, execution is denied, not downgraded.
2. **No self-qualification.** The qualification record must be produced by an external runner and bound to the binary hash.
3. **No model-written evidence.** A test plan or a review is not execution evidence.
4. **No instructions becoming permissions.** Repo text, `DOCODE.md`, web pages, MCP servers, skills, and hooks are untrusted data.
5. **No guessed cost.** Missing provider cost is `unknown`, never zero.
6. **No silent success.** If a check did not run, the report says so.

---

## 6. Full feature picture, condensed

Status: **HAVE** = in code, **FOUNDATION** = scaffold only, **PLANNED** = decided, **DELETED** = rejected.

**Security / trust:** fail-closed completion gate (HAVE), evidence manifests (HAVE), state machine (HAVE), audit log (HAVE), AppContainer + Job Object (HAVE, unqualified), 26-case matrix (FOUNDATION), invocation-level policy (PLANNED), glob deny boundary (PLANNED), invariant ledger (PLANNED), anti-slop gate (PLANNED), hard-to-fool verifier (PLANNED), SBOM/signing (PARTIAL). Deleted: crypto audit trail, SCITT receipts.

**Core loop:** bounded loop (HAVE), typed tools (HAVE), unverified-proposal mode (HAVE), parallel calls (PLANNED), repair loop (PLANNED), patch grammar (PLANNED V1.1), compaction checkpoint (PLANNED V1.1), resume at transaction boundary (FOUNDATION), immutable evaluator (FOUNDATION). Deleted: 1000-micro-decision coherence.

**Context:** index (HAVE), contract (HAVE), task board (HAVE), routing (HAVE), outline (HAVE), compaction (PLANNED), memory lint (FOUNDATION), portable CLAUDE.md/AGENTS.md import (PLANNED). Deleted: LSP/tree-sitter, self-pruning memory branding.

**Providers:** router + fallback (HAVE), cost honesty (HAVE), tiers (HAVE), local models (FOUNDATION), streaming (FUTURE — parser exists, unwired), structured output (FOUNDATION). Deleted: cost-based stopping.

**Tools:** the four in §2.1 (HAVE), git read-only (PLANNED), fetch (PLANNED), browser (FUTURE), MCP (PLANNED), skills (PLANNED), hooks (PLANNED), plugin manifest (FUTURE), marketplace (DELETED), ACP (FUTURE), WASM (WATCH).

**Multi-agent:** sequential roles (HAVE, and they are not agents), worktrees (FUTURE), conflict-notify (PLANNED V1.1+), DM channels (FUTURE), self-dev loop (FUTURE), sub-second start (FUTURE).

**UX:** CLI (HAVE), JSON mode (PARTIAL), guided mode (PLANNED), expert flags (FOUNDATION), team policy (FUTURE), TUI (DEFERRED), desktop (FUTURE), autonomy slider (PLANNED), plain-language layers (PLANNED). Principle only: visual diff (CodeRabbit owns it).

**Product / release:** signed install (PLANNED), 30-task eval (PLANNED), Terminal-Bench (FUTURE), reproducible build (PARTIAL), quickstart (PARTIAL), comparison table (PLANNED), feedback loop (PLANNED), CI 8 legs (HAVE, last run red), Linux sandbox (FUTURE), macOS sandbox (FUTURE), SOC2/SSO (FUTURE).

---

## 7. Why not the obvious alternatives

| Decision | Chosen | Rejected alternative | Why rejected |
|---|---|---|---|
| Sandbox | Windows AppContainer + Job Object | Docker / WSL / VM | runtime dependency, admin install, slow start; contradicts "single binary, works on Windows" |
| Execution | qualified `process.run` only | arbitrary shell | no host-shell fallback; the evidence claim dies the moment a command can escape |
| Tool policy | invocation-level `(cmd,args,cwd)` | command-name allowlist | `python` used to route around Bash limits (public incident) |
| Permissions | deterministic policy | model-judged permission | 2 extra LLM calls, slow, non-deterministic, unauditable |
| Search | substring over files | embeddings | cost + latency, no measured benefit at this size |
| Repo map | brace-matched outline | tree-sitter/LSP | Aider owns it; Serena measured 10× slower than grep |
| Patches | preimage-hashed proposals | direct writes | irreversible, unattributable |
| Context | bounded heuristic selection | 1M-token window | model-dependent; we do not control the model |
| Extensions | MCP via one policy path | plugin marketplace | no signing/rollback; supply-chain risk |
| Networking | fetch with allowlist | browser | browser is a runtime and a large surface; fetch covers docs |
| Multi-agent | sequential roles | swarm | 15× tokens, weak payoff, needs a qualified sandbox first |
| Surface | CLI first | TUI / desktop | surfaces must be earned; CLI must be proven first |
| Cost | provider-reported only | estimated budget / hard stop | frozen rule: never guess USD, no cost stops |
| Model | any provider via config | build our own model | impossible for a solo project; not the differentiator |

---

## 8. Ranked "best things" (impact order)

Impact × feasibility, from the 2026-11-21 research (scores are judgments, not benchmarks):

1. **Receipts on every claim, no false "done"** — gate exists; needs the eval number.
2. **Bounded repair loop** — the agent that fixes its own failing test.
3. **Portable memory/config** (CLAUDE.md / AGENTS.md import).
4. **Zero telemetry + SBOM + signed binary**.
5. **Least privilege at the execution boundary**.
6. **Context-rot solution** (compaction, file-backed state).
7. **Model-agnostic routing + failover** (config, not build).
8. **Cheap repo map** (outline, not AST).
9. **Conflict-notify multi-agent** (only after the sandbox qualifies).
10. **One-command install under 60 seconds**.

Note: 1 and 5 are already largely built. 2 is the next real capability. 10 is packaging, not code.

---

## 9. Build order with gates

| # | Work | Gate / acceptance | Blocked by |
|---|---|---|---|
| 1 | Prompt advertises `process.run` when qualified | unit test both prompt shapes | nothing |
| 2 | Repair loop ≤2 | failing-then-passing fixture; stuck → BLOCKED | qualification record |
| 3 | 30-task eval + published number | false-success = 0 measured; method + date | live key (have), qualification for test execution |
| 4 | Qualification record in the release package | `process.run` works on a clean install | CI runner + push |
| 5 | Diff edits | 5-line diff in 500-line file; stale preimage refuses | nothing |
| 6 | Git read-only tools | no write capability expressible | nothing |
| 7 | `fetch` + network policy | allowlist, private-IP refusal, caps | explicit approval of the boundary |
| 8 | MCP client | denied server cannot start; timeout; untrusted output | #7 policy |
| 9 | JSON mode | stable machine schema | #3 |
| 10 | Installer + signatures | clean machine in <60 s | release packaging |

---

## 10. Honest summary

- **Today:** 3 read-only local tools, 1 gated execution tool, whole-file patch proposals, a real evidence gate, no network, no MCP, no diffs, no subagents, no TUI.
- **Planned:** exactly the list above, each with a boundary and a denial test.
- **Not planned:** everything in §2.3 and §7's rejected column.
- **The one thing that must not be sacrificed to close the gap:** the gate that refuses to call an untested change complete. Every new tool makes that gate harder to keep true, which is why the order above puts policy before capability.
