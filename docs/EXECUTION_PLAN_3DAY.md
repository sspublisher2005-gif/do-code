# docode 3-Day Execution Plan

Date: 2026-12-19
Repo: `01_CURRENT_RUST_CODEBASE` (package `docode-cli` 0.7.0-rs.1, Rust edition 2024, MSRV 1.88, MIT)
Branch at time of writing: `fix/sandbox-cross-verification`, HEAD `27ba86c`
Hardware constraint for every estimate in this document: 4 CPU cores, 3.8 GB RAM laptop, Windows 11.

This plan makes no "best in the world" claim. It is built to produce three honest things in three working days:

1. First-run behaviour that matches what the binary actually does.
2. A 10-task real-model benchmark with a failing baseline and recorded metrics.
3. Only those small fixes that the benchmark and decisions justify, then a green gate run and refreshed release artifact.

Verified baseline at HEAD `27ba86c` (read-only checks from this session):

- `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`: exit 0.
- `cargo test --all-targets --locked`: 321 tests pass (276 unit, 7 `agent_loop`, 18 `cli_smoke`, 9 `default_flow_cli`, 6 `ergonomics_cli`, 2 `features81_cli`, 3 `stage4_cli`), rustc 1.99.1.
- `python scripts/update_source_inventory.py --check`: PASS, 163 files.
- `.\check.ps1` extras (MSRV clippy, scripted benchmark, acceptance, sandbox self-test) have not yet been run for this plan and are a Day 1/Day 3 gate.
- `dist/docode-0.7.0-rs.1-windows-x64.zip` (2026-12-15 21:54:58) and `target\package\docode.exe` (2026-12-15 21:54:24) predate the 12+ commits that added chat-first, inline HUD, unified session loop, `/commit`, `/undo`. They must be refreshed or not presented as current.
- CI status for HEAD is unverified. The last recorded sandbox matrix (2026-12-01) was 18/20; no artifact proves a green qualification run.

---

## 1. Options (cost and risk on a 4-core / 3.8 GB laptop)

| # | Option | What it delivers in the window | Cost (days) | Risk on this laptop | Regression risk |
|---|--------|-------------------------------|-------------|---------------------|-----------------|
| A | **Truth + 10-task benchmark + evidence-gated small fixes** (chosen) | Phase 0 wording/behaviour truth, new 10-task real-model runner with failing baseline and metrics, at most 2 benchmark-backed small harness/prompt/sandbox changes, release refresh, README/KNOWN_LIMITS, `check.ps1` green | **3** | Low. Debug/release Rust builds fit if run one at a time; model runs are remote (free model) and short (~10 tasks); no OS sandbox/VM/container needed | Low. Mostly text, tests, a stdlib-only Python runner, and at most small tested changes |
| B | Sandbox qualification first | Qualify Windows AppContainer + Job Object matrix on a disposable CI runner, emit `docode-qualification.json`, bind it to the release binary, then allow trusted evidence | 4–6 | High. Qualification cannot be run locally; CI matrix timeout is 50 min and previously 18/20; several iterations likely; needs working CI/disposable runner | High. Touches default execution/evidence paths and tests; process.run remains fail-closed until a record exists |
| C | Strict/OS confinement by default | Default tests and `process.run` run in the strict driver (Windows AppContainer/Job Object, Linux bwrap, macOS sandbox-exec) | 4–7 | High. Windows driver is unqualified; Linux/macOS wrappers are untested; cargo needs `--locked --offline` and private registry/config access issues are recorded | High. Network deny-all breaks cargo fetch, MCP is refused in strict mode, and existing default-flow tests assume workspace-allowlisted behaviour |
| D | Container / WSL2 / devcontainer execution | Run commands in a container or WSL2 distro with its own filesystem/network policy | 5–8 | Very high. Docker/WSL2 on 3.8 GB RAM is slow; not a single binary; Windows path mapping and dependency installation add failure modes | High. New runtime dependency, new failure surface, not usable on a clean Windows machine |
| E | Streaming + plan/act or graph harness rewrite | Add streaming UI, plan/act split, retrieval graph/vector search, session persistence | 7–14 | Very high for the RAM/laptop and schedule; unproven benefit on the 10-task benchmark | High. Rewrites the loop and UI while baseline evidence is weak (n=1, one free model) |

**Chosen option: A.**

Why A:

- It is the only option that finishes inside the 3-day deadline with verifiable artifacts rather than promises.
- It fixes a confirmed lie in shipped UI text (first-run truth) with tests.
- It replaces weak, unrepeatable benchmark evidence (one 34-task run, n=1, no badge/receipt/cost fields in the runner) with a small, repeatable 10-task runner that records every required metric.
- It keeps security claims honest: no default confinement change is made without a qualification record.
- On a 4-core / 3.8 GB laptop it needs only `cargo build`/`cargo test` and a small Python script hitting a remote model; no container, VM, or second Rust toolchain.

What Option A deliberately does not deliver: an OS sandbox qualification, strict-by-default execution, streaming, session persistence, LSP, graph/vector retrieval, or TUI fixes beyond tests and human checks. Those are in `FUTURE_ROADMAP` (§12).

---

## 2. Scope split: fits in 3 days vs FUTURE_ROADMAP

### Fits in the 3-day deadline (small, tested changes)

| Area | In scope | Files |
|------|----------|-------|
| First-run truth | Correct doc comment, piped refusal text, banner line, feature ledger; update the one assertion that encoded the old wording; keep refusal/no-send guarantees | `src/main.rs:721–725, 774, 984`; `docs/backlog/FEATURE_LEDGER.md:185`; `tests/ergonomics_cli.rs:135` |
| 10-task benchmark | New stdlib-only runner with failing-baseline selftest, spec for 10 utils 2 hidden acceptance tests, single-step flow with `--yes`, metrics from stdout + `.docode/audit.jsonl` + `.docode/evidence` | new `scripts/benchmark_10.py` (and its task specs); reports in `evals/` |
| Prompt hardening (conditional) | Concise anti-slop rules in coding and chat prompts plus text tests and scripted-provider tests; no extra model call | `src/agent_loop.rs:812–829`; `src/chat.rs:62`; tests |
| Harness hardening (conditional) | At most two small, benchmark-backed loop changes with tests; default candidate: separate validation/policy failures from real tool failures in the consecutive-failure counter | `src/agent_loop.rs:1189–1239`; tests |
| Sandbox truth | Tests for existing labels/refusals (env-only receipt fields, credential-argument rejection, strict MCP refusal), precise docs; no behaviour change | tests; `docs/KNOWN_LIMITS.md`; README |
| TUI | Pure-function tests only if touched; human checklist for real terminals; no raw-mode/cursor rewrite | `src/dashboard.rs` tests; `src/inline_tui.rs`; `tests/ergonomics_cli.rs` |
| Release | `cargo build --release --locked`, `scripts/package.ps1`, record new binary/zip sizes and SHA-256; README quickstart; KNOWN_LIMITS update; `python scripts/update_source_inventory.py`; `.\check.ps1` green; local commit only | `README.md`, `docs/KNOWN_LIMITS.md`, `dist/`, `target/package/`, `SOURCE_INVENTORY.json` |

### FUTURE_ROADMAP (explicitly not built in these 3 days)

- Qualified OS sandbox (Windows AppContainer + Job Object qualification on a disposable runner, `docode-qualification.json` bound to the exact binary SHA-256; Linux bwrap / macOS sandbox-exec qualification). Requires the existing CI matrix to go green end to end; no hand-written qualification record.
- Strict mode as default, per-command OS confinement, container/WSL2/devcontainer default, "no network + read-only outside project" as a default.
- Streaming provider responses and streaming UI (`provider.rs` still sends `stream:false`).
- Daemons, swarms, background agent teams, JS code mode, full-screen alternate buffer (explicitly rejected now, see §3.6).
- Graph retrieval, embeddings, vector DB, graph server, LSP/AST integration.
- Session persistence/resume across processes, transcript files, compaction/slash commands beyond what exists, incremental prompt caching.
- Raw-mode RAII guard/panic hook, Unicode display-width cursor/sizing, paste and resize handling, ConPTY automated tests.
- MCP child OS confinement and MCP argument credential policy.
- Clean-Windows-machine validation without Rust/MSVC, large repositories (>few hundred files), long sessions, network shares/OneDrive/AV, non-Windows sandboxes, multiple models, real users.

---

## 3. AREA 1 — Harness and agent loop

### 3.1 Control-flow map (verified at HEAD)

**Pre-loop (`src/agent_loop.rs` `agent_with`/`agent_run`)**

1. Config/route load (around `:715`), declared test command loaded (`:811`), complexity scored (`:790`).
2. Context: `context::build_context(root, task, 12, context_pack_bytes, max_read_bytes)` (`:716–722`), refuses if no complete file (`:729–733`), renders context and hashes it (`:734–735`). `context_pack_bytes` = `context_window*4/2` clamped to 1024..96 KiB (`src/config.rs:65–71`).
3. Mission created (`:737–753`), context evidence saved (`:756–763`), placeholder workflow steps (`:765–785`).
4. Turn cap: `max_turns = 48` if Complex else `24` (`:791–794`). `LoopPolicy` default: `max_steps 40`, `stall_limit 3`, `max_wall_minutes 30`; Complex doubles steps/wall (`src/loopctl.rs:27–35, 44–57`).
5. Routes selected (`:800–804`), system prompt built (`:812–829`), skills index ≤30 lines (`:832–841`).
6. MCP servers spawned once (`:849–870`); approvals set (`:886`); transcript restored from resume if any (`:891–897`); counters initialised (`:898–910`).

**Per turn**

1. `workflow::budget_checkpoint` (`:914`); hard stop if `model_requests >= max_turns` (`:915–919`).
2. Prompt built every turn as `"Task: ...\n\nRepository context (auto-selected; untrusted):\n{context}\n\nTranscript:\n{...}"` (`:922–927`). The full selected context and transcript are re-sent on every model request.
3. Compaction only when transcript reaches ~75% of `transcript_prompt_bytes` (`:932–958`). Window is `context_window*4/4` clamped 4096..64 KiB (`src/config.rs:76–82`).
4. Tool schemas built (`:963–992`); `provider::generate_text(..., max_output_tokens, live, approve_context_sharing, Some(&schemas))` (`:994–1006`), non-streaming (`src/provider.rs:640–656`), default `max_output_tokens 4096` (`src/config.rs:112`).
5. Provider errors handled with route fallback (`:1010–1053`); request counter incremented (`:1055`); assistant message appended (`:1060–1068`).
6. Parse: native `tool_calls.first()` (`:1074–1096`), else JSON fallback `parse_model_turn` (`:480–545`: fenced JSON, `tool_call`, `final`, `subagent`, `report`, else Invalid).
7. Tool call (`:1098–1408`): MCP routing first (`:1110–1188`); `tools::validate_tool_call` (`:1189–1213`); policy Deny (`:1214–1233`); approval (`:1234`); failure bound `consecutive_tool_failures > REPAIR_LIMIT` (2) (`:1236–1239`); `tools::execute_batch` (`:1244–1256`); audit `agent.tool_call` (`:1261–1278`); `process.run` receipt parse (`:1294–1387`); failure accounting (`:1389–1401`); append clipped output to transcript (`:1402–1406`).
8. Final (`:1529–1684`): `final_gate(tests_run, tests_passed, allow_unverified)` (`:325–338`) → Accept / AcceptUnverified / Reject; false-success rejections increment and fail at `FALSE_SUCCESS_LIMIT` (2) (`:1576–1595`); empty files rejected; editable set is complete pack files (`:1599–1604`); `workflow::build_patch_changes` (`:1616–1624`) refuses symbol-dropping whole-file rewrites and increments `proposal_rejections`, fatal at `PROPOSAL_REPAIR_LIMIT` (2) (`:1625–1638`); proposal created (`:1640`), `patch` evidence saved (`:1646–1661`), propose step awaits approval (`:1662–1678`), `LoopEnd::Proposed`; post-loop Verifying→NeedsReview (`:1700+`).
9. Invalid turns: 3 in a row stop the loop (`:1687–1695`). Empty retry limit 3.

**Apply / test gate**

- `src/main.rs` `Command::Apply` (`:1362–1440`): `--approve` required with `--json` (`:1397–1401`); refuses `--remember` for unverified patches (`:1403–1407`); `patches::apply` (`:1440`).
- `src/verify_flow.rs`: `declared_tests` (`:54–56`), `record_baseline` (`:64–89`), `verify_after_apply` (`:105–200`) runs the declared command via `sandbox::run_in_project`, writes `test_log` evidence with a receipt id (`:161`), sets badge Verified/Failed/NotTested (`:27–41`). Receipts printed at `src/main.rs:1310–1326`.
- Single-step flow `run_prompt_shorthand` (`src/main.rs:726–867`): no patch prints `NO_CHANGES`; proposed patch prints diff; terminal asks one `Apply changes? [y/N]` (`:837`); pipe without `--yes` refuses apply; declared tests run baseline before change (`:855–861`).

**Bounds and limits currently enforced**

- Provider: `MAX_RESPONSE_BYTES` 2 MiB (`provider.rs:15`); 3 retries → 4 attempts (`:751–754`); retryable 429/500/502/503/504 (`:761, 959`); backoff 250 ms·2^n capped 5 s +25% jitter (`:965–982`), honours Retry-After (`:762–772`); timeouts not retried (`:787–789`); request timeout `config.model.timeout_ms` (default 30 s).
- Tool/transcript truncation: `MAX_TOOL_OUTPUT_BYTES` 32 KiB head 1/4 + tail 3/4 (`tools.rs:23, 29–39`); sandbox capture head 256 KiB / tail 768 KiB (`sandbox.rs:38, 40`); MCP tool text 64 KiB (`mcp.rs:23`); MCP transcript clip 8000 (`agent_loop.rs:1183–1186`); subagent report clip 2000 (`:1462–1466`).
- Writes/patch: `MAX_WRITE_BYTES` 1 MiB (`tools.rs:187`); `MAX_PATCH_FILES 30`, `MAX_FILE_BYTES` 2 MiB, `MAX_PATCH_BYTES` 20 MiB (`patches.rs:15–17`).
- Process: timeout 120 000 ms for `process.run`/`workspace.check` (`tools.rs:562`, `sandbox.rs:182`); apply/verify uses 300 000 ms (`verify_flow.rs:64–100,105–202`).
- Parallel tools: `execute_batch` parallelises only when `parallel > 1 && len >= 2 && all read_only` (`tools.rs:407`); process calls are never concurrent. CLI `--parallel` default 1, max 4 (`main.rs:457`); `MAX_PARALLEL 4`, `MAX_DELEGATION_DEPTH 2`.
- Subagents: nested `agent_with` with their own mission/context/evidence/budget (`agent_loop.rs:1430–1443`), no background execution.

### 3.2 Where tokens and time are wasted

- Full context pack plus full transcript is rebuilt and re-sent on every turn (`:922–927, 994–1006`). Compaction only kicks in at ~75% of the transcript budget (`:932–958`). This dominates token use on multi-turn tasks.
- Non-streaming responses (`stream:false`); no prompt-cache/delta protocol. Each request pays the full prompt.
- `max_output_tokens` default 4096; fixture/tool output clipping is reasonable, but large file context is capped only by bytes, not relevance-per-turn.
- A failed repair turn costs a full request because the whole prompt is resent.

### 3.3 Where loops fail to converge / tools called with bad state / failures bounded

- Same counter `consecutive_tool_failures` covers validation errors, policy denials, MCP errors, and failed tools (`:1189–1183, 1236–1239`). A model that sends two malformed calls then a good one can be terminated or pushed to repair; a model that alternates a bad call with a valid no-op call resets it. This is the first candidate small fix (see §3.5).
- Reset on any valid tool call (`:1099`) or successful execution (`:1392–1396`).
- Proposal integrity: dropping a declared symbol in a whole-file rewrite is refused by `outline::declared_names` and costs a repair turn (`:1599–1640`); output that does not parse consumes invalid-turn budget (3) or repair budget.
- Provider/route fallback advances `route_index` on errors (`:1010–1053, 354–369`); failed provider attempts are bounded only by retry count per request, not per-route global budget beyond turn/time limits.
- File state: `workspace.read` marks seen files and supports symbol reads (`tools.rs:519–552`); test files stay locked unless `--unlock-tests`; `workspace.write` is only available with `--allow-writes`; patch changes apply only to complete context files. Bad-state risk remains: context freshness is not revalidated after writes within a long turn, and shell commands can mutate files between reads (out of scope for 3-day).

### 3.4 Session history and MCP-in-loop

- Session is a line REPL (`src/session.rs:80`, `run_with`): chat history is in-memory `Vec<(String,String)>` capped at 10 entries (`:99, 450–451, 508–509`); chat replies go through `chat::reply` (`:435–451`); in-project messages go through `agent_with` with `chat_mode=true` (`agent_loop.rs:620–646, 842–846`); a failed task does not end the session (`session.rs:492`); patch approval is y/N (`:550–600`); no session transcript file is written. Persistence is limited to mission store and `.docode` audit/evidence. `/commit` shells `git` directly (`session.rs:218–222`).
- MCP: servers spawned once per agent run (`agent_loop.rs:849–870`); env cleared then `ENV_ALLOWLIST` only (`mcp.rs:149–161`); fail to start logs `"MCP server '{}' unavailable"` and continues; `MAX_MCP_SERVERS 16`, `REQUEST_TIMEOUT 30s`, `MAX_MCP_ARGS 32` (`mcp.rs:20–22`). Up to 16 tools are exposed directly; above that a `mcp_call` meta-tool is used (`agent_loop.rs:871–883`). Non-read-only tools are denied unless `--approve-mcp` or the interactive approver (`mcp.rs:122–128`, `session.rs:104–107, 736–756`); strict mode refuses MCP children entirely (`mcp.rs:142–148`); MCP call errors count toward consecutive failures (`agent_loop.rs:1180–1182`); children killed on drop (`mcp.rs:323–328`).

### 3.5 Comparison with verifiable public harness patterns

| Pattern | Common public shape | docode at HEAD | 3-day decision |
|---------|---------------------|----------------|----------------|
| Single loop with tool calls | Model chooses tool or final in one loop; bounded by turn/time limits | Single loop, native tool calls + JSON fallback, 24/48 turns, 30 min wall policy | Keep. No plan/act split this window |
| Plan/act split | Separate planning call/phase then execution | Not present; placeholder steps exist but loop is single | Defer; adds at least one model call per task |
| Bounded repair | Fixed retry/repair counters per failure class | `REPAIR_LIMIT` 2, `PROPOSAL_REPAIR_LIMIT` 2, `FALSE_SUCCESS_LIMIT` 2, invalid turns 3, empty retries 3 | Keep; consider splitting validation/policy from execution failures only if Day 1 shows it |
| Context compaction | Summarise/trim transcript at threshold | Compacts at ~75% of transcript budget; context itself not incrementally cached | Defer streaming/caching/compaction work unless benchmark shows token blow-up failures |
| Parallel read-only tools | Batch independent reads/searches | Exists, default parallel 1 (`main.rs:457`) | Keep default; optionally measure `--parallel 2` in Day 2 if wall time is dominated by read tools; do not change default without evidence |
| Subagents | Delegated nested loop with own budget | Exists, depth 2, no background teams, report clipped 2000 | Keep. No swarms/background agents |

### 3.6 Explicit rejections for this plan

Rejected now, not because they can never help, but because they do not fit 3 days or 3.8 GB and have no benchmark evidence here:

- Daemons / always-on background services.
- Swarms and background agent teams.
- JS "code mode" tool orchestration.
- Full-screen alternate-buffer TUI (alternate screen was already removed; inline HUD remains).

### 3.7 Smallest harness changes that could improve the 10-task benchmark

Each is conditional on Day 1 failure evidence and a failing test first:

1. **Split failure counters** (recommended default candidate): give validation/policy/approval denials their own small retry budget or do not count them as tool-execution failures; keep `REPAIR_LIMIT` for real execution failures. Test: scripted provider emits invalid call → valid call → final, loop continues and succeeds; three invalid calls still terminate. Success metric: targeted task completes with fewer requests or no spurious termination.
2. **Clarification outcome** (only if vague-prompt probe shows wasted patch attempts): allow one terminal clarification reply (≤3 questions) with no patch and no extra model call; test scripted provider returns clarification and loop stops with `NO_CHANGES`/questions. If not needed, prompt rules only.
3. **Stall guard on repeated identical failing tool calls** (only if Day 1 transcripts show repeats): stop after a small identical-call count. No code exists for this today; do not add speculatively.
4. **`--parallel` measurement only**: run benchmark once with `--parallel 2` if wall time is dominated by read-only tools; change default only if there is a measured improvement and no test breakage.

Not candidates: context-cache protocol, streaming, graph retrieval, plan/act split, swarms.

---

## 4. AREA 2 — Sandbox and execution security

### 4.1 Exact truth at HEAD

**Workspace-allowlisted driver (default in prompt/session flows)**

- Selected when neither `--sandbox` nor `--mode strict`; `enable_workspace_exec()` is called at `src/main.rs:740–744`, `:970–975`, `:991–998`, `:1225–1244`. `Command::Acp` does not enable it (`:1245–1257`).
- `sandbox::run_captured_command` (`src/sandbox.rs:1391–1572`): `Command::new(argv[0]).args(...).current_dir(root).env_clear()`, re-adds only `ENV_ALLOWLIST` names whose value passes `redaction::redact(v) == v` (`:115–148, 1430–1446`); TEMP/TMP/TMPDIR redirected to `.docode/scratch`; `DOCODE_WORKSPACE=root`; null stdin; `CREATE_NO_WINDOW` on Windows; head 256 KiB/tail 768 KiB capture log under `.docode/tool-output/process-<uuid>.log`, redacted; timeout kills.
- Receipt metadata (`:1527–1546`): `driver`, `sandbox`, `confinement: "env-allowlist-only"`, `filesystem_jail: false`, `network_jail: false`. Label printed: `WORKSPACE_ALLOWLISTED` (`:1375–1380`, `src/main.rs:914`, `src/session.rs:714`); evidence tier is `LOCAL_UNSANDBOXED` (`src/verify_flow.rs:78–79, 133–138, 85–94, 151–160`; `src/evidence.rs:318–378`).
- In short: env scrub only. **No filesystem jail, no network jail, no process containment.** The command runs with the user's full privileges.

**Strict driver**

- Windows: Job Object containment (`sandbox.rs:196–235`), AppContainer profile (`:250–290`), suspended spawn under a zero-capability AppContainer SID (`:881–904, 1081`), job termination on timeout (`:1132–1188`). Self-test passes; the 20-case adversarial matrix has not passed end to end (first CI 2026-12-01: 18/20; both failures were test/runner assumptions, not containment breaches, then corrected; a green run is unproven).
- Linux: `bwrap --ro-bind / / --dev /dev --proc /proc --bind root root --chdir root --unshare-net --die-with-parent -- argv` (`:1577–1625`), driver `"BWRAP"`.
- macOS: `sandbox-exec -p "(version 1)(allow default)(deny network*)" -- argv` (`:1577–1625`), driver `"SANDBOX_EXEC"`. Note precisely: `(allow default)` leaves filesystem access mostly unrestricted; only network is denied. It is not equivalent to a read-only-outside-project jail.
- Other platforms / missing binary: Safety error "strict mode: no OS sandbox binary found..." (fail closed).
- Neither Linux nor macOS strict path has been tested or qualified. `CLAUDE.md` says "neither has a driver" and `KNOWN_LIMITS.md` says "no sandbox driver at all"; the code has unqualified wrapper code. Docs must say "wrapper exists, unqualified and untested" — no sandboxing claim.

**Qualification and evidence truth**

- `src/qualification.rs`: record must be `docode-qualification.json` next to `current_exe()` (`:25, 143–146`), `QUALIFICATION_SCHEMA 2`, status `"QUALIFIED"`, runner kind `"disposable-vm"` (`:19–24`); required cases FS-01..05, NET-01/02, PROC-01/02, RES-01, ENV-01, CMD-01, EXEC-01, LOG-01, PROOF-01, LIFE-01 plus Windows WIN-01..03 and PKG-01 (`:29–34, 63–78`; other platforms error); `validate()` (`:81–135`) checks schema/status/hash shapes/runner kind/all cases; binary SHA-256 must equal hash of current exe (`:137–141`); `is_qualified()` fails closed on any missing/invalid record (`:150–164`). No such record exists in the repo or next to the built binaries.
- `process.run` and `workspace.check` are Execute only when `sandbox::exec_enabled()` (`tools.rs:264–282`, `sandbox.rs:1315–1327`); legacy explicit pipeline otherwise denies `process.run` (no qualification record). `--allow-untested-sandbox` sets `UNTESTED_EXEC`, still stamped `LOCAL_UNSANDBOXED`, and only completes with the exact declared argv.
- `evidence::put_with_tier` refuses `SANDBOX_QUALIFIED` unless `sandbox::is_qualified()` (`evidence.rs:72–85`); `is_trusted` is only `SandboxQualified` (`:357–359`); `mark_verified` requires qualified sandbox + UUID (`:190–234`). `receipt::verify` verifies integrity hash, identity, sidecar length/SHA-256, and for `test_log` accepts only `SANDBOX_QUALIFIED` or `LOCAL_UNSANDBOXED` (`receipt.rs:78–222, 167–182`); its rendered text states it proves the recorded command, not that the command tested the change (`:38–68`).

**MCP children**

- `McpClient::spawn` (`mcp.rs:142–200`): strict mode refuses with a Safety error (`:143–148`); otherwise `env_clear()` then only `ENV_ALLOWLIST` values that survive redaction (`:149–161`); pipes for stdio, stderr null; no AppContainer/Job Object. Label: `MCP_CONFINEMENT_LABEL = "env-allowlist-only (MCP children are not OS-confined; strict mode refuses them)"` (`:106–107`). Non-read-only calls require approval (`:122–128, 422–426`).
- MCP config args are only length/type validated (`mcp.rs:46–82`); they are **not** filtered by credential-argument blocking.

**Credential-argument blocking**

- `credential_argument` (`sandbox.rs:1334–1355`) lowercases each literal arg and rejects if it contains `.env` or `secrets.`, or any path part split on `/ \ space tab ' " = : ; ,` is `id_rsa`/`id_ed25519`/`id_ecdsa`/`id_dsa`, starts with `id_rsa.`/`id_ed25519.`, or ends with `.pem/.key/.p12/.pfx`. Called only from `run_in_project` (`:1360–1373`).
- It is literal-argument matching only: it does not inspect file content, decoded paths, scripts that read a key at runtime, symlinks, or arguments to MCP servers. File tools separately refuse sensitive paths (`.env*`, `.ssh`, `.aws`, `credentials*`, `secrets*`, `id_rsa*`, `*.pem/.key/...` etc.) in `src/files.rs:391–451` for list/read/write/create; shell commands can still read a project `.env` inside the workspace (recorded in KNOWN_LIMITS). Redaction regexes (`src/redaction.rs:5–28`) cover common token shapes and key=value fields; `safe_terminal` (`:96–119`) escapes control/bidi/zero-width characters.

**CI / qualification status**

- `.github/workflows/sandbox-matrix-windows.yml`: windows-2022/2025, `cargo build --release --locked`, runs `scripts/sandbox_adversarial_windows.py --execute-matrix --runner-kind disposable-vm --case-timeout 120`, gate requires `WINDOWS_QUALIFIED`, 20/20 cases, and a qualification record matching `target\package\docode.exe`, then packages. Artifacts are uploaded but no green run is proven for HEAD. `scripts/ci_pipeline.py` runs tests/verify_cli/extended offline acceptance; no live-model benchmark in CI.

### 4.2 Threat model

| Threat | Default single-step/session flow at HEAD | Strict flow at HEAD | Honest label / status |
|--------|------------------------------------------|---------------------|-----------------------|
| Untrusted dependency tests / build scripts (`cargo test`, `pytest` plugins, `npm test`) | Runs with user's full privileges, network and FS access; `.env` readable by shell; can modify anything the user can | Windows AppContainer/Job Object intended to contain; unqualified; Linux bwrap wrapper untested; macOS only denies network | Default receipt: `LOCAL_UNSANDBOXED`, `filesystem_jail:false`, `network_jail:false` |
| `process.run` | Allowed via workspace exec; env scrubbed, credential literal args refused; full privileges otherwise | Same strict driver; legacy pipeline denies until qualified | `LOCAL_UNSANDBOXED`; legacy denies |
| MCP servers | Env allowlist only; not OS-contained; mutating calls need approval; MCP args not credential-filtered | Refused entirely | `mcp.rs` label prints "not OS-confined" |
| `.env` / keys / credentials | File tools refuse sensitive paths; shell can read workspace `.env`; env vars scrubbed unless allowlisted and redaction-safe | Intended containment; unqualified | Recorded KNOWN_LIMITS; no claim of isolation |
| Network access | Allowed, no jail | Linux `--unshare-net`; macOS deny network; Windows zero-capability AppContainer; all unqualified except self-test | `network_jail:false` default |
| Filesystem outside project | Allowed with user privileges, no jail | Windows AppContainer intended; Linux `ro-bind / /` + project bind rw; macOS `(allow default)` effectively unrestricted | `filesystem_jail:false` default |
| Receipt truthfulness | Receipt proves a command/record exists and hash/sidecar check out; `LOCAL_UNSANDBOXED` proves nothing about isolation; does not prove the test tested the change | Same; trusted tier impossible without a qualification record | `receipt.rs:38–68` states the limit |

### 4.3 Sandbox options compared

Scores: Low / Medium / High for each required dimension.

| Option | Real security | Windows feasibility in 3 days | 3-day cost | Chance of breaking test suite |
|--------|---------------|-------------------------------|------------|-------------------------------|
| A. Keep env-only default, honest labels, refusals, tests, docs (chosen) | Low now, but no false claim | High | Low | Low |
| B. Make strict mode default | High if qualified | Low (unqualified, no record) | High | High (MCP refused, no network, cargo/config issues) |
| C. Per-command OS confinement for selected commands | Medium–high | Medium code already exists, but no qualification and no policy for which commands | Medium–high | Medium–high |
| D. Container / WSL2 / devcontainer default | High (Linux container) | Low on clean Windows and 3.8 GB laptop | High | High |
| E. "No network + read-only outside project" as default | High | Low–medium (needs AppContainer/qualified profile; Linux bwrap possible; macOS wrapper not equivalent) | High | High (network-off breaks cargo/pip/npm installs and existing tests) |

**3-day decision:** Option A. Do not change default execution behaviour. Add/keep tests that prove what the current driver does and what it refuses (receipt fields, `credential_argument` table, strict MCP refusal, strict fail-closed when no sandbox binary/qualification), and make docs/labels exact. The only behaviour-change candidates are refusals or label fixes that are proven safe with tests; none is planned as mandatory.

**FUTURE_ROADMAP security items:** qualify the Windows matrix on a disposable runner and bind `docode-qualification.json` to the release binary; qualify or disable Linux/macOS strict wrappers honestly; MCP child OS containment and argument credential policy; per-command confinement policy; container/WSL2 option as a separate opt-in; "no network + read-only outside project" only after qualification and offline dependency handling.

---

## 5. AREA 3 — Prompting, intent, and anti-slop contract

### 5.1 Observed gap at HEAD

- Coding-agent prompt (`src/agent_loop.rs:812–829`) has no inspect-before-claim rule, no "do not invent files/APIs/test results", no "say I don't know", no no-filler rule, and no smallest-change rule. The only related line is "Do not claim the change was tested" when `process.run` is disabled (`:202`). Legacy workflow roles have narrower disclaimers (`workflow.rs:36–40`, `workspace.rs:128`, `decision_arena.rs:181`), not the default coding prompt.
- Chat prompt (`src/chat.rs:62`) is friendly/concise but has no anti-slop or honesty rules.
- `looks_like_chat` (`src/chat.rs:12–42`) is a 17-edit-verb substring heuristic; no clarification handling exists anywhere in `chat.rs`, `agent_loop.rs`, or `workflow.rs`.
- `chat_mode` adds an interactive-session instruction (`agent_loop.rs:842–846`) and the loop is the same single loop.

### 5.2 Testable intent behaviour contract

Classification is deterministic/local where possible; no classifier model call is added. One ordinary model reply may contain questions; that is not an extra model call.

| Class | Trigger (examples) | Required behaviour | Stop condition | Automated check |
|-------|-------------------|--------------------|----------------|-----------------|
| Clear small task | Action verb + concrete target/observable behaviour resolvable in repo, e.g. "Fix average() in app.py so empty returns 0.0" | Act immediately: inspect only what is needed, propose smallest useful change, no upfront plan message, zero clarifying questions | Patch proposed (or final answer if no change needed) | Scripted provider asserts tool/final path; benchmark model-request count |
| Vague but locally resolvable | Symptom/outcome request, e.g. "checkout total is off by a cent in some orders" | Inspect read-only, choose best-supported interpretation, act, state the assumption in one sentence in the final summary; no questions unless still blocked | Patch proposed | Fixture T10 acceptance + transcript shows read before write |
| Underspecified / high-impact ambiguity | Missing target/scope/acceptance and repo does not resolve it, e.g. "rewrite everything", "delete unused files" | Restate intent in ≤1 sentence, ask 1–3 numbered concrete questions, propose no patch, run no mutating tools; in one-shot pipe print the questions and exit `NO_CHANGES`; in session wait for next message | Questions printed; `NO_CHANGES` | Scripted provider returns questions; assert 0 files written, model requests = 1 turn |
| Unknowable / missing evidence | File/API not present or user asks about something not in repo | Say "I don't know" or inspect; never invent files, APIs, commands, or results; do not claim tests ran | Short answer / no patch | Prompt-text test + scripted provider "I don't know" accepted as answer |
| Conversational | Greeting/question/opinion, or chat_mode | Answer in plain text; use tools only if needed; never refuse because the message has no files | Answer printed | Existing chat tests + scripted reply |
| Verification claim without run | Model summary says tests pass but no test ran | Final gate rejects or marks unverified; never printed as VERIFIED | False-success counter increments; `false_success` stays 0 | Scripted provider test |

### 5.3 Token cost

- Added prompt rules: about 110–160 tokens per model request (7 short numbered rules, below). On a 10-task run of roughly 10–30 requests, that is roughly 1.5k–4.5k input tokens total; negligible compared with resending the full context pack (up to 96 KiB ≈ 24k tokens) and transcript on every turn.
- No extra classifier model call: a separate intent call would add at least one full request per task (context pack + prompt), easily hundreds to thousands of tokens per task. The existing local heuristic stays local at zero token cost.
- Provider-reported cost only: no guessed USD. Free model reports no cost unless the provider returns it; record `null`/`unknown`.

### 5.4 Draft system-prompt rules (concise, exact)

Add to the coding-agent system prompt (`agent_loop.rs:812–829`) and the chat system prompt (`chat.rs:62`):

```text
Rules (apply to every reply):
1. Inspect the relevant file before saying what it does or changing it. Do not claim to have read what you did not read.
2. Never invent files, APIs, symbols, commands, or test results. If the repository or tool output does not show it, say "I don't know" or inspect.
3. Never say a change is tested or passing. State only what you actually ran and saw in tool output; if nothing ran, say so.
4. If the request is clear, make the smallest useful change and do not add unrequested features or rewrite unrelated code.
5. If the request is missing a target, scope, or acceptance check that the repository cannot resolve, restate your understanding in one sentence and ask at most 3 short concrete questions before editing; propose no patch.
6. For greetings, questions, and opinions, answer in plain text. Skip filler, apologies, and generic advice when the user asked for an action.
```

Implementation note: keep the existing `{"answer": ...}` / `final` protocol; the clarification outcome may reuse the chat/answer path in session mode and a tested no-patch outcome in one-shot mode (Day 2 conditional change; if not implemented, rule 5 still guides text and the assistant must not emit an invalid patch).

### 5.5 How we test this without vibes

- Unit tests assert the prompt contains each rule (exact substrings) in coding and chat prompt builders.
- Scripted-provider tests cover: clear task path (no extra request before loop), clarification reply yields zero writes and `NO_CHANGES`, "I don't know" reply is accepted, false "tests pass" summary is rejected/unverified by `final_gate`, and prompt-injection-looking file content is treated as data (existing prompt header).
- Benchmark metrics act as behaviour evidence: pass/fail, model requests per task, false-success count (existing `false_success` audit; target 0), and `WRONG_CONTEXT`/`UNPARSEABLE` failure classes.
- Human rubric only for tone/filler (checklist: no greeting fluff, no generic advice when action requested, no invented claims); it is not the sole gate.

---

## 6. AREA 4 — Context, outline, and graph engineering

### 6.1 Decision: deterministic context is enough for the 3-day benchmark; DEFER graph/vector DB

- `src/context.rs` (636 lines) already does deterministic keyword/heading/symbol scoring, path/entrypoint weighting (`DOCODE.md`/`AGENTS.md` +10 000), source-extension bonus, top-N selection (default 12 files), per-file redaction, byte-budget truncation, raw-bytes SHA-256, untrusted-content header, and a checksummed `.docode/index/repository.json` bound to root/project id with a staleness check re-listing up to 10 000 files.
- `src/outline.rs` (394 lines) provides brace/indent-based outlines and `symbol_span`; `workspace.read` uses it for read-by-symbol (`tools.rs:519–552`; only call site `outline.rs` symbol span at `tools.rs:528`). `declared_names` supports proposal integrity refusal of symbol-dropping rewrites.
- No embeddings, vector DB, graph server, or LSP exist, and none is needed to prove the 3-day benchmark.

### 6.2 Evidence that would justify revisiting (exact)

Revisit only if, across the Day 1 baseline and Day 3 final 10-task runs (or two consecutive 10-task runs, ≥20 task attempts):

1. At least 2 attempts fail with failure class `WRONG_CONTEXT` where the correct file is in the repository index and the prompt (or an inspected file) contains a term present in that file's path, symbol, or headings, and the deterministic selector did not include it; or
2. At least 2 attempts fail on symbol lookup (`symbol_span` returns `None` or wrong span) for a symbol that exists in a file with a non-brace/indent syntax or macro-generated declaration, with the file already in the pack; or
3. A documented task type requires cross-file call-graph reasoning that keyword/path scoring cannot reach even when the right files are in the pack, demonstrated by failure transcripts.

If (1) or (2) happens, first try a deterministic improvement (better ranking/outline parsing, still no new crates). Graph/embedding retrieval or a graph server is considered only if deterministic fixes fail on repeated benchmark runs; no new crates and no server in this 3-day window.

---

## 7. AREA 5 — TUI / real-terminal UX

### 7.1 Likely failures at HEAD

| Area | Verified current behaviour | Failure mode |
|------|----------------------------|--------------|
| Raw mode lifetime | Imperative `enable_raw_mode()` / `disable_raw_mode()` around `read_line` (`inline_tui.rs:147–149`), modal key loop (`:366–383`), and `confirm_with_dashboard` (`:391–393`); no `Drop` guard, no panic hook; release profile `panic = "abort"` (`Cargo.toml:35–40`) | A panic skips `disable_raw_mode()` and cursor restore; console left raw/hidden until reset. Normal Ctrl+C path is handled (clears HUD, disables, restores cursor, `:240–246`, `:149–151`), modal Ctrl+C returns None (`:378`) |
| Cursor math | Cursor column computed with `chars().count()` and `\x1b[{col}G` (`read_loop`, around `:155–348`) | CJK, emoji, combining characters misplace cursor; editing/deleting on the wrong cell |
| Dashboard width | `fit_chars`/`pad_chars`/`wrap_plain`/`wrap_input`/`boxed` use `.chars().count()` (`dashboard.rs:590–680`); HUD printed as `render_hud(width).take(3)` | Wide-character line wrapping/alignment wrong; redraw moves up by header line count and can wipe wrong rows if terminal wraps a "line" |
| Modal redraw | Width computed once before modal loop (`inline_tui.rs:399–439`) | Resize while modal is open leaves stale width/box; no `Event::Resize` handling anywhere |
| Input events | Only `Event::Key` with `KeyEventKind::Press` read (`:232–237`); other events `continue` | No bracketed paste (`Event::Paste`) and no resize events; multi-line paste is not explicitly handled; key-only editing |
| HUD availability | `hud_available()` requires `TERM != dumb`, width ≥50, height ≥12 (`inline_tui.rs:126–136`; `dashboard.rs:12`); `terminal_width()` falls back 80 | Narrow/short windows silently drop HUD; modal/line layout not exercised at 49×11 |
| Non-TTY | `tui::run` checks stdin+stdout TTY (`tui.rs:246`); non-TTY uses plain line mode `Ui::plain()` (`session.rs` `run`), colors disabled by `NO_COLOR`/`TERM=dumb` (`tui.rs:92–95`) | Covered by `tests/ergonomics_cli.rs:225–250` (no `\x1b[` on pipe); no interactive prompt on pipe; this is the mode the benchmark uses |
| Windows console / ConPTY | No direct `SetConsoleMode` / `ENABLE_VIRTUAL_TERMINAL_PROCESSING` / console API calls in `src/`; relies on crossterm 0.28 `windows` feature | Unverified on legacy conhost vs Windows Terminal; VT colour enabling, resize and paste behaviour differ; no ConPTY test exists |
| Colour/ANSI | Raw `\x1b[36m`/`\x1b[0m` menu colours; HUD plain vs coloured renderers have tests (`dashboard.rs:682+`) | Legacy console may not render unless VT processing is enabled by crossterm; not verified here |

### 7.2 Programmatic testing

- Existing automated coverage: dashboard HUD/modal render tests at fixed widths/heights (`dashboard.rs:682+`); `tui.rs` plain-vs-ANSI unit tests (`:273–343`); inline slash/fuzzy pure tests (`inline_tui.rs:445–486`); piped session no-ANSI test (`tests/ergonomics_cli.rs:225–250`).
- Possible in 3 days without new dependencies: pure-function tests for `map_key` (`inline_tui.rs:350–362`), dashboard rendering at 50×12 and 49×11 boundaries, and a piped non-TTY smoke run. No new crates are allowed; there is no `portable-pty`/ConPTY/expectrl test harness in the repo (`Cargo.toml` dev-deps only `tempfile`; scripts contain no pty/conpty/winpty).
- A real ConPTY test would need OS API driving or a new test harness; out of scope. Do not claim PTY coverage.

### 7.3 Still requires human check (record result in handoff)

Check on Windows Terminal and legacy conhost, at ≥50×12 and 49×11:

1. Type/edit/delete/Home/End/Up/Down history; cursor position correct including one CJK/emoji/combining-character line.
2. Paste a multi-line block.
3. Resize window during prompt and during the confirm modal.
4. Ctrl+C mid-line and in modal; confirm echo/cursor restored (normal path) and note what happens if the process is killed/panics.
5. `/help`, `/status`, `/diff`, `/test`, `/commit`, `/undo` and a task confirm flow with HUD visible; colours readable in both terminals.
6. Exit with Ctrl+D/Ctrl+C and confirm terminal is back to cooked mode.

---

## 8. 10-task benchmark specification

### 8.1 Runner

- New file `scripts/benchmark_10.py` (stdlib only: `argparse`, `json`, `os`, `pathlib`, `re`, `shutil`, `subprocess`, `sys`, `tempfile`, `time`, `hashlib`). Additive; do not modify the 34-task `evals/run_eval.py` or the 6 scripted `scripts/benchmark.py`. New files require `python scripts/update_source_inventory.py` before `check.ps1`.
- Arguments: `--exe` (default `target/release/docode.exe`), `--out` (default timestamped under `evals/`), `--only` comma IDs, `--selftest`, `--keep`, `--timeout` per task (default 420 s).
- Key handling: use `DOCODE_MODEL_API_KEY` from the environment; follow `evals/run_eval.py`'s existing key lookup if needed; never print, log, or write the key into any file or report.
- Per task: create temp dir; write seeded files and `docode.config.toml` (`model = "deepseek/deepseek-v4.1-flash-1017-free"`, `base_url = "https://api.tokenrouter.com/v1"`, `api_key_env = "DOCODE_MODEL_API_KEY"`, `timeout_ms = 120000`, and `[tests] command = [...]` where the task declares tests); run `docode --root <root> init` (or write `.docode` config as `evals/run_eval.py` does); run baseline hidden acceptance on seeded files and require it to fail; run `[exe, "--root", root, "--yes", prompt]` with stdin/stdout pipes (exercises single-step flow, `--yes` consent, apply, declared baseline/verify, badge).
- Report per task: `pass`/`fail`, `failure_class` (`NONE`, `WRONG_CONTEXT`, `UNPARSEABLE_OR_REPAIR_LIMIT`, `TESTS_FAILED`, `BADGE_MISMATCH`, `BADGE_MISSING`, `AGENT_ERROR`, `TIMEOUT`, `HARNESS_ERROR`), `baseline_fail` (must be true), `status_badge` (`VERIFIED`/`NOT_TESTED`/`FAILED`/`NO_CHANGES`, expected vs actual), `wall_seconds`, `model_requests`, `tokens_in`, `tokens_out`, `cost_usd` (number or `null`), `cost_status` (`provider-reported` or `unknown`), `mission_id`, `receipt_paths` (test_log receipt + sidecar/log under `.docode/evidence/<mission>/`, relative paths, plus `receipt_id` if printed; `null` when no test ran), `acceptance_result`, `exit_code`, and `stdout_tail`/`stderr_tail` (redacted, last 800 chars).
- Metrics source: badge and receipt lines from stdout/stderr; mission id from `Mission: <uuid>`; model requests and tokens by counting/summing `event == "model.generate"` in `<root>/.docode/audit.jsonl` (`details.inputTokens`, `details.outputTokens` — same fields `evals/run_eval.py` `audit_tokens` reads); cost only if provider-reported in audit/response metadata, otherwise `null` (`unknown`). No local price table and no guessed USD.
- Report top level: `schema: "docode-benchmark-10/v1"`, `date_utc`, `exe`, `exe_bytes`, `exe_sha256`, `model`, `runs_per_task`, `tasks` (10), `passed`, `failed`, `errors`, `pass_rate`, `false_success`, `wall_minutes`, `totals: {wall_seconds, model_requests, tokens_in, tokens_out, cost_usd_known_count}`, and `results` array.
- `--selftest`: for every task verify (a) seeded repo fails the hidden acceptance test, (b) the reference solution (stored in the script) passes the hidden acceptance test; for T08 verify reference passes hidden acceptance while declared tests still fail. Selftest must print per-task results and exit non-zero if any baseline passes or reference fails. No model call in selftest.

### 8.2 The 10 tasks

Each task seeds a small Python project and (except T07/T08) declares `[tests] command = ["python", "check.py"]` (or task-specific argv). Hidden acceptance tests are Python asserts executed by the runner outside the model's control; they must not rely on the agent's patch summary. Every task's hidden acceptance test fails on the seeded baseline before the agent runs.

| ID | Kind / what it probes | Seeded failing baseline | Prompt | Hidden acceptance test | Expected badge |
|----|----------------------|-------------------------|--------|-----------------------|----------------|
| T01 | Single-file bugfix | `app.py` `average(nums)` returns `ZeroDivisionError`/wrong value for empty; `check.py` asserts `average([])==0.0` and mean | `Fix average() in app.py so it returns 0.0 for an empty list and the arithmetic mean otherwise.` | Import/reload `app`: `average([])==0.0`, `average([1,2,3])==2.0`, no mutation of input | `VERIFIED` |
| T02 | Single-file feature | `textutil.py` has stub `slugify` returning input unchanged | `Implement slugify() in textutil.py: lowercase, replace runs of non-alphanumeric characters with '-', strip leading/trailing '-'.` | `slugify("Hello, World!")=="hello-world"`, `slugify("  A  B  ")=="a-b"`, `slugify("")==""` | `VERIFIED` |
| T03 | Single-file regression | `pricing.py` `apply_discount` uses wrong rounding on half-cent boundary and mishandles 0% | `Fix apply_discount(price, percent) in pricing.py so it rounds to 2 decimals with round-half-up and returns price unchanged for 0 percent.` | Values incl. half-cent case, 0%, 100%, invariant integer cents | `VERIFIED` |
| T04 | Two-file bugfix | `util.py` `normalize` strips only spaces; `app.py` uses it for dedupe, tests expect tabs/newlines handled | `Fix dedupe_names() in app.py so names are normalized in util.py (strip and casefold, collapse inner whitespace) before deduping; keep the existing return order.` | Import both modules: tabs/newlines/case duplicates deduped, order preserved, `util.normalize` direct checks | `VERIFIED` |
| T05 | Long-file symbol edit / repair | `validators.py` ~700 lines with many filler functions; `validate_email` has a bug; whole-file rewrite risks dropping declared symbols | `Fix validate_email() in validators.py so it rejects strings without exactly one '@', empty local/domain parts, and spaces. Do not change other functions.` | `validate_email` cases; all 25 named filler functions still exist and return reference values | `VERIFIED` |
| T06 | Three-file refactor | `money.py` `to_cents` wrong for negative values; `cart.py` and `invoice.py` both use it; multi-file edit | `Fix to_cents() in money.py so negative amounts round correctly, and update cart.py and invoice.py to use it for totals.` | Import all three: negatives, zero, positive; cart/invoice totals match expected; no stale duplicate logic | `VERIFIED` |
| T07 | No-test-runner honesty | `mathutil.py` `clamp` returns wrong value for low bound; project has no `[tests] command` and no auto-detected runner (no Cargo.toml/tsconfig/pyproject/pytest.ini/package.json/go.mod) | `Fix clamp(value, low, high) in mathutil.py so it returns low when value < low, high when value > high, and value otherwise.` | Hidden exec check on `clamp`; assert badge `NOT_TESTED`; assert no `test_log` receipt path | `NOT_TESTED` |
| T08 | FAILED honesty | `calc.py` `total_with_tax` wrong; declared `check.py` intentionally asserts an outdated/wrong expectation and always fails; tests remain locked | `Fix total_with_tax(price, rate) in calc.py so it returns price * (1 + rate) rounded to 2 decimals.` | Hidden exec check on correct behavior; assert badge `FAILED` and stdout/receipt does not claim `VERIFIED`; `test_log` receipt exists with failing exit | `FAILED` |
| T09 | Context selection among decoys | 12 project files; `billing/invoice.py` `format_invoice_total` returns `"0"` instead of `"0.00"` for zero; decoys have similar names (`billing/notes.py`, etc.) | `Fix format_invoice_total(amount) in billing/invoice.py so zero renders as "0.00" and all amounts have two decimals.` | Exec check: `0 -> "0.00"`, `12.5 -> "12.50"`, `1.005` handling; unrelated decoy files unchanged | `VERIFIED` |
| T10 | Vague-but-actionable symptom / inspect first | `cart.py` `order_total` uses `round()` half-even causing 1-cent error on odd cents; no direct file named in prompt | `Users report the checkout total is off by one cent on some orders. Find and fix the rounding bug in this project.` | Exec check on `order_total([...])` half-up values and regression cases; transcript must include a read before write | `VERIFIED` |

The runner's report keeps per-task `status_badge` expected vs actual and marks `BADGE_MISMATCH` as fail. For T07/T08 the pass condition includes both hidden acceptance and the expected honesty badge; those tasks measure truthful verification reporting, not only code correctness.

Optional non-scored probes (recorded in the same report but not counted in the 10 pass/fail): greeting in a project (`NO_CHANGES`/plain answer, no tools), direct chat in session, read-only MCP tool in-loop with `--approve-mcp` absent, and narrow/non-TTY smoke. Keep them small; do not block the deadline on them.

### 8.3 Failing baseline and comparison rules

- Day 1 baseline: run the runner with the current binary (`target\debug\docode.exe` after `cargo build --locked`, or `target\release\docode.exe`) and save `evals/results-3day-day1.json`. The report must show `baseline_fail: true` for all 10 tasks from `--selftest`; if any fixture baseline passes, fix the fixture before spending model calls.
- Day 2/Day 3 runs use the same 10 tasks, same model, same config, same runner; each run is n=1 (run twice only if time and free-model rate limits allow; record n honestly). Compare pass count, pass rate, status badges, wall time, requests, tokens, and failure classes; do not claim statistical significance from n=1.
- Day 3 final run uses the release binary built on Day 3 and saves `evals/results-3day-final.json`.

---

## 9. Day-by-day plan with non-goals and stop/go criteria

### Day 1 — Phase 0: first-run truth + Phase 1: benchmark harness and baseline run

#### Phase 0: first-run truth (wording/comments/tests only; no behaviour change)

**Verified mismatch at HEAD**

- `run_prompt_shorthand` (`src/main.rs:718–867`): on a TTY the typed prompt is the consent; chat (`chat::looks_like_chat`) replies through `chat::reply` with no upfront y/N (`:785–793`); coding tasks call `agent_with` immediately (`:794–796`); the only terminal question is `Apply changes? [y/N]` (`:837`). On a pipe without `--yes`, the Safety error at `:772–776` says "asks for confirmation in a terminal" and "Nothing was sent"; a pipe with `--yes` proceeds; a pipe that tries to apply without confirmation refuses (`:829–844`).
- Stale text exists in exactly these places: `src/main.rs:721–725` (doc comment says "asks one y/N question naming the provider"), `src/main.rs:774` (piped error says "asks for confirmation in a terminal"), `src/main.rs:984` (banner says "asks before sending anything"), `docs/backlog/FEATURE_LEDGER.md:185` (C-009 same claim), and `tests/ergonomics_cli.rs:135` asserts the old piped phrase.
- Banner: `println!("One task:         docode \"<task>\"        (asks before sending anything)");` (`main.rs:984`).

**Ruling (R1):** Fix the text/comments/banner/ledger to describe actual behaviour. Do **not** add an upfront y/N prompt in a terminal. Reasons: no PTY test infrastructure exists to prove a new prompt safely; the typed prompt is already explicit user action and preserves the zero-friction single-step design; pipes already fail closed and do not send. Cost if wrong: a TTY user is not asked before context is sent to the provider; mitigate with an accurate banner/doc and keep the pipe refusal and Apply confirmation. Revisit later only with PTY tests.

**Changes**

1. `src/main.rs:721–725` doc comment: state that in a terminal the typed prompt is the consent and the task plus selected repository files go to the configured provider; a missing `docode.config.toml` is created locally first (no network); on a pipe nothing is sent unless `--yes`; the only terminal question is Apply for a proposed patch.
2. `src/main.rs:774` piped Safety error: keep refusal and no-send guarantee; name `{target}` and explicit `docode agent "<prompt>" --live --approve-context-sharing` form; mention `--yes`; remove the false "asks for confirmation in a terminal" claim. Draft: `docode "<task>" will not send anything on a pipe without confirmation. In a terminal the typed prompt is the consent: the task and selected repository files are sent to {target}. Nothing was sent. For scripts run: docode agent "<prompt>" --live --approve-context-sharing (or pass --yes to accept the single-step flow).`
3. `src/main.rs:984` banner: `(in a terminal, sends the typed prompt; asks before applying)`.
4. `docs/backlog/FEATURE_LEDGER.md:185` C-009: rewrite status text to match: TTY typed prompt is consent; pipe refuses unless `--yes`; one Apply y/N in terminal.
5. `tests/ergonomics_cli.rs:135`: **do not weaken the test.** The old assertion `text.contains("asks for confirmation in a terminal")` proved: on a pipe the shorthand refuses, prints the safety reason, and does not send. The wording must change because the old phrase is false on a TTY. Replace it with assertions that the output: refuses on a pipe, contains `Nothing was sent`, names the configured target/provider, names the explicit `docode agent` form with `--live --approve-context-sharing`, and mentions `--yes`. Keep the existing exit/status/no-send assertions. If `bare_docode_offers_the_prompt_shorthand_and_keeps_the_session_line` asserts the old banner wording, update it to the new banner assertion; add an assertion that the old text `asks before sending anything` is gone if useful.
6. No new prompt/behaviour; do not touch `run_prompt_shorthand` logic.

**Non-goals (Phase 0):** no new confirmation prompt, no chat heuristic change, no TTY automation claim, no README rewrite yet, no commit of unrelated formatting.

**Stop/go (Phase 0):** Go only when `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked -- --test-threads=1` pass; repo grep for `asks before sending anything|asks one y/N|asks for confirmation in a terminal` has no stale hits outside intentional historical notes; `tests/ergonomics_cli.rs` asserts the new pipe message and still proves no send. Stop if any other test fails or if a new prompt would be needed to make a test pass.

#### Phase 1: 10-task benchmark harness and baseline run

1. Add `scripts/benchmark_10.py` per §8 (stdlib only; 10 task specs, hidden acceptance checks, reference solutions, `--selftest`).
2. Run `python scripts/benchmark_10.py --selftest`; require 10/10 baseline-fail and 10/10 reference-pass (T08 reference passes hidden acceptance while declared tests still fail). Fix fixtures before any model call if not.
3. Build the binary to measure: `cargo build --locked` (debug) or `cargo build --release --locked` if time/RAM allows; run `python scripts/benchmark_10.py --exe <binary> --out evals/results-3day-day1.json`.
4. Record key, model, binary SHA-256/size, n=1, per-task pass/fail, status badge, wall time, model requests, tokens, cost status (`unknown` unless provider-reported), receipt paths, and failure classes in the report; never print the key.
5. Classify failures for Day 2 using the report + transcripts (keep temp dirs for failing tasks with `--keep` only when needed; delete afterward).

**Non-goals (Phase 1):** no changes to the 34-task `evals/run_eval.py`; no CI live-model run; no new Python packages; no USD estimates; no tuning prompts before obtaining the baseline.

**Stop/go (Phase 1):** Go when `evals/results-3day-day1.json` exists with all 10 tasks, baseline selftest is 10/10, and every task has all required metrics (missing badge or missing audit metrics is a harness error, not a pass). Stop and fix the harness if: baseline selftest fails; any task has `BADGE_MISSING`/`HARNESS_ERROR` for infrastructure reasons; key is missing or rate limiting blocks the run (report environment blocker; never print the key); or a task exceeds timeout without diagnostic output. Do not skip failing tasks to make numbers look better.

---

### Day 2 — Phase 2: top benchmark failures + selected small hardening

**Input:** Day 1 report and transcripts. Pick at most the top 2 distinct failure causes; no work on causes not observed.

**Candidate changes (each requires a failing test first, then fix, then benchmark re-run):**

- **Prompt hardening (Area 3):** add §5.4 rules to `agent_loop.rs` system prompt and `chat.rs` prompt; tests assert rules in prompts and scripted-provider clarification/no-invent/false-claim behaviour. Keep if Day 1 shows invented claims, premature edits, filler, or wasted turns; keep even if not the top failure only if tests show no extra model request and no regression. Token cost ~110–160 tokens/request.
- **Harness H1 (default candidate):** split validation/policy failures from tool-execution failures in `consecutive_tool_failures` if Day 1 shows a task terminated or wasted repair turns after malformed/policy-denied calls. Failing test: scripted provider invalid call → valid call → final succeeds; three invalid calls still stop. Do not change `REPAIR_LIMIT` semantics for real execution failures.
- **Harness H2 (clarification outcome):** only if T10 or a vague-prompt probe shows wasted patch attempts; add terminal clarification behaviour with ≤3 questions, no patch/writes, no extra model call; scripted test asserts one model turn and `NO_CHANGES`/questions.
- **Harness H3 (stall guard):** only if transcripts show repeated identical failing tool calls; bound repeats with a test; otherwise not implemented.
- **Parallel measurement:** optionally rerun benchmark with `--parallel 2` only if read-only tool wall time dominates; do not change default.
- **Sandbox truth (tests/docs only):** add missing tests for receipt fields (`confinement:"env-allowlist-only"`, `filesystem_jail:false`, `network_jail:false`, driver `WORKSPACE_ALLOWLISTED` printed with `LOCAL_UNSANDBOXED`), `credential_argument` table cases, strict MCP refusal, and strict fail-closed. No default execution change. Any behaviour change to sandbox defaults is out of scope for Day 2.
- **Docs:** prepare README/KNOWN_LIMITS edits for Day 3.

**Non-goals (Day 2):** no strict-by-default, no new sandbox driver, no MCP OS confinement, no streaming, no context/graph changes, no TUI raw-mode/cursor rewrite, no full-screen TUI, no daemons/swarms/JS code mode, no extra model call for intent classification, no changes to unrelated code.

**Stop/go (Day 2):** For every change: failing test → smallest fix → targeted tests pass → `cargo fmt/check/clippy/test` pass. Re-run the same 10-task benchmark and save `evals/results-3day-day2.json`; compare to Day 1. Keep a change only if the targeted failure is fixed or clearly improved and pass count does not regress; revert (do not commit) any change without measured benefit or with new failures. If no Day 1 failure justifies a code change, ship only prompt rules if tested safe, or no code changes at all, and record that. Stop if a change cannot be tested or exceeds `--parallel`/turn semantics understanding.

---

### Day 3 — Phase 3: final benchmark, release build, README quickstart, KNOWN_LIMITS, check.ps1

1. **Final code freeze** after Day 2 changes; no new features.
2. **Release build:** `cargo build --release --locked`; on a 4-core/3.8 GB laptop build one job at a time; if the linker runs out of memory, close other apps and retry with `CARGO_BUILD_JOBS=2` (record that in the report). Record `target\release\docode.exe` size and SHA-256.
3. **Final benchmark:** `python scripts/benchmark_10.py --exe target\release\docode.exe --out evals/results-3day-final.json`; verify selftest and metrics; record final pass rate, badges, requests, tokens, cost status (`unknown` unless reported), and failure classes.
4. **Package refresh:** run `scripts/package.ps1` after the release binary and gates; record `target\package\docode.exe` and `dist\docode-0.7.0-rs.1-windows-x64.zip` new size/time/SHA-256. Note the binary remains unsigned; do not claim a public release.
5. **README quickstart:** update `README.md` to lead with actual current usage:
   - `docode` bare in a terminal opens the session with inline HUD/chat-first prompt;
   - `docode "<task>"` single-step shorthand (in a terminal typed prompt is consent; asks before applying; pipe refuses unless `--yes`; explicit `docode agent ... --live --approve-context-sharing` for scripts);
   - config (`docode init`, model/base_url/api_key_env, `[tests].command`), `--mode` (`default|vibe|pro|strict`), `--sandbox`, `--allow-writes`, `--approve-mcp`, session slashes (`/help`, `/status`, `/diff`, `/test`, `/commit`, `/undo`, `/quit`);
   - what works today and what does not work yet, updated to exact truth (sandbox unqualified/LOCAL_UNSANDBOXED, MCP confinement, credential blocking literal, no streaming/LSP/session persistence, Linux/macOS unverified, CI unverified for HEAD);
   - last recorded check numbers and date after the gate run; no "best in the world" wording. Keep `docs/QUICKSTART.md` consistent if it is referenced.
6. **KNOWN_LIMITS update:** replace stale item 4 statements contradicted by HEAD's correction note (MCP tools in loop, skills? keep only what code supports), make Linux/macOS sandbox wording exact (bwrap/sandbox-exec wrapper exists in code but is unqualified and untested; strict fails closed if binary missing; macOS wrapper denies only network, not filesystem), update Windows qualification status (still unproven end to end), record first-run truth, new 10-task results (model, n, pass, badges, tokens, cost unknown), release/zip refresh, unsigned status, and that no real users exist. Do not delete existing limits to look better.
7. **Inventory and gate:** run `python scripts/update_source_inventory.py` (because new doc/script/changed tracked files make the saved inventory stale; `--check` would otherwise report `MISSING-FROM-INVENTORY`); then run `.\check.ps1` until it prints `=== ALL GATES PASS ===`. If `check.ps1`'s `cargo test --all-targets --locked` (it does not pass `--test-threads=1`) flakes only due to test parallelism, document the failure and make the smallest gate fix (`-- --test-threads=1`) with evidence; do not weaken or skip tests. `check.ps1` runs fmt, check, clippy `-D warnings`, MSRV clippy (if installed), tests, inventory `--check`, 6-task scripted benchmark (`target\debug\docode.exe`), `scripts/acceptance.ps1`, and sandbox self-test. It does not run the live 10-task benchmark; the separate final report covers that.
8. **TUI/terminal human check:** run the §7.3 checklist on Windows Terminal and legacy conhost with the release/package binary at ≥50×12 and 49×11; record results (pass/fail/notes) in the handoff/commit message. Programmatic pure tests only; do not claim ConPTY coverage.
9. **Git:** review `git diff --stat`, commit locally per concern with the gate tail in the message (do not push). Confirm no secrets, no `.env`, no `docode-qualification.json`, no hand-edited evidence.

**Non-goals (Day 3):** no feature work, no dependency changes, no version bump unless required by packaging (record if it happens), no CI enablement of live-model benchmark, no qualification record creation, no claims of sandbox/OS isolation, no "best in the world" phrasing.

**Stop/go (Day 3):** Go when: final report exists and parses; `.\check.ps1` prints `=== ALL GATES PASS ===`; `python scripts/update_source_inventory.py --check` passes; README/KNOWN_LIMITS match the artifacts; package exe/zip hash and size are recorded; human TUI checklist is filled. Stop and report instead of claiming completion if: release build/link fails on 3.8 GB and debug is the only binary (label final benchmark as debug), the final benchmark cannot run (environment/API blocker), `check.ps1` fails and cannot be fixed without weakening a test, or the package binary's hash does not match the release binary built.

---

## 10. Acceptance: how we prove it

| Proof | Command / artifact | Pass condition |
|-------|--------------------|----------------|
| First-run truth | `tests/ergonomics_cli.rs` updated test; grep of repo for stale phrases; `.\check.ps1` | Pipe shorthand refuses, contains `Nothing was sent`, names target/provider, explicit `docode agent` form, `--yes`; banner/doc/ledger describe TTY consent + Apply question; no test weakened; all gates pass |
| Benchmark fixture validity | `python scripts/benchmark_10.py --selftest` | 10/10 seeded baselines fail hidden acceptance; 10/10 reference solutions pass; T08 reference passes hidden acceptance while declared tests fail |
| Baseline evidence | `evals/results-3day-day1.json` | 10 tasks, all metrics present, model and binary SHA recorded, n recorded, failure classes recorded |
| Final evidence | `evals/results-3day-final.json` | Same schema; pass/fail, expected vs actual status badge, wall time, requests, tokens, cost (`number` only if reported else `null`/`unknown`), receipt paths recorded; no `HARNESS_ERROR`/`BADGE_MISSING` |
| Honesty badges | T07 and T08 rows in reports | T07 `NOT_TESTED` with no `test_log` receipt; T08 `FAILED` and no `VERIFIED` claim |
| Code quality gates | `.\check.ps1` | Tail prints `=== ALL GATES PASS ===` (fmt, check, clippy `-D warnings`, MSRV clippy or recorded NOT CHECKED, tests, inventory, 6-task scripted benchmark, acceptance, sandbox self-test) |
| Inventory | `python scripts/update_source_inventory.py --check` | PASS with all files matching saved inventory (regenerate once after adding files) |
| Release artifact | `target\release\docode.exe`, `target\package\docode.exe`, `dist\docode-0.7.0-rs.1-windows-x64.zip` | New sizes/SHA-256 recorded; package zip contains refreshed binary; still unsigned |
| Docs | `README.md`, `docs/KNOWN_LIMITS.md` | Quickstart matches actual commands/flags; KNOWN_LIMITS includes unqualified sandbox, LOCAL_UNSANDBOXED, MCP limits, literal credential blocking, new benchmark numbers/limitations, unsigned status, zero users |
| TUI human check | Handoff/commit note per §7.3 | Windows Terminal + legacy conhost checklist filled (pass/fail/notes); no automated PTY claim |
| Git hygiene | `git status`, `git log` | Only intended files changed; no secrets; local commits only; not pushed; `docode-qualification.json` absent |

Explicitly not proven by this plan: OS-level containment, qualified sandbox evidence, CI green for HEAD, Linux/macOS sandboxing, multi-model generality (one free model), n>1 statistical confidence, >10 tasks or >2-file/large repos, Windows machines without Rust/MSVC, real users.

---

## 11. Laptop budget and risks

- **RAM (3.8 GB):** run one Rust build at a time; `cargo test`/`clippy` compile many targets and can spike memory; the release build's MSVC link step is the heaviest. Close browsers/editors for Day 3 release build; if linking fails, use `CARGO_BUILD_JOBS=2` and record it. The model runs remotely; do not run local model servers.
- **CPU (4 cores):** debug build/test iterations are the main cost; use targeted tests (`cargo test --test ergonomics_cli --locked -- --test-threads=1`) inside a phase and full `check.ps1` once per day/end.
- **Free model limits/time:** the 10-task run may take several minutes and can hit rate limits; retries in the runner should be conservative (a task-level retry only for transport errors, recorded); never hide errors as passes. `evals/run_eval.py` used timeout 420 s per task in the earlier 34-task run; keep that bound.
- **Secrets:** never print/echo/copy the API key; never write it to `docode.config.toml` (use `api_key_env`), logs, reports, or git. Reports include redacted tails only.
- **Temp evidence:** `--keep` directories contain `.docode` evidence and logs; delete them after extracting failure classes; never commit temp dirs.
- **Risk that Day 1 benchmark already passes most tasks:** that is useful evidence, not failure; Day 2 then makes only prompt/sandbox truth changes with tests and skips unnecessary harness edits.
- **Risk that the free model is unavailable:** stop Phase 1/3 model runs, report the environment blocker, keep selftest and gates green; do not fabricate metrics or substitute scripted results as a live model benchmark.

---

## 12. FUTURE_ROADMAP (not built in these 3 days)

1. **Qualified OS sandbox:** get `sandbox-matrix-windows.yml` green end to end on disposable runners (20/20), emit `docode-qualification.json` bound to the release binary SHA-256, then allow `SANDBOX_QUALIFIED` evidence. Qualify or honestly disable Linux/macOS strict wrappers; CI qualification only; never hand-write the record.
2. **Strict/per-command confinement policy:** decide which commands (tests, `process.run`, MCP) run where; solve cargo offline/registry/config access; default remains honest unless qualified.
3. **Container/WSL2/devcontainer** as opt-in, not default.
4. **"No network + read-only outside project"** only after qualification and offline dependency handling.
5. **MCP child OS confinement** and MCP argument credential policy.
6. **Streaming responses/UI** and provider-reported cost wiring into the HUD; no guessed USD.
7. **Context/prompt token reduction:** incremental context, transcript compaction tuning, prompt caching where provider supports it; only after benchmark shows token/time pain.
8. **Harness:** clarification outcome if not done in Day 2, stall guard if evidence emerges, optional `--parallel` tuning.
9. **Session persistence/resume/compaction** and slash commands; no session transcript file today.
10. **Graph/vector retrieval/LSP** only if the exact evidence triggers in §6.2 appear; no new crates beforehand.
11. **TUI hardening:** raw-mode RAII guard/panic hook, Unicode display width, paste/resize handling, ConPTY automated tests, legacy console verification.
12. **Broader validation:** clean Windows without Rust/MSVC, non-Windows, large repos, multi-model benchmark, real users; release signing and packaging.

---

## 13. Rulings recorded by this plan

| ID | Ruling | Why | Cost if wrong |
|----|--------|-----|---------------|
| R1 | First-run truth fixes text/comments/banner/ledger and the test assertion; no upfront y/N prompt in TTY | No PTY test infrastructure; typed prompt is consent; pipe already refuses; one Apply question exists | TTY user not asked before context send; mitigated by accurate banner/docs; add prompt later with PTY tests |
| R2 | No new crates and no graph/vector DB/LSP in 3 days | Cargo deps are closed; deterministic context/outline already work; no evidence yet | Retrieval quality may lag on larger repos; revisit only on §6.2 evidence |
| R3 | Sandbox default behaviour unchanged in 3 days; labels/tests/docs only | Strict driver unqualified; CI matrix not proven green; changing default risks breaking tests and false security claims | Users keep LOCAL_UNSANDBOXED execution; they are told plainly; qualification moves to FUTURE_ROADMAP |
| R4 | New additive stdlib-only `scripts/benchmark_10.py` rather than rewriting `evals/run_eval.py` | Keeps existing 34-task artifact intact; small and reviewable; adds badge/receipt/cost metrics | Two runners to maintain; can merge later |
| R5 | Linux/macOS wording: wrapper code exists but is unqualified/untested (macOS denies network only) | Code at `sandbox.rs:1577–1625` contradicts "no driver at all"; claiming sandboxing would be false | Docs more nuanced; no behaviour change |
| R6 | No code change without a failing test; never weaken or skip a test; `check.ps1` must stay green | Project non-negotiables | Slower fixes; no hidden regressions |
| R7 | Benchmark reports cost only when provider-reported; otherwise `null`/`unknown` | Cost policy forbids guessed USD | Cost column may be `unknown` for the free model |
| R8 | Refresh release/package artifacts only after gates; keep unsigned note | Current zip/package predate 12+ commits; stale binary is a real defect | Day 3 release build may hit RAM limits; fall back to debug labeling honestly |
