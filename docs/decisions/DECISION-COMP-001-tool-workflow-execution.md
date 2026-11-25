# Decision: tool surface, workflow shape, and execution model for the beta

**Date:** 2026-11-26
**Status:** PROPOSED — V2 and V6 need Reliability sign-off before code.
**Inputs:** `RESEARCH-COMP-SHELL-007`, `WORKFLOW-COMP-008`, `SHELL-SEC-009`, `GAP-BETA-004/005/006`, `docs/research/wishlist-and-painpoints.md` (2026-11-21), vendor docs fetched 2026-11-26.
**Rule:** every claim below is cited to code or to a vendor doc fetched on the date above. Anything else is labelled UNVERIFIED.

---

## 1. The defect that outranks everything else

`workflow.rs:1327` computes:

```rust
let required_steps_passed = test_satisfied && review_passed && security_passed;
```

- `review` is set Passed at `workflow.rs:782` and `security` at `:809`, both **from model output**.
- `agent_loop.rs:166-186` sets only `research`, `plan`, `test`, `devops`. It never sets `review` or `security`.

Consequences, both verified:

1. **An agent mission can never reach `Completed`, even with a qualified sandbox and a verified `test_log`.** `review_passed` and `security_passed` are structurally false.
2. **The gate is currently honest for the wrong reason.** It blocks on two missing *opinions*, not on evidence — and `workflow.rs:1335` prints "Model test plans and reviews are not execution evidence" while the same gate requires two of them.

This contradicts `docs/TOOL_AND_FEATURE_PLAN.md:176` ("no model-written evidence") in the one place that matters.

**Decision V2:** `required_steps_passed` must be execution evidence only. Model roles stay as advisory transcript, never as gate inputs. The gate becomes `trusted_test_evidence > 0 && status ∈ {NeedsReview, Verifying}`.

Acceptance test: an agent mission with a fake verified `test_log` reaches `Completed`; the same mission without it returns `Completion allowed: false`.

---

## 2. Execution model — ours vs theirs

Vendor docs fetched 2026-11-26; ours cited to source.

| | OS isolation | Default | Worst failure it does not prevent |
|---|---|---|---|
| **Do Code** | AppContainer + JobObject + DACL + sanitized env + zero-capability network deny (`sandbox.rs`) | **Denied** until a binary-bound record ships (`qualification.rs:138-152`) | Nothing has ever been executed through it by a user. Safe and **sterile**. |
| **Codex** | Seatbelt / bwrap+seccomp / Windows MXC | **On by default**, all platforms | **Silent degradation**: `unelevated` has weaker network isolation and no denied read paths; stronger mode needs Win11 24H2 build 26100.9278+, so most Win10 users are downgraded without being told |
| **Claude Code** | Seatbelt / bubblewrap+seccomp | **Off by default**; **native Windows runs commands unsandboxed**; fails open when dependencies are missing | `bypassPermissions`; `dangerouslyDisableSandbox`; an allow rule can approve the unsandboxed retry with no prompt |
| **OpenCode** | **None documented** | Shell has host filesystem, process and network authority | Base policy `{"action":"*","resource":"*","effect":"allow"}`; `external_directory` allowed by default |

**Decision V3:** Windows-native OS isolation is the one place every competitor is weakest on Windows. It is the wedge. The beta must state the trade in the README, not hide it: *"safer and less useful than Codex or Claude Code until the qualification record ships."*

**Copy:** Codex's exposed *effective* sandbox mode (so a downgrade can never be silent); Claude Code's credential deny/mask rules and protected-path list; OpenCode's ordered last-match rules.
**Refuse:** default-allow `*`; fail-open sandbox; `--yolo` / `danger-full-access` presets; any fallback that degrades quietly.

---

## 3. Workflow shape — one loop, not two

| | Control flow | Who stops it | On failure |
|---|---|---|---|
| `docode run` | Code: fixed 6-role sequence (`workflow.rs:419-814`) | Code, then `verify`/`complete` | Step → Blocked/Failed with a `failure_code` |
| `docode agent` | Model, one tool call or one `final` per turn (`agent_loop.rs:238-359`) | Code: `final_gate` (`:48-61`), `REPAIR_LIMIT=2` (`:198`), `MAX_TURNS=24` (`:21`) | Model reads the error and retries |

**Decision V1:** `agent` is the only path. The 6-role pipeline becomes advisory transcript, not a gate. Delete `best_of_n` (N× the same unverifiable opinions). If `run` survives, it must be an alias to the same loop.

Port from the pipeline before deleting: `Interrupted` on rate-limit/pause (`workflow.rs:354-373`) instead of a lost transcript.

---

## 4. Tool surface — ours vs theirs

| Capability | Do Code | OpenCode | Claude Code |
|---|---|---|---|
| Built-in tools | **3 + 1 gated** | ~18 | ~50 |
| Targeted edit | **No** — whole file only | `oldString`/`newString` | `oldString`/`newString`, unique or `replace_all` |
| Shell | Gated on qualification | Host authority | Bash/PowerShell + permission rules |
| Fetch / search | **None** | Yes | `WebFetch(domain:…)`, `WebSearch` |
| MCP / plugins / hooks / subagents | **None** | All | All |
| Verified completion gate | **Yes — currently unpassable (§1)** | No | No |

**Decision V4:** do not chase tool count. Build only what serves the wedge, in this order:

1. **Substring edit** (`old`→`new`, unique match, resolved to full content at proposal time). Fixes the measured impossibility: 4096 output tokens vs 13 files above it, `main.rs` at ~19k tokens.
2. **Advertise `process.run` from one predicate** across `agent_loop.rs:23`, `provider.rs:35`, `tools.rs:138`, and the `provider.rs:1008` count test.
3. **`finish_reason` capture** so a length stop cannot masquerade as a complete proposal.
4. **`fetch`** only after the founder approves network egress. Policy: separate client, no provider credentials, `Policy::none()`, byte cap on `chunk()`, allowlist matched on the **resolved** address.
5. **Git read-only**, then **MCP**, then **hooks** — all after qualification, because all need process spawn.

**Refuse for beta:** plugin marketplace, browser, swarm, TUI, parallel calls.

---

## 5. User pain — and the uncomfortable finding

Two evidence sets disagree, and the disagreement is the strategy:

- **Academic/incident evidence** (`docs/research/wishlist-and-painpoints.md`, 2026-11-21): the bottleneck is **verification** — +30% LOC with no rise in resolved issues, +49% PR-to-merge time; test theater; agents lying about tests. Our gate targets this.
- **Issue-tracker volume** (`RESEARCH-COMP-SHELL-007`, reactions as proxy, checked 2026-11-26): users complain loudest about **quota burn** (728👍), **opaque per-run cost**, and **approval prompts firing on the wrong thing**. Not about false completion.

**Decision V5:** keep the gate as the differentiator, but stop ignoring what users actually shout about. Two cheap additions that need no new trust boundary: per-mission token/cost reporting with `unknown` preserved, and approval rules scoped to the actual command rather than a wrapper. Both map to code we already have (`risk.rs`, provider usage mapping).

**Rule:** reaction counts are a proxy for engaged minorities, not prevalence. Do not quote them as market data.

---

## 6. What "one day" honestly buys

| Today | Not today |
|---|---|
| This decision record | A downloadable beta |
| The `review`/`security` gate fix + its acceptance test | The qualification record (needs CI + push) |
| Substring edit (4 files, no gate) | Fetch (needs a founder decision) |
| An approved-or-rejected set of rejected alternatives | MCP, hooks, plugins, subagents |

---

## 7. Open decisions (founder)

1. **Push authorization** — 14 commits are local; CI cannot verify them and the qualification producer cannot run.
2. **Network egress** — `fetch` is the only item that adds an attack surface rather than reducing one. Approve or reject explicitly.
3. **Delete `docode run`?** — it is the public demo path in `README.md:23`. Deleting it is a product decision, not a code cleanup.
4. **Beta positioning** — "patch-proposal tool with receipts" (honest today) versus "coding agent that verifies itself" (true only after the record ships).
