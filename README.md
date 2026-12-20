# Do Code (`docode`)

An evidence-first coding agent for the terminal. It reads your repository, proposes
reviewable patches, and **will not say a change works unless a test it ran proves it**.
When it cannot prove that, it says so and names what is missing.

Windows x64 first (one platform until it is proven). Single Rust binary, no runtime
to install, no daemon, no telemetry, no account.

## The one guarantee

Every "done" is stamped with which kind of evidence produced it:

- `QUALIFIED` — a sandboxed test actually ran and passed, and the build carries a
  binary-bound qualification record.
- `LOCAL_UNSANDBOXED` — a test ran, but outside the operating-system sandbox.
- `UNVERIFIED` — nothing ran. The reason is printed, in the same place progress is.

There is no fourth state, and no code path that turns "looks fine" into "done".

## Commands

```powershell
# 1. build and install (unsigned; SmartScreen may warn)
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Zip .\dist\docode-*-windows-x64.zip -Sha256 <hash from package.ps1>

# 2. check the install and the project
docode init
docode doctor

# 3. give it a task (the model cannot run tests, so it proposes; you review)
docode agent "make the failing test in tests/foo.rs pass" --allow-unverified-proposal

# 4. run the test yourself; docode records the real exit code
docode record-test <mission-id> -- cargo test

# 5. verify, then complete only if a recorded run passed
docode verify <mission-id>
docode complete <mission-id>

# 6. anyone can re-check a saved receipt offline: copy <evidence-id>.json + .txt, then
docode receipt-verify <evidence-id>.json [--binary .\docode.exe]

# 7. drive it from an editor over ACP (Agent Client Protocol v1, JSON-RPC on stdio)
docode acp --live --approve-context-sharing
```

`docode agent` proposes patches; nothing is written until you approve. `docode session`
is the interactive line-mode version: one task per line, diff shown, explicit `y` to apply.
It also closes the loop without leaving: `/test cargo test` runs the command in the project,
records the real exit code, and tells you whether it passed; `/status` says what the last
mission still needs. `/help` lists every command.

## What works today

- Six tools: `workspace.list`, `read`, `search`, `write`, `delete`, `rename`.
- Immutable test lock: test files are refused unless you pass `--unlock-tests <reason>`,
  which is audited. The agent cannot edit a test to make its own fix pass.
- Mutation journal: every write/delete records before/after SHA-256 and binds to a
  checkpoint, so `docode undo` is exact.
- Risk-gated approval: delete/overwrite asks once and can be remembered per project;
  `--allow-writes` pre-approves those three mutations for that one run, in memory only;
  dangerous and critical actions are never remembered.
- Providers: OpenAI-compatible, Ollama, Anthropic, Google. Keys come from the
  environment; no key is ever written to disk.
- `docode record-test`: runs the command you type, stores its output and exit code
  as `LOCAL_UNSANDBOXED` evidence, and opens completion only on exit 0. The model
  cannot invoke it. In `docode session`, `/test <command>` does the same thing
  without leaving the session.
- `docode receipt-verify`: re-hashes a saved receipt and its log offline, so a
  reviewer who does not trust the agent can check it with no project and no network.
- `docode acp`: an Agent Client Protocol v1 server on stdin/stdout, so an editor
  (Zed and others) can send a task and read the result. Stdout carries protocol
  messages only. No MCP servers are connected and no session history is replayed.
- `--json` on the machine-facing commands, for scripting.

## What does not work yet

- **The default test driver is not an OS sandbox.** `docode "<task>"` and `docode session` run
  tests with `WORKSPACE_ALLOWLISTED`: an env-allowlisted local process with your full privileges
  (receipts say `filesystem_jail:false`, `network_jail:false`). Pass `--sandbox` / `--mode strict`
  to use AppContainer (Windows), `bwrap` (Linux) or `sandbox-exec` (macOS) instead. The Linux and
  macOS wrappers exist but are unqualified and untested in this build (macOS `sandbox-exec` denies
  network only).
- **No sandbox qualification record exists.** The Windows sandbox (AppContainer + restricted token +
  Job Object, default-deny) is implemented and the CI matrix runs it; a spot check is not a
  qualification. Without a qualified `docode-qualification.json` next to the binary, `process.run`
  stays off.
- **Commands may not reference `.env*`, `secrets.*`, or private-key paths.** This checks literal
  arguments only; an interpreter script that opens a file by an obfuscated name still needs
  `--sandbox`. MCP children are env-allowlisted but not OS-confined, and strict mode refuses them.
- **No streaming UI:** model replies arrive whole, then print. No LSP, hooks, or session import.
- **Linux/macOS** are verified by CI only; live execution on those platforms is untested here.
- **Honest limits of approval:** patch apply is still an explicit y/N (or single-key modal in the
  TTY HUD); `/commit` commits locally only after y/N and never pushes.

## Evidence, and what it does not mean

`.\check.ps1` runs fmt, check, clippy, all tests, the acceptance script (which fails
if a claim names a test that did not pass), and the qualification writer's self-test.

A green gate means those checks passed **on this machine, for this commit**. It does
not mean CI passed, the sandbox is qualified, or the product is production-ready.

Last recorded run: 2026-12-01, `check.ps1` green - 230 tests (210 unit + 4 agent
loop + 16 CLI smoke), acceptance 10 of 10 rows delivered, qualification self-test
14/14. CI status for HEAD is unverified.

`docs/KNOWN_LIMITS.md` is the authoritative limits list; `scripts/acceptance.ps1`
is the machine-readable claim record.

## Build from source

Requires stable Rust (MSRV 1.88). No other toolchain.

```bash
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo test --all-targets --locked -- --test-threads=1
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
```

## Cost policy

Do Code does not predict prices, estimate cost before a request, or stop work on a
guessed USD budget. If the provider reports a cost, it is shown. If it does not, the
display says `unknown`. No guessed number is ever presented as a fact.

## License

See `LICENSE`.
