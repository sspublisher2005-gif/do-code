# Harness study: Claude Code, Codewhale, OpenCode vs Do Code

Date: 2026-12-20. Status: read-only study. No product code changed by this pass.

## Method and evidence labels

| Label | Meaning |
|---|---|
| **Observed** | Saw it in this pass: `--help` output, installed file metadata, source line, or test command output. |
| **Inferred** | Concluded from source structure or public docs, not executed. |
| **Unknown** | Not established; do not present as fact. |

Artifacts inspected:

- Installed binaries: `claude` 2.1.353 (proprietary, npm wrapper to a native binary), `codewhale` 0.10.5 (`fbfb04730783`, 213,057,536 bytes), `opencode` 2.6.6 (MIT), `docode` 0.7.0-rs.1 (7,564,288 bytes).
- Help output saved under `%TEMP%\opencode_harness_study\`: `claude_help.txt` (320 lines), `codewhale_help.txt`, `opencode_help.txt`, `docode_help.txt`.
- Codewhale source at pinned `codewhale-hq/Codewhale` commit `22c83275455b4b031c2582e528637f135d6a0323` (MIT). Paths below are relative to the repo.
- OpenCode source at pinned `anomalyco/opencode` commit `a1e41091db8a29080ea5919eb14892ced04cecf3` (MIT). Paths below are relative to the repo.
- Claude Code: public docs on `code.claude.com/docs` and CLI `--help` only. No source, no binary decompilation, no model requests, no auth files read. Treat its internals as **Unknown**.
- No credentials were used; no `.env*` or key files were read. No REA binary inspection was needed.

Known limitation of this pass: selected source files were downloaded and read, not whole repositories. Codewhale's `session_manager.rs` (10,669 lines), `mcp.rs` (10,369) and `turn_loop.rs` (11,390) were sampled; OpenCode's `compaction.ts` was read in its prompt/constants sections, not end to end. Claims about unread bodies are marked accordingly.

## 1. What each harness is

### 1.1 Claude Code CLI (closed, black-box only)

**Observed** from `claude_help.txt` and the docs pages fetched (`how-claude-code-works`, `checkpointing`, `permission-modes`, `sub-agents`, `costs`, `sessions`):

- Broad surface: interactive default, `-p/--print` non-interactive with `--output-format text|json|stream-json`, `--input-format text|stream-json`, `--include-partial-messages`, `--include-hook-events`.
- Session lifecycle: `-c/--continue`, `-r/--resume`, `--fork-session`, `-n/--name`, `--from-pr`, `/resume` picker, export transcripts, shared history with the VS Code extension. Docs say sessions are stored locally and tied to a project directory.
- Background sessions: `--bg/--background`, `claude attach`, `claude agents`, `claude logs`, `claude stop`, `claude rm`, `claude respawn`; `--cloud`, remote control.
- Permission control: `--permission-mode acceptEdits|auto|bypassPermissions|manual|dontAsk|plan`, `--allowedTools`/`--disallowedTools`, `--permission-prompts host|none`, Shift+Tab cycling in the TUI. Docs describe auto mode as a classifier model reviewing actions before asking, and manual mode asking before edits/shell/network.
- Context/cost controls: `--autocompact <auto|tokens>` (minimum 100k), `--max-budget-usd` (print only), `--effort low|medium|high|xhigh|max`, `--model`, `--fallback-model`, `--append-system-prompt`, `--exclude-dynamic-system-prompt-sections` ("Move per-machine sections ... into the first user message. Improves cross-user prompt-cache reuse"), `--bare`, `--restricted`, `--safe-mode`, `--setting-sources`, `--mcp-config`, `--agents` JSON/custom subagents, `--plugin-dir`.
- Checkpointing docs: every prompt that starts a turn creates a checkpoint; the 100 most recent checkpoints are kept; `/rewind` (alias `/undo`) opens a rewind menu; snapshots track file edits made by Claude's editing tools.
- Subagents docs: each subagent runs in its own context window with a custom system prompt, specific tool access, and its own permission rules.
- Cost docs: spend limits, context management, model selection, extended thinking, preprocessing hooks; average cost figures are cited for enterprise deployments.
- Hooks and plugins exist (`--debug=hooks,mcp`), but their contract was not read in depth here (**Unknown** detail).

**Inferred** (from docs, not code): the design center is a high-ceiling interactive product with many escape hatches, strong session continuity, and classifier-backed autonomy. **Unknown**: loop internals, compaction algorithm, tool scheduling, retry policy, persistence format.

### 1.2 Codewhale CLI (open, Rust workspace)

**Observed** from source and `--help`:

- Large Rust workspace (crates: `cli`, `engine`, `commands`, `execpolicy`, `sandbox`, `tools`, `snapshot`, `lsp`, `memory`, `hooks`, `mcp`, `runtime`, `state`, `tui`, `tui-kit`, `workflow`, `fleet`, `plugins`, `skills`, `protocol`, `core`, ...). The engine crate alone has 961 files. This is a full platform, not a small CLI.
- CLI surface: interactive default, `exec` non-interactive, `sessions`, `resume`, `receipts [ID|--last] [--format md|json]` (alias `receipt`), `review`, `agents`, `mcp`, `plugins`, `config`, `update`, `uninstall`, `doctor`, `init`, `web`; advanced commands `model`, `fork`, `rc`, `serve`, `app-server`, `mcp-server`, `dispatch`, `fleet`, `workflow`, `lane`, `thread`, `sandbox`, `metrics`, `stats`, `providers`.
- Flags include `--fresh`, `-c/--continue`, `-r/--resume <id>`, `--session-id`, `--permission-mode ask|accept-edits|plan|auto-review|full-access`, `--approval-policy on-request|untrusted|never`, `--sandbox-mode read-only|workspace-write|danger-full-access|external-sandbox`, `--max-subagents 1..128` (default 64), `--conversation-mode` (`standard` / `creator`), `--agent <external ACP agent>`, `--telemetry <BOOL>` (default on for first-party builds; `CODEWHALE_TELEMETRY=0` always wins).
- Source scale: `turn_loop.rs` 11,390 lines, `session_manager.rs` 10,669, `mcp.rs` 10,369, `receipts.rs` 2,194, `compaction.rs` 1,602, `prompts.rs` 4,042, `project_context.rs` 3,947, `cost_status.rs` 5,510.

Observed mechanics (details in section 2):

- The turn loop is split into private phases under `crates/engine/src/core/engine/`: `preparation.rs` (`prepare_model_step`, heartbeat phase `Preparing`), `model_step.rs`, `tool_batch.rs` (`plan_tool_calls`, `execute_planned_tools`, `process_tool_results`, `FleetDenialGuard`), `continuation.rs` (`continue_model_step`), `compaction.rs`, `streaming.rs`, `review.rs`.
- `TurnLoopProgress` carries explicit budgets: `step_budget_exhaustion_is_terminal`, `context_recovery_attempts`, `auto_compaction_suppressed`, `tool_call_budget`, `todo_reminder`, `goal_continuations_this_turn`, `consecutive_empty_repl_rounds`, `reasoning_only_reprompts`, `empty_stop_retries`, `stream_retry_budget`, `stream_open_timeout_retry_budget`, `stream_unknown_outcome_retry_budget`, `child_request_retries`; constants include `EMPTY_STOP_MAX_RETRIES = 2`, `MAX_IMAGE_COUNT_RECOVERIES = 3`, `MAX_TOOL_CALLS_PER_RESPONSE = 256`, `REPEATED_UPSTREAM_FAILURE_NOTICE_AT = 2`.
- Typed termination: `RunTerminationReason` = `Resolved | Unresolved | Canceled | Timeout | BudgetExhausted | ApprovalRequired | ModelError | ToolError | InfrastructureError`; `classify_turn_termination()` gives terminal error categories precedence over earlier recovered tool errors and approval history (`crates/engine/src/core/runtime_contract/termination.rs`).
- `streaming.rs` distinguishes capacity reservation policies `Strict` vs `Receipt` with cancellation-aware backpressure, retry-observation events, stream retry budgets, unknown-outcome retry classification, repeated upstream failure tracking, and delta scrubbers that drop forged tool-call wrapper markers.
- `continuation.rs` handles output-limit continuation, queued steer messages, shell and subagent completion delivery, goal continuation, and reasoning-only re-prompts bounded by `reasoning_only_max_reprompts`.
- Approval posture is a first-class enum with a cycle order: `Suggest -> AcceptEdits -> Auto -> Bypass` plus `Never`; `capped_at(ceiling)` enforces a ceiling (`crates/execpolicy/src/approval_mode.rs`). CLI adds `plan`.
- Risk classification is binary `Benign | Destructive`; shell is benign only when `execpolicy::command_safety::is_parallel_readonly_command` proves it read-only; file writes, MCP actions, unknown tools, `fetch_url` and URL-opening browser actions are destructive (`crates/engine/src/core/authority/risk.rs`). The `execpolicy` crate is serious static analysis: `command_safety.rs` (~170 KB), `shell_expand.rs` (~282 KB), plus rule matcher, tool rules, TOML rules, bash arity.
- Windows sandbox: **truthfully not advertised**. `windows.rs` says Codewhale does not provide an in-process Windows sandbox; `is_available()` returns `false`; a future helper would provide process-tree containment with a Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) and must not claim filesystem, network, registry, or AppContainer isolation until implemented and tested.
- Snapshots: a side git repo per workspace (`<state dir>/<project_hash>/<worktree_hash>/.git`), driven with `git --git-dir=... --work-tree=...` so the user's `.git` is never touched; pre-turn / post-turn / per-tool / post-tool snapshots; `DEFAULT_MAX_SNAPSHOTS = 50`, 2 GB workspace cap, 7-day retention prune; snapshots are non-fatal; post-turn snapshots are reserved through `PendingPostTurnSnapshot` and `/undo` waits with `wait_for_pending_post_turn_snapshots` so undo after a turn cannot race the snapshot; snapshots cover files changed by shell commands, not just tool edits.
- Compaction: engine-owned auto/manual/emergency lifecycle (`handle_manual_compaction`, `run_auto_compaction`, `recover_context_overflow`, `commit_compaction_checkpoint`), `CompactionPass` records, `AutoCompactionStep` `Proceed|Restart|EndTurn`, compaction notices emitted as status events, failed compaction never replaces live history. A v2 survival contract documents per-field rules (`Always`, `LastRoundVerbatim`, `LastRoundBounded`, `LatestOnly`, `RestateFromLiveState`, `Summarize`, `Prune`, `NeverDurable`); the schema table is compile-time documentation and the runtime enforcement path is `last_round.rs` (**not read** in this pass).
- Receipts: one read-only builder shared by `/receipts`, `codewhale receipts`, and the runtime API (`session_receipt`, `thread_receipt`, `run_receipts_command`, `crates/engine/src/receipts.rs`). It reads saved session transcripts, the approval log, turn outcomes, and snapshot diffs; normalizes `ToolStep`s and `ApprovalStep`s; classifies outcomes as `Ok | Failed | Interrupted | Running | Unknown`; bounds command/query/error text and passes it through a secret redactor; exports no reasoning text and no raw tool output. Its own doc states limits plainly: runtime-thread snapshots are not tagged per thread, snapshots cover anything that wrote to the workspace during the turn, and snapshots are pruned, so older turns have none. It labels claims `local_record_only`, `not_safety_certification`, `not_provider_compatibility_certification`.
- Resume and sessions: auto-resume is opt-in and refuses to guess; explicit `--resume`/`--continue` wins, `--fresh` wins the other way; candidates are the newest non-archived sessions for the same workspace, up to `MAX_AUTO_RESUME_CANDIDATES = 10`; every candidate is fully loaded and its recorded workspace re-checked before resuming; unreadable candidates are skipped and counted rather than hidden. Session listing is one pure offline projection shared by surfaces, capped at `MAX_PROJECTED_SESSIONS = 500`, and deliberately does not invent a "last message" preview it does not store.
- Export: interactive `/export` produces sanitized, lossy Markdown; `session_export.rs` produces a full-fidelity `tar.xz` with `session.json` (complete transcript, thinking, branch journal, approval receipts, artifacts), `container.json` for version-tolerant resume, artifacts as regular files only, and a `manifest.json` written last.
- Request manifest: `/preview-request` describes the next primary model request (dialect, endpoint, wire model, exact tool catalog, token estimates, whole-body hash); facts not yet knowable are absent rather than guessed; token counts are explicitly offline estimates.
- Instruction loading (`project_context.rs`): `AGENTS.md` is canonical; `.claude/instructions.md`, `CLAUDE.md`, `.codewhale/instructions.md`, `.deepseek/instructions.md` are read-only compatibility fallbacks; foreign agent formats (Cursor, Cline, Windsurf, Gemini, Copilot, Muse) are read only when explicitly opted in, because treating another tool's file as authority is an injection surface. Instruction budgets and a repo constitution (`.codewhale/constitution.json`) sit on top.
- Prompt composition (`prompts.rs`): layers loaded from one compiled-in `text` module, environment block, memory section, user constitution, approval/model/shell labels; static prefix measurement and instruction-prefix guard functions exist.
- Hooks: `crates/hooks` has a lifecycle outbox plus JSONL sinks opened privately on Unix (0700 dirs / 0600 files) because hook events carry tool payloads, prompts and paths; `~` expansion is centralized.
- Other subsystems observed by file presence, not deep-read (**Inferred**): LSP client with post-edit diagnostics hooks (`lsp` crate, mentioned in `turn_loop.rs` docs), SQLite memory crate, subagent crate (`tools/subagent/` with advisor, board, budget_handback, coordinator/ledger, delivery, governor, lifecycle, mailbox, naming, worktree), RLM (persistent Python kernel submitting bounded invocations to the same turn engine, no HTTP sidecar), worker model pool with optimistic revision checks, conversation modes with pluggable loadouts (`standard`, `creator`).

### 1.3 OpenCode CLI (open, Rust CLI + TypeScript/Effect core)

**Observed** from source and `--help`:

- Hybrid architecture: `packages/cli-rs` (Rust client: crates `cli`, `tui`, `ui`, `plugin`, `acp`, `store`, `mini`, `local`, `api`, `service`, `util`, `plugin-abi`, `api-types`, `parity`, ...) and `packages/core` (TypeScript on Effect). The CLI connects to a local background server; `--standalone` runs a private server, `--server <url>` attaches to one.
- CLI flags: `--auto` (auto-approve permissions not explicitly denied), `-c/--continue`, `-s/--session <id>`, `-p/--prompt`, `--log-level`, `--print-logs`; subcommands `run`, `session`, `serve`, `service`, `api`, `mini`, `acp`, `mcp`, `plugin`, `models`, `stats`, `machine`, `pair`, `debug`, `upgrade|update`, `uninstall`, `auth`, `reload`.
- Core session runner (`packages/core/src/session/runner/`):
  - `step.ts`: a step attempt returns one typed `Outcome`: `Completed { needsContinuation, cache? } | Retry { error, decision, freshAssistant } | RecoverFull | Compacted | TrimMedia | RequireSignature | OutputLimit { needsContinuation } | EmptyResponse`. Retries are allowed only before output. On the last step, any call other than `endsTurnTool` is rejected (`step.ts:130`). Tool executions are forked as tool-call events arrive, after the called event is published; a start snapshot is forked during the request (`step.ts:85`) and snapshotted diffs are captured after tool output. Cancellation interrupts tool fibers, with a cooperative stop grace window.
  - `retry.ts`: pluggable retry policy (`attempt`, `delay`, `ModelRetry` hook override) that publishes `RetryScheduled`.
  - `llm.ts`: `MAX_MEDIA_RECOVERIES = 4` (`llm.ts:46`), `MAX_STEPS_PROMPT = "This is your last step: tools won't run. Reply with what you did, what's left, and what to do next."` (`llm.ts:48-49`), `CONTINUE_AFTER_OUTPUT_LIMIT`, `CONTINUE_AFTER_EMPTY_RESPONSE`, per-agent step allowances; it runs `compaction.compact({ reason: "auto" })` before requests and on `overflow`; synthetic continuation messages are published to the session bus (`llm.ts:514`, `llm.ts:535`).
  - `live-text.ts`: in-memory live text overlay so partial assistant text can be displayed before the message is persisted.
- Compaction (`packages/core/src/session/compaction.ts`, 1,461 lines; constants at `compaction.ts:154-203`):
  - Defaults: `keep = 15_000` tokens, `auto = true`, `background = true`.
  - Reserve and fit: `RESERVE_MIN = 16_000`, `RESERVE_SHARE = 0.15`, `UNKNOWN_WINDOW = 200_000`, `SUMMARY_OUTPUT_FLOOR = 32_000`; on provider "too long" rejection, `SHRINK_STEPS = [0.85, 0.7, 0.5, 0.35]`.
  - Summary transcript degradation levels, applied in order: whole; tool outputs clipped; tool outputs removed and tool inputs clipped; only user text, clipped; omitted (`TRANSCRIPT_LEVELS`, clip 2,000 chars).
  - Media estimates: image 1,500 tokens, PDF 2,000, video 500 base64 chars/token, audio 650.
  - Background precompute: starts 60,000 tokens before the ceiling (`PRECOMPUTE_LEAD`), only while at least 30,000 ms of the latest response's prompt-cache lifetime remains (`CACHE_LIFETIME = 5 min`, `CACHE_MARGIN = 30 s`), keeps a precomputed summary only if the live tail stays under 40% of budget (`PRECOMPUTED_TAIL_SHARE`), stops after 2 consecutive failures (`PRECOMPUTE_MAX_FAILURES`).
  - Summary prompt (`compaction.ts:205-280`): a fixed Markdown template with `Objective`, `Requirements`, `Decisions`, `Work State` (`Completed` / `Active` / `Blocked`), `Next Move`, `Relevant Files` (max 15, outside-cwd paths allowed), `Important Context`; rules say keep bullets terse, preserve exact paths/symbols/commands/error strings, carry forward only unanswered user requests, preserve workflow state (uncommitted/committed/pushed/merged), and never mention the summary process. The summarizer is told to leave out harness instructions (`AGENTS.md`, environment details) because the next agent receives current versions separately. An update mode rewrites an existing checkpoint, with a legacy-format rewrite path keyed to issue #48058; a `NUDGE` re-asks if the model did not fill the template.
  - Compaction can run under a dedicated `compaction` agent/model override; native provider-side compaction is recognized in history (`isNativeCompaction`).
- Context assembly (`session/context.ts`): two-phase `select` (session, agent, instructions, tool snapshot) and `load` (model plus active history); instructions come from cwd, machine, MCP, skills, env secrets, and reference instructions; attachment paths are kept in a cacheable prefix.
- System prompt: `runner/prompt/system.txt` is only 13 lines of generic harness instructions plus a tool-guidance placeholder; `system-prompt.ts` renders tool-dependent lines (prefer dedicated tools over shell; do not chain shell commands with separators; use write for full files and edit for targeted changes; run independent tool calls in parallel). Most prompt content is assembled elsewhere rather than in one giant static prompt.
- Permissions (`permission/policy.ts`, `permission.ts`, `tool/runtime.ts`):
  - A `Policy` is a composition of `rules`, `override` (last-match-wins layer) and `fallback` (ask-settling layer preserving deny/allow); effects form a deny > ask > allow lattice; `reachableEffects()` over-approximates what a policy can do; `isActionDenied`, `hasDeny`, `relevant`, `scopedRules` support UI and tool gating.
  - Windows path handling is explicit: `ignoresCase()` treats Windows volume and UNC paths as case-insensitive on any host, including local server paths and workspace-prefixed paths, so a rule for `.opencode/x` also matches `.OPENCODE/x` (`policy.ts:19-47`).
  - `explicitActions = ["artifact_publish"]` (`policy.ts:62`): even a blanket allow rule does not auto-allow these; they still ask.
  - `missingAgentPermissions` denies everything for an agent with no rules; `Unattended` context + declined/cancelled/blocked errors let non-interactive runs reject instead of hanging.
  - `tool/runtime.ts` validates inputs against Standard Schema/JSON Schema codecs, caches codecs in a WeakMap, maps permission settlement errors to tool failures, and supports "code mode" schema overrides (strip descriptions for shorter signatures).
- Undo/revert (`session/revert.ts`, `snapshot.ts`): revert is a staged operation — `stage` validates the boundary message, runs an optional `beforeRestore`, captures or reuses a snapshot, restores per-file snapshots, and sets `session.revert` state; `commit` finalizes, `clear` removes. Files revert is selectable (`files?: boolean`). Snapshots are per-file tree IDs, not whole-repo blobs.
- Concurrency (`session/run-coordinator.ts`): per-key serialized executions with a doorbell, `run`, `wake`, `poke`, `interrupt`, `awaitIdle`, distinct `active` / `draining` / settling states, and a `continued` run inside an interrupted turn; different keys run concurrently. In the Rust CLI, `run/prompt.rs` settles a run, handles session ownership, cancels persistent shells on exit, answers or rejects permission and question forms in non-interactive mode with explicit feedback text ("This non-interactive run cannot ask the user for permission, so the request was rejected..."), and derives a terminal outcome.
- TUI (`cli-rs`): `prompt/confirm.rs` and `prompt/spinner.rs`; `mini` mode has a subagent tracker (`mini/src/subagents.rs`) that rebuilds tabs/frames from session messages, exposes `tabs()`, `detail(session)`, and `permissions()`, with bounded frame (80) and event (64) buffers and 50 ms to 2 s retry backoff for discovery.
- Sessions store (`store/src/sessions.rs`): session records with root/family (fork lineage), locations, cost, status, active set, eviction and tombstone handling; `session/history.ts` stores messages and parts in SQL (Drizzle) with compaction boundaries bounding reads and replayability checks.

## 2. Subsystem comparison

### 2.1 Agent loop and termination

| Capability | Claude Code | Codewhale | OpenCode | Do Code today |
|---|---|---|---|---|
| Typed loop outcomes | Unknown | 8-variant `RunTerminationReason` with precedence rules | 8-variant step `Outcome` | Ad hoc `Result` + mission statuses; no typed terminal reason (`src/agent_loop.rs`, `src/mission.rs`) |
| Step/turn budgets | Unknown | Explicit `TurnLoopProgress` budgets for retries, empty stops, reasoning-only, tool calls per response, context recovery | Per-agent step allowance, `MAX_MEDIA_RECOVERIES = 4`, retry only before output | `MAX_TURNS = 24`, `EMPTY_RETRY_LIMIT = 3`, `REPAIR_LIMIT`, delegation depth 2 (`agent_loop.rs:20-26`, `:426`) |
| Last-step contract | Unknown | Goal/continuation handling in `continuation.rs` | Last step rejects tools except `endsTurnTool`; explicit last-step prompt (`llm.ts:48-49`) | Final JSON must be `{"final": ...}`; no forced no-tools wrap-up after budget |
| Empty / reasoning-only / output-limit recovery | Unknown | Separate budgets and re-prompts | `EmptyResponse`, `OutputLimit` outcomes + synthetic continuations | Empty replies retried 3x; no output-limit continuation; no reasoning-only distinction |
| Cancellation | Unknown | Cancel token, heartbeat phases, terminal `Canceled` | Fiber interruption + 5 s cooperative stop grace | Console Ctrl+C only; no in-loop cancellation/heartbeat |
| Stream failure classes | Unknown | Budgets for stream open timeout, unknown outcome, repeated upstream failures; explicit unknown-outcome retry rule | Retry policy only before output; publishes retry event | Provider error string; no retry/unknown-outcome taxonomy |

What they do better here:

- Codewhale's separation of "terminal reason" from "loser errors that were recovered" prevents a late success from being mislabeled by an earlier recovered tool error, and vice versa; its budget names encode lessons (empty stop, reasoning-only, stream-open timeout, unknown outcome) that Do Code currently conflates into generic failures.
- OpenCode's "retry only before output" is the correct billing rule: once a response has streamed visible/partial output, re-issuing it silently can double-bill and duplicate tool calls. Do Code today has no such distinction because it does not stream.
- OpenCode's mandatory last-step prompt is a small, cheap way to stop loops from ending with a dangling tool call when the step budget runs out.

### 2.2 Streaming and tool scheduling

| Capability | Claude Code | Codewhale | OpenCode | Do Code today |
|---|---|---|---|---|
| Live SSE streaming | Yes (`stream-json`, partial messages) | Yes, with backpressure reservation policies | Yes, live text overlay + stream events | **No**: live paths send `"stream": false` (`src/provider.rs:251`, `:649`, `:664`); `parse_sse_chunks` exists but is test-only (`src/provider.rs:513-516`) |
| Tools as stream arrives | Unknown | Partial tool-call deltas with marker scrubbers | Tool fiber forked as each tool-call event arrives, after called event published | Model must finish whole JSON turn before any tool runs |
| Backpressure / cancellation-aware stream | Unknown | `Strict` vs `Receipt` capacity reservation, cancel-aware | Effect stream scopes, fiber interruption | None |
| Parallel tool calls | Unknown | `MAX_TOOL_CALLS_PER_RESPONSE = 256` | Independent calls run concurrently by design | Read-only calls parallel up to `MAX_PARALLEL = 4`; mutations serialized (earlier audit) |

What they do better here: streaming changes both perceived latency and correctness (early tool dispatch, cancellation). Do Code is furthest behind on this axis and already has a parser and tests for SSE frames, so the gap is mostly plumbing and failure policy.

### 2.3 Context, compaction, prompt caching

| Capability | Claude Code | Codewhale | OpenCode | Do Code today |
|---|---|---|---|---|
| Compaction | Auto-compact threshold, 100 checkpoints, `/rewind` | Engine-owned auto/manual/emergency + survival contract, overflow recovery | Background precompute, reserve/cache-aware thresholds, shrink steps, media trimming, 5-level transcript degradation | Deterministic byte clipping: `transcript_for_prompt` keeps head+tail with a marker; `compact_transcript_for_window` triggers at 75% of window and halves the cap, no model call (`src/agent_loop.rs:36-76`) |
| What survives compaction | Unknown | Documented per-field contract | Fixed summary template; rules preserve user asks, paths, commands, errors, workflow state; harness instructions excluded | Byte-level: older turns elided; no semantic summary |
| Prompt-cache awareness | `--exclude-dynamic-system-prompt-sections` to improve cache reuse; prompt caching documented | Static compiled-in prefix, prefix measurement/guard functions, request manifest with whole-body hash | Cache lifetime drives precompute timing; attachment paths in cacheable prefix | System prompt re-built per turn from tool policy, outline/probe/project state; no prefix-stability or usage tracking |
| Media / sensitive context | Unknown | Instruction budgets; foreign instruction files opt-in only | Media token estimates and trimming; image resize in prompt materialization | Context ranking heuristics, bounded pack; redaction; `.env` excluded |

What they do better here: all three avoid head/tail byte elision as the only long-context strategy. OpenCode's summary template and "leave out harness instructions / environment details because the next agent gets current versions separately" is the cleanest small blueprint. Codewhale's survival contract adds the missing safety rule: failed compaction must not replace live history. Claude Code's cache flag names a cheap win Do Code does not get today: if dynamic per-turn content (probe results, changing focus hints) sits in the system prompt, every turn is a cache miss.

### 2.4 Permissions, risk, sandbox

| Capability | Claude Code | Codewhale | OpenCode | Do Code today |
|---|---|---|---|---|
| Modes | manual, acceptEdits, plan, auto (classifier), bypassPermissions, dontAsk; Shift+Tab | Suggest, AcceptEdits, Auto, Bypass, Never + plan; `--approval-policy`; ceiling clamp | Default rules + `--auto` (auto-approve not-explicitly-denied); per-agent rulesets; unattended mode rejects instead of hanging | `--yes`, `--approve-mcp`, interactive y/N; risk score on commands/mutations; no permission modes |
| Static command analysis | Unknown | Dedicated `execpolicy` crate (command safety, shell expansion, arity, TOML rules) | Rules match tool/action/resource patterns | `src/risk.rs` scoring heuristics |
| Explicit-consent actions | Unknown | Risk `Destructive` for writes, MCP actions, unknown tools, `fetch_url`, URL-opening | `explicitActions = ["artifact_publish"]` still ask under blanket allow | Mutating MCP tools ask per call unless `--approve-mcp`; strict mode refuses unconfined MCP children; credential argument guard |
| Windows path case handling | Unknown | Unknown (not verified) | Explicit `ignoresCase()` for drive/UNC/workspace paths | Not verified; likely case-sensitive matching |
| OS sandbox | Docs: sandboxed bash mode referenced; not inspected | **None advertised on Windows**; `is_available() == false`; future Job Object helper process-containment only | Server-side permissions; OS sandbox not inspected | Env-allowlist-only driver; strict `--sandbox` fails closed when confinement unavailable; receipts state `filesystem_jail:false`, `network_jail:false` |

What they do better here: mode articulation. Users of Claude Code and Codewhale can say "look but don't touch" (`plan`), "edit without asking but ask for risky commands" (`acceptEdits`), or "never ask" (`bypass`/`full-access`) without global `--yes`. That maps almost directly onto Do Code's existing risk/approval machinery. Codewhale's honest Windows story (no fake sandbox, one future containment slice at a time) matches Do Code's current receipts and is the right precedent, not a gap to close by pretending. Do Code's per-call MCP approval and credential-argument refusal are ahead of what OpenCode/Claude Code docs show.

### 2.5 Snapshots, undo, sessions, receipts

| Capability | Claude Code | Codewhale | OpenCode | Do Code today |
|---|---|---|---|---|
| Snapshot scope | Edits made by Claude's editing tools; 100 most recent checkpoints | Side git repo per workspace; pre/post turn and per tool; includes shell-command file changes; 50 snapshots / 2 GB / 7 days | Per-file snapshot IDs at step start, capture/restore staged revert | Per-apply checkpoints of changed file bytes with conflict checks; `docode undo`, `/rewind`, `/undo` (`src/patches.rs`, `src/main.rs:1441-1496`, `src/session.rs:22-30`). Does **not** capture files changed by `process.run` commands |
| Session continuity | `--continue`, `--resume`, `--fork-session`, naming, `/resume` picker, cross-surface history | Explicit or opt-in auto-resume with workspace re-check and unreadable-candidate reporting; pure offline listing cap 500; full-fidelity tar.xz export and sanitized `/export` | `--continue`, `--session`, server-side session store with fork lineage, history bounded by compaction boundaries | Chat history exists only in the live session process; no persisted session file, no `--continue`/`--resume`/list/export (mission transcript and evidence are persisted per mission, not resumable as chat) |
| Receipts | `/rewind` menu; cost/budget flags | One builder over transcript + approvals + snapshots; redacted/bounded; explicit "not recorded"; claim labels | Session stats/usage; persisted parts in SQL | Evidence receipts per mission (`--receipt`, `src/evidence.rs`, `src/verify_flow.rs`); no unified turn receipt with snapshot diffs and approval log; cost label `n/a` (`src/dashboard.rs:163-166`) |
| Cost/token visibility | `--max-budget-usd` (print), `/cost`-style docs | Usage persistence, cost status, route budgets, manifest estimates | Context usage service, session cost in store | No token/cost accumulation shown in HUD (`dashboard.rs:122`, `:163-166`) |

What they do better here: session continuity is the biggest daily-use gap. Codewhale's "no surprise resume" rules are the right guardrails for a beginner-friendly tool: explicit resume wins, opt-in auto-resume at most, same-workspace verification, unreadable sessions reported not swallowed. Codewhale's receipts are the model for turning Do Code's evidence log into a user-readable "what happened / what changed / what ran / what was never checked" record. Snapshot coverage of shell side effects is a real gap in Do Code's undo, but a full side-git implementation is too large for a 3-day slice.

### 2.6 Extensibility and other subsystems

- **Hooks/plugins**: Codewhale has a lifecycle outbox with private sinks; OpenCode has a plugin service/hook bus (`session`, `prompt`, `tool`, `permission`) and ACP; Claude Code has hooks/plugins (`--debug=hooks,mcp`, plugins). Do Code has MCP client, skills, and an ACP mode (`src/acp.rs`), no general hook/plugin API. This is a platform feature, not a 3-day fit.
- **Subagents**: Codewhale has a governor, mailbox, budget handback, and worktrees; OpenCode has subagent tabs in mini mode and a plugin-owned subagent tool; Claude Code has per-subagent context windows and permission rules. Do Code has bounded delegation (`MAX_DELEGATION_DEPTH = 2`) and records reports as untrusted; it does not show subagent activity or budgets.
- **LSP/memory**: Codewhale runs LSP diagnostics post-edit and has a SQLite memory crate; OpenCode has instruction and skill services; Do Code has a local memory store with `verify` (`src/memory.rs:258`), outline/symbol helpers (`src/outline.rs`), and skills (`src/skills.rs`). No LSP.
- **Model routing**: Codewhale has route budgets, worker model pool, request tuning (reasoning effort, max output tokens), RLM Python kernel; Claude Code has `--fallback-model`, `--effort`; OpenCode has per-agent model overrides. Do Code has a router and provider adapters, no fallback chain or effort knob verified.
- **Telemetry**: Codewhale defaults telemetry on for first-party builds. Do Code is local-first/offline by default; keep that.

## 3. Where Do Code already leads or is not behind

- **Proof gate**: Do Code ties every applied change to a baseline/post-apply test gate and prints `VERIFIED / NOT_TESTED / FAILED` (`src/verify_flow.rs:4-41`); `final_gate` refuses unverified proposals unless explicitly allowed (`src/agent_loop.rs:334`). None of the three harnesses inspected make a verified test result a structural condition of completion; tests are tool calls the model may or may not make.
- **Truthful failure labels**: `dashboard.rs` safety labels never claim confinement; `sandbox.rs` receipts state `env-allowlist-only`, `filesystem_jail:false`, `network_jail:false`; strict mode fails closed. Codewhale is similarly honest about Windows sandbox; Claude Code/OpenCode not verified.
- **Small surface and size**: one 7.5 MB Rust binary, default help shows only `init`, `doctor`, `session` plus the prompt shorthand (`docode_help.txt`), versus 213 MB Codewhale and server+client hybrids. That is a real advantage for non-coders on low-end Windows laptops.
- **Safety edges**: credential-argument refusal in the sandbox driver, per-call consent for non-read-only MCP tools, strict refusal of unconfined MCP children, test-file lock unless `--unlock-tests`, baseline diff plus conflict-checked undo.
- **Honest anti-slop prompt**: in-progress Phase 2 edits add shared anti-slop/honesty rules to the agent and chat system prompts and split pre-execution rejections from real tool failures (`git diff` on `src/agent_loop.rs`, `src/chat.rs` at time of writing). This directly targets the "claiming without doing" failure mode; do not duplicate it.

## 4. Ranked improvements for Do Code

Scoring: user impact, token/time savings, risk, fit to the 3-day window and to the product wedge ("honest, proof-carrying coding agent for Windows-first non-coders"). Only Rust; no new crates unless noted; piped output must stay byte-identical.

### P0 — build next (small, high leverage, low risk)

1. **Stream in the live path (TTY only).**
   What: use the existing SSE path (`src/provider.rs:516`) for the interactive session/chat when stdout is a TTY; print incremental text, keep piped output exactly as today, and fall back to non-streaming on parse/transport failure with a visible note.
   Rules: once any text or tool-call fragment has been shown, never silently re-request (OpenCode's "retry only before output"); cap stream open/read stalls (Codewhale's stream-open timeout distinction) and report `INTERRUPTED` rather than success.
   Why: removes the biggest perceived-latency gap and enables early tool dispatch later. Existing parser and tests lower the risk. Estimate: 1-2 days including tests; split from tool-call streaming (text deltas only first).

2. **Session persistence and explicit resume.**
   What: append each chat/session turn to a per-workspace session file (atomic write, bounded size, redacted), then add `docode session --continue`, `--resume <id>`, and a `sessions` listing. Re-check workspace path and format version on load; report unreadable sessions instead of silently starting fresh. No surprise auto-resume by default.
   Why: non-coders expect to close the terminal and come back; today chat history dies with the process (`src/session.rs` keeps `chat_history` in memory). Codewhale's `session_resume.rs` rules are the template. Estimate: 1 day; test with temp dirs for resume, corrupt file, wrong workspace.

3. **Model-written compaction with a survival contract.**
   What: when the deterministic 75% threshold hits, first ask the model for a compact structured summary only if a summary request fits the window; on any failure keep the existing byte-clipping path unchanged (failed compaction must not replace live history). Keep the newest K turns verbatim; summarize only user/assistant content; exclude harness instructions and environment blocks (they are re-supplied); preserve exact paths, commands, errors, open user asks, and whether changes are applied/tested. Show a one-line `context compacted` notice. Start with a fixed template (OpenCode's headings are a good model, rewritten in Do Code's own words).
   Why: byte clipping loses the failing command or the user's constraint at exactly the wrong time; summary costs one call but saves repeated turns on long tasks. Estimate: 1-1.5 days.

4. **Typed termination and provider retry budget.**
   What: give `agent_run` an explicit terminal reason (e.g. `Resolved`, `UnverifiedProposal`, `BudgetExhausted`, `Interrupted`, `ApprovalRequired`, `ModelError`, `ToolError`, `RejectedRepairExhausted`) and make the printed receipt derive from it. Add bounded provider retries only for failures before any output (5xx/timeout/connection reset), each visibly labeled; never retry after partial output.
   Why: current behavior can report a generic failure after a recovered tool error, or burn turns on repeated denied calls; Phase 2 already separates rejection budget, so build on that. Estimate: 0.5-1 day, mostly tests and message wording.

5. **Stabilize the prompt prefix and count usage.**
   What: keep the system prompt byte-stable for the whole session (tool policy and static rules only); move dynamic per-turn material (probe/outline findings, context pack, subagent reports) into the user/tool messages. Capture provider `usage` from responses when present and accumulate per session; show real token counts and cost only when the provider reports them, otherwise keep `n/a` (do not estimate and present as billed).
   Why: providers with prompt caching bill cached prefixes far cheaper; Do Code currently rebuilds the prompt every turn. HUD currently always shows `cost: n/a` (`src/dashboard.rs:163-166`). Estimate: 0.5 day.

6. **One truthful turn receipt.**
   What: a `docode receipts [--last] [--format md|json]` (or extend `--receipt`) that reads only persisted records: prompt, files changed (from baseline/checkpoint diffs), commands run with exit code and whether each was read-only/approved, tool failures, test verdict (`VERIFIED/NOT_TESTED/FAILED`), and an explicit "not recorded" for anything absent. Bound and redact all free text. Reuse `src/evidence.rs` and `verify_flow.rs`; do not add snapshot machinery yet.
   Why: supportability and the "proof-carrying" wedge; Codewhale's receipts show the shape and the claim labels. Estimate: 1 day.

### P1 — only if P0 lands and tests are green

7. **Permission modes as thin wrappers over existing risk logic.** `--permission-mode ask|accept-edits|plan|auto|full-access`, persisted in session config and shown in the HUD. `plan` means propose only, no `process.run` mutations; `accept-edits` auto-approves file edits but still asks for destructive commands/MCP; `auto` uses the existing risk score with a visible reason; `full-access` maps to today's `--yes`. Add Windows case-insensitive path matching for protected paths (OpenCode `policy.ts:19-47`) and test mixed-case drive paths. Estimated 0.5-1 day.
8. **Per-checkpoint metadata and retention.** Today checkpoints restore file bytes only for applied patches. At minimum, record which command/turn was running when each checkpoint was created and prune old checkpoints deterministically; state in the receipt that shell-command side effects are not covered. Full pre/post-turn snapshots (including shell side effects) should wait for evidence that users hit it. 0.5 day.
9. **HUD live phase and tool activity from real events.** Wire existing `AgentEvent`/`ToolFinished` into the dashboard so the spinner shows current tool, elapsed time, and last result status; keep the layout identical below 50x12 and `TERM=dumb`. Requires the human real-terminal check.

### P2 — explicitly later / do not build now

- **OS sandbox qualification** (AppContainer/bwrap): no 3-day change; keep truthful labels/refusals/tests. Optionally evaluate a Windows Job Object kill-on-close helper for `process.run` as a separate, clearly labeled process-containment feature, not a sandbox — but only after the rest, and not with sandbox wording.
- **Graph/vector retrieval**: no evidence the deterministic context ranker failed a real benchmark; wait for the 10-task benchmark. A four-test context benchmark module is already being added in Phase 2.
- **Hooks/plugins, LSP, SQLite memory, RLM, subagent governor/worktrees, worker model pools, auto-router classifier, background shells, web/ACP server expansions**: all real in competitors, all platforms of their own; none fits the wedge or the window.
- **Cloning competitor file structure**: Codewhale's 11k-line turn loop and 10k-line session manager are cautionary, not aspirational.

## 5. What each competitor would copy from Do Code

- Explicit proof status attached to every applied change (`VERIFIED / NOT_TESTED / FAILED`), not just tool output (all three lack an enforced gate in what was inspected).
- Fail-closed strict mode and receipts that state exactly which jails exist (`filesystem_jail:false`, `network_jail:false`) instead of naming a sandbox that is not there.
- Tiny visible command surface for non-coders; legacy commands remain reachable but hidden from `--help`.
- Credential-argument refusal and per-call consent for mutating MCP tools.

## 6. Evidence gaps / unknowns

- Claude Code internals (loop, compaction, retries, permissions implementation, session storage format) are **Unknown**; only CLI surface and docs were read. No REA/binary inspection was performed.
- Codewhale `last_round.rs` (runtime enforcement of the survival contract), LSP diagnostic flow, memory schema, subagent governor, and the MCP/session manager bodies were not read in depth; statements about them are **Inferred** from file layout and docs.
- OpenCode `compaction.ts` body after the prompt section (reserve calculation, precompute swap, overflow retries) and `model-request.ts` transcript shaping were only sampled; line references are accurate for what was read, conclusions about unread branches are **Inferred**.
- Do Code Phase 2 edits are in progress in the working tree (anti-slop rules, rejection budget split, context benchmark tests). This report deliberately excludes those from recommendations; re-check `git diff` before acting on items 1-6 to avoid overlap or conflicts.
- No benchmarks were run in this pass beyond citing existing Do Code gate results; no claim here is a performance measurement of competitors against Do Code.
