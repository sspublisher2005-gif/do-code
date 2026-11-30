# Do Code — Agent Instructions

## Build / Test / Lint

Prepend to PATH in each PowerShell shell:
```
$env:Path = "$env:USERPROFILE\.cargo\bin;C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64;" + $env:Path
```

- Build: `cargo build --locked`
- Test: `cargo test --all-targets --locked` (matches CI; `--bins` alone hides integration failures)
- Lint: `cargo clippy --all-targets --locked -- -D warnings`
- Format: `cargo fmt --all`
- All gates: `.\check.ps1`

## Repo map

- `src/main.rs` — CLI entry, command dispatch
- `src/provider.rs` — model adapters (OpenAI-compatible, Ollama, Anthropic, Google), native tool calling
- `src/agent_loop.rs` — single tool-call loop, bounded repair, false-success gate
- `src/workflow.rs` — mission pipeline, `verify()`/`complete()` evidence gate
- `src/context.rs` — context selection (substring ranking, 96KB cap)
- `src/sandbox.rs` — Windows AppContainer + Job Object driver, `run_in_project`, receipts
- `src/session.rs` - line-mode interactive session (`docode session`), apply with an explicit y
- `src/tui.rs` - terminal styling for the session: ANSI colour on a TTY only, piped output stays plain
- `src/acp.rs` - Agent Client Protocol v1 server on stdio (`docode acp`), JSON-RPC only on stdout
- `src/qualification.rs` — evidence-driven `is_qualified()`
- `src/testlock.rs` — test files refused unless `--unlock-tests <reason>`
- `src/tools.rs` — tool policy + validation + execution
- `src/evidence.rs` / `audit.rs` / `message_store.rs` — hash-chained evidence, audit, transcript
- `src/risk.rs` — 0-5 risk engine, approval memory
- `src/patches.rs` — patch proposal + apply + undo
- `src/router.rs` — per-role model routing + cost tiers
- `src/outline.rs` — compact repo outline
- `evals/run_eval.py` — 30 fixed proposal tasks, harness-executed acceptance checks
- `evals/reference.py` — known-good solutions; `--selftest` proves the checks are not vacuous

## Never do

- Never rewrite whole files. Use targeted edits.
- Never claim done without a passing test.
- Never add features not in `docs/BETA_INDEX.md` or `docs/backlog/FEATURE_LEDGER.md` without recording them first.
- Never change files outside the task scope.
- Never remove safety checks, the evidence gate, or approval gates.
- Never add a paid API/service or dependency without explicit consent.
- Never write secrets to files, reports, examples, or logs.

## Definition of done

A task is done when: the relevant tests pass, `.\check.ps1` is green, the diff is reviewed, and the change is committed with an evidence-backed message.

## Frozen decisions (do not re-litigate)

- Rule 1 (PDR): keep only what beats alternatives; delete the rest.
- Windows first → Linux → macOS, one at a time.
- No hard cost stops, no forced browser testing (frozen founder rules).
- `--parallel N` is **approved** as of 2026-11-26: bounded (1..=4), read-only
  tool calls only, process execution and writes stay serial. The earlier
  "no --parallel flag" freeze is superseded by that decision.
- Publish when the core loop is proven by real tests with false-success = 0, not "full-only".
