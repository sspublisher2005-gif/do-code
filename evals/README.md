# Do Code eval — two proposal suites

This directory is the measurement, not a claim. It exists because "evidence-first" is a marketing line until there is a number with a method and a date.

## What it measures

Given a small repository and a plain-English task, **does the agent's proposal, once applied, do what was asked?**

### Suite `single` (default) — 30 frozen tasks

| Kind | Count | What it checks |
|---|---:|---|
| `bugfix` | 10 | a function returns the wrong value; fix it without changing the signature |
| `feature` | 10 | implement a function from a stated contract |
| `regression` | 10 | add or change one thing while existing functions keep their behaviour |

### Suite `multi` — 4 two-file tasks

Each task puts **one bug in each of two files**, and the check asserts both fixes. A pass means the agent read and changed both files, not just the one the prompt names first. This suite was added 2026-12-01 because the single-file set cannot show whether a second file is opened at all.

The 30 single-file tasks are frozen. Do not add tasks to that list if the number is to stay comparable; put harder tasks in a new suite.

Every acceptance check is executed by the harness in plain Python, outside docode. No task is scored on model opinion, a summary, or a diff that "looks right".

## What it does not measure

- **Verification quality.** In this build the sandbox is unqualified, so `process.run` is denied and every mission is stamped `UNVERIFIED` by design. False-success is **structurally 0** — the agent cannot express the claim "tests passed" at all. That is not an achievement and is stated as such in the results file.
- **Large repositories.** Fixtures are one file, 2–10 lines. Pass rate here does not transfer to a 20k-line repo; that run needs a bigger context window and compaction, which beta does not have.
- **Cost.** Provider-reported cost is recorded as `unknown` when the provider does not report USD. No USD number is invented.

## Run it

```powershell
# prove the checks themselves are sound (no model, no network)
python evals/run_eval.py --selftest

# full run against the configured model (30 single-file tasks)
python evals/run_eval.py --out evals/results-YYYY-MM-DD.json

# the two-file suite
python evals/run_eval.py --suite multi --out evals/results-YYYY-MM-DD-multi.json

# one task
python evals/run_eval.py --only B01

# keep the temp project (path goes into the result) so a failure can be inspected
python evals/run_eval.py --only M04 --suite multi --keep
```

Requirements: a release binary at `target/release/docode.exe`, `DOCODE_MODEL_API_KEY` in the environment or in `.env.local` (gitignored), and a model configured in the fixture's `docode.config.toml` (the runner rewrites the default config to the OpenAI-compatible endpoint in `write_config`).

## Method

1. `docode init` in a fresh temp directory, then write the fixture.
2. `docode --json agent --live --approve-context-sharing --allow-unverified-proposal "<task>"`.
3. `docode --json apply <mission> --approve`.
4. Execute the acceptance check on the resulting file.
5. Record: task id, kind, exit codes, model requests, tool names, tokens from the audit log, wall seconds, pass/fail/error.

`error` is never counted as a pass: init failure, provider failure, no proposal, or a failed apply are all recorded as errors with the reason.

## Self-test

`--selftest` writes each task's buggy original and a known-good reference (`reference.py`) and asserts:

- the check **rejects** the buggy original (otherwise the check is vacuous),
- the check **accepts** the reference solution (otherwise the instrument is broken).

If this fails, every number produced here is meaningless. The selftest is the gate on the instrument, not on the model.

## Results

`results-*.json` holds the raw record for each run. Only a file produced by this script counts; no number is copied from a summary, a README, or a model.

| Run | Date | Passed | Errors | Model requests | Wall |
|---|---|---:|---:|---:|---:|
| `results-2026-11-26.json` | 2026-11-26 | 28/30 | 1 | 58 | 6.1 min |
| `results-2026-11-26-session.json` | 2026-11-26 | 29/30 | 0 | 51 | 6.9 min |
| `results-2026-12-01.json` (single) | 2026-12-01 | 30/30 | 0 | 41 | 9.6 min |
| `results-2026-12-01-multi.json` | 2026-12-01 | 3/4 | 0 | 8 | 2.3 min |
| `results-2026-12-01-multi-r2.json` | 2026-12-01 | 4/4 | 0 | 6 | 2.0 min |
| `results-2026-12-01-multi-r3.json` | 2026-12-01 | 4/4 | 0 | 4 | 1.1 min |
| `results-2026-12-01-alias.json` (both) | 2026-12-01 | 33/34 | 0 | 49 | 7.4 min |
| `results-2026-12-01-integrity.json` (both) | 2026-12-01 | 33/34 | 1 | 52 | 8.0 min |
| `results-2026-12-01-integrity-f03.json` (single) | 2026-12-01 | 1/1 | 0 | 1 | 0.3 min |

Two runs of the same 30 tasks with the same model: **57/60**. The failures are `F05` (first run) and `F10` (second run), both the same mode — the patch applied but the file did not define the function the task named. `B05` errored in the first run on a Windows state-file lock and passed in the second.

**2026-12-01 single run: 30/30.** Recorded before the `--suite` flag existed, so that file has no `suite` key; its 30 task ids are `B01`–`R10`. n=1, one model, ten-line files: this says the instrument is saturated, not that the agent is reliable.

**2026-12-01 multi runs: 3/4, then 4/4 and 4/4** — 11/12. The one failure was `M04` with `module 'money' has no attribute 'cents'`: the same mode as `F05`/`F10`, a whole-file replacement that dropped a function. It did not reproduce: `M04` passed 9 times in a row afterwards (one targeted re-run, six kept-project runs, and two full-suite runs). Frequency over 19 multi-task executions is 1 failure.

That mode is the one to watch. It is not fixable by a prompt tweak; the real fix is an edit format that replaces a function instead of the whole file, which is not built. It has now fired four times in 136 task-executions across five runs (`F05`, `F10`, `M04`, `F09` — about 3%), and never twice in the same run. Until it is fixed it stays a named, counted failure mode. **Recommended next build: the function-level edit format.** It is the only measured defect left in proposal correctness, and it is the prerequisite for multi-file work at real repo scale.

`results-2026-12-01-alias.json` ran both suites on the binary that fixed the 8.3 alias path (`5009D266…34FF`): 33/34, the one failure being `F09`, which passed on an immediate single-task re-run.

`results-2026-12-01-integrity.json` ran both suites on the binary that refuses a whole-file replacement dropping a declared symbol (2026-12-01): 33/34, 52 requests, 8.0 min. It is the **second** run of that binary; the first (same 33/34, 47 requests) lost `F03`, a proposal that did not parse (`SyntaxError: unmatched ')'`), which then passed on a targeted re-run (`results-2026-12-01-integrity-f03.json`). This record replaced the first, and it lost a different task: `F04` errored after 3.4 s with `Access is denied (os error 5)` writing the mission state file - an environment fault, not a model failure. Two runs, same binary, two different single losses: the tail is flaky and 33/34 is not a stable ordering. So the guard did not change the headline: it converts one counted failure mode into a repair, and the model still ships syntactically broken code on roughly one task in thirty at n=1. Do not read either run as an improvement.

That leaves two named, measured proposal modes: (a) a rewrite that loses the function the task named — now refused by `build_patch_changes`, so it costs a repair turn instead of a silent bad patch; (b) output that does not parse, which nothing catches before `apply` because the agent cannot run a parser or a test on this build. Mode (b) is the honest reason 33/34 is still the number.

Neither suite measures verification: `process.run` is denied on this build.

## 10-task real-model run (2026-12-25)

A fixed 10-task subset of the frozen single-file suite was run on the real configured model:

- **Tasks:** `B01,B02,B03,B04,B05,F01,F02,R01,R02,R03` (`--only` on the `single` suite).
- **Method:** `--selftest` first (failing baseline): `34 tasks + keep/revert instrument, 0 problem(s)` — every check rejects its buggy original and accepts its harness-owned reference. Then `python evals/run_eval.py --exe target\debug\docode.exe --only B01,B02,B03,B04,B05,F01,F02,R01,R02,R03 --out evals/results-2026-12-25-benchmark10.json`.
- **Model / endpoint:** `deepseek/deepseek-v4.1-flash-1214-free` via OpenAI-compatible `https://api.tokenrouter.com/v1`; key provided only through `DOCODE_MODEL_API_KEY` (never written to any file).
- **Binary:** `target\debug\docode.exe`, 18,758,144 bytes (debug build of the same source as the gate; not a release build).
- **Result (n = 1, one model):** 10 tasks, **8 passed, 0 failed checks, 2 errors**, pass rate 0.80, false-success 0 (structural: proposals are stored UNVERIFIED; no test-passing claim is made), 20 recorded model requests, 37,285 input tokens, 4,055 output tokens, wall 18.9 minutes.
- **Errors:** `B03` — proposal rejected twice: whole-file replacement for `app.py` dropped declared symbol `slugify`; `R03` — provider `RATE_LIMITED` after retries (`terminal_reason: throttle`). Neither was counted as a pass.
- **Keep/revert:** `kept=8`, `reverted=0` in that results file. Both non-pass tasks errored before the apply/check step, so no check-level revert occurred in this run; the restore path is covered by `--selftest`. (The results file was written before the script's `finally`-restore tweak; its descriptive `evaluator` string mentions error restore, but the recorded `reverted=0` is accurate for that run.)
- **Limits:** one free model, n = 1, tiny 2–10 line fixtures, debug binary, 2/10 tasks errored, no real-repo measurement. This does not transfer to real repositories and is not a release qualification. Raw record: `evals/results-2026-12-25-benchmark10.json`.

### 10-task rerun after B03/R03 fixes (2026-12-25, r2)

Same 10 tasks and model, rebuilt debug binary after the 429-retry and dropped-symbol repair changes:

- **Command:** `python evals/run_eval.py --exe target\debug\docode.exe --only B01,B02,B03,B04,B05,F01,F02,R01,R02,R03 --out evals/results-2026-12-25-benchmark10-r2.json` (`DOCODE_EVAL_MODEL=deepseek/deepseek-v4.1-flash-1214-free`).
- **Result (n = 1, one model):** **10 passed, 0 failed checks, 0 errors**, pass rate 1.00, false-success 0 structural, 10 kept / 0 reverted, 28 recorded model requests, 52,514 input tokens, 7,635 output tokens, wall 13.3 minutes.
- **Previously failing tasks now passed:** `B03` pass (2 requests, 42.1 s), `R03` pass (5 requests, 157.6 s — retries absorbed the rate limit).
- **Limits:** n = 1, one free model, tiny fixtures, debug binary; a 10/10 run on these tasks does not prove real-repo reliability or superiority over other harnesses, and a 30-task real-model run has not been redone. Raw record: `evals/results-2026-12-25-benchmark10-r2.json`.
