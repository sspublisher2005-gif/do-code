# REA static pass — all five coding agents (2026-12-21)

Continuation of `docs/HARNESS_STUDY_2026-12.md` and `docs/HARNESS_STUDY_ADDENDUM_2026-12.md`.
REA 6.10.1 (`rea-agents`) was used through its local CLI and MCP server. JDK/Ghidra were removed on user request, so **no Ghidra decompilation was available**. Every claim below is either an observed REA output, an observed source line, or explicitly marked unknown.

## 0. What ran and where evidence lives

- REA tool families used: `inspect_artifact`, `inspect_managed_artifact`, `inspect_pe_imports`, `inspect_native_exports`, `inspect_pe_certificates`, `inspect_pe_load_config`, `inspect_pe_resources`, `inspect_binary_hardening`, `inspect_byte_entropy`, `inspect_go_binary` (including bounded `include_string_literals`), `inspect_rust_binary`, `inspect_dwarf_units`, `inspect_electron_fuses`, `audit_release_exposure`, `export_evidence_bundle`, `search_guidance`/`read_guidance_section`.
- Per-target `inspect-artifact` bundles are on disk under `%TEMP%\opencode_harness_study\v4\<agent>\inspect-artifact.bundle.json` (`jcode`, `antigravity`, `claude`, `opencode`, `codewhale`). OpenCode's bundle is 4,845,546 bytes because it contains the Bun module inventory.
- The MCP investigation memory was reset by a server restart. The earlier 4.95 MB MCP export (77 records) was overwritten by a post-restart export that returned `records: 0`; the static values below remain the observed tool outputs, and the CLI `inspect-artifact` bundles are intact. The MCP export must be regenerated before it is used as a handoff proof bundle.
- REA CLI `rea doctor` now reports optional engines absent (expected after JDK/Ghidra deletion) and stale registrations in other clients. Dry-run `rea setup --dry-run --all-detected` plans 18 actions: REA MCP registration updates/creates in Claude Code, Cursor, CodeBuddy, Cline, Antigravity, Copilot CLI, VS Code, Pi, Qoder, Droid, Kiro, Kilo, plus 6 skill installs. **Nothing was applied.**

## 1. Binary identity and packaging (observed)

| Target | Bytes | SHA-256 | REA artifact result |
|---|---:|---|---|
| Antigravity `agy.exe` | 325,098,784 | `d198efc2…a2190060b` | PE, 14 sections; Go binary |
| jcode `jcode.exe` | 172,731,392 | `443edd98…92804a0d5` | PE, 5 sections; Rust native |
| Claude Code `claude.exe` | 326,468,768 | `133e0a0b…4af905c9db` | PE, 36 sections; `bun-profile.exe` exports; `inspect_artifact` sees the PE root only (later read-only Bun payload extraction is noted in §7) |
| OpenCode `opencode.exe` | 273,736,584 | `0288c42b…2539cb9b` | `bun-standalone` |
| Codewhale `codewhale.exe` | 213,057,536 | `61045c29…2563440bc` | PE, 5 sections; Rust-like exports |

None of the five is a managed PE/CLI assembly (`inspect_managed_artifact`: `not-managed`). None has DWARF `.debug_info` or an Electron fuse sentinel.

### OpenCode Bun inventory (unique structural win)

`inspect_artifact` on OpenCode reports `root_format: bun-standalone`, layout `bun-1.3.9`, carrier `pe-section`, payload offset `115271176`, payload length `158449154`, and **779 modules**:

- 687 JavaScript ESM modules on the `server` side, 63 `text`, 26 `file`, 2 `napi`, 1 `wasm`; 92 client-side entries.
- Synthetic source names are `B:/~BUN/root/...` (the build directory, not original repo paths). 670 modules carry bytecode; 0 carry source maps; total stored content is 95,085,769 bytes.
- Entry point: `bun-modules/62`, source `B:/~BUN/root/opencode`, 12,102 bytes of source and 55,048 bytes of bytecode. `compile_exec_argv`: `--smol --user-agent=opencode/latest/2.6.6/cli --use-system-ca --no-warnings --`.
- Bundle-local docs/native payloads include `compact-*.md`, `permission-*.md`, `provider-*.md`, `agent-*.md`, `prompt-*.md`, `codemode-agents-*.md`, and `opentui-*.dll`.
- **Claude Code:** `inspect_artifact` returns only the root PE, but a later read-only Bun payload extraction recovered the module manifest: **162 modules total = 5 compiled JavaScriptCore bytecode modules (no recoverable source) + 157 non-code assets** (151 zstd text files, 2 WOFF2 fonts, 2 minified JS libraries, 2 native N-API addons; `v5/probe11.out` lists 155 asset modules and the 8,424-byte metadata table / 52 = 162). Compiled loop/compaction/retry logic remains **Unknown**.

## 2. Static security and build facts (observed)

| Target | Imports | Exports | Certificate table | TLS / CFG / hardening | Resources / debug |
|---|---|---|---|---|---|
| Antigravity | 4 DLLs, 179 named (KERNEL32 172, ADVAPI32 3, bcrypt 3, dbghelp 1) | 20 (`cli`): SQLite trampolines, Go HTTP bridge, ICU | present; leaf `Google LLC` (DigiCert chain) | 3 TLS callbacks; CFG off; ASLR/NX/high-entropy on; Authenticode present | 0 resources; no debug |
| jcode | 32 DLLs, 434 named (ws2_32, crypt32, secur32, advapi32, kernel32) | 149 (Oniguruma, `aws_lc_0_45_0_*`) | absent | 1 TLS callback; CFG instrumented; ASLR/NX/high-entropy on | 0 resources; no debug |
| Claude Code | 5 DLLs, 369 named + 18 delay DLLs | 681; DLL name `bun-profile.exe` (V8/Node C++ symbols) | present; leaf `Anthropic, PBC` (DigiCert chain) | 4 TLS callbacks; CFG instrumented; ASLR/NX/high-entropy on | 18 resources, 2 icon groups; no debug |
| OpenCode | 4 DLLs, 356 named + 11 delay DLLs | 738; DLL name `bun-profile.exe` | present; leaf `Anomaly Innovations, Inc` (Microsoft chain) | 5 TLS callbacks; CFG instrumented; ASLR/NX/high-entropy on | 4 resources, 1 icon group; no debug |
| Codewhale | 29 DLLs, 470 named (ws2_32, crypt32, advapi32, user32, VCRUNTIME) | 149 (Oniguruma, `aws_lc_0_47_0_*`) | absent | 4 TLS callbacks; CFG instrumented; ASLR/NX/high-entropy on | 0 resources; no debug |

Notable API evidence:

- jcode and Codewhale both import Winsock, crypto/certificate APIs, registry APIs, process APIs, and credential/token APIs (`OpenProcessToken`; Codewhale also `CredReadW`/`CredWriteW`). Both export the same Oniguruma/aws-lc family, suggesting a shared Rust static-link pattern.
- Antigravity imports only console/core Windows APIs plus `IsDebuggerPresent`, `GetTempPathW`, `RegOpenKeyExA`/`RegQueryValueExA`; no network Winsock imports in its import table (Go networking is via syscalls/runtime).
- OpenCode/Claude import `ConnectNamedPipe`, spawn APIs, filesystem APIs and V8/Node runtime symbols; OpenCode's Bun inventory includes a native `opentui` DLL.

Build metadata:

- **Antigravity Go build info**: `go1.28-20261211-RC00 … X:boringcrypto,nogolistexportnewformat,noruntimecgopurego`; module path `google3/third_party/jetski/cmd/cli/cli`, `mod google3 (devel)`, `-buildmode=pie`, tags `external,include_agyhub_bundle`, `CGO_ENABLED=1`, `GOOS=windows`, `GOAMD64=v1`, experiments including `boringcrypto,greenteagc,mapsplitgroup,randomizedheapbase64`. No module dependencies are embedded. Bounded string-literal recovery discovered 100,000 candidates but returned only the first 2,000 short candidates (all 2-byte junk under the current limits); no feature keywords were recovered, so this is not evidence of absence.
- **jcode**: no cargo-auditable `.dep-v0` metadata (`auditable_metadata: null`); one inferred rustc path hash; no Go metadata.
- **Claude Code**: no cargo-auditable metadata; two inferred rustc hashes; no Go metadata.
- **OpenCode**: no cargo-auditable metadata; six inferred rustc hashes; no Go metadata.
- **Codewhale**: no cargo-auditable metadata; one inferred rustc hash; no Go metadata.
- Whole-file entropy (16 KiB blocks): Antigravity 6.5556, jcode 6.4146, Claude Code 6.9153, OpenCode 6.8534, Codewhale 6.4290. No packed/high-entropy conclusion is possible from these whole-file numbers alone.

Release exposure (`audit_release_exposure`): jcode and Codewhale completed; jcode reports low-severity `native.pdb_path` exposed (`jcode.pdb`). Antigravity, Claude Code, and OpenCode were refused with `resource_constraint` because the tool's fixed input allowance is 268,435,456 bytes; increasing the evidence-reply limit does not admit larger files. That check is **not run** for those three.

## 3. Source gaps closed in this pass

### 3.1 Codewhale (MIT, pinned `22c83275455b4b031c2582e528637f135d6a0323`)

- **Survival enforcement is real, not just documentation.** `crates/engine/src/compaction/last_round.rs:1-5` defines the recent-history floor; oversized retained tool results are capped at 8 KiB (`:17`, `:331-346`). `last_round_start` keeps the previous tool-bearing round (`:157-178`). `validate_retained_coverage` rejects any replacement that drops a last-round user message, tool result, tool call, or assistant output (`:431-497`); `validate_survival_contract` requires exactly one checkpoint and anchored text (`:517-542`); replacement history calls validation before being returned (`:571-584`). `survival_contract.rs:1-7` confirms the schema table is compile-time documentation and `last_round.rs` is the runtime path.
- **Memory is a separate opt-in SQLite v2 store** (`crates/memory/src/sql/schema.sql:1-119`): statuses `candidate/active/stale/superseded/rejected` (`:8`), immutable text trigger (`:43-46`), FTS5 + trigram indexes, tombstones, lineage/replacements, events with **no memory text/URI/payload** (`:68`), embeddings bounded to 8192 dimensions. Validation limits: 8 KiB body, 64 KiB frame, max 16 evidence items / 32 tags / 64 dependencies (`crates/memory/src/policy.rs:6-7,71-80`), and secret-pattern refusal before storage (`:26-42`). Memory docs state the DB is **not encrypted at rest**, workspace scope is keyed by git-origin hash, and there is no supported external/mem0 backend (`docs/MEMORY.md:160-199`).
- **Memory hooks are pure plans, not commands** (`crates/memory/src/hooks.rs:1-3`): 14 boundary events, 10 intent types, default policy disabled (`:11-75`); host retains permission checks.
- **Lifecycle outbox** (`crates/hooks/src/lifecycle_outbox.rs:1-36`): opt-in JSONL event log plus optional webhook; payloads are constructed from bounded, pre-redacted fields and never raw tool args/environment/transcript; delivery is non-blocking with a single writer and monotonic `seq`; webhook delivery is best-effort and never blocks the local append (`:134-197`). This is separate from the shell-command hook system (`crates/engine/src/hooks.rs:1-7`).
- **Project hooks/MCP authority** (`crates/engine/src/hooks/authority.rs`): project `.codewhale/hooks.toml` and `mcp.json` require workspace trust **and** approval of the exact file digest; symlinks/special files are refused (`:26-83`). Hook failure/security behavior is documented truthfully: hooks are arbitrary shell commands, observer events continue, non-zero receipts log metadata only, timeouts kill the whole process group, and denial receipts redact sensitive tokens/paths (`docs/HOOKS.md:707-746`).
- **Subagent governor/ledger**: `governor.rs:1-28` is a rate-limit-aware AIMD launch gate (never interrupts in-flight work; quota exhaustion is not treated as a throttle). Defaults are 64 concurrent subagents, hard cap 128, 1024 running+queued admission (`docs/SUBAGENTS.md:523-570`). Children have no default step/time limit; only owner/evaluator limits are authoritative and a child cannot remove them (`:686-749`). `coord/ledger.rs:1-14,80-222` provides durable write-scope claims and reconciliation receipts.
- **LSP**: post-edit diagnostics are non-blocking and degrade to no diagnostics; custom extension names are validated and each server is gated by workspace trust plus a digest approval receipt (`crates/lsp/src/lib.rs:1-13`, `crates/lsp/src/approval.rs:9-95`). Built-in/custom server launch is refused until approved.

### 3.2 OpenCode (MIT, pinned `a1e41091db8a29080ea5919eb14892ced04cecf3`)

- **Plugin hooks are in-process and typed**: domains are `aisdk`, `session`, `permission`, `push`, `shell`, `tool` (`packages/core/src/plugin/hooks.ts:15-22`); only `tool.execute.before` may fail/reject a call (`:26-34`); callbacks fire in registration order and dispose with scope (`:75-107`). The plugin API exposes `hook`, `reload`, and transform hooks for agent/command/integration/mcp/model/provider/reference/skill/tool/vcs/websearch (`packages/plugin/src/README.md:1-10,29-79`).
- **Permission policy is layered and fails to `ask` by default**: path actions are case-insensitive on Windows/macOS and for Windows/UNC/machine-prefixed paths even from other hosts (`packages/core/src/permission/policy.ts:9-48`); `override` is last-match-wins, `fallback` only settles `ask` and preserves `deny`/`allow` (`:70-135`); multiple resources combine under `deny > ask > allow` (`:137-148`); `evaluate` falls back to `{ effect: "ask" }` (`:133-135`). `permission.ts:144-155` limits "Allow always" on web URLs to the site and refuses wildcard-like sites.
- **Permission service semantics**: `assert` asks when needed, `assertNotDenied` never asks, `allows` never asks (`packages/core/src/permission.ts:166-183`); closing the service rejects pending requests (`:207-220`); saved project approvals are `allow` rules (`:223-230`).
- **ACP bridge permission is default-reject**: it asks the client via `session/request_permission` with `once`/`always`/`reject` options and maps anything except `once`/`always` to `reject` (`packages/cli-rs/crates/acp/src/permission.rs:41-89`). ACP setup carries cwd, session, additional directories, and MCP servers (`packages/cli-rs/crates/acp/src/service.rs:29-37`); connection close removes unprompted sessions (`:47-49`).
- **ACP compaction updates** are explicit status messages for started/completed/failed, including auto-compaction failures with no started event (`packages/cli-rs/crates/acp/src/compaction.rs:40-90`).
- **Local server auth**: cookies last 400 days, file tickets 1 hour; session tokens are HMAC-signed with a key derived from the server password so password rotation revokes sessions, and file tickets are bound to an exact path (`packages/server/src/auth.ts:16-85`). Auth is optional when no password is configured (`:30-49`).
- **Provider error handling**: context-overflow detection covers many provider message shapes but explicitly excludes throttling/rate-limit/request-body-size errors (`packages/ai/src/provider-error.ts:6-95`); quota/account caps are classified separately (`:101-110`). Structured refusals map to `content-filter` with raw `refusal` so a refused response cannot read as complete (`packages/ai/src/protocols/utils/lifecycle.ts:21-26`).
- Still unread: most of the 18,016-file repo (desktop, web site, most provider implementations, full TUI, schema/database end to end); no live server/ACP/plugin runtime test.

### 3.3 jcode (MIT, pinned `632b29e76cfe615b0e34253b025a10447ad241c3`)

No new jcode source was re-read in this pass beyond the 3,162/4,008 checked-out files from the earlier sparse checkout (`crates`, `docs`, `src`, `tests` are present). Earlier source findings in `HARNESS_STUDY_ADDENDUM_2026-12.md` §2 remain the source of truth for loop caps, compaction, `TURN_STOP`, hooks and tool ceilings. Unread directories remain `.github`, `scripts`, `sdk`, `packaging`, `vendor`, `examples`, `verification`; TUI/provider runtimes/daemon IPC were not audited end to end; no live tests.

## 4. What this changes for Do Code

Prioritized, and only where evidence supports it:

1. **Compaction proof beats "summary replaced".** Codewhale validates the replacement before accepting it and refuses with “history was not replaced” when any last-round user message, tool call/result, or assistant output is dropped (`last_round.rs:431-497,571-584`). Do Code should adopt the invariant (even with its smaller history model) and keep its own exact `VERIFIED/NOT_TESTED/FAILED` wording.
2. **Permission default and Windows path correctness.** OpenCode's `ask` default, deny>ask>allow multi-resource aggregation, and case-insensitive Windows/UNC matching (`policy.ts:19-48,133-148`) are directly reusable ideas for Do Code's risk/path checks. Keep it labeled policy, not sandbox.
3. **Memory needs explicit boundaries before any feature.** Codewhale's separate store, immutable text/tombstones, no-text audit events, secret refusal and token limits are the right minimum bar; its own docs warn the DB is unencrypted and injected into prompts (`docs/MEMORY.md:160-179`). Do Code should not add memory without those boundaries.
4. **Server auth is opt-in in OpenCode, not proof of local safety.** If Do Code ever serves beyond stdio, OpenCode's default-password-optional behavior (`auth.ts:30-49`) is a warning: bind only loopback and fail closed by default.
5. **Plugin/hook surface is a platform, not a 3-day feature.** OpenCode's typed domains and Codewhale's separate outbox/hook authority are strong references, but both are large. Keep Do Code's MCP consent gate and ACP mode; do not copy hook ecosystems now.
6. **Subagent controls should be owner-authoritative and honest about budgets.** Codewhale's AIMD governor and "BudgetExhausted is not success" rule are useful if Do Code ever adds delegation; not in current scope.

## 5. Residual unknowns

- **No function-level decompilation/pseudocode** for any of the five binaries after JDK/Ghidra removal. Antigravity and Claude Code internals (loop/retry/compaction/permission enforcement/telemetry/auth) remain unknown beyond imports/exports/strings/metadata.
- **Claude Code compiled logic** remains unknown: 5 JavaScriptCore bytecode modules need a JS-bytecode disassembler; the Bun contract surface (module manifest, type declarations, permission policy text, tool schemas, hook docs) was recovered read-only outside `inspect_artifact` (§7).
- **Release exposure** was not run for antigravity/Claude/OpenCode due the 256 MiB tool ceiling.
- **Antigravity Go string literals** were truncated to 2,000 of 100,000 discovered candidates and returned no feature-keyword hits; not evidence of absence.
- **No live behavior**: no model requests, logins, TUI/ACP/server/daemon/memory/hook execution, or perf claims. Native Windows process capture is still unavailable.
- **Source coverage is not whole-repo**: OpenCode and Codewhale key gaps were closed, but their full trees were not audited; jcode's non-crate directories remain unread.
- **MCP proof bundle**: rerun/export the MCP static session if a single self-contained proof bundle is required; the current `v4\rea_mcp_evidence.bundle.json` is a 125-byte empty post-restart export.

## 6. REA repair state

- REA CLI and MCP server work: `rea --version` = `6.10.1`; MCP `binary_session` successfully refreshed providers and offline static tools ran.
- `rea doctor` is `healthy: false` only because optional engines are absent (Ghidra/Hopper/IDA/Jadx/Kuna) and 12 client registrations are stale. No REA files or skills were edited by the JDK/Ghidra install/removal.
- The full registration/skill repair is a **read-only dry-run** so far: 18 planned actions across 12 client config files and 6 skill directories, including `C:\Users\shash\.claude.json`. It was not applied; it applies only after explicit go — modifying other agents' configuration files and installing skills needs approval.

## 7. 2026-12-23 closure update (read-only)

- **Claude Code contract surface (observed from Bun payload, not executed):** 162 modules total (5 compiled JSC bytecode + 157 non-code assets: 151 zstd text, 2 fonts, 2 JS libs, 2 native addons); `claude-code.d.ts` is 26,030 lines, `tools-external.d.ts` is 5,897 lines; 121 built-in tool input schemas; 37 hook input event types; full auto-mode permission classifier policy text (hard security boundaries vs intent-clearable soft blocks); context accounting categories and prompt-cache/append-door docs. These are contract/policy facts; turn loop, compaction algorithm, retry loop, and streaming logic remain unreadable bytecode.
- **Antigravity symbol map (names only):** `v5/p15_agy.out` parsed 294,112 Go functions and 8,104 file paths from the pclntab string pool; the closure pass reports 3,089 app `.go` files and 62,404 non-proto jetski function names after filtering. Packages include permissions, policyguardian, sandbox proxy, cloud proxy, native swarm, workflows, ACP, telemetry redaction. Function bodies and literal policy text were not recovered (no decompiler).
- **OpenCode / Codewhale / jcode:** closure pass reports deeper pinned-source reads (turn loop, skills, MCP, tools, sessions, compaction, permissions, ACP, provider errors). Treat those as source-backed; no live execution or benchmark was run.
- **Correction on the 33/34 (97.1%) result:** repository evidence (`docs/KNOWN_LIMITS.md:37-40`, `docs/backlog/DECISION_LOG.md` 2026-12-01) records 34 fixtures, one free model, 52 model requests, 8.0 minutes, 33/34 passed (n=1 real-model proposal-quality run). It is not an offline scripted-fixture result; it is still not a competitor ranking.
- **Still unknown:** Claude Code compiled JS bodies (5 modules), Antigravity function bodies/prompt literals, no live behavior for any of the five, no head-to-head benchmark, and no function-level decompilation on this laptop.
