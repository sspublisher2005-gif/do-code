# Do Code — Handoff Brief (read this first)

**Date:** 2026-11-25 · **Full detail:** `HANDOFF_FULL.md` (same folder) · **Code:** `D:\projects\do code\do code_OpenCode_Windows_Compatible\01_CURRENT_RUST_CODEBASE`

---

## What it is

A **Windows-first coding agent written in Rust** whose only real differentiator is that it **proves what it did**: sandboxed execution, hash-chained evidence, and a completion gate that refuses to mark a mission done without a verified test log.

Not "the best agent". Not "the fastest". The claim being built is: **no false success, and you can audit the work.**

## Why it exists

Three failures reported by daily agent users:
1. Agent says "done" without a test ever running.
2. No audit trail of what was executed or changed.
3. Windows is treated as second class; sandboxing is rare there.

Rule 1 (frozen): keep a feature only if it makes users succeed better than the alternatives. Otherwise delete it. This killed a lot of planned features — see the DELETED rows in `docs/backlog/FEATURE_LEDGER.md`.

## Long-term aim vs beta scope

- Long-term: a usable agent for **non-coders and engineers**, Windows first, eventually all platforms.
- Beta scope: **Windows developers who already use AI coding tools**. Non-coder UX is deferred, not abandoned.

Both are real. The beta narrowing wins until the beta ships.

## Current state (verified 2026-11-25)

| Item | State |
|---|---|
| Branch | `fix/sandbox-cross-verification`, HEAD `1fae80f` |
| Pushed? | **No. 9 commits ahead, never pushed.** |
| `.\check.ps1` | **ALL GATES PASS** (fmt, check, clippy, 151 unit, 2 agent_loop, 11 cli_smoke) |
| Independent review of newest change | **VERIFIED**, one Medium finding fixed (§ below) |
| Live model call | **VERIFIED 2026-11-25** — `model test --live` PASS, 3.9 s, cost unknown |
| Real agent mission end-to-end | **VERIFIED 2026-11-25** — read file, correct patch, applied, host test `ok`; flag-off run refused |
| 30-task eval / false-success number | **Does not exist.** |
| Installer, signed build, streaming UX, diff edits | **Do not exist.** |

Code: 34 modules, 17,136 lines, 15 runtime crates, Rust 1.88, edition 2024, MIT.

## P0 / P1 / P2 / P3 in one line each

- **P0** — without these the beta cannot work: tool loop, streaming, incremental edits, on-demand file reads, per-tool permissions, resume, real eval, truthful docs, installable binary.
- **P1** — what makes it worth choosing: verification bundle, plain-language explain, secret redaction wired to tool output, prompt-injection defence, headless JSON mode.
- **P2** — later: TUI, MCP, hooks, skills, subagents, OAuth, non-coder guided mode, other OS sandboxes.
- **P3** — do not build: multi-agent "company", marketplace, desktop GUI, SOC2/SSO, training a model.

**Caveat:** the P0/P1 lists were written *before* measuring the code. Several P0 items already exist, and P1 mentions a "hard spend cap" that the founder later froze off. Counted from the brief on 2026-11-25 the scope is **10 P0 / 8 P1 / 13 P2 / 9 P3** — the "11/8/22/8" figure in older docs is stale. Trust the code and `docs/backlog/DECISION_LOG.md`, not the old lists.

## The hard blocker you must understand

`process.run` is allowed only when the sandbox is **qualified**. Qualification requires a record bound to the exact binary hash. **No record ships with a local build**, so:

```
is_qualified() = false → process.run denied → tests never run
→ tests_run = false → the false-success gate rejects every `final`
→ `docode agent` can never produce anything on a normal machine
```

This is deliberate fail-closed design. The fix is **release packaging** (ship binary + record together), never weakening the gate.

The newest change (`--allow-unverified-proposal`, default off) makes the agent useful anyway: it accepts a proposal with no test, stamps it UNVERIFIED on four surfaces, and still forbids `complete`. Independent review: **VERIFIED**. Its Medium finding — the approval-memory guard disabled `--remember` for every mission — was found and **fixed** on 2026-11-25.

## What to do next, in order

1. **Human:** put a working API key in `$env:DOCODE_MODEL_API_KEY`, then `cargo run --locked -- --root . model test --live --approve-context-sharing`. Stop if 401 — that is a key problem, not a code problem.
2. **Agent:** run one real `docode agent` mission with and without `--allow-unverified-proposal`; record exact output.
3. **Agent:** ship the qualification record next to the binary; confirm `process.run` executes and writes a receipt.
4. **Human:** authorize push; watch all 8 CI legs.
5. **Then:** 30-task eval → installer → streaming wiring → incremental diffs.

## Rules you must not break

- Never weaken `complete()`, `verify()`, the false-success gate, `tool_policy`, or `qualification`.
- Never edit tests to make a failing test pass.
- Never claim a live result you did not run. Label `UNVERIFIED`.
- Never push, publish, deploy, reset or clean. Only the human authorizes that.
- Never write the API key to a file. It is environment-only by design.
- Preserve any uncommitted work you find.
- Read `docs/PDR.md` (Rule 1) and `docs/backlog/DECISION_LOG.md` before proposing a feature or reopening a decision.

## Where the truth lives

| Question | File |
|---|---|
| What are we building and why | `docs/PDR.md` |
| Every feature and its status | `docs/backlog/FEATURE_LEDGER.md` |
| Every decision, dated | `docs/backlog/DECISION_LOG.md` |
| Architecture and trust boundaries | `docs/ARCHITECTURE.md` |
| Build/test commands and never-do list | `AGENTS.md` |
| Beta plan and P0/P1/P2/P3 | `docs/plans/docode-beta-implementation-plan.md`, `docs/product/docode-beta-product-brief.md` |
| Research and sources | `docs/research/` |
| Independent reviews | `C:\Users\shash\.config\opencode\council\reviews\` |
| Lessons with preventions | `C:\Users\shash\.config\opencode\council\lessons.md` |

---

**Honest summary:** a solid, well-tested *safety core* with a real differentiator, wrapped in an agent that has never talked to a live model from this machine and cannot execute a test without release packaging. The claims are small on purpose. Do not inflate them.
