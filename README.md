# Do Code (`docode`)

**Do Code** is an evidence-first AI coding agent: it reads your repository, plans with your consent, proposes reviewable patches, and refuses to claim anything works without real evidence. The CLI (`docode`) ships today; a desktop app (like OpenCode's CLI + desktop pairing) is planned on top of the same engine.

**Repo:** [github.com/sspublisher2005-gif/do-code](https://github.com/sspublisher2005-gif/do-code) (public) · **Status:** feature-rich prototype, developed and gate-verified on native Windows x64 (Rust 1.99.1 MSVC, MSRV 1.88).

**Verified on the current source (2026-11-26, this machine):** `cargo fmt --check` clean · `cargo check --all-targets --locked` clean · `cargo clippy --all-targets -D warnings` clean · **174 tests pass** (158 unit + 2 `agent_loop` + 14 `cli_smoke`) · release build OK. SBOM and `cargo audit` results in older docs belong to earlier revisions and are **not** re-verified here.

**Honest limits (do not remove):** no retained artifact shows the Windows sandbox matrix completing. `artifacts-sandbox/sandbox-adversarial.json` is `BLOCKED` with 1 of the 20 applicable cases executed; a 20/20 local run was recorded in `docs/backlog/DECISION_LOG.md` on 2026-11-22 but its report and qualification record were not kept, so it is **UNVERIFIED**. A fixture spot check (not a qualification) passes 8/8 on 2026-11-28 - source read-only, outside reads denied, network denied, source tree byte-identical afterwards, writes only where granted, toolchain reachable, and a real `cargo test --locked --offline` compiles, links and passes inside the sandbox from a shell with no MSVC on PATH (`scripts/sandbox_spotcheck.ps1`). Qualification is evidence-driven via a binary-bound record. `process.run` is advertised to the model and executes only when the sandbox is qualified; on an unqualified build the agent is told it cannot test, and `docode complete` requires verified test evidence. **CI re-run with the current source is not confirmed** — do not claim CI-verified or production-ready from local gates alone. Linux/macOS compile and test in CI but have no sandbox driver.

## Install (Windows x64, unsigned)

There is **no published release yet**. Build the zip yourself, then install it:

```
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Zip .\dist\docode-0.7.0-rs.1-windows-x64.zip -Sha256 <hash printed by package.ps1>
```

The build is **unsigned**: SmartScreen may warn. The installer refuses a hash mismatch, never edits your PATH, installs to `%LOCALAPPDATA%\Programs\docode`, and supports `-Uninstall`. Without a qualification record the build is proposal-only, and the agent says so instead of claiming a test passed.

## Product name history (kept for provenance)

The project began under a previous name that was taken elsewhere, so it was renamed; the TypeScript 0.6.0-ts.2 reference remains at `reference/DoCode_TS_0.6.0-ts.2_MemoryDecision_Merge_WIP.zip` (historical archive) for parity work and rollback. Every user-visible surface says **Do Code**; the binary is `docode`; the crate id is `docode-cli` for lockfile/SBOM stability.

## Why Rust

The Rust implementation is intentional: a compiled single CLI executable avoids a Python or Node.js runtime dependency. `clap` is used for the command parser, and the Tokio runtime is configured for a single thread because the current CLI only needs bounded async provider diagnostics. This is an architectural choice, not a comparative performance claim. The included Linux binary is about 8 MB and startup/command timings are measured only on one warm-cache Linux runner; no comparison to TypeScript or RSS benchmark is available. Official references: [Cargo installation](https://doc.rust-lang.org/stable/cargo/getting-started/installation.html), [Clap](https://docs.rs/clap/latest/clap/), [Reqwest](https://docs.rs/reqwest/latest/reqwest/).

## Implemented in the supplied Rust source revision (feature parity incomplete)

The current source tree now contains more than the initial CLI skeleton:

- Native `docode` commands for `init`, `doctor`, `config`, `files`, `audit`, `index`, `context`, `agents`, `plan`, `run` (six sequential role calls), `agent` (the single tool-call loop), `session` (interactive line-mode: one task per line, apply with an explicit `y`), `mission`, `apply`, `verify`, `complete`, `resume`, `undo`, `freeze`, `unfreeze`, `sandbox`, `memory`, `pilot`, `decisions`, `evidence`, `model test`, `tasks`, `contract`, `lessons`, `approvals`, and `risk`.
- Strict typed TOML configuration, local initialization without network use, privacy defaults, environment-variable-based keys, and URL/provider policy checks.
- Bounded read-only file access, sensitive-path exclusion, redaction at terminal boundaries, local inter-process audit logging, project identity and private state directories.
- Hash-bound mission state, typed steps/transitions, local evidence bytes/manifests, repository index and bounded context packs with a prioritized (but untrusted) project `DOCODE.md`.
- Consent-gated sequential role workflow (researcher, architect, coder, tester, reviewer and security). DevOps/build execution remains blocked; the workflow records that step as blocked rather than pretending it ran. Coder output is a proposal only; role perspectives are not independent experts and no shell/build/test/browser execution is performed.
- Reviewable replacement patches for existing text files, explicit approval, checkpoints, hash-conflict checks and conflict-aware undo.
- Local, user-confirmed Learning Memory with project/global separation and list/search/show/edit/docodet/verify/reindex/export/import/reset operations.
- Offline and consented live Decision Arena briefs with integrity-checked local records. No repository content or memory is attached to Decision Arena prompts.
- Provider request shapes for OpenAI-compatible and Ollama-compatible services, Anthropic, and Google; requests require explicit consent, disallow redirects, have timeouts/response bounds, and display only provider-reported usage.
- Regression tests and cross-platform CI/test scripts cover Linux/macOS/Windows and are executed locally on Windows and by CI on every platform leg.

Current verified state (2026-11-26, native Windows x64 with Cargo available): 158 unit tests + 2 `agent_loop` + 13 `cli_smoke` pass, clippy `-D warnings` clean, fmt clean. `docode session` gives an interactive line-mode surface (one task per line, diff, explicit `y` to apply); `agent` and `apply` accept `--json` for scripting; `--parallel N` (1-4) runs independent read-only tool calls concurrently. The Windows sandbox driver is implemented and `sandbox self-test` launches a process with a receipt; no matrix report or qualification record was retained (`artifacts-sandbox/sandbox-adversarial.json` is `BLOCKED`, 1 of 20 executed), so **`process.run` stays disabled**. The agent is told this explicitly and refuses to claim a change was tested. Patch edit/create/delete/rename with checkpoints exists. Sandboxed execution is Windows-only; Linux/macOS have no sandbox driver. First measured eval: **28/30 proposals correct** on 30 fixed single-file tasks (`evals/results-2026-11-26.json`), with the instrument self-tested and the limits stated — it measures proposal correctness, not verification. Streaming is a tested parser only; TUI, session resume, MCP, hooks and a multi-file eval are not implemented. See `docs/BETA_STATE_2026-11-26.md` for the current honest state and `docs/STATUS.md` for history.

## Mission engine (loop control, contracts, teams, compounding)

Missions now run through a bounded loop controller (`[loop]` config): a maximum step count, a wall-clock budget, and stall detection that pauses at safe boundaries when the same failure repeats — it never kills in-flight work. Before the coder starts, every mission derives and stores a spec-first contract (goal, success criteria, allowed/forbidden paths, required tests, security requirements, rollback plan) and rejects any proposed path the contract forbids. Plans decompose onto a shared task board with per-file locks and dependency checks (`docode tasks`). Role calls route through per-role model routes with an ordered fallback chain (`[routing]`), switching only on provider transport failures and audit-logging every switch. Teams are complexity-gated automatically (simple = architect+coder; standard adds tester+reviewer; complex adds security) with opt-in `run --best-of-n N` for hard tasks. A 0-5 risk engine gates actions: silent for low risk, ask-once-and-remember for reviewable actions (`docode apply --approve --remember`), always-ask for dangerous ones, never-auto-approved for critical ones (`docode risk "<command>"` shows the policy; `docode approvals show|docodet` manages memory). The compounding loop turns completed missions into user-approved playbooks (`docode lessons propose|list|approve|reject|archive`) that brief future missions with matching tasks; memory is tiered hot/warm/cold over plain git-friendly files. Every applied change is recorded in a per-mission mutation journal with before/after hashes and checkpoint binding (`docode mission show`).

## Cost policy (explicit product decision)

Do Code does **not** predict prices, calculate an estimated cost before a request, or stop missions because an estimated or configured USD budget was reached. This includes no `--max-cost-usd` and no estimated-cost Decision Arena trigger. The CLI may report usage/cost returned by a provider after a request; if a provider does not report a verified USD cost, display `unknown`. It must not guess price or pretend zero cost. Provider/account quotas and provider errors are handled normally. Output-token caps, request timeouts, response-size limits, cancellation, and security/resource limits remain because these are execution-safety controls, not price predictions.

## Build and test

Requires Rust/Cargo stable. Install using the official rustup method from the [Cargo Book](https://doc.rust-lang.org/stable/cargo/getting-started/installation.html).

```bash
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
./target/release/docode --version
./target/release/docode --help
```

The CI workflow spans Ubuntu, macOS, and Windows on the declared MSRV (Rust 1.88.0) and the current pinned compiler (Rust 1.99.1). Its Python test harness is for CI only: it exercises the real compiled executable, writes a JSON report, and records toolchain-setup/build durations plus repeated-process startup and representative command latencies. It never calls a live model. Toolchain setup duration may be affected by preinstalled/cached components and is not guaranteed to represent a clean download. The supplied Linux binary has been runtime-tested. The cross-platform matrix has run (8 legs: `ubuntu-latest`, `macos-latest`, `windows-latest`, `windows-2025` x Rust 1.88.0 and 1.99.1). The most recent observed run was red and its fix is not yet pushed, so CI status for the current commit is **UNVERIFIED**.

For static checks when Cargo is unavailable, run `python scripts/static_preflight.py --archive ./docode-cli-source.zip --binary ../binaries/docode-linux-x86_64 --report static-preflight.json`. The Python script verifies manifests/config TOML, CI YAML shape, harness syntax, selected source markers and ZIP integrity; it is not a Rust parser/compiler or security certification. The current project includes the real `Cargo.lock` supplied by the build run. In this independent authoring environment, `rustc`/`cargo` are absent and the distribution hosts cannot be reached; use the supplied logs as provenance and rerun all locked build/test gates on an actual Rust host. See `docs/FEATURE_PARITY_LEDGER.md`, `docs/TEST_RESULTS_2026-10-26.md`, and `docs/CROSS_PLATFORM_TEST_PLAN.md`.

## Basic usage

```bash
docode init
docode doctor
docode config show
docode files list
docode files read src/main.rs
docode files search TODO src
docode audit --tail 20
docode model test                  # no network
docode model test --live --approve-context-sharing  # explicit diagnostic request
```

`model test --live` sends only a fixed diagnostic prompt; it never attaches project source, `DOCODE.md`, `.docode` state or memory. Live provider calls can incur provider charges and are subject to the configured provider's retention policies.

## Feature parity roadmap

`docs/FEATURE_PARITY_LEDGER.md` is the refreshed command/module comparison against TypeScript. `docs/RUST_PARITY_LEDGER.md` is now only a compatibility pointer. Do not delete the TypeScript reference or call the Rust line production-ready until build logs are complete, feature parity is resolved, all required tests and OS matrix evidence exist, sandbox review passes, and release gates pass.


## Latest test status (2026-10-26)

See `docs/TEST_RESULTS_2026-10-26.md` for independently repeated Linux results and explicit limits; `docs/DEEP_TEST_REPORT_2026-10-24.md` is historical context. The supplied Cargo log reports 70 tests passing in Claude’s Rust environment. The independent environment did not re-run Cargo; it ran the compiled binary’s 24-check black-box suite and local fixture lifecycle, both passing. Warm-cache start/command timings exist, but install duration, cold-cache behavior and RSS are unmeasured.


## Latest reproducibility/supply-chain update — 26 October 2026

CI now requires a reviewed `Cargo.lock`, uses `cargo test --all-targets --locked`, and has a pinned `cargo-cyclonedx` 0.5.9 wrapper for a Cargo-aware CycloneDX 1.5 SBOM in the Linux/Rust 1.99.1 job. Eight wrapper/validator tests pass locally, including a mocked orchestration test. **The plugin itself has not run in this no-Cargo environment.**

The supplied Linux binary currently passes 24/24 black-box checks, 37/37 extended offline acceptance checks, and 6/6 fail-closed/safety probes. These do not replace Rust compilation. The native OS sandbox is implemented but not qualified (no qualification record ships with this build), so `process.run` remains disabled and a mission cannot be completed; some feature parity and cross-platform verification work also remains.


The required CI-gate evaluator has its own regression suite (`scripts/test_ci_pipeline_gates.py`, **7/7 PASS**) after a review exposed a stale step-name mismatch that could hide a Cargo-test failure in the final summary. CI now treats missing/failed/duplicate required gates as failures. This is test-harness validation; hosted CI is still needed to verify the real pipeline.
