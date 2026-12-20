# Harness study addendum: Antigravity CLI, jcode, and gap fills

Date: 2026-12-20. Status: read-only study. No product code changed.
Companion to `docs/HARNESS_STUDY_2026-12.md` (Claude Code 2.1.353, Codewhale 0.10.5, OpenCode 2.6.6).

## 0. Method, evidence labels, artifacts

Labels: **Observed** = captured CLI output, file metadata, source line, or REA record in this pass; **Inferred** = concluded from source/docs/layout, not executed; **Unknown** = not established.

New artifacts inspected:

- **Antigravity CLI `agy` 1.6.1**: `C:\Users\shash\AppData\Local\agy\bin\agy.exe`, 325,098,784 bytes, SHA-256 `d198efc2f2b164e5f8662646967354df2ff73f7d36180ff4d5d9833a2190060b`. Proprietary Google binary; no public source found. Captured help under `%TEMP%\opencode_harness_study\v2\agy_*.txt`.
- **jcode v1.11.7**: `C:\Users\shash\AppData\Local\jcode\bin\jcode.exe`, 172,731,392 bytes, SHA-256 `443edd98d1b571286c852f154462d040dbdde250e172370c89a166b92804a0d5`. MIT source at `1jehuang/jcode`, tag `v1.11.7`, commit `632b29e76cfe615b0e34253b025a10447ad241c3`, sparse checkout under `%TEMP%\opencode_harness_study\src\jcode`. Captured help under `v2\jcode_*.txt`. Paths in section 2 are relative to that checkout.
- No credentials/auth files were read. Antigravity's data directory was listed by name only; conversation DB/log/settings contents were not opened. No model requests were made. No competitor performance claim was reproduced.

### Antigravity REA evidence

`tools.rea` evidence bundle exported to `%TEMP%\opencode_harness_study\v2\rea_agy_bundle.json` (86,951 bytes, 14 records, 2 unknowns). The binary session was closed after export.

| Record | Evidence ID | What it establishes |
|---|---|---|
| `inspect_artifact` (root inventory) | `ev_a5f25b5854ee25c7ea21f429ecdad88973a158de7faaf0b7ccb07d3f3963d598` | PE artifact exists; root-only inventory; child containers not examined |
| Artifact graph / view | `ev_6e13f13f7c8c494ae985a327b39125145cb8a94f4a6e3a4b9a9d2002a3db7228`, `ev_5163b670df803026efcf0ff22bdded2cc5a39f69814dc3f5df60a57c484da924` | Graph/view records for the same artifact |
| `inspect_pe_imports` | `ev_ac485902f826d2e386e83486007bd95dc95f621d9bc246e08e1182be47ab53fc` | PE32+ amd64; 4 DLLs (`ADVAPI32`, `KERNEL32`, `bcrypt`, `dbghelp`), 179 imports, 0 delay imports, imphash `9554b836ab2e7fe464936d6df33e2845` |
| `inspect_native_exports` | `ev_35b9ad75f55fd5f335d56ba4083181b49b2ac7d24c60a99f20b6c1c1040772f8` | 20 exports: SQLite trampolines (`authorizerTrampoline`, `commitHookTrampoline`, `preUpdateHookTrampoline`, ...), Go HTTP bridge (`goHttpRequestSend`, `goOnMessage`, `goOnHeaders`, ...), `uprv_getICUData_uts46` |
| `inspect_go_binary` | `ev_1325071ab020b7b3aa12a8c24ec192dc6e5e0dbcc5c0fcdbeaf24c91b586d399` (parent `ev_6623235f26368f5e59995ba7823df8388ed0cc7e02a0516fedac5c47d9085c60`) | Go build info complete: `go1.28-20261211-RC00`, module path `google3/third_party/jetski/cmd/cli/cli`, main `google3 (devel)`, 0 captured dependencies, 9 build settings |
| `inspect_pe_certificates` | `ev_e6d082500e085a2c93e9039d8384b16cc4bfe7f965abf8178c6f0cfd3105c053`, view `ev_7863503da4a5a3a0b0b7c5d29decd50424cfe7faaaf099cdbe3fd60b077f7e53` | Authenticode-signed; signer subject `Google LLC` (Mountain View, CA); DigiCert chain; RFC 3161 timestamp |

REA limits recorded: `inspect_rust_binary` refused `resource_constraint` (325 MB file exceeds the 268,435,456-byte default); `inspect_managed_artifact` refused the default 134,217,728-byte snapshot cap and was not retried at ~478 MB free RAM; `binary_overview`/`search_strings` returned `provider_unavailable` because no Ghidra/Hopper/IDA/Kuna provider is configured; native Windows PTY capture is unavailable (descendant cleanup unverified). Two open unknown records remain: `unk_01ba0ee47e22d591447a750251828be18c534639ec30d8226f1277c3c304ecec` (earlier experiment-input placeholder) and `unk_89d1854dbf419506f2ca5c40917e4d4fb17d986bf777cdc46cc24a7e9ee4629e` (REA process capture unavailable here).

## 1. Antigravity CLI 1.6.1 (`agy`)

### 1.1 Identity and evidence posture

**Observed:** `agy --version` prints `1.6.1` (exit 0). `agy --help` is rejected (`unknown subcommand: --help`); `agy help` prints the root usage. The binary is an Authenticode-signed Google LLC PE32+ amd64 executable, Go-built from a Google-internal `google3/third_party/jetski/...` module path, exporting SQLite, Go HTTP bridge, and ICU symbols. **Inferred:** self-contained Go binary using cgo/SQLite and ICU, with an embedded HTTP/RPC layer. **Unknown/not available:** no public source or license text was found in this pass; treat as proprietary closed-source. Do not copy strings, prompts, assets, or UI text.

### 1.2 CLI surface (Observed from captured `agy` help)

Global flags (`agy_root_help.txt`):

- Session/workspace: `--continue`/`-c`, `--conversation`, `--resume` (alias for `--conversation`), `--add-dir` (repeatable), `--project`, `--new-project`, `--model`, `--agent`, `--effort none|low|medium|high|xhigh|max`, `--mode accept-edits|auto|plan`, `--sandbox`, `--settings` (session-only JSON object or file path, never saved).
- Non-interactive I/O: `-p`/`--print` (`--prompt` alias), `-i`/`--prompt-interactive`, `--output-format text|json|stream-json`, `--input-format text|stream-json` (stream-json reads one NDJSON message per line, runs one turn per message, and requires `--output-format stream-json`), `--json-schema` (string or file; for stream-json only the final result), `--print-timeout` (default `0` = wait), `--disable-slash-commands` (print mode).
- Surfaces/server: `--no-server` (embedded language server), `--server` (attach to running shared server; fail if none), `--hub` (Web UI), `--hub-port` (default `0` uses 4400), `--remote-agent`, `--remote-control`, `--log-file`.
- Consent: `--dangerously-skip-permissions` auto-approves all tool permission requests without prompting.

Subcommands: `acp`, `agent`/`agents`, `agentview`, `changelog`, `conversations`, `help`, `install`, `login`, `logout`, `mcp`, `mic-serve`, `models`, `plugin`/`plugins`, `remote-control`, `server`, `update`, `usage`.

Notable subcommand contracts:

- `server start|status|stop|restart|run` manages a shared local CLI server "so conversations and Agent View state stay alive across terminal sessions"; global flags go before `server`. `restart` warns/lists active turns and has `--wait`/`--force`.
- `acp` is a stdio ACP server. Flags include `--app-data-dir` default `antigravity-cli`, `--cloud_code_endpoint` default `https://daily-cloudcode-pa.googleapis.com`, `--gemini-dir` default `.gemini`, `--ide-mcp-port` default 0 (requires `nc` in PATH), `--include-default-customizations` default true, `--is_google3_workspace`, `--login`, `--override_user_agent_name`, `--process-per-session`, `--sandbox`, `--stdio` default, `--use_stubby_auth`, `--worker` (internal), `--disable-telemetry`; underscore aliases exist for many flags.
- `conversations list` (`--limit` default 20, `0` = all, `--sort size|age`); `clean` (`--dry-run`, `--keep-recent`, `--min-size`, `--older-than`, `-y/--yes`); `compact` (`--dry-run`, `--delete-backups`, `--undo`, `-y/--yes`) described as "Shrink idle conversations, keeping the originals as backups".
- `mcp add [flags] <name> <commandOrUrl> [args...]`: `--header`/`-H` repeatable, `--env`/`-e` repeatable, `--type stdio|http` default stdio; URL auto-detected; flags must precede `<name>`; use `--` for dash-prefixed commands. Also `remove`, `list`, `enable`, `disable`.
- `plugin`: `list [--json]`, `import [source]` (gemini|claude), `install`, `uninstall`, `enable`, `disable`, `validate [target] [--strict] [--json]`, `link`, help. `validate` accepts a plugin dir/`plugin.json`, zip file/HTTPS URL, GitHub repo URL, or `marketplace.json`; it fetches to a temp folder and only reads, does not install or run; errors/warnings/notes and strict exit codes.
- `remote-control start|status|stop|pair|unpair` (pair/unpair described as Business), `mic-serve --addr` default `127.0.0.1:4713`, `agentview [search]` (`--needs-you`, `--remote-agent`), `usage` (`--json`, `--output-format text|json|stream-json`), `install` (`--dir`, `--skip-aliases`, `--skip-path`), `models`, `login`/`logout`, `changelog`, `update`. `update --help` only prints `Usage of update:` (exit 2).

### 1.3 Static architecture

**Observed:** module path `google3/third_party/jetski/cmd/cli/cli`; Go 1.28 RC; PE imports `ADVAPI32`, `KERNEL32`, `bcrypt`, `dbghelp`; exports include SQLite trampolines, Go HTTP bridge callbacks, and ICU data. **Inferred:** a monolithic Go CLI with embedded HTTP client/server code and SQLite persistence, compiled into one 325 MB signed executable; no separate Node/Python runtime needed. **Observed data layout (names only):** `%USERPROFILE%\.gemini\antigravity-cli` contains `conversations/<uuid>.db` (plus `-shm`/`-wal` patterns), `conversation_summaries.db`, `brain/<uuid>`, `builtin/{contrib,plugins,skills}`, `cache`, `crashes`, `daemon`, `implicit/*.pb`, `log`, `media_cas`, `updater`, `settings.json`, `installation_id`, `jetski_state.pbtxt`, `onboarding.json`, `cli.log`. **Inferred:** SQLite-backed conversations; **Unknown:** schema, migration, retention, encryption, and content of those files (not opened).

### 1.4 Capabilities and gaps

- **Modes/permissions:** three named modes (`accept-edits`, `auto`, `plan`), plus bypass flag and sandbox flag. **Unknown:** what each mode allows, whether `auto` uses a classifier, how permission prompts settle, whether `--sandbox` is real OS isolation or terminal restrictions only. Do not describe it as equivalent to Do Code's strict sandbox.
- **Sessions:** continuation by most recent (`--continue`) or ID (`--conversation`), Agent View listing, a shared server that keeps state alive, list/clean/compact/undo with backups. **Inferred:** this is the strongest session UX surface observed in this study; **Unknown:** persistence format and ownership/locking details.
- **Extensibility:** MCP, plugins, imports from Gemini/Claude plugin sources, marketplace validation, ACP stdio, `--process-per-session` isolation for ACP, Web UI hub. **Unknown:** plugin execution sandboxing, hook model, plugin API surface.
- **Models/quota/remote:** `models`, `usage`, OAuth login/logout, remote agent/remote control, mic serving, shared server. **Unknown:** routing/fallback/retry, context/compaction policy, streaming implementation, provider billing. No model call was made.
- **Telemetry/privacy:** `--disable-telemetry` exists on ACP; cloud endpoint default observed. **Unknown:** what is sent by default, retention, auth token storage.

## 2. jcode v1.11.7 (MIT, source-backed)

### 2.1 Identity and build

**Observed:** `jcode --no-update version --json` reports `"version": "v1.11.7 (632b29e76)"`, `"semver": "1.11.7"`, `"git_hash": "632b29e76"`, `"git_tag": "v1.11.7"`, `"release_build": true`, build time `2026-12-20 16:42:24 +0000`. Source at commit `632b29e76cfe`; GitHub API reports MIT license. Installed `jcode.exe` is **NotSigned** (`Get-AuthenticodeSignature`), while `docs/WINDOWS.md:117-127` requires SHA-256 Authenticode signatures for Windows releases once the documented Azure signing setup is configured; `docs/WINDOWS.md:9` claims Windows 11 x64 manually verified. The README's benchmark table (`README.md:79-103`, e.g. 3.3 MB per extra headless session, 19.1 ms first input) is a vendor claim with a cited script; it was not reproduced here.

### 2.2 Architecture and surface

**Observed (docs + CLI help):** single-server, multi-client daemon: one server owns sessions and state; TUI clients connect, reconnect, and can survive server reloads (`docs/SERVER_ARCHITECTURE.md:9-13`). Unix domain sockets are replaced by native Windows named pipes (`docs/WINDOWS.md:3,154`). Config/data root is `~/.jcode` (or `JCODE_HOME`), installed binaries under `%LOCALAPPDATA%\jcode`. Modes include local daemon, opt-in serverless gateway/client (`--serverless`, `JCODE_SERVERLESS=1`), SSH transport, cloud/remote attach, mobile/companion, ACP, harness API, and executable lifecycle hooks.

CLI surface (captured `jcode_help.txt` and subcommand help): `mcp`, `serve`, `acp`, `server` (`exec-worker`, `serverless-gateway`, `start`, `promote`, `reload`, `stop`), `connect`, `run`, `login`, `account`, `mobile`, `repl`, `update`, `version`, `usage`, `telemetry`, `self-dev`, `debug`, `auth`, `provider`, `memory`, `session`, `ambient`, `cloud` (`runtime`, `env`, `ephemeral`, `sessions`, `replace`, `move`, `return`, `where`, `fork`, `send`, `status`, `wait`, `logs`, `problems`, `doctor`, `attach`, `machine`), `pair`, `permissions`, `transcript`, `companion`, `dictate`, `setup-hotkey`, `setup-launcher`, `browser`, `replay`, `model`, `provider-test-coverage`, `provider-doctor`, `auth-test`, `restart`, `menubar`, `help`. Provider enum is broad: Jcode login, native Claude OAuth/API (`claude`; old `claude-subprocess` hidden/removed), OpenAI/Codex OAuth and many API providers, local LM Studio/Ollama, Gemini/Antigravity/Google, and others. Tool profiles/allowlists are exposed globally (`--tool-profile`, `--tools`, `--disabled-tools`, MCP tool modes).

### 2.3 Turn loop, cancellation, termination, recovery

**Observed in source:**

- `run_reserved_turn_streaming_mpsc` is an explicit `'turn_loop` (`crates/jcode-app-core/src/agent/turn_streaming_mpsc.rs:55-100`). It checks cancellation before starting any new provider request (`:89-100`), repairs missing tool outputs before the request (`:107-113`), and builds a split static/dynamic prompt for caching (`:136-137`). A session-migration lease can stop the local loop (`:101-106`).
- Bounded recoveries exist: `MAX_CONTEXT_LIMIT_RETRIES = 5` (`agent/turn_loop_policy.rs:19`), `MAX_EMPTY_POST_TOOL_CONTINUATION_ATTEMPTS = 5` (`:27`), `MAX_MALFORMED_TOOL_CALL_ROUNDS = 3` (`agent/response_recovery.rs:356`), plus guardrail reconsideration and pause/guardrail classification (`response_recovery.rs:26-60`).
- Turn-stop diagnostics treat completion evidence as mandatory: `TURN_STOP` classifies `normal`, `interrupted`, `failure`, `crash`, `limit`, `guardrail`, `unknown`; `normal` means only that the provider ended normally, and a `Done` without provider completion evidence is `unknown`, not success (`docs/TURN_STOP_DIAGNOSTICS.md:7-35`). Logs intentionally exclude prompt text, hidden reminders, image bytes, credentials, and raw provider error bodies.
- `session.rs` stores one-step rewind snapshots and soft-interrupt queues on the `Agent` (`agent.rs:104-111,142-148`), and exposes token usage events with cache read/write counters (`turn_streaming_mpsc.rs:24-42`).

**Not verified:** exact stream backpressure/reservation behavior, provider-specific retry timings, and live cancellation; only source-level policy is observed. No live model requests were made.

### 2.4 Context, compaction, prompt caching

**Observed in source:**

- Defaults: 200,000-token budget, compaction at 80%, critical at 95%, manual compact allowed above 10%, keep 10 recent turns, minimum 2 turns, emergency tool result cap 4,000 chars, emergency image cap 1,024 chars, 12 MB payload-image budget, flat image cost 1,600 tokens, OpenAI encrypted compaction cost 8,000, fixed 18,000-token system/tool overhead, 20-message token history (`crates/jcode-compaction-core/src/lib.rs:7-75`).
- Summary prompt is a compact four-section prompt: Context, What we did, Current state, User preferences (`jcode-compaction-core/src/lib.rs:86-94`). `safe_compaction_cutoff` walks the cutoff backward until every kept tool result has its matching tool use in the kept suffix, and returns 0 rather than compact if unmatched (`:277-330`).
- Manual compaction calls `force_compact_with` and reports background summarization; unavailable provider compaction returns a visible refusal (`crates/jcode-app-core/src/agent/compaction.rs:117-175`). Context-limit recovery performs a synchronous `hard_compact_with`, resets cache/provider session state, and retries; a 413 payload-too-large path strips oversized images oldest-first before retrying (`:185-305`). Serverless relay mode uses a local checkpoint instead of issuing another hosted summary turn (`:62-115`).
- Prompt-cache stability is explicit: `Agent` freezes the tool list after the first request (`agent.rs:155-158`), snapshots `AGENTS.md` and available skills so mid-session installs/writes do not rewrite the cached prefix (`:184-195`), and documents late-tool/skill announcements in the transcript instead (`agent/late_tool_announcements.rs`). `docs/HARNESS.md:103-139` exposes a per-session context ceiling through the bridge API and distinguishes compaction budget from an exact outbound token limit.

**Assessment:** the design directly addresses Do Code's P0 compaction/cache gaps. The particularly reusable parts are the safe tool-pair cutoff, frozen prefix snapshots, flat cost estimates for opaque media/compaction payloads, and explicit failure/non-replacement path. Its four-section summary is simpler than OpenCode's and less complete for multi-step work; Do Code should use a richer template while adopting the safety rules.

### 2.5 Permissions, safety, hooks

**Observed:** jcode has **no Claude-style global permission mode** such as plan/accept-edits/bypass. The `permissions` subcommand reviews pending **ambient-mode** permission requests (`src/cli/dispatch.rs:790-791`; `jcode-tui-permissions/src/lib.rs:19-104`), and the ambient safety system has only two tiers: auto-allowed read/list/search actions and requires-permission for everything else (`crates/jcode-base/src/safety.rs:35-40,132-184`). `docs/SAFETY_SYSTEM.md:3-17` marks that layer as design and ambient-only. This is not a sandbox or general approval gate.

Instead, normal tool safety is layered:

- **Session tool ceiling:** creation-time `read_only`/`tool_allowlist` narrows the tool surface and cannot be widened later; children can only narrow parent policy (`crates/jcode-app-core/src/tool/mod.rs:79-94,153-175,205-247`; `docs/HARNESS_TOOL_POLICY.md`). The doc explicitly states this is an invocation policy, not a filesystem sandbox.
- **Deterministic destructive-command gate:** `bash` runs `command_risk::assess`; catastrophic commands are permanently denied, confirm-level commands require a substantive `justification` on retry, and bare affirmations below 25 chars do not pass (`crates/jcode-app-core/src/tool/bash_destructive_gate.rs:13-46`; `crates/jcode-command-risk/src/gate.rs:25-108`). `apply_patch` checks catastrophic target paths (`tool/apply_patch.rs:183-184`). Ordinary shell execution is otherwise ungated unless a hook or allowlist is configured.
- **Hooks:** `pre_tool` runs synchronously before every tool call; exit 2 blocks, JSON `permissionDecision: deny` or `ask` blocks, `updatedInput` rewrites input, `additionalContext`/`systemMessage` appends context. Other non-zero exits, timeouts (default 5 s), missing binaries and spawn errors **fail open** with a warning (`docs/HOOKS.md:156-197`; `crates/jcode-base/src/hooks.rs:16-22,107-111`). `ask` blocks because jcode has no interactive hook approval prompt (`docs/HOOKS.md:188`). `post_tool_feedback` runs synchronously on successful tools and appends stdout (8 KB cap, 10 s timeout); observers (`turn_start`, `turn_end`, `session_start`, `session_end`, `post_tool`) are detached fire-and-forget (`docs/HOOKS.md:65-150`). `pre_tool_transform` fails open and leaves input unchanged on invalid/nonzero/timeout (`docs/HOOKS.md:198-214`). Recursion is guarded by `JCODE_HOOKS_DISABLED=1`.
- **No verified OS sandbox on Windows:** a Linux "Elastic" sandbox design doc exists, but this pass did not verify a Windows confinement implementation. Do not attribute one.

**Assessment:** jcode is less conservative than Do Code by default for shell/MCP, relying on hooks and a destructive-command gate. Its fail-open policy is a deliberate trust boundary, not a model to copy into a proof-carrying tool. The session tool ceiling and "cannot widen, child only narrows" rule are worth adopting.

### 2.6 Sessions, persistence, resume

**Observed in source/docs:**

- Sessions are stored as `~/.jcode/sessions/<id>.json` with a sibling `.journal.jsonl` (`crates/jcode-base/src/session/storage_paths.rs:7-9,30-43`); a session journal cap is 512 KiB (`crates/jcode-base/src/session.rs:292`) and compaction state is held in `StoredCompactionState` in journal metadata (`crates/jcode-base/src/session/journal.rs:10-27`). Durable writes use temp-file + rename + fsync + `.bak` recovery; `write_json_fast` is atomic-rename without fsync (`crates/jcode-storage/src/lib.rs:519-640`).
- `/resume`, `/session`, `/sessions` are local UI commands, not chat prompts; Enter resumes in the current terminal, Ctrl+Enter opens a new terminal, and unavailable terminal launch prints `jcode --resume <id>` (`docs/RESUME_BEHAVIOR.md:3-8,24-34`). Importable external sessions are converted to Jcode sessions before resume. `/save` bookmarks sessions in the picker.
- `docs/HARNESS.md` also documents session env overrides, context ceilings, and usage-event semantics; no live resume test was run.

**Assessment:** every comparator now has first-class session continuation (`Claude`, `Codewhale`, `OpenCode`, `jcode`, `Antigravity`). Do Code's in-memory-only chat history is the clearest table-stakes gap.

### 2.7 Swarm, memory, self-dev, Windows

- **Swarm (Observed docs):** one-level root-only fan-out; workers cannot spawn another generation; coordinator/worktree-manager roles coordinate a shared versioned plan; runtime state survives reload/crash via daemon snapshots (`docs/SWARM_ARCHITECTURE.md:12-41,56-84,102-136`). This is a platform-sized subsystem, not a 3-day fit.
- **Memory (Observed docs):** local graph JSON at `~/.jcode/memory/global.json` and `projects/<workspace-hash>.json`, but recall is **remote Jev typed relevance decisions**, not local embeddings/BM25/sidecar LLM; at most 24 memories and 64 KiB per batch, 60 s deadline, auto-recall capped at 8 KiB and at most 5 results, pending results expire after 2 minutes, no fallback on a failed batch (`docs/MEMORY_ARCHITECTURE.md:5-22,86-114,135-139`). Query and candidate memory content are sent to the configured Jev route, so this is a privacy boundary, not an offline memory implementation.
- **Self-dev (Observed source + docs):** a `selfdev` tool with persistent build-request state (queued/building/completed/failed/superseded/cancelled), reload context, and queue files under the jcode home (`crates/jcode-app-core/src/tool/selfdev/mod.rs:119-190,203-240,417-492`). README describes build/test/reload self-iteration (`README.md:135-146`); not executed here.
- **Other surfaces (Inferred from crates/docs):** ACP, harness API server, MCP remote/stdio, browser tools, session search, todo policy, command risk, provider runtime crates, companion/mobile/voice, cloud handoff, SSH transport, cloud/env commands. Breadth is far larger than Do Code's wedge.

### 2.8 What Do Code should take from jcode

1. **Session contract:** atomic file + journal with bounded size and backup recovery; explicit `--continue`/`--resume`, local picker as a non-prompt command, unreadable sessions reported rather than silently discarded.
2. **Termination evidence:** a provider stop classification with an explicit `unknown` state for missing completion evidence; never print success from a bare `Done`. This directly strengthens Do Code's truthful status labels.
3. **Compaction safety:** never split tool call/result pairs; freeze prompt/tool prefixes; render opaque media/compaction costs conservatively rather than as raw base64 length; retry only bounded context overflows.
4. **Session tool policy:** a read-only/allowlist ceiling set at creation that children can only narrow; label it as a tool policy, not a sandbox.
5. **Do not copy:** shared daemon/serverless/cloud surfaces, swarm, self-dev, remote Jev memory, hook ecosystem, broad provider/auth surface, or fail-open security defaults. Do Code's fail-closed strict path and consent gates are advantages.

## 3. Gap fills for the original three harnesses

### 3.1 Claude Code 2.1.353 (black-box CLI help only)

Newly captured subcommand help (Observed, no config/auth files read):

- `mcp`: commands include `add`, `add-from-claude-desktop`, `add-json`, `get`, `list`, `login`, `logout`, etc. `mcp add` has `--transport`, `--callback-port`, `--client-id`, `--client-secret`, `-e/--env`, `-H/--header`; `mcp list/get` distinguishes unapproved `.mcp.json` servers (`Pending approval`, not connected), approved servers (health-checked unless disabled), and in untrusted folders user/plugin/managed stdio servers are not started and show `Not checked`. This is stronger explicit MCP trust-state reporting than the prior report captured.
- `agents`: manages background agents; options include `--json`, `--all`, `--cwd`, `--model`, `--agent`, `--add-dir`, `--effort`, `--permission-mode`, `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions` (makes bypass available without defaulting to it), `--mcp-config`, `--plugin-dir`. Background dispatch is a first-class session surface.
- `plugin`: `configure`, `details` (component inventory and projected token cost), `disable`, `enable`, `eval`, plus marketplace commands. `plugin install` has `--accept-command <sha256>` to accept a marketplace-declared command by exact hash (refuses if catalog/command changed), `--config`, `--json`. `plugin eval` explicitly warns that loading a plugin is not a security guarantee and requires trust confirmation in an untrusted directory. This shows a hash-pinned install consent edge and explicit trust warnings.
- `doctor`: reads settings files in the current directory without a trust prompt. `setup-token`: requires Claude subscription. `install [stable|latest|version]`: installs native build; `--force`.
- Still **Unknown:** all loop internals, retry/compaction algorithms, binary internals, session storage format, permission enforcement implementation, plugin/hook API details. No REA binary inspection was performed for Claude Code in this pass. Treat the CLI surface as observed and everything below it as unknown.

### 3.2 OpenCode 2.6.6 (source-backed)

Fills prior unread branches in `packages/core/src/session/compaction.ts` and `model-request.ts`:

- **Compaction reserve/shrink:** automatic trigger keeps the greater of 16,000 tokens or 15% of the window free; unknown window assumed 200,000; summary output floor 32,000; overflow shrinks toward 85%, 70%, 50%, 35% of the first rejected request, then fails (`compaction.ts:152-203,398-414,780-871`). `deliver()` resends unchanged requests only while estimates fit; once rejected it retries with `flattenAndDropOldest` as text; payload-too-large/media-limit first switches to text mode; non-size provider errors go through the session retry policy, while unusable summaries never retry (`:767-871`).
- **Summary validation/recovery:** if the model returns an empty/unusable summary, a `NUDGE` prompt asks it again without tools; a second failure returns `compaction.failed` (`:660-681`). Previous summaries are rewritten at the current detail level, with an explicit one-time legacy-format rewrite (`:260-277`).
- **Background precompute:** starts when within `min(60_000, (ceiling - cycleStart)/2)` of the ceiling; idle summaries require a measured prompt >= 200,000, the `idle_compaction` flag, no outstanding background job, matching model/credential, TTL >= 30 min, and are held until swap-in if the tail stays <= 40% of budget; after 2 failures no new background summary starts until the next compaction (`:338-354,435-545`; constants `:190-203`). This prevents rewriting the cached prefix before compaction is actually due.
- **Message requests:** output reserve defaults to catalog/output limit capped at 256k, fitted to context minus estimated prompt with 15% estimate error and 1% window headroom, minimum 1,024 (`model-request.ts:60-113`). Media bounding drops oldest images/audio/video from the request when size/count budgets trigger, replacing them with an explicit "removed, do not claim contents from memory; re-read/re-attach" note; thresholds are per-kind plus optional total bytes (`:374-443`).
- **History boundaries:** compaction boundaries are `latest`/`local`/model-ref; native compaction windows replay only on the provider/model/credential that made them; malformed native windows are skipped instead of failing the session; part rows are hydrated in ordinal order (`history.ts:30-48,83-152`).
- Still **Unknown:** full plugin/service internals and ACP permission flow were not read end-to-end; no runtime test was performed.

### 3.3 Codewhale 0.10.5 (source-backed)

- **Survival contract:** `crates/engine/src/compaction/survival_contract.rs` is compile-time documentation only (`!` header), not the runtime enforcement path; it defines eight survival rules (`Always`, `LastRoundVerbatim`, `LastRoundBounded`, `LatestOnly`, `RestateFromLiveState`, `Summarize`, `Prune`, `NeverDurable`) over header, user, assistant, tool_result, compaction, branch_summary, message and system entries, plus live-state restatement fields (anchors, branch/worktree, background handles, billed parent tokens, compaction receipt). The separate runtime `last_round.rs` was not present in the sampled source tree, so end-to-end enforcement remains **Unknown**.
- **Compaction failure handling:** engine compaction documents that failed compaction leaves the conversation unchanged; successful result is applied then checkpointed (`crates/engine/src/core/engine/compaction.rs:112,700-732,1044-1060`). The child projection failure path logs "original Session retained" (`:725`). This confirms the prior report's non-replacement rule at source level.
- **Hooks:** `crates/hooks/src/lib.rs:22-23` documents private directory/file modes (0700/0600) because hook events carry payloads, prompts and paths; `WebhookHookSink` POSTs JSON with 10 s timeout and optional bearer token (`:115-153`). The lifecycle outbox body file was not in the sampled tree; its delivery guarantees remain **Unknown**.
- **Session projection:** one projection builds list rows from already-read metadata only, caps at 500 rows, and deliberately uses the session title as preview rather than inventing a "last message" (`session_projection.rs:15-38,164-200,217-235`). Good template for Do Code's `sessions` list.
- **Request manifest:** typed `Availability` values keep unknowable facts absent rather than guessed; MCP tool state without connecting is typed unavailable, and billing basis `Unknown` never becomes a fake dollar/zero (`request_manifest.rs:21-38,80-110,149-168,293-313`).
- **RLM:** persistent Python kernel context with bounded helpers (`context_meta`, `peek`, `search`, `chunk`, `sub_query*`, `sub_rlm`); prompt explicitly forbids batching dependent work and requires Python for exact counts/aggregates (`crates/engine/src/rlm/prompt.rs:77-104,132-166`). This is a specialized large-context mode, not a Do Code beta feature.
- **Still unread/Unknown:** LSP crate (`lsp` directory absent from sampled tree), memory schema, subagent governor/ledger, full hooks outbox body. No claims are made beyond available files.

## 4. Revised ranked leverage for Do Code

No revision lowers the existing P0 list: TTY-only SSE streaming; persisted sessions with explicit continue/resume; model-written compaction with failure non-replacement; typed terminal reasons and pre-output-only provider retries; stable prompt prefix and provider-reported usage; unified truthful turn receipt. New evidence raises two items in priority within that list and adds one P1:

- **Sessions (P0 #2) is now non-negotiable table stakes.** All five comparators expose continuation by recent session or ID; jcode adds journaled atomic persistence and an explicit local picker; Antigravity adds list/clean/compact/undo and a shared server. Do Code should implement the smallest local file + `--continue`/`--resume`/`sessions` first, and not build a daemon yet. Report unreadable/foreign-workspace sessions openly.
- **Termination evidence (P0 #4):** adopt jcode's explicit stop classification with `unknown` when provider completion evidence is missing, plus OpenCode's no-retry-after-partial-output rule. A tool/turn result must never be reconstructed from a bare `Done`.
- **Compaction safety (P0 #3):** use jcode's tool-pair-safe cutoff and frozen prompt/tool snapshots, OpenCode's "exclude harness/instruction/environment material that is re-supplied" rule and explicit summary validation/nudge, and Codewhale's failed-compaction-never-replaces-history guarantee. Keep Do Code's own template and exact `VERIFIED/NOT_TESTED/FAILED` state.
- **New P1 — session tool ceiling and Windows path policy.** Add a creation-time read-only/allowlist ceiling that children can only narrow (jcode) and case-insensitive Windows drive/UNC path matching for protected paths (OpenCode `policy.ts:19-47`). Label it as a tool policy, not a sandbox.
- **New P1 — hook/gate truthfulness if hooks ever ship.** jcode's hooks are a useful reference for gates (`exit 2` blocks, `updatedInput`, `additionalContext`) but its fail-open default and lack of interactive approval are a warning. Any future Do Code hook must declare fail-open vs fail-closed and never turn `ask` into silent allow. Not in the 3-day scope.
- **Explicitly do not build now:** Antigravity/jcode-scale daemons, serverless/cloud/remote control, swarm, self-dev binary reload, remote Jev memory, plugin marketplaces, RLM, ACP process-per-session, broad provider OAuth. These are platforms, not the wedge. Also do not call any competitor's OS "sandbox" equivalent to Do Code's fail-closed receipt without independent verification.

What Do Code can still claim as differentiated, based only on inspected evidence: enforced verification gate (`VERIFIED/NOT_TESTED/FAILED` tied to a baseline/post-apply test gate), fail-closed strict mode with explicit `filesystem_jail:false`/`network_jail:false` receipts, per-call consent for mutating MCP tools, credential-argument refusal, and a tiny visible command surface. None of the five comparators showed an equivalent enforced proof gate.

## 5. Remaining unknowns / limitations

- **Antigravity CLI internals:** loop, retries, streaming, compaction, permission enforcement, sandbox guarantee, SQLite schema, plugin/hook API and telemetry behavior are all **Unknown**. Only CLI help, binary structure/imports/exports/signing, Go build metadata, and directory-entry names were observed. No binary decompilation was possible with configured REA providers.
- **Antigravity live behavior:** no login, model turn, session creation, plugin validation fetch, or MCP connection was executed. `--mode`/`--sandbox` semantics are not verified.
- **jcode:** source was sampled (pinned commit), not audited crate-by-crate; no live daemon/session/TUI/Windows named-pipe/self-dev/ACP/streaming test was run. No real model requests. Vendor performance numbers were not reproduced. Exact Windows named-pipe implementation and whether the installed unsigned binary matches the release signing policy in all respects were not tested.
- **Claude Code:** remains closed black-box; only additional subcommand help was captured. No binary REA inspection, config/auth reads, plugin run, or live session.
- **Codewhale/OpenCode:** they remain selective-and-sampled source reads, not full-repository audits. Codewhale `last_round.rs`, LSP, memory and subagent governor files were not in the sampled tree; OpenCode plugin/ACP bodies were not read end-to-end.
- **No benchmark:** no claim in this addendum is a measured performance comparison. Do Code's human TTY check and the planned real-model benchmark remain separate gates.
