# Do Code eval — 30 fixed proposal tasks

This directory is the measurement, not a claim. It exists because "evidence-first" is a marketing line until there is a number with a method and a date.

## What it measures

Given a small repository and a plain-English task, **does the agent's proposal, once applied, do what was asked?**

30 frozen tasks in `run_eval.py`:

| Kind | Count | What it checks |
|---|---:|---|
| `bugfix` | 10 | a function returns the wrong value; fix it without changing the signature |
| `feature` | 10 | implement a function from a stated contract |
| `regression` | 10 | add or change one thing while existing functions keep their behaviour |

Every acceptance check is executed by the harness in plain Python, outside docode. No task is scored on model opinion, a summary, or a diff that "looks right".

## What it does not measure

- **Verification quality.** In this build the sandbox is unqualified, so `process.run` is denied and every mission is stamped `UNVERIFIED` by design. False-success is **structurally 0** — the agent cannot express the claim "tests passed" at all. That is not an achievement and is stated as such in the results file.
- **Large repositories.** Fixtures are one file, 2–10 lines. Pass rate here does not transfer to a 20k-line repo; that run needs a bigger context window and compaction, which beta does not have.
- **Cost.** Provider-reported cost is recorded as `unknown` when the provider does not report USD. No USD number is invented.

## Run it

```powershell
# prove the checks themselves are sound (no model, no network)
python evals/run_eval.py --selftest

# full run against the configured model
python evals/run_eval.py --out evals/results-YYYY-MM-DD.json

# one task
python evals/run_eval.py --only B01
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

Two runs of the same 30 tasks with the same model: **57/60**. The failures are `F05` (first run) and `F10` (second run), both the same mode — the patch applied but the file did not define the function the task named. `B05` errored in the first run on a Windows state-file lock and passed in the second.

Neither run measures verification: `process.run` is denied on this build.
