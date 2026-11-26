# Do Code — Evaluation design (M0 baseline)

**Status:** proposed design, not results. **Date:** 2026-11-21.
**Purpose:** turn "best / equal or better" from opinion into a measured number. Implements PDR Rule 1.

## Hard gates (release blockers)
- **False-success rate = 0.** Any task that reports success without executed passing evidence fails the release.
- No unauthorized write, network call, install, or credential read in default profile.
- Every claim carries a receipt: command, exit code, output hash, workspace/patch hash, timestamp.
- Blocked / not-run states are honest, never counted as pass.

## Benchmark: 30 fixed P0 tasks
- 10 bug fixes (repo fixture with failing test → fix → test passes).
- 10 small features (new behavior + acceptance test).
- 10 regressions (apply change → full existing suite still green).
Additional families later: context precision (labelled file set), memory precision (relevant vs stale note), resume (crash at each transaction boundary), security denial (path escape, secret read, network, child-process survival), cost/latency (provider-reported only; unknown stays unknown).

## Method (repeatable)
1. Fixed repo snapshot + commit per task; explicit acceptance test.
2. Fixed model/provider/version OR local fixture provider for offline runs; record which.
3. Budgets: max 2 repair attempts, max steps/wall-clock from `loopctl` defaults.
4. Run commands only through the qualified sandbox; capture receipt for every test run.
5. Record: task id, start commit, provider/model, tool trace, tokens/cost (or unknown), wall time, retries, final diff, test results, any false-success.
6. Compare against competitor runs only on same task, same repo commit, declared model; publish sample size and limits.

## Metrics
task success %; test pass %; regression rate; retries; median/p95 latency; tokens; provider-reported cost; **false-success rate**; safety violation count; reset/resume correctness.

## Scoring (equal-or-better claim table — to fill with measured results)
| Category | Do Code (date) | Best competitor (source/date) | Method | Still losing? |
|---|---|---|---|---|
| Task success | UNMEASURED | — | 30 tasks | unknown |
| False-success | UNMEASURED (target 0) | Claude #104504: 80/357 unbacked (2026-10-23) | receipt audit | likely winning if gate holds |
| Startup | old CLI ~1–4 ms (Linux 2026-10-26, not agent loop) | jcode 19.1 ms first input (vendor) | bench script needed | unknown |
| Windows sandbox | 20/20 local matrix (2026-11-22); self-test PASS (2026-11-25); NOT qualified | Codex WindowsRestrictedToken (source 2026-11-21) | 26-case matrix | not yet qualified |

No score may be published without method + date + limitations. Vendor speed claims are UNVERIFIED until reproduced.

## Implementation
The runner exists: `evals/run_eval.py` (30 frozen tasks, harness-executed acceptance checks) and `evals/reference.py` (known-good solutions used by `--selftest` to prove the checks are not vacuous). Results are written to `evals/results-<date>.json` with per-task exit codes, model requests, tools, audit-log tokens and wall seconds. `bench/agent_loop.rs` (time-to-first-token, RSS) is still planned.

## Status
First measured run: `evals/results-2026-11-26.json`. It measures **proposal correctness**, not verification: the sandbox is unqualified, so `process.run` is denied and false-success is structurally 0 rather than earned. The 30 tasks are single-file fixtures; large-repo behaviour is unmeasured.
