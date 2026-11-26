# Troubleshooting

Every entry is a real failure this build can produce. If a message is not here, read the error
literally: it names the reason and usually the fix.

## `Provider key: not set`

`docode doctor` prints the exact variable name. It comes from `model.api_key_env` in
`docode.config.toml`.

```
$env:DOCODE_MODEL_API_KEY = "<your key>"
docode doctor
```

The key is never written to disk by docode. If you need it in a new shell, set it again or use your
own secret manager.

## `task description must be 8..20000 bytes`

The task is too short to act on, or longer than 20 KB. Write one sentence with a verb ("fix the
failing test in src/lexer.rs"), not a project brief.

## `requires --live and --approve-context-sharing`

Both flags are consent gates, not ceremony. Without them no request is sent. Add both:

```
docode session --live --approve-context-sharing
```

## `--parallel must be between 1 and 4`

Bounded on purpose. `--parallel 4` is the maximum; writes and process calls stay serial anyway.

## `tool 'workspace.write' is disabled`

File mutations are offered only when the run passed `--allow-writes`. Without it the agent proposes
a patch, which is reviewed before it is applied. That is the default on purpose: a tool write has no
diff preview.

## `write refused: '...' was not read in this session`

The agent tried to replace, delete or rename a file it never read. Correct behaviour. It must read
first; then the same call succeeds.

## `'tests/x.rs' is a test file. Tests are locked for this run` (code `tests_locked`)

The agent tried to change a test. That is refused by default so a passing test means something.
Re-run with `--unlock-tests "<why>"` on `agent`, `session` or `apply` if the test genuinely needs to
change; the reason is printed and written to the audit log for every test file touched.

## `UNVERIFIED` on every patch, and `complete` exits non-zero

Expected on any binary you built yourself. `process.run` requires a qualification record next to the
binary whose `binary_sha256` matches that exact file. Without one the agent cannot test, and the
completion gate refuses. Do not work around it; see `docs/KNOWN_LIMITS.md`.

## `Access is denied. (os error 5)` while writing mission state

Windows file locking. The build already retries for 3 seconds. If it still fails, something else is
holding `.docode/` - an antivirus real-time scan, a sync client (OneDrive, Dropbox), or a second
docode process. Close the other holder, or move the repo out of a synced folder.

## `cargo test` fails with a temp-file race

Run it the way CI does:

```
cargo test --all-targets --locked -- --test-threads=1
```

Parallel test threads share a Windows temp path race in the test harness; this is not a product bug.

## SmartScreen blocks the installer or the exe

The build is unsigned. Verify the SHA-256 from `package.ps1` before choosing "Run anyway". If the
hash matches the zip you expected, the binary is the one you built.

## `401` / `403` / `402` / `429` from the provider

That is the provider, not docode: bad key, no access to that model, exhausted quota, or rate limited.
Check the model name in `docode.config.toml` and the account behind the key. Nothing is retried
silently.

## The model returns prose instead of a tool call

The loop asks again with a repair hint, up to a small limit, then stops with the mission preserved.
Narrow the task. A free or small model does better with one file and one verb.

## `freeze` blocks a live run

`docode unfreeze --approve` if that is what you want. Freeze exists so a live model call cannot
happen while you believe it is off.
