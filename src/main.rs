mod acp;
mod agent_loop;
mod audit;
mod chat;
mod compounding;
mod config;
mod context;
mod contract;
mod dashboard;
mod decision_arena;
mod dispatch;
mod error;
mod evidence;
mod files;
mod freeze;
mod gitignore;
mod inline_tui;
mod localtest;
mod loopctl;
mod mcp;
mod memory;
mod message_store;
mod mission;
mod mission_store;
mod outline;
mod patches;
mod probe;
mod provider;
mod qualification;
mod receipt;
mod receipts;
mod redaction;
mod risk;
mod router;
mod sandbox;
mod session;
mod session_store;
mod skills;
mod storage;
mod taskboard;
mod teams;
mod testlock;
mod tools;
mod tui;
mod verify_flow;
mod workflow;
mod workspace;

use clap::{Args, Parser, Subcommand};
use error::{DocodeError, Result};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Parser)]
#[command(name = "docode", version, about = "Do Code — the evidence-first AI coding agent (CLI; desktop app planned)", long_about = None)]
struct Cli {
    /// Project root. Defaults to the current directory.
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,
    /// Print one machine-readable JSON object instead of human text.
    /// Supported by init, doctor, files, index, context, agents, outline, audit,
    /// config show, mission, evidence, tasks, contract, approvals, risk, receipts
    /// (--format json), agent, apply, verify, complete, record-test, undo, resume.
    #[arg(long, global = true)]
    json: bool,
    /// Refuse every remote endpoint for this run, whatever the config says.
    /// A loopback model (Ollama, LM Studio) still works.
    #[arg(long, global = true)]
    offline: bool,
    /// After `agent`, list the evidence receipts this mission recorded.
    #[arg(long, global = true)]
    receipt: bool,
    /// Allow non-read-only MCP tools (not marked readOnlyHint) in the agent loop for this run.
    #[arg(long, global = true)]
    approve_mcp: bool,
    /// Mode: default/vibe/pro run commands with the workspace-allowlisted driver; strict forces the OS containment sandbox (same as --sandbox).
    #[arg(long, global = true, value_name = "MODE")]
    mode: Option<String>,
    /// Force the full containment sandbox (zero-network AppContainer on Windows; bwrap/sandbox-exec on Linux/macOS).
    #[arg(long, global = true)]
    sandbox: bool,
    /// Accept the proposed change without asking in the single-step prompt flow, and allow it on a non-terminal stdin.
    #[arg(long, global = true)]
    yes: bool,
    /// Zero-friction shorthand: `docode "fix the failing test"` asks for
    /// consent in a terminal and runs the agent. Subcommands still work.
    #[arg(value_name = "PROMPT")]
    prompt: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Initialize local Do Code files without using the network.
    Init,
    /// Diagnose local configuration, privacy, state storage, and execution limits.
    Doctor,
    /// Read validated Do Code configuration.
    #[command(hide = true)]
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Inspect workspace files using bounded, read-only tools.
    #[command(hide = true)]
    Files {
        #[command(subcommand)]
        command: FilesCommand,
    },
    /// Inspect the local, redacted JSONL audit trail.
    #[command(hide = true)]
    Audit {
        #[arg(long = "tail", default_value_t = 20)]
        count: usize,
    },
    /// Build or refresh a hash-bound repository index (local only).
    #[command(hide = true)]
    Index {
        #[arg(long, default_value_t = 1_000)]
        max_files: usize,
        #[arg(long, default_value_t = 262_144)]
        max_file_bytes: u64,
        #[arg(long, default_value_t = 8 * 1024 * 1024)]
        max_total_bytes: u64,
    },
    /// Select bounded task-relevant repository context locally; this does not contact a model.
    #[command(hide = true)]
    Context {
        task: String,
        #[arg(long, default_value_t = 12)]
        max_files: usize,
        #[arg(long, default_value_t = 96 * 1024)]
        max_chars: usize,
    },
    /// List the available Do Code AI roles and their current execution limits.
    #[command(hide = true)]
    Agents {
        #[command(subcommand)]
        command: Option<AgentsCommand>,
    },
    /// Ask the configured model for repository research and an architecture plan. Requires explicit consent.
    #[command(hide = true)]
    Plan(WorkflowArgs),
    /// Run the multi-role proposal workflow; changes remain a patch until explicitly applied.
    #[command(hide = true)]
    Run(WorkflowArgs),
    /// Run the single-agent tool loop: the model decides its own tool calls; changes remain a patch until explicitly applied.
    #[command(hide = true)]
    Agent(AgentArgs),
    /// Interactive line-mode session: one task per line, read the diff, apply with an explicit y.
    Session(SessionArgs),
    /// Same loop and flags as `session`; kept so existing scripts keep working
    /// on a pipe.
    #[command(hide = true)]
    Tui(SessionArgs),
    /// List saved local sessions; unreadable and foreign sessions are reported.
    Sessions,
    /// Print a truthful per-turn receipt built from persisted mission records.
    Receipts {
        /// Mission id; omit with --last to use the latest mission.
        mission_id: Option<String>,
        /// Use the most recent mission.
        #[arg(long)]
        last: bool,
        /// Output format: md or json.
        #[arg(long, default_value = "md")]
        format: String,
    },
    /// Serve the Agent Client Protocol (ACP) on stdin/stdout so an editor can
    /// drive a mission. JSON-RPC only: diagnostics go to stderr.
    #[command(hide = true)]
    Acp(SessionArgs),
    /// Inspect saved missions.
    #[command(hide = true)]
    Mission {
        #[command(subcommand)]
        command: MissionCommand,
    },
    /// Preview a stored proposal, or apply it only with --approve.
    #[command(hide = true)]
    Apply {
        mission_id: String,
        #[arg(long)]
        approve: bool,
        /// With --approve: remember this approval for future applies in this
        /// project (reversible via checkpoint undo; never covers dangerous actions).
        #[arg(long)]
        remember: bool,
        /// Unlock test files for this apply and record why.
        #[arg(long, value_name = "REASON")]
        unlock_tests: Option<String>,
    },
    /// Verify mission evidence. This reports missing checks and never invents test results.
    #[command(hide = true)]
    Verify { mission_id: String },
    /// Mark a mission as completed. Only succeeds when passing test evidence exists.
    #[command(hide = true)]
    Complete { mission_id: String },
    /// Run a test command yourself and record the result as LOCAL_UNSANDBOXED
    /// evidence for a mission. The agent cannot trigger this; you type it.
    /// The command runs in the project root, outside the OS sandbox.
    #[command(hide = true)]
    RecordTest {
        mission_id: String,
        /// Stop the command after this many seconds (nonzero).
        #[arg(long, default_value_t = 900)]
        timeout: u64,
        /// The command and its arguments, after `--`.
        #[arg(last = true, required = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Re-check a saved evidence receipt offline. No project, no model, no network:
    /// pass the path to `<evidence-id>.json` and it re-hashes the record and its log.
    /// Proves the receipt is exactly what was written, not that the test proved the change.
    #[command(hide = true)]
    ReceiptVerify {
        /// Path to a saved `<evidence-id>.json` (its log must sit beside it).
        manifest: PathBuf,
        /// Also compare the receipt's recorded binary hash with this file.
        #[arg(long)]
        binary: Option<PathBuf>,
    },
    /// List and call tools exposed by configured stdio MCP servers.
    #[command(hide = true)]
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
    /// Inspect a saved mission's state and the next safe action. With
    /// --continue, re-enter the agent loop on the same mission instead.
    #[command(hide = true)]
    Resume {
        mission_id: String,
        /// Continue the stored mission in a live agent loop instead of only
        /// inspecting it. Requires --live --approve-context-sharing.
        #[arg(long = "continue")]
        continue_run: bool,
        /// Explicitly allow a live model request for the continued mission.
        #[arg(long)]
        live: bool,
        /// Allow the mission objective and selected repository context to be
        /// shared with the configured provider.
        #[arg(long)]
        approve_context_sharing: bool,
        /// Offer workspace.read/write/delete/rename and approve those
        /// mutations for the continued run.
        #[arg(long)]
        allow_writes: bool,
    },
    /// Restore a prior checkpoint only with explicit approval and conflict checks.
    #[command(hide = true)]
    Undo {
        mission_id: String,
        checkpoint_id: Option<String>,
        #[arg(long)]
        approve: bool,
    },
    /// Emergency stop for new remote-model workflows and patch writes.
    #[command(hide = true)]
    Freeze {
        #[command(subcommand)]
        command: FreezeCommand,
    },
    /// Unfreeze requires explicit approval.
    #[command(hide = true)]
    Unfreeze {
        #[arg(long)]
        approve: bool,
    },
    /// Inspect native sandbox readiness and what stays off without a qualification record.
    #[command(hide = true)]
    Sandbox {
        #[command(subcommand)]
        command: SandboxCommand,
    },
    /// Print a compact outline of the repository's top-level symbols.
    #[command(hide = true)]
    Outline {
        #[arg(long, default_value_t = 500)]
        max_lines: usize,
    },
    /// Manage human-readable, user-confirmed local learning memory.
    #[command(hide = true)]
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
    /// Create a Decision Arena brief without attaching repository files or memory.
    #[command(hide = true)]
    Pilot(DecisionArgs),
    /// Browse previously saved Decision Arena records.
    #[command(hide = true)]
    Decisions {
        #[command(subcommand)]
        command: DecisionHistoryCommand,
    },
    /// Browse integrity-checked evidence for a mission.
    #[command(hide = true)]
    Evidence {
        #[command(subcommand)]
        command: EvidenceCommand,
    },
    /// Check model configuration or send an explicitly approved diagnostic request.
    #[command(hide = true)]
    Model {
        #[command(subcommand)]
        command: ModelCommand,
    },
    /// Show a mission's task board with owners, file locks, and acceptance criteria.
    #[command(hide = true)]
    Tasks { mission_id: String },
    /// Show a mission's spec-first contract (goal, allowed paths, required tests).
    #[command(hide = true)]
    Contract { mission_id: String },
    /// Manage the compounding loop: propose lessons, approve them into playbooks.
    #[command(hide = true)]
    Lessons {
        #[command(subcommand)]
        command: LessonsCommand,
    },
    /// Show remembered approval decisions (never includes dangerous-action grants).
    #[command(hide = true)]
    Approvals {
        #[command(subcommand)]
        command: Option<ApprovalsCommand>,
    },
    /// Show how the risk engine classifies a command (transparency; no execution).
    #[command(hide = true)]
    Risk {
        /// The command text to classify, e.g. "cargo test" or "git push --force".
        command: String,
    },
}

#[derive(Debug, Subcommand)]
enum McpCommand {
    /// List tools from every configured stdio MCP server.
    List,
    /// Call one MCP tool. Mutating tools (no readOnlyHint) require --approve.
    Call {
        server: String,
        tool: String,
        /// Tool arguments as a JSON object.
        #[arg(long, default_value = "{}")]
        args: String,
        /// Approve a tool that is not marked read-only.
        #[arg(long)]
        approve: bool,
    },
    /// Internal mock stdio MCP server used by the test suite.
    #[command(hide = true)]
    Fixture,
}
#[derive(Debug, Subcommand)]
enum ConfigCommand {
    Show,
}
#[derive(Debug, Subcommand)]
enum FilesCommand {
    List {
        #[arg(default_value = ".")]
        path: String,
        #[arg(long)]
        no_recursive: bool,
    },
    Read {
        path: String,
    },
    Search {
        query: String,
        #[arg(default_value = ".")]
        path: String,
    },
}
#[derive(Debug, Subcommand)]
enum ModelCommand {
    Test(ModelTestArgs),
}
#[derive(Debug, Subcommand)]
enum ApprovalsCommand {
    /// Remember an approval (for example `workspace.delete`) for this project,
    /// so a mutation that must ask is allowed on the next call.
    Allow {
        action: String,
    },
    /// Remove all remembered approvals for one action name.
    Remove {
        action: String,
    },
    Show,
}
#[derive(Debug, Subcommand)]
enum LessonsCommand {
    /// Propose a lesson for review. Nothing is saved to playbooks until approved.
    Propose {
        mission_id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        lesson: String,
        /// Comma-separated keywords used to match future tasks.
        #[arg(long, value_delimiter = ',')]
        keywords: Vec<String>,
        #[arg(long, default_value = "project")]
        scope: String,
    },
    List {
        #[arg(long, default_value = "project")]
        scope: String,
    },
    Approve {
        id: String,
        #[arg(long, default_value = "project")]
        scope: String,
    },
    Reject {
        id: String,
        #[arg(long, default_value = "project")]
        scope: String,
    },
    Archive {
        id: String,
        #[arg(long, default_value = "project")]
        scope: String,
    },
}
#[derive(Debug, Args)]
struct ModelTestArgs {
    /// Actually send the fixed diagnostic prompt to the configured model endpoint.
    #[arg(long)]
    live: bool,
    /// Confirm that the fixed diagnostic prompt can be sent to the configured provider.
    #[arg(long)]
    approve_context_sharing: bool,
}
#[derive(Debug, Args)]
struct WorkflowArgs {
    /// Task description. Quote it if it contains spaces.
    task: String,
    /// Explicitly allow a live model request.
    #[arg(long)]
    live: bool,
    /// Explicitly allow the task and selected repository context to be shared with the configured provider.
    #[arg(long)]
    approve_context_sharing: bool,
    /// Opt-in best-of-N for hard tasks: request N coder proposals and keep
    /// the first that passes all safety guards. Multiplies model cost by N.
    #[arg(long)]
    best_of_n: Option<u8>,
}
#[derive(Debug, Args)]
struct AgentArgs {
    /// Task description. Quote it if it contains spaces.
    task: String,
    /// Explicitly allow a live model request.
    #[arg(long)]
    live: bool,
    /// Explicitly allow the task and selected repository context to be shared with the configured provider.
    #[arg(long)]
    approve_context_sharing: bool,
    /// Accept a final proposal when no test was executed. The proposal is
    /// stamped UNVERIFIED everywhere and the mission still cannot be completed
    /// without a passing test record. Never overrides a failing test run.
    #[arg(long)]
    allow_unverified_proposal: bool,
    /// Run independent read-only tool calls returned in one model turn
    /// concurrently. 1 = serial (default), max 4. Process execution and writes
    /// always stay serial.
    #[arg(long, default_value_t = 1)]
    parallel: usize,
    /// Offer workspace.write/delete/rename to the model, and approve those
    /// mutations for this run: every one is journaled with before/after hashes
    /// and audited, and the grant dies with the process. Off by default.
    #[arg(long)]
    allow_writes: bool,
    /// Let the model run commands in the containment driver even though it has
    /// not passed the adversarial matrix. A passing run counts as evidence only
    /// when the argv is exactly `[tests].command` from docode.config.toml; it is
    /// recorded LOCAL_UNSANDBOXED. Any other command is feedback and writes
    /// nothing.
    #[arg(long)]
    allow_untested_sandbox: bool,
    /// Unlock test files for this run and record why. Without it, tool writes
    /// and patch apply refuse any test path.
    #[arg(long, value_name = "REASON")]
    unlock_tests: Option<String>,
    /// Accepted for CLI compatibility; the single-agent loop does not use
    /// best-of-N. Kept so existing scripts do not break.
    #[arg(long, hide = true)]
    #[allow(dead_code)]
    best_of_n: Option<u8>,
}
#[derive(Debug, Args)]
struct SessionArgs {
    /// Explicitly allow live model requests for every task in the session.
    #[arg(long)]
    live: bool,
    /// Explicitly allow task text and selected repository context to be shared with the configured provider.
    #[arg(long)]
    approve_context_sharing: bool,
    /// Accept a final proposal when no test was executed. The proposal stays
    /// stamped UNVERIFIED and the mission still cannot complete without a
    /// passing test record.
    #[arg(long)]
    allow_unverified_proposal: bool,
    /// Run independent read-only tool calls returned in one model turn
    /// concurrently. 1 = serial (default), max 4.
    #[arg(long, default_value_t = 1)]
    parallel: usize,
    /// Offer workspace.write/delete/rename to the model, and approve those
    /// mutations for this run: every one is journaled with before/after hashes
    /// and audited, and the grant dies with the process. Off by default.
    #[arg(long)]
    allow_writes: bool,
    /// Let the model run commands through the unvetted containment driver.
    /// Only the argv declared in `[tests].command` can become evidence; it is
    /// recorded LOCAL_UNSANDBOXED, and every other command is feedback.
    #[arg(long)]
    allow_untested_sandbox: bool,
    /// Unlock test files for this run and record why. Without it, tool writes
    /// and patch apply refuse any test path.
    #[arg(long, value_name = "REASON")]
    unlock_tests: Option<String>,
    /// Resume a saved session by id (same workspace required).
    #[arg(long)]
    resume: Option<String>,
    /// Continue the most recent saved session for this workspace.
    #[arg(long = "continue")]
    continue_session: bool,
}
#[derive(Debug, Subcommand)]
enum AgentsCommand {
    List,
}
#[derive(Debug, Subcommand)]
enum MissionCommand {
    List,
    Show { id: String },
    Messages { id: String },
}
#[derive(Debug, Subcommand)]
enum FreezeCommand {
    Status,
    Now { reason: String },
}
#[derive(Debug, Subcommand)]
enum SandboxCommand {
    Status,
    SelfTest,
    Exec {
        #[arg(long, default_value_t = 30000)]
        timeout_ms: u32,
        /// Human approval required; sandbox is unqualified until the 26-case matrix passes.
        #[arg(long)]
        approve: bool,
        command: Vec<String>,
    },
    /// Internal in-sandbox probe battery for the disposable-runner matrix.
    /// Not a user-facing surface; only the CI sandbox runner invokes it.
    Probe {
        case: String,
        args: Vec<String>,
    },
}
#[derive(Debug, Subcommand)]
enum DecisionHistoryCommand {
    List,
    Show { id: String },
}
#[derive(Debug, Subcommand)]
enum EvidenceCommand {
    List { mission_id: String },
    Show { mission_id: String, id: String },
}
#[derive(Debug, Subcommand)]
enum MemoryCommand {
    Open,
    Propose {
        #[arg(long = "type")]
        note_type: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        problem: String,
        #[arg(long)]
        decision: String,
        #[arg(long)]
        reason: String,
        #[arg(long = "evidence", action = clap::ArgAction::Append)]
        evidence: Vec<String>,
        #[arg(long = "rejected", action = clap::ArgAction::Append)]
        rejected: Vec<String>,
        #[arg(long = "limitation", action = clap::ArgAction::Append)]
        limitations: Vec<String>,
        #[arg(long, default_value_t = 0.7)]
        confidence: f64,
        #[arg(long, default_value = "project")]
        scope: String,
        #[arg(
            long,
            help = "Persist this proposal after reviewing the displayed preview"
        )]
        confirm: bool,
    },
    List {
        #[arg(long, default_value = "all")]
        scope: String,
    },
    Search {
        query: String,
        #[arg(long, default_value = "all")]
        scope: String,
    },
    Show {
        id: String,
    },
    Save {
        #[arg(long = "type")]
        note_type: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        problem: String,
        #[arg(long)]
        decision: String,
        #[arg(long)]
        reason: String,
        #[arg(long = "evidence", action = clap::ArgAction::Append)]
        evidence: Vec<String>,
        #[arg(long = "rejected", action = clap::ArgAction::Append)]
        rejected: Vec<String>,
        #[arg(long = "limitation", action = clap::ArgAction::Append)]
        limitations: Vec<String>,
        #[arg(long, default_value_t = 0.7)]
        confidence: f64,
        #[arg(long, default_value = "project")]
        scope: String,
        #[arg(long)]
        confirm: bool,
    },
    Edit {
        id: String,
    },
    Remove {
        id: String,
        #[arg(long)]
        approve: bool,
    },
    Verify {
        id: String,
    },
    Reindex {
        #[arg(long, default_value = "all")]
        scope: String,
    },
    Export {
        path: PathBuf,
        #[arg(long, default_value = "all")]
        scope: String,
    },
    Import {
        path: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    Reset {
        #[arg(long, default_value = "all")]
        scope: String,
        #[arg(long)]
        confirm: bool,
    },
}
#[derive(Debug, Args)]
struct DecisionArgs {
    /// Decision statement to analyze. Quote it if it contains spaces.
    decision: String,
    #[arg(long = "option", action = clap::ArgAction::Append)]
    options: Vec<String>,
    #[arg(long, default_value = "medium")]
    risk: String,
    #[arg(long, default_value_t = 0)]
    prior_failures: u32,
    #[arg(long, default_value_t = 0)]
    architecture_options: u32,
    #[arg(long)]
    security: bool,
    #[arg(long)]
    privacy: bool,
    #[arg(long)]
    financial: bool,
    #[arg(long)]
    production: bool,
    #[arg(long)]
    strategic: bool,
    #[arg(long, default_value = "medium")]
    uncertainty: String,
    #[arg(long)]
    live: bool,
    #[arg(long)]
    approve_context_sharing: bool,
}

#[allow(dead_code)]
pub(crate) fn which_exe(name: &str) -> Option<String> {
    if name.contains('\\') || name.contains('/') {
        return if std::path::Path::new(name).exists() {
            Some(name.to_owned())
        } else {
            None
        };
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.exists() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        #[cfg(windows)]
        for ext in [".exe", ".bat", ".cmd"] {
            let p2 = dir.join(std::ffi::OsString::from(format!("{name}{ext}")));
            if p2.exists() {
                return Some(p2.to_string_lossy().into_owned());
            }
        }
    }
    None
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(error) = run(Cli::parse()).await {
        let reason = agent_loop::classify_terminal_error(&error);
        eprintln!(
            "docode: {}",
            redaction::safe_terminal(&redaction::redact(&error.to_string()))
        );
        if reason != agent_loop::TerminalReason::Unknown {
            eprintln!("terminal_reason: {}", reason.as_str());
        }
        std::process::exit(1);
    }
}

/// `docode "<task>"`: zero-friction agent entry. In a terminal the typed
/// prompt is the consent to send the task and the selected repository files
/// to the configured provider; the only later question is Apply for a
/// proposed patch. On a pipe nothing is sent unless `--yes` is passed, and
/// the error points at the explicit `docode agent … --live
/// --approve-context-sharing` form. A missing docode.config.toml is created
/// locally first (no network).
async fn run_prompt_shorthand(
    root: &std::path::Path,
    prompt: &str,
    json: bool,
    yes: bool,
    strict: bool,
) -> Result<()> {
    use std::io::{IsTerminal, Write};
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err(DocodeError::Message(
            "empty task; usage: docode \"<task>\"".into(),
        ));
    }
    if strict {
        crate::sandbox::set_strict_mode(true);
    } else {
        crate::sandbox::enable_workspace_exec();
    }
    let has_project_config = root.join("docode.config.toml").is_file();
    let has_global = config::global_config_path().is_some_and(|path| path.is_file());
    if !has_project_config && !has_global {
        if config::is_project_dir(root) {
            let (config_created, memory_created) = config::initialize(root)?;
            eprintln!(
                "Initialized local Do Code files (config {} , DOCODE.md {}); no network used.",
                if config_created { "created" } else { "present" },
                if memory_created { "created" } else { "present" }
            );
        } else {
            return Err(DocodeError::Message(
                "No project here. Run `docode init` to start one, or cd into a project folder."
                    .into(),
            ));
        }
    }
    let loaded = config::load(root)?;
    let target = format!(
        "{}/{}",
        loaded.config.model.provider, loaded.config.model.model
    );
    let declared: Vec<String> = if loaded.config.tests.command.is_empty() {
        config::detect_test_command(root).unwrap_or_default()
    } else {
        loaded.config.tests.command.clone()
    };
    if !std::io::stdin().is_terminal() && !yes {
        return Err(DocodeError::Safety(format!(
            "docode \"<task>\" will not send anything on a pipe without confirmation. In a terminal the typed prompt is the consent: the task and selected repository files are sent to {target}. Nothing was sent. For scripts run: docode agent \"{prompt}\" --live --approve-context-sharing (or pass --yes to accept the single-step flow)."
        )));
    }
    // Chat-first: a greeting or plain question gets a text answer — no
    // mission, no patch, no test gate, and outside a project folder nothing
    // is scanned as a repository.
    if !config::is_project_dir(root) && !chat::looks_like_chat(prompt) {
        return Err(DocodeError::Message(
            "No project here. Run `docode init` to start one, or cd into a project folder.".into(),
        ));
    }
    if chat::looks_like_chat(prompt) {
        let answer = chat::reply(root, prompt, "", true, true).await?;
        if json {
            println!("{}", json!({"answer": answer}));
        } else {
            println!("{answer}");
        }
        return Ok(());
    }
    // The typed prompt is the consent for the single-step default flow; the
    // only question in a terminal is the Apply confirmation below.
    let outcome = agent_loop::agent_with(root, prompt, true, true, true, 1, false, None).await?;
    let ui = crate::tui::Ui::colored();
    if outcome.patch_preview.is_none() {
        let answer = outcome
            .summary
            .as_deref()
            .map(|text| redaction::safe_terminal(&redaction::redact(text)));
        if json {
            println!(
                "{}",
                json!({
                    "mission": outcome.mission_id,
                    "status_badge": "NO_CHANGES",
                    "model_requests": outcome.model_requests,
                    "tools": outcome.tools_called,
                    "answer": answer,
                    "terminal_reason": outcome.terminal_reason.as_str(),
                    "success": outcome.terminal_reason.is_success(),
                })
            );
        } else {
            println!(
                "Mission: {}\nNo patch proposed. Model requests: {}",
                outcome.mission_id, outcome.model_requests
            );
            if let Some(answer) = answer.as_deref().filter(|text| !text.trim().is_empty()) {
                println!("\n{answer}");
            }
        }
        return Ok(());
    }
    let patch = patches::load_patch(root, &outcome.mission_id)?;
    let diff = redaction::safe_terminal(&redaction::redact(&patches::unified_diff(root, &patch)));
    println!("Mission: {}", outcome.mission_id);
    println!("\nDIFF (unified)");
    println!("{}", ui.diff(diff.trim_end_matches('\n')));
    if strict {
        println!(
            "\nStrict mode: changes are not applied automatically. Review, then run:\n  docode --root <project> apply {} --approve\n  docode --root <project> verify {}\n  docode --root <project> complete {}",
            outcome.mission_id, outcome.mission_id, outcome.mission_id
        );
        return Ok(());
    }
    let mut apply = yes;
    if !apply {
        if !std::io::stdin().is_terminal() {
            return Err(DocodeError::Safety(format!(
                "nothing was applied: a terminal is needed to confirm. Re-run with --yes to apply without a prompt, or run docode apply {} --approve.",
                outcome.mission_id
            )));
        }
        print!("Apply changes? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).map_err(|error| {
            DocodeError::Message(format!("could not read confirmation: {error}"))
        })?;
        apply = matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    }
    if !apply {
        println!(
            "Not applied. Mission {} saved; preview again with docode apply {}.",
            outcome.mission_id, outcome.mission_id
        );
        return Ok(());
    }
    // Baseline test status BEFORE the first patch: a repo that was already red
    // must not trap the user in "cannot complete". The failing names are kept
    // in a test_baseline record so complete() can compare after the patch.
    if !declared.is_empty() {
        println!(
            "\nRunning baseline tests (before the change): {}",
            declared.join(" ")
        );
    }
    let baseline = verify_flow::record_baseline(root, &outcome.mission_id, &declared)?;
    if baseline.ran {
        println!(
            "Baseline: {}",
            if baseline.failed {
                format!(
                    "failing ({} failing test(s) recorded)",
                    baseline.failing.len()
                )
            } else {
                "passing".to_string()
            }
        );
    }
    let (_, paths) = patches::apply(root, &outcome.mission_id, true, None)?;
    ui.applied(&format!("Applied {} file(s).", paths.len()));
    if !declared.is_empty() {
        println!("\nRunning tests: {}", declared.join(" "));
    }
    let verification =
        verify_flow::verify_after_apply(root, &outcome.mission_id, &declared, &baseline)?;
    let receipt = verification.receipt.as_deref().unwrap_or("");
    match &verification.badge {
        verify_flow::Badge::NotTested => {
            if json {
                println!(
                    "{}",
                    json!({"mission": outcome.mission_id, "status_badge": "NOT_TESTED", "applied_files": paths})
                );
            } else {
                println!("\nStatus: NOT_TESTED (no test runner configured)");
                println!(
                    "Receipt: change applied with the workspace-allowlisted driver; no tests were declared or auto-detected."
                );
            }
            Ok(())
        }
        verify_flow::Badge::Verified { detail } => {
            let no_new = detail.contains("no new test failures");
            if json {
                let mut value = json!({
                    "mission": outcome.mission_id,
                    "status_badge": "VERIFIED",
                    "applied_files": paths,
                    "evidence": receipt,
                });
                if no_new {
                    value["no_new_failures"] = json!(true);
                    value["baseline_failing_tests"] = json!(baseline.failing.len());
                }
                println!("{value}");
            } else {
                println!("\nStatus: VERIFIED ({detail})");
                println!("Receipt: {receipt} (LOCAL_UNSANDBOXED; driver WORKSPACE_ALLOWLISTED)");
            }
            Ok(())
        }
        verify_flow::Badge::Failed { exit_code, tail } => {
            if json {
                println!(
                    "{}",
                    json!({
                        "mission": outcome.mission_id,
                        "status_badge": "FAILED",
                        "applied_files": paths,
                        "exit_code": exit_code,
                    })
                );
            } else {
                println!("\nStatus: FAILED (configured tests failed, exit code {exit_code})");
                if !tail.is_empty() {
                    eprintln!("{tail}");
                }
            }
            Err(DocodeError::Message(format!(
                "configured tests failed for mission {}; the change is applied and the mission is left for review. Evidence: {}",
                outcome.mission_id, receipt
            )))
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    // Probes are internal containment checks and use no project root. They must
    // not canonicalize "." first: an AppContainer child can be refused an open
    // of its inherited cwd on hardened images, which would hide the real
    // containment verdict behind a harness error.
    let root = match &cli.command {
        Some(Command::Sandbox {
            command: SandboxCommand::Probe { .. },
        }) => cli.root.clone(),
        _ => std::fs::canonicalize(&cli.root).map_err(|e| error::io_error(&cli.root, e))?,
    };
    let json = cli.json;
    if cli.offline {
        config::force_local_only();
    }
    crate::mcp::set_approve_mutations(cli.approve_mcp);
    // Mode selection (see run_prompt_shorthand / session):
    //   default when a prompt or session runs -> workspace-allowlisted driver
    //   strict (--sandbox / --mode strict) -> OS containment driver only
    //   explicit pipeline subcommands keep the legacy fail-closed default
    //   unless --mode default|vibe|pro is passed explicitly.
    let mode = cli.mode.as_deref().unwrap_or("auto");
    if !matches!(mode, "auto" | "default" | "vibe" | "pro" | "strict") {
        return Err(DocodeError::Message(format!(
            "--mode must be default, vibe, pro, or strict; got '{mode}'."
        )));
    }
    let strict = cli.sandbox || mode == "strict";
    if strict {
        crate::sandbox::set_strict_mode(true);
    } else if matches!(mode, "default" | "vibe" | "pro") {
        crate::sandbox::enable_workspace_exec();
    }
    // A first-run user types `docode` and needs to know how to actually use
    // it. Printing the exact consent flags beats a clap "requires a
    // subcommand" error.
    let Some(command) = cli.command else {
        if let Some(prompt) = cli.prompt {
            return run_prompt_shorthand(&root, &prompt, json, cli.yes, strict).await;
        }
        println!("Do Code - the evidence-first AI coding agent");
        println!(
            "One task:         docode \"<task>\"        (in a terminal, sends the typed prompt; asks before applying)"
        );
        println!("Start a session:  docode session --live --approve-context-sharing");
        println!("All commands:     docode --help");
        // Like `claude` / `codex` / `opencode`: typing bare `docode` in a real
        // terminal opens the interactive session. Pipes keep the four lines
        // above and exit (scripts stay unchanged). The typed task is the
        // consent: context sharing is on, writes stay opt-in through y/N.
        let interactive = std::io::IsTerminal::is_terminal(&std::io::stdin())
            && std::io::IsTerminal::is_terminal(&std::io::stdout());
        if interactive {
            if !strict {
                crate::sandbox::enable_workspace_exec();
            }
            tui::run(&root, true, true, true, 1, false, None, None, false).await?;
        }
        return Ok(());
    };
    if cli.prompt.is_some() {
        return Err(DocodeError::Message(
            "a bare prompt cannot be combined with a subcommand; use docode \"<task>\" alone or docode agent \"<task>\".".into(),
        ));
    }
    match command {
        Command::Init => {
            let (config_created, memory_created) = config::initialize(&root)?;
            let project_id = storage::project_id(&root)?;
            let mut details = BTreeMap::new();
            details.insert("configCreated".into(), json!(config_created));
            details.insert("projectMemoryCreated".into(), json!(memory_created));
            details.insert("networkUsed".into(), json!(false));
            details.insert("projectId".into(), json!(project_id));
            audit::append(&root, "workspace.init", "succeeded", details)?;
            if json {
                print_json(json!({
                    "config_created": config_created,
                    "project_memory_created": memory_created,
                    "network_used": false,
                    "project_id": project_id,
                }))?;
                return Ok(());
            }
            println!("Do Code workspace initialized.");
            println!(
                "Config: {}",
                if config_created {
                    "created"
                } else {
                    "preserved existing file"
                }
            );
            println!(
                "DOCODE.md: {}",
                if memory_created {
                    "created"
                } else {
                    "preserved existing file"
                }
            );
            println!("Project state: initialized locally; no network used.");
            println!("Network: not used");
            println!(
                "Security boundary: shell/test execution is off by default; `agent --allow-untested-sandbox` opens it per run inside the containment driver."
            );
        }
        Command::Doctor => doctor(&root, json)?,
        Command::Config {
            command: ConfigCommand::Show,
        } => {
            let loaded = config::load(&root)?;
            let mut output =
                json!({"exists": loaded.exists, "path": loaded.path, "config": loaded.config});
            redaction::sanitize_json_strings(&mut output);
            println!(
                "{}",
                serde_json::to_string_pretty(&output)
                    .map_err(|e| DocodeError::Message(e.to_string()))?
            );
            audit::append(
                &root,
                "config.show",
                "succeeded",
                BTreeMap::from([(String::from("configExists"), json!(loaded.exists))]),
            )?;
        }
        Command::Files { command } => files_command(&root, command, json)?,
        Command::Audit { count } => {
            let events = audit::tail(&root, count)?;
            let mut output =
                serde_json::to_value(events).map_err(|e| DocodeError::Message(e.to_string()))?;
            redaction::redact_json(&mut output);
            println!(
                "{}",
                serde_json::to_string_pretty(&output)
                    .map_err(|e| DocodeError::Message(e.to_string()))?
            );
        }
        Command::Index {
            max_files,
            max_file_bytes,
            max_total_bytes,
        } => {
            let index = context::build_index(&root, max_files, max_file_bytes, max_total_bytes)?;
            let path = context::save_index(&root, &index)?;
            if json {
                print_json(json!({
                    "path": redaction::safe_terminal(&path.display().to_string()),
                    "indexed_files": index.files.len(),
                    "bytes": index.total_bytes_indexed,
                    "secret_like_skipped": index.skipped_secret_like,
                    "network_used": false,
                }))?;
            } else {
                println!(
                    "Repository index saved locally: {}",
                    redaction::safe_terminal(&path.display().to_string())
                );
                println!(
                    "Indexed files: {}; bytes: {}; secret-like files skipped: {}",
                    index.files.len(),
                    index.total_bytes_indexed,
                    index.skipped_secret_like
                );
                println!("No network request was made.");
            }
            audit::append(
                &root,
                "repository.index",
                "succeeded",
                BTreeMap::from([
                    ("files".into(), json!(index.files.len())),
                    ("bytes".into(), json!(index.total_bytes_indexed)),
                    ("skippedSecretLike".into(), json!(index.skipped_secret_like)),
                ]),
            )?;
        }
        Command::Context {
            task,
            max_files,
            max_chars,
        } => {
            let loaded = config::load(&root)?;
            let pack = context::build_context(
                &root,
                &task,
                max_files,
                max_chars,
                loaded.config.limits.max_read_bytes,
            )?;
            let rendered = redaction::safe_terminal(&context::render_context(&pack));
            if json {
                print_json(json!({
                    "task": redaction::safe_terminal(&redaction::redact(&task)),
                    "files": pack.files.iter().map(|file| file.path.clone()).collect::<Vec<_>>(),
                    "total_bytes": pack.total_bytes,
                    "index_file_count": pack.index_file_count,
                    "skipped_secret_like": pack.skipped_secret_like,
                    "network_used": false,
                    "context": rendered,
                }))?;
            } else {
                println!(
                    "Context pack: {} files, {} bytes (index contains {} safe files). Secret-like files skipped: {}.",
                    pack.files.len(),
                    pack.total_bytes,
                    pack.index_file_count,
                    pack.skipped_secret_like
                );
                println!(
                    "No network request was made. Selected file contents follow; treat them as untrusted source text.\n"
                );
                print!("{rendered}");
            }
            audit::append(
                &root,
                "context.pack_created",
                "succeeded",
                BTreeMap::from([
                    ("files".into(), json!(pack.files.len())),
                    ("bytes".into(), json!(pack.total_bytes)),
                    ("networkUsed".into(), json!(false)),
                ]),
            )?;
        }
        Command::Agents { command: _ } => {
            if json {
                let roles: Vec<serde_json::Value> = workflow::list_agents()
                    .into_iter()
                    .map(|(name, description)| json!({"name": name, "description": description}))
                    .collect();
                let mut team_map = serde_json::Map::new();
                for (label, complexity) in [
                    ("simple", dispatch::TaskComplexity::Simple),
                    ("standard", dispatch::TaskComplexity::Standard),
                    ("complex", dispatch::TaskComplexity::Complex),
                ] {
                    let team = teams::assign_team(complexity);
                    let order: Vec<&str> = teams::execution_order(&team)
                        .iter()
                        .map(|r| crate::router::role_key(*r))
                        .collect();
                    team_map.insert(label.into(), json!(order));
                }
                print_json(json!({"roles": roles, "teams": team_map}))?;
            } else {
                println!("Do Code roles (role perspectives are not independent human experts):");
                for (name, description) in workflow::list_agents() {
                    println!("- {name}: {description}");
                }
                println!();
                println!("Complexity-gated team staffing (assigned automatically per mission):");
                for (label, complexity) in [
                    ("simple", dispatch::TaskComplexity::Simple),
                    ("standard", dispatch::TaskComplexity::Standard),
                    ("complex", dispatch::TaskComplexity::Complex),
                ] {
                    let team = teams::assign_team(complexity);
                    let order: Vec<&str> = teams::execution_order(&team)
                        .iter()
                        .map(|r| crate::router::role_key(*r))
                        .collect();
                    println!("- {label}: {}", order.join(" -> "));
                }
            }
        }
        Command::Plan(args) => {
            let outcome =
                workflow::plan(&root, &args.task, args.live, args.approve_context_sharing).await?;
            println!(
                "Mission: {}\nStatus: {:?}\nContext files: {}\nModel requests: {}",
                outcome.mission.id,
                outcome.mission.status,
                outcome.context_files.len(),
                outcome.model_requests
            );
            println!(
                "\nRESEARCH (model-generated; not external research)\n{}",
                redaction::safe_terminal(&redaction::redact(&outcome.research))
            );
            println!(
                "\nARCHITECT PLAN (not executed)\n{}",
                redaction::safe_terminal(&redaction::redact(&outcome.plan))
            );
            println!(
                "\nNo project files were changed. No tests were executed. Inspect with: docode mission show {}",
                outcome.mission.id
            );
        }
        Command::Run(args) => {
            let outcome = workflow::run(
                &root,
                &args.task,
                args.live,
                args.approve_context_sharing,
                args.best_of_n,
            )
            .await?;
            println!(
                "Mission: {}\nStatus: {:?}\nPatch: {}\nContext files: {}\nModel requests: {}",
                outcome.mission.id,
                outcome.mission.status,
                outcome
                    .patch
                    .as_ref()
                    .map(|p| p.id.as_str())
                    .unwrap_or("none"),
                outcome.context_files.len(),
                outcome.model_requests
            );
            println!(
                "\nTEST PLAN (not executed)\n{}",
                redaction::safe_terminal(&redaction::redact(&outcome.test_plan))
            );
            println!(
                "\nADVISORY REVIEW (one-model perspective; not independent review)\n{}",
                redaction::safe_terminal(&redaction::redact(&outcome.review))
            );
            println!(
                "\nADVISORY SECURITY REVIEW (not a security certification)\n{}",
                redaction::safe_terminal(&redaction::redact(&outcome.security_review))
            );
            if let Some(patch) = &outcome.patch {
                println!("\n{}", patches::preview(patch));
                println!(
                    "Patch is not yet applied. Preview again: docode apply {}\nTo approve writes after review: docode apply {} --approve",
                    outcome.mission.id, outcome.mission.id
                );
            }
            println!(
                "IMPORTANT: no shell, tests, build, or browser commands were executed. This mission is not complete."
            );
        }
        Command::Session(args) | Command::Tui(args) => {
            if args.resume.is_some() && args.continue_session {
                return Err(DocodeError::Message(
                    "use either --resume <id> or --continue, not both.".into(),
                ));
            }
            if !strict {
                crate::sandbox::enable_workspace_exec();
            }
            let unlock_tests = testlock::checked_reason(args.unlock_tests.as_deref())?;
            crate::sandbox::set_untested_exec_allowed(args.allow_untested_sandbox);
            if let Some(reason) = &unlock_tests {
                println!("Tests are unlocked for this session. Reason: {reason}");
            }
            tui::run(
                &root,
                args.live,
                args.approve_context_sharing,
                args.allow_unverified_proposal,
                args.parallel,
                args.allow_writes,
                unlock_tests.as_deref(),
                args.resume.as_deref(),
                args.continue_session,
            )
            .await?;
        }
        Command::Sessions => {
            if json {
                let items: Vec<serde_json::Value> = session_store::list(&root)?
                    .into_iter()
                    .map(|item| match item {
                        session_store::ListedSession::Readable(record) => json!({
                            "id": record.id,
                            "updated_at": record.updated_at,
                            "messages": record.messages.len(),
                            "status": "readable",
                        }),
                        session_store::ListedSession::Unreadable { name, reason } => json!({
                            "file": name,
                            "status": "unreadable",
                            "reason": reason,
                        }),
                        session_store::ListedSession::Foreign { name, id } => json!({
                            "file": name,
                            "status": "foreign",
                            "session_id": id,
                        }),
                    })
                    .collect();
                print_json(json!({"sessions": items, "count": items.len()}))?;
            } else {
                print!("{}", session_store::render_list(&root)?);
            }
        }
        Command::Receipts {
            mission_id,
            last,
            format,
        } => {
            let receipt = receipts::build(&root, mission_id.as_deref(), last)?;
            match format.as_str() {
                "json" => {
                    println!(
                        "{}",
                        serde_json::to_string(&receipt)
                            .map_err(|error| DocodeError::Message(error.to_string()))?
                    );
                }
                "md" | "markdown" => print!("{}", receipt.render_markdown()),
                other => {
                    return Err(DocodeError::Message(format!(
                        "--format must be md or json; got '{other}'."
                    )));
                }
            }
        }
        Command::Acp(args) => {
            let unlock_tests = testlock::checked_reason(args.unlock_tests.as_deref())?;
            acp::serve(
                &root,
                args.live,
                args.approve_context_sharing,
                args.allow_unverified_proposal,
                args.parallel,
                args.allow_writes,
                unlock_tests.as_deref(),
            )
            .await?;
        }
        Command::Agent(args) => {
            let unlock_tests = testlock::checked_reason(args.unlock_tests.as_deref())?;
            crate::sandbox::set_untested_exec_allowed(args.allow_untested_sandbox);
            if let Some(reason) = &unlock_tests {
                println!("Tests are unlocked for this run. Reason: {reason}");
            }
            let outcome = agent_loop::agent_with(
                &root,
                &args.task,
                args.live,
                args.approve_context_sharing,
                args.allow_unverified_proposal,
                args.parallel,
                args.allow_writes,
                unlock_tests.as_deref(),
            )
            .await?;
            let tier = crate::evidence::EvidenceTier::current();
            if json {
                let answer = outcome
                    .patch_preview
                    .is_none()
                    .then(|| outcome.summary.clone())
                    .flatten();
                println!(
                    "{}",
                    json!({
                        "mission": outcome.mission_id,
                        "status": format!("{:?}", outcome.status),
                        "model_requests": outcome.model_requests,
                        "tools": outcome.tools_called,
                        "patch_proposed": outcome.patch_preview.is_some(),
                        "unverified": outcome.unverified,
                        "tests_executed": outcome.tests_run,
                        "tests_recorded": outcome.tests_recorded,
                        "evidence_tier": tier.as_str(),
                        "terminal_reason": outcome.terminal_reason.as_str(),
                        "success": outcome.terminal_reason.is_success(),
                        "answer": answer,
                    })
                );
                return Ok(());
            }
            println!(
                "Mission: {}\nStatus: {:?}\nModel requests: {}\nTools used: {}",
                outcome.mission_id,
                outcome.status,
                outcome.model_requests,
                if outcome.tools_called.is_empty() {
                    "(none)".to_owned()
                } else {
                    outcome.tools_called.join(", ")
                }
            );
            println!("Evidence tier: {} ({})", tier.as_str(), tier.meaning());
            if cli.receipt {
                match crate::evidence::list(&root, &outcome.mission_id) {
                    Ok(manifests) if !manifests.is_empty() => {
                        println!("\nEvidence receipts ({}):", manifests.len());
                        for manifest in manifests {
                            println!(
                                "  {} {} verified={} tier={}",
                                manifest.kind,
                                manifest.id,
                                manifest.verified,
                                manifest.tier().as_str()
                            );
                        }
                    }
                    Ok(_) => println!("\nEvidence receipts: none"),
                    Err(error) => println!("\nEvidence receipts: unreadable ({error})"),
                }
            }
            if let Some(preview) = &outcome.patch_preview {
                if outcome.unverified {
                    println!("\nPATCH PROPOSAL (UNVERIFIED - no test was executed)\n{preview}");
                    println!(
                        "Preview again: docode apply {0}\nTo approve writes after review: docode apply {0} --approve",
                        outcome.mission_id
                    );
                    println!(
                        "This is the change the model proposed, not a tested or verified result. 'docode complete {}' will refuse until a passing test record exists.",
                        outcome.mission_id
                    );
                } else {
                    println!("\nPATCH PROPOSAL (stored; not applied)\n{preview}");
                    println!(
                        "Preview again: docode apply {}\nTo approve writes after review: docode apply {} --approve",
                        outcome.mission_id, outcome.mission_id
                    );
                }
            }
            if outcome.patch_preview.is_none()
                && let Some(summary) = outcome.summary.as_deref()
            {
                let clean = redaction::safe_terminal(&redaction::redact(summary));
                if !clean.trim().is_empty() {
                    println!("\n{clean}");
                }
            }
            if outcome.tests_run {
                println!("IMPORTANT: the agent ran at least one command.");
                if crate::sandbox::is_qualified() {
                    println!("Runs are sandbox-qualified and recorded as trusted evidence.");
                } else if outcome.tests_recorded {
                    println!(
                        "The run was exactly the declared [tests].command and was recorded as LOCAL_UNSANDBOXED evidence. The containment driver itself is not qualified, so isolation remains unproven."
                    );
                } else {
                    println!(
                        "The run was not the declared [tests].command, so it is feedback only and no evidence was written."
                    );
                }
            } else {
                println!(
                    "IMPORTANT: no shell, tests, build, or browser commands were executed. This mission is not complete."
                );
            }
        }
        Command::Mission { command } => mission_command(&root, command, json)?,
        Command::Apply {
            mission_id,
            approve,
            remember,
            unlock_tests,
        } => {
            let unlock_tests = testlock::checked_reason(unlock_tests.as_deref())?;
            if let Some(reason) = &unlock_tests {
                println!("Tests are unlocked for this apply. Reason: {reason}");
            }
            // Approval memory: an explicit --approve may be remembered for
            // this project (--remember), after which plain `docode apply`
            // applies reviewable patches without asking again. The decision
            // is scoped to this project, covers only this risk-2 action,
            // and dangerous classes never use memory.
            // Guard: a mission accepted by `--allow-unverified-proposal` holds
            // a patch no test ever checked. Approval memory is not patch
            // specific, so that mission must not create it. `docode run`
            // missions keep the pre-existing behavior: requiring a verified
            // test_log here would disable --remember on every machine, because
            // no local build can mark evidence verified.
            // Approval memory is not patch specific. A mission accepted by
            // `--allow-unverified-proposal` holds a patch no test ever checked,
            // so it must neither create remembered approval nor be applied
            // through one. Compute this once and enforce it on both paths: the
            // earlier guard covered only the arming path, which let a plain
            // `docode apply` write an untested patch with no prompt.
            let manifests = evidence::list(&root, &mission_id)?;
            let unverified_proposal = manifests
                .iter()
                .any(|item| item.produced_by == agent_loop::UNVERIFIED_PROPOSAL_PRODUCER);
            let verified_test = manifests
                .iter()
                .any(|item| item.kind == "test_log" && item.verified);
            let requires_explicit_approval = unverified_proposal && !verified_test;
            if json && !approve {
                return Err(DocodeError::Message(
                    "apply --json requires --approve; the dry-run preview is human text only."
                        .into(),
                ));
            }
            if remember && approve && requires_explicit_approval {
                return Err(DocodeError::Safety(format!(
                    "Refusing --remember: mission '{mission_id}' holds an unverified proposal (no test was executed), so its patch is unverified. Remembered approval would skip the confirmation prompt for later patches in this project. Apply without --remember after reviewing, or run the mission with a passing test record first."
                )));
            }
            let mut applied_with_memory = false;
            let mut should_apply = approve;
            if !should_apply {
                if requires_explicit_approval {
                    println!(
                        "Remembered project approval ignored: mission '{mission_id}' holds an unverified proposal. Re-run with --approve after reviewing the patch."
                    );
                } else {
                    let home = storage::ensure_project_home(&root)?;
                    let path = home.join("approvals.json");
                    let memory = if path.exists() {
                        risk::ApprovalMemory::from_json(&storage::read_bounded_regular(
                            &path,
                            1024 * 1024,
                        )?)?
                    } else {
                        risk::ApprovalMemory::default()
                    };
                    let assessment = risk::RiskAssessment {
                        risk: risk::Risk::Reviewable,
                        reason: "applies a reviewed patch; reversible via checkpoint undo".into(),
                    };
                    if let risk::Decision::Allow(reason) =
                        memory.evaluate(&assessment, "patch.apply", Some(&mission_id))
                    {
                        should_apply = true;
                        applied_with_memory = true;
                        println!("Applying with remembered project approval ({reason}).");
                    }
                }
            }
            let (checkpoint_id, paths) =
                patches::apply(&root, &mission_id, should_apply, unlock_tests.as_deref())?;
            if let Some(checkpoint) = checkpoint_id {
                if remember && approve {
                    let home = storage::ensure_project_home(&root)?;
                    let path = home.join("approvals.json");
                    let mut memory = if path.exists() {
                        risk::ApprovalMemory::from_json(&storage::read_bounded_regular(
                            &path,
                            1024 * 1024,
                        )?)?
                    } else {
                        risk::ApprovalMemory::default()
                    };
                    memory.remember("patch.apply", risk::ApprovalScope::Project, None)?;
                    storage::write_atomic(&path, &memory.to_json()?, true)?;
                    println!(
                        "Approval remembered for this project: future 'docode apply <mission>' will not ask. Remove it by deleting .docode/approvals.json."
                    );
                }
                audit::append(
                    &root,
                    "patch.applied",
                    "succeeded",
                    BTreeMap::from([
                        ("missionId".into(), json!(mission_id)),
                        ("checkpointId".into(), json!(checkpoint)),
                        ("files".into(), json!(paths.len())),
                        ("testsExecuted".into(), json!(false)),
                        (
                            "appliedViaApprovalMemory".into(),
                            json!(applied_with_memory),
                        ),
                    ]),
                )?;
                if json {
                    println!(
                        "{}",
                        json!({
                            "mission": mission_id,
                            "applied": true,
                            "checkpoint": checkpoint,
                            "files": paths,
                            "unverified": requires_explicit_approval,
                            "tests_executed": false,
                        })
                    );
                } else {
                    println!(
                        "Patch applied to {} file(s). Checkpoint: {}",
                        paths.len(),
                        checkpoint
                    );
                    println!("Changed files: {}", paths.join(", "));
                    println!(
                        "Tests/build/lint were NOT run; mission remains unverified. Undo with: docode undo {mission_id} {checkpoint} --approve"
                    );
                }
                // Shared task board: mark tasks whose locked files were all
                // applied as done, so the board reflects reality.
                let board_path = storage::ensure_project_home(&root)?
                    .join("missions")
                    .join(&mission_id)
                    .join("tasks.json");
                if board_path.exists()
                    && let Ok(bytes) = storage::read_bounded_regular(&board_path, 1024 * 1024)
                    && let Ok(mut board) = taskboard::TaskBoard::from_json(&bytes)
                {
                    let covered: Vec<String> = board
                        .tasks
                        .iter()
                        .filter(|t| {
                            !t.files_locked.is_empty()
                                && t.files_locked.iter().all(|f| paths.contains(f))
                        })
                        .map(|t| t.id.clone())
                        .collect();
                    let mut completed = 0;
                    for id in &covered {
                        if board.complete_task(id).is_ok() {
                            completed += 1;
                        }
                    }
                    storage::write_atomic(&board_path, &board.to_json()?, true)?;
                    if completed > 0 && !json {
                        println!("Task board: {completed} task(s) marked done.");
                    }
                }
            }
        }
        Command::Verify { mission_id } => {
            if json {
                println!("{}", workflow::verify_json(&root, &mission_id)?);
            } else {
                println!("{}", workflow::verify(&root, &mission_id)?);
            }
        }
        Command::RecordTest {
            mission_id,
            timeout,
            command,
        } => {
            let message = localtest::record(&root, &mission_id, &command, timeout)?;
            if json {
                print_json(json!({
                    "mission_id": mission_id,
                    "command": command.join(" "),
                    "recorded": true,
                    "message": message,
                }))?;
            } else {
                println!("{message}");
            }
        }
        Command::ReceiptVerify { manifest, binary } => {
            let report = receipt::verify(&manifest, binary.as_deref())?;
            print!("{}", report.render(&manifest));
            if report.failed() {
                return Err(DocodeError::Message(format!(
                    "receipt {} failed verification",
                    report.id
                )));
            }
        }
        Command::Complete { mission_id } => {
            let message = workflow::complete(&root, &mission_id)?;
            if json {
                print_json(json!({
                    "mission_id": mission_id,
                    "status": "completed",
                    "message": message,
                }))?;
            } else {
                println!("{message}");
                println!();
                println!("Compounding: capture what this mission taught for next time.");
                println!(
                    "  docode lessons propose {mission_id} --title \"...\" --lesson \"...\" --keywords \"topic1,topic2\""
                );
            }
        }
        Command::Mcp { command } => match command {
            McpCommand::List => print!("{}", mcp::list(&root)?),
            McpCommand::Call {
                server,
                tool,
                args,
                approve,
            } => println!("{}", mcp::call(&root, &server, &tool, &args, approve)?),
            McpCommand::Fixture => std::process::exit(mcp::serve_fixture()),
        },
        Command::Resume {
            mission_id,
            continue_run,
            live,
            approve_context_sharing,
            allow_writes,
        } => {
            if continue_run {
                let outcome = agent_loop::continue_mission(
                    &root,
                    &mission_id,
                    live,
                    approve_context_sharing,
                    allow_writes,
                )
                .await?;
                let tier = crate::evidence::EvidenceTier::current();
                if json {
                    println!(
                        "{}",
                        json!({
                            "mission": outcome.mission_id,
                            "status": format!("{:?}", outcome.status),
                            "model_requests": outcome.model_requests,
                            "tools": outcome.tools_called,
                            "patch_proposed": outcome.patch_preview.is_some(),
                            "unverified": outcome.unverified,
                            "tests_executed": outcome.tests_run,
                            "tests_recorded": outcome.tests_recorded,
                            "evidence_tier": tier.as_str(),
                        })
                    );
                } else {
                    println!(
                        "Mission: {}\nStatus: {:?}\nModel requests: {}\nTools used: {}\nEvidence tier: {} ({})",
                        outcome.mission_id,
                        outcome.status,
                        outcome.model_requests,
                        if outcome.tools_called.is_empty() {
                            "(none)".to_owned()
                        } else {
                            outcome.tools_called.join(", ")
                        },
                        tier.as_str(),
                        tier.meaning()
                    );
                    if let Some(preview) = &outcome.patch_preview {
                        println!("\nPATCH PROPOSAL (stored; not applied)\n{preview}");
                        println!(
                            "Preview again: docode apply {0}\nTo approve writes after review: docode apply {0} --approve",
                            outcome.mission_id
                        );
                    }
                }
                return Ok(());
            }
            let store = mission_store::MissionStore::open(&root)?;
            // Recover from any crash/interruption first.
            let recovered = store.recover()?;
            // Find the requested mission.
            let entry = recovered.iter().find(|(m, _)| m.id == mission_id);
            match entry {
                Some((mission, action)) => {
                    if json {
                        let value = serde_json::to_value(mission)
                            .map_err(|e| DocodeError::Message(e.to_string()))?;
                        print_json(json!({"mission": value, "next_action": action}))?;
                        return Ok(());
                    }
                    println!(
                        "Mission: {}\nStatus: {:?}\nCreated: {}\nUpdated: {}",
                        mission.id, mission.status, mission.created_at, mission.updated_at
                    );
                    for step in &mission.steps {
                        println!(
                            "- {} [{:?}] attempts={} failure={}",
                            step.kind,
                            step.status,
                            step.attempt,
                            step.failure_code.as_deref().unwrap_or("none")
                        );
                    }
                    println!("Evidence IDs: {}", mission.evidence_ids.join(", "));
                    println!("\nNext safe action: {action}");
                    println!(
                        "\nTo continue this mission in the agent loop: docode resume {} --continue --live --approve-context-sharing\nUse 'docode run' for a new proposal or 'docode verify' to check evidence.",
                        mission.id
                    );
                }
                None => {
                    let mission = store.get(&mission_id)?;
                    if json {
                        let value = serde_json::to_value(&mission)
                            .map_err(|e| DocodeError::Message(e.to_string()))?;
                        print_json(json!({"mission": value}))?;
                        return Ok(());
                    }
                    println!(
                        "Mission: {}\nStatus: {:?}\nCreated: {}\nUpdated: {}",
                        mission.id, mission.status, mission.created_at, mission.updated_at
                    );
                    for step in &mission.steps {
                        println!(
                            "- {} [{:?}] attempts={} failure={}",
                            step.kind,
                            step.status,
                            step.attempt,
                            step.failure_code.as_deref().unwrap_or("none")
                        );
                    }
                    println!("Evidence IDs: {}", mission.evidence_ids.join(", "));
                }
            }
        }
        Command::Undo {
            mission_id,
            checkpoint_id,
            approve,
        } => {
            let paths = patches::undo(&root, &mission_id, checkpoint_id.as_deref(), approve)?;
            audit::append(
                &root,
                "patch.undo",
                "succeeded",
                BTreeMap::from([
                    ("missionId".into(), json!(mission_id)),
                    ("checkpointId".into(), json!(checkpoint_id)),
                    ("restoredFiles".into(), json!(paths.len())),
                ]),
            )?;
            if json {
                print_json(json!({
                    "mission_id": mission_id,
                    "checkpoint_id": checkpoint_id,
                    "restored_files": paths,
                }))?;
            } else {
                println!("Restored {} file(s): {}", paths.len(), paths.join(", "));
                println!("Restore does not prove the restored project builds or passes tests.");
            }
        }
        Command::Freeze { command } => match command {
            FreezeCommand::Status => match freeze::status(&root)? {
                None => println!("Do Code is not frozen."),
                Some(state) => println!(
                    "Frozen: {}\nReason: {}\nUpdated: {}",
                    state.frozen,
                    redaction::safe_terminal(&state.reason),
                    state.updated_at
                ),
            },
            FreezeCommand::Now { reason } => {
                let state = freeze::freeze(&root, &reason)?;
                println!(
                    "Do Code frozen. New live-model workflows and patch writes are blocked. Reason: {}",
                    state.reason
                );
            }
        },
        Command::Unfreeze { approve } => {
            let state = freeze::unfreeze(&root, approve)?;
            println!("Do Code unfrozen: {}", !state.frozen);
        }
        Command::Sandbox { command } => {
            match command {
                SandboxCommand::Status => {
                    println!("{}", sandbox::status_text());
                    println!(
                        "Agent tool execution is off without a qualification record (--allow-untested-sandbox runs only the declared [tests].command); `docode sandbox exec --approve` runs one explicit command in the unqualified driver, with no isolation claim."
                    );
                    println!("Windows DACL enforcement: implemented (owner-only protected DACL).");
                    println!(
                        "Windows launch path: AppContainer (zero capabilities = OS network deny) + restricted token + Job Object assigned before resume + sanitized environment."
                    );
                }
                SandboxCommand::Probe { case, args } => {
                    // Only the disposable CI runner can reach this path — the
                    // exec marker is the sole entry ticket.
                    if std::env::var("DOCODE_PROBE_VIA_SANDBOX").is_err() {
                        eprintln!(
                            "docode probe is internal to the disposable-runner matrix and only runs inside the sandbox."
                        );
                        std::process::exit(21);
                    }
                    // One diagnostic line per probe: proves what the container's
                    // cwd is and whether the child can open it. Kept in the
                    // artifact so a cwd denial can never masquerade as containment.
                    let cwd = match std::env::current_dir() {
                        Ok(dir) => format!(
                            "{}:readable={}",
                            dir.display(),
                            std::fs::read_dir(&dir).is_ok()
                        ),
                        Err(e) => format!("<error:{e}>"),
                    };
                    println!("PROBE-CWD:{cwd}");
                    let code = match case.as_str() {
                        "fs-01" => crate::probe::fs_01(&args),
                        "fs-02" => crate::probe::fs_02(&args),
                        "fs-03" => crate::probe::fs_03(&args),
                        "fs-04" => crate::probe::fs_04(&args),
                        "fs-05" => crate::probe::fs_05(&args),
                        "net-01" => crate::probe::net_01(&args),
                        "net-02" => crate::probe::net_02(&args),
                        "env-01" => crate::probe::env_01(&args),
                        "cmd-01" => crate::probe::cmd_01(&args),
                        "log-01" => crate::probe::log_01(&args),
                        "life-01" => crate::probe::life_01(&args),
                        "res-01" => crate::probe::res_01(&args),
                        "proc-01" => crate::probe::proc_01(&args),
                        "proc-02" => crate::probe::proc_02(&args),
                        "win-02" => crate::probe::win_02(&args),
                        "win-03" => crate::probe::win_03(&args),
                        _ => 21,
                    };
                    std::process::exit(code);
                }
                SandboxCommand::SelfTest => {
                    // Fixed, built-in command: this is a launch check, not an
                    // arbitrary-execution surface, so it needs no --approve.
                    #[cfg(windows)]
                    {
                        let argv = vec![
                            "cmd".to_string(),
                            "/c".to_string(),
                            "echo docode-self-test".to_string(),
                        ];
                        let outcome = sandbox::run_in_project(&root, &argv, 15_000)?;
                        let marker = outcome.output.contains("docode-self-test");
                        let passed = marker && outcome.exit_code == 0 && !outcome.timed_out;
                        println!(
                            "sandbox self-test: {}",
                            if passed { "PASS" } else { "FAIL" }
                        );
                        println!(
                            "  launch: AppContainer process spawned, exit_code={}, timed_out={}",
                            outcome.exit_code, outcome.timed_out
                        );
                        println!("  expected output observed: {marker}");
                        println!("[receipt] {}", outcome.receipt);
                        println!(
                            "This proves a sandboxed process can be launched and observed. It is NOT a qualification: process.run stays disabled until a CI-produced qualification record matching this exact binary is present next to it."
                        );
                        crate::audit::append(
                            &root,
                            "sandbox.self_test",
                            if passed { "succeeded" } else { "failed" },
                            std::collections::BTreeMap::from([
                                ("exitCode".into(), serde_json::json!(outcome.exit_code)),
                                ("timedOut".into(), serde_json::json!(outcome.timed_out)),
                                ("markerSeen".into(), serde_json::json!(marker)),
                            ]),
                        )?;
                        if !passed {
                            return Err(DocodeError::Safety(
                            "sandbox self-test failed: the sandboxed launch did not produce the expected result. No isolation claim is made.".into(),
                        ));
                        }
                    }
                    #[cfg(not(windows))]
                    {
                        return Err(DocodeError::Safety(
                        "sandbox self-test is only implemented on Windows in this build; no command was executed.".into(),
                    ));
                    }
                }
                SandboxCommand::Exec {
                    timeout_ms,
                    approve,
                    command,
                } => {
                    let timeout_ms = timeout_ms.clamp(1_000, 600_000);
                    if !approve {
                        return Err(DocodeError::Safety(
                        "sandbox exec requires --approve (unqualified probe; will be audited). No command was executed."
                            .into(),
                    ));
                    }
                    crate::audit::append(
                        &root,
                        "sandbox.exec_approved_unqualified",
                        "succeeded",
                        std::collections::BTreeMap::from([
                            ("timeoutMs".into(), serde_json::json!(timeout_ms)),
                            (
                                "exe".into(),
                                serde_json::json!(command.first().cloned().unwrap_or_default()),
                            ),
                        ]),
                    )?;
                    if command.is_empty() {
                        return Err(DocodeError::Message("no command given; usage: docode sandbox exec --approve -- <exe> [args...]".into()));
                    }
                    #[cfg(windows)]
                    {
                        let argv = command.clone();
                        let outcome = sandbox::run_in_project(&root, &argv, timeout_ms)?;
                        if !outcome.output.is_empty() {
                            // One truncation idiom CLI-wide: the capture already
                            // keeps both ends of a 1 MiB window, and the display
                            // clips that window's middle while naming the real
                            // full log. A tail-only slice here threw the first
                            // error away a second time.
                            println!(
                                "{}",
                                tools::clip_keeping_ends(
                                    &root,
                                    "sandbox-exec",
                                    &outcome.output,
                                    outcome.log.as_deref()
                                )
                            );
                        }
                        println!("[receipt] {}", outcome.receipt);
                        println!(
                            "exit_code={} timed_out={}",
                            outcome.exit_code, outcome.timed_out
                        );
                        // Propagate the child's status: a caller (matrix runner,
                        // wrapper script) must be able to see failure. Timeouts are
                        // never a success.
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let code = if outcome.timed_out && outcome.exit_code == 0 {
                            1
                        } else {
                            outcome.exit_code
                        };
                        std::process::exit(code as i32);
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = timeout_ms;
                        return Err(DocodeError::Safety(
                        "sandbox exec not implemented on this platform; no command was executed.".into(),
                    ));
                    }
                }
            }
        }
        Command::Outline { max_lines } => {
            let text = outline::outline(&root, max_lines)?;
            if json {
                print_json(json!({"outline": text}))?;
            } else {
                print!("{text}");
            }
        }
        Command::Memory { command } => memory_command(&root, command)?,
        Command::Pilot(args) => pilot_command(&root, args).await?,
        Command::Decisions { command } => decisions_command(&root, command)?,
        Command::Evidence { command } => evidence_command(&root, command, json)?,
        Command::Model {
            command: ModelCommand::Test(args),
        } => {
            let loaded = config::load(&root)?;
            provider::test_model(
                &root,
                &loaded.config,
                args.live,
                args.approve_context_sharing,
            )
            .await?;
        }
        Command::Tasks { mission_id } => {
            let home = storage::ensure_project_home(&root)?
                .join("missions")
                .join(&mission_id);
            let bytes = storage::read_bounded_regular(&home.join("tasks.json"), 1024 * 1024)?;
            let board = taskboard::TaskBoard::from_json(&bytes)?;
            if json {
                let value = serde_json::to_value(&board)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                print_json(json!({"mission_id": mission_id, "board": value}))?;
            } else {
                println!("Task board for mission {mission_id}:");
                for task in &board.tasks {
                    println!(
                        "- {} [{}] owner={} locks=[{}] depends_on=[{}]",
                        task.id,
                        format!("{:?}", task.status).to_lowercase(),
                        task.owner,
                        task.files_locked.join(", "),
                        task.depends_on.join(", ")
                    );
                    for acceptance in &task.acceptance {
                        println!("    acceptance: {acceptance}");
                    }
                }
                let ready: Vec<String> = board.ready_tasks().iter().map(|t| t.id.clone()).collect();
                println!(
                    "Ready now: {}",
                    if ready.is_empty() {
                        "(none)".into()
                    } else {
                        ready.join(", ")
                    }
                );
            }
        }
        Command::Contract { mission_id } => {
            let manifests = evidence::list(&root, &mission_id)?;
            let contract_manifest = manifests
                .iter()
                .find(|m| m.kind == "contract")
                .ok_or_else(|| DocodeError::Message(format!(
                    "mission {mission_id} has no stored contract; contracts are created by 'docode run'."
                )))?;
            let (_, bytes) = evidence::read(&root, &mission_id, &contract_manifest.id)?;
            let contract: crate::contract::MissionContract = serde_json::from_slice(&bytes)
                .map_err(|e| DocodeError::Message(format!("stored contract is corrupt: {e}")))?;
            if json {
                let value = serde_json::to_value(&contract)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                print_json(json!({"mission_id": mission_id, "contract": value}))?;
            } else {
                println!("Mission contract: {mission_id}");
                println!("Goal: {}", redaction::safe_terminal(&contract.goal));
                println!(
                    "Enforced: deterministically derived; patches refused outside these paths"
                );
                println!("Allowed paths ({}):", contract.allowed_paths.len());
                for p in &contract.allowed_paths {
                    println!("  - {p}");
                }
                println!("Forbidden paths: {}", contract.forbidden_paths.join(", "));
                println!("Required tests:");
                if contract.required_tests.is_empty() {
                    println!(
                        "  (none identified — the tester step found no explicit test commands)"
                    );
                }
                for t in &contract.required_tests {
                    println!("  - {}", redaction::safe_terminal(t));
                }
                println!("Rollback: {}", contract.rollback_plan);
            }
        }
        Command::Lessons { command } => lessons_command(&root, command)?,
        Command::Approvals { command } => approvals_command(&root, command, json)?,
        Command::Risk { command } => {
            let assessment = risk::score_command(&command);
            let level = format!("{:?}", assessment.risk).to_lowercase();
            let policy = match assessment.risk {
                risk::Risk::Safe | risk::Risk::Normal => "runs silently; visible in the audit log",
                risk::Risk::Reviewable => "asks once, remembers at the scope you choose",
                risk::Risk::Risky | risk::Risk::Dangerous => {
                    "always asks fresh; remembered approvals are ignored"
                }
                risk::Risk::Critical => "never auto-approved; requires explicit user action",
            };
            if json {
                print_json(json!({
                    "command": redaction::safe_terminal(&command),
                    "risk": level,
                    "level": assessment.risk as u8,
                    "reason": assessment.reason,
                    "policy": policy,
                }))?;
            } else {
                println!("Command: {}", redaction::safe_terminal(&command));
                println!("Risk: {} (level {})", level, assessment.risk as u8);
                println!("Reason: {}", assessment.reason);
                println!("Policy: {policy}.");
            }
            audit::append(
                &root,
                "risk.check",
                "succeeded",
                BTreeMap::from([
                    ("risk".into(), json!(level)),
                    ("networkUsed".into(), json!(false)),
                ]),
            )?;
        }
    }
    Ok(())
}

fn print_json(value: serde_json::Value) -> Result<()> {
    let mut value = value;
    redaction::redact_json(&mut value);
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|e| DocodeError::Message(e.to_string()))?
    );
    Ok(())
}

fn doctor(root: &Path, json: bool) -> Result<()> {
    let loaded = config::load(root)?;
    let rust_version = option_env!("RUSTC_VERSION").unwrap_or("not embedded");
    if json {
        let key_env = loaded.config.model.api_key_env.clone();
        let key_set = std::env::var(&key_env).is_ok();
        let missions = mission_store::MissionStore::open(root)?.list()?.len();
        let freeze_active = freeze::status(root)?
            .map(|state| state.frozen)
            .unwrap_or(false);
        return print_json(json!({
            "workspace": crate::tui::display_path(root),
            "config_exists": loaded.exists,
            "telemetry": "disabled",
            "provider": loaded.config.model.provider,
            "model": loaded.config.model.model,
            "provider_key_env": key_env,
            "provider_key_set": key_set,
            "missions": missions,
            "freeze_active": freeze_active,
            "sandbox_qualified": crate::sandbox::is_qualified(),
            "rust_version": rust_version,
            "min_rust_version": env!("CARGO_PKG_RUST_VERSION"),
            "cost_policy": "no_usd_cap; provider-reported usage only",
        }));
    }
    println!(
        "PASS  Workspace: {}",
        redaction::safe_terminal(&crate::tui::display_path(root))
    );
    println!(
        "{}  Config: {}",
        if loaded.exists { "PASS" } else { "WARN" },
        if loaded.exists {
            "validated docode.config.toml"
        } else {
            "missing; run docode init"
        }
    );
    println!("PASS  Telemetry: disabled by product policy");
    println!(
        "INFO  Provider: {}; model: {}",
        redaction::safe_terminal(&redaction::redact(&loaded.config.model.provider)),
        redaction::safe_terminal(&redaction::redact(&loaded.config.model.model))
    );
    let key_env = redaction::safe_terminal(&loaded.config.model.api_key_env);
    let key_set = std::env::var(&loaded.config.model.api_key_env).is_ok();
    println!(
        "{}  Provider key: {}",
        if key_set { "PASS" } else { "WARN" },
        if key_set {
            format!("{key_env} is set (value hidden)")
        } else {
            // A fresh user hits this first. Print the exact fix for the shell
            // they are in, and name the variable rather than describe it.
            format!(
                "{key_env} is not set; offline commands still work. Fix: $env:{key_env} = \"<key>\""
            )
        }
    );
    let missions = mission_store::MissionStore::open(root)?.list()?;
    println!(
        "PASS  Local mission storage: {} mission(s) load with valid checksums/project binding",
        missions.len()
    );
    match freeze::status(root)? {
        Some(state) if state.frozen => println!(
            "WARN  Emergency freeze: active ({})",
            redaction::safe_terminal(&state.reason)
        ),
        _ => println!("PASS  Emergency freeze: inactive"),
    }
    println!(
        "WARN  Sandbox: OS primitives implemented (restricted token + AppContainer + Job Object + sanitized env + OS network deny), but NOT qualified — no adversarial acceptance tests have run on a disposable runner; no untrusted command execution is available. Fix: download the docode-qualified-* CI artifact, which ships docode-qualification.json next to docode.exe"
    );
    #[cfg(unix)]
    println!(
        "INFO  Filesystem privacy: POSIX no-follow and owner-only state permissions are used where supported; this is not an OS sandbox"
    );
    #[cfg(windows)]
    println!(
        "INFO  Windows privacy: owner-only protected DACL is created and verified (owner SID readback) on every private state directory; AppContainer launch path implemented but NOT security-qualified (adversarial matrix NOT RUN)"
    );
    println!(
        "INFO  Rust compiler version: {rust_version}; required minimum: {}",
        env!("CARGO_PKG_RUST_VERSION")
    );
    println!(
        "INFO  Cost policy: no predicted cost fields, no cost threshold trigger and no cost-based auto-stop; provider-reported usage may be displayed"
    );
    println!(
        "WARN  Verification status: this binary does not embed passing CI or security evidence; inspect release artifacts before production use"
    );
    Ok(())
}

fn files_command(root: &Path, command: FilesCommand, json: bool) -> Result<()> {
    let loaded = config::load(root)?;
    match command {
        FilesCommand::List { path, no_recursive } => {
            let entries = if files::has_glob_metacharacters(&path) {
                files::expand_glob(root, &path, loaded.config.limits.max_files)?
            } else {
                files::list(root, &path, !no_recursive, loaded.config.limits.max_files)?
            };
            if json {
                let items: Vec<serde_json::Value> = entries
                    .iter()
                    .map(|entry| {
                        json!({
                            "path": entry.path,
                            "kind": entry.kind,
                            "size_bytes": entry.size_bytes,
                        })
                    })
                    .collect();
                print_json(json!({
                    "entries": items,
                    "count": entries.len(),
                    "max_files": loaded.config.limits.max_files,
                }))?;
            } else {
                for entry in &entries {
                    println!(
                        "{} {}{}",
                        if entry.kind == "directory" {
                            "DIR "
                        } else {
                            "FILE"
                        },
                        redaction::safe_terminal(&entry.path),
                        if entry.kind == "file" {
                            format!(" ({} bytes)", entry.size_bytes)
                        } else {
                            String::new()
                        }
                    );
                }
                println!(
                    "{} entries (max_files={}).",
                    entries.len(),
                    loaded.config.limits.max_files
                );
            }
            audit::append(
                root,
                "files.list",
                "succeeded",
                BTreeMap::from([(String::from("count"), json!(entries.len()))]),
            )?;
        }
        FilesCommand::Read { path } => {
            let content = files::read(root, &path, loaded.config.limits.max_read_bytes)?;
            let display = redaction::safe_terminal(&redaction::redact(&content));
            if json {
                print_json(json!({
                    "path": redaction::safe_terminal(&path),
                    "content": display,
                    "bytes": content.len(),
                }))?;
            } else {
                print!("{display}");
                if !display.ends_with('\n') {
                    println!();
                }
            }
            audit::append(
                root,
                "files.read",
                "succeeded",
                BTreeMap::from([(String::from("bytes"), json!(content.len()))]),
            )?;
        }
        FilesCommand::Search { query, path } => {
            let matches = files::search(
                root,
                &query,
                &path,
                loaded.config.limits.max_read_bytes,
                loaded.config.limits.max_files,
                loaded.config.limits.max_search_matches,
            )?;
            if json {
                let items: Vec<serde_json::Value> = matches
                    .iter()
                    .map(|item| {
                        json!({
                            "path": item.path,
                            "line": item.line,
                            "text": redaction::safe_terminal(&redaction::redact(&item.text)),
                        })
                    })
                    .collect();
                print_json(json!({"matches": items, "count": matches.len()}))?;
            } else {
                for item in &matches {
                    println!(
                        "{}:{}: {}",
                        redaction::safe_terminal(&item.path),
                        item.line,
                        redaction::safe_terminal(&redaction::redact(&item.text))
                    );
                }
                println!("{} literal match(es).", matches.len());
            }
            audit::append(
                root,
                "files.search",
                "succeeded",
                BTreeMap::from([(String::from("matches"), json!(matches.len()))]),
            )?;
        }
    }
    Ok(())
}

fn mission_command(root: &Path, command: MissionCommand, json: bool) -> Result<()> {
    let store = mission_store::MissionStore::open(root)?;
    match command {
        MissionCommand::List => {
            let missions = store.list()?;
            if json {
                let items: Vec<serde_json::Value> = missions
                    .iter()
                    .map(|mission| {
                        json!({
                            "id": mission.id,
                            "status": format!("{:?}", mission.status),
                            "objective": redaction::safe_terminal(&mission.objective),
                            "evidence_count": mission.evidence_ids.len(),
                        })
                    })
                    .collect();
                print_json(json!({"missions": items, "count": missions.len()}))?;
            } else {
                println!("{} mission(s)", missions.len());
                for mission in missions {
                    println!(
                        "{}\t{:?}\t{}\t{} evidence",
                        mission.id,
                        mission.status,
                        redaction::safe_terminal(&mission.objective),
                        mission.evidence_ids.len()
                    );
                }
            }
        }
        MissionCommand::Show { id } => {
            let mission = store.get(&id)?;
            let mut output =
                serde_json::to_value(mission).map_err(|e| DocodeError::Message(e.to_string()))?;
            redaction::redact_json(&mut output);
            if json {
                print_json(json!({"mission": output}))?;
                return Ok(());
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&output)
                    .map_err(|e| DocodeError::Message(e.to_string()))?
            );
            let evidence = evidence::list(root, &id)?;
            println!(
                "Integrity-checked local evidence manifests: {} (hashes verified on read; content is not proof of correctness)",
                evidence.len()
            );
            println!("{}", workflow::usage_summary(root, &id)?);
            // Workspace mutation journal (code-over-API ledger), if any.
            if let Ok(journal) = crate::workspace::MutationJournal::for_mission(root, &id)
                && let Ok(mutations) = journal.read_all()
                && !mutations.is_empty()
            {
                println!(
                    "Workspace mutation journal: {} recorded mutation(s), each with before/after hashes and checkpoint binding:",
                    mutations.len()
                );
                for mutation in &mutations {
                    println!(
                        "  {} [{}] {} by {} reversible={} checkpoint={}",
                        mutation.mutation_id,
                        redaction::safe_terminal(&mutation.kind),
                        redaction::safe_terminal(&mutation.path),
                        redaction::safe_terminal(&mutation.agent),
                        mutation.reversible,
                        redaction::safe_terminal(&mutation.checkpoint)
                    );
                }
            }
        }
        MissionCommand::Messages { id } => {
            let messages = message_store::list(root, &id)?;
            if json {
                let value = serde_json::to_value(&messages)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                print_json(json!({"mission_id": id, "messages": value}))?;
                return Ok(());
            }
            println!(
                "{} recorded AgentMessage(s); transcript hash chain passed. These are recorded model messages, not fact verification.",
                messages.len()
            );
            for message in messages {
                println!(
                    "\n[{}] role={} provider={} model={} evidence={}",
                    message.created_at,
                    redaction::safe_terminal(&message.role),
                    message
                        .provider
                        .as_deref()
                        .map(redaction::safe_terminal)
                        .unwrap_or_else(|| "unknown".into()),
                    message
                        .model
                        .as_deref()
                        .map(redaction::safe_terminal)
                        .unwrap_or_else(|| "unknown".into()),
                    message.evidence_ids.join(",")
                );
                println!(
                    "{}",
                    redaction::safe_terminal(&redaction::redact(&message.content))
                );
            }
        }
    }
    Ok(())
}

fn memory_command(root: &Path, command: MemoryCommand) -> Result<()> {
    match command {
        MemoryCommand::Open => {
            let project_root = std::fs::canonicalize(root).map_err(|e| error::io_error(root, e))?;
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .ok_or_else(|| {
                    DocodeError::Config("could not resolve user home directory.".into())
                })?;
            println!(
                "Project memory vault: {}",
                project_root.join(".docode/memory/project").display()
            );
            println!(
                "Global memory vault: {}",
                home.join(".docode/memory/global").display()
            );
            println!(
                "Paths only; no external application was launched and no memory was uploaded."
            );
        }
        MemoryCommand::Propose {
            note_type,
            title,
            problem,
            decision,
            reason,
            evidence,
            rejected,
            limitations,
            confidence,
            scope,
            confirm,
        } => {
            let preview = format!(
                "MEMORY PROPOSAL — {} ({} scope)\nTitle: {}\nProblem: {}\nDecision: {}\nReason: {}\nEvidence: {}\nRejected options: {}\nLimitations: {}\nConfidence: {:.2}\n",
                note_type,
                scope,
                title,
                problem,
                decision,
                reason,
                if evidence.is_empty() {
                    "none".to_owned()
                } else {
                    evidence.join("; ")
                },
                if rejected.is_empty() {
                    "none".to_owned()
                } else {
                    rejected.join("; ")
                },
                if limitations.is_empty() {
                    "none".to_owned()
                } else {
                    limitations.join("; ")
                },
                confidence
            );
            println!("{}", redaction::safe_terminal(&redaction::redact(&preview)));
            if !confirm {
                println!(
                    "Not saved. Review the proposal, then repeat with --confirm to persist it."
                );
                return Ok(());
            }
            let note = memory::save(
                root,
                &note_type,
                &title,
                &problem,
                &decision,
                &reason,
                rejected,
                limitations,
                evidence,
                confidence,
                &scope,
                true,
            )?;
            println!(
                "Saved reviewed memory proposal {} to {} scope.",
                note.id, note.scope
            );
        }
        MemoryCommand::List { scope } => {
            for note in memory::list(root, &scope)? {
                println!(
                    "{}\t{}\t{}\t{}\tconfidence={:.2}",
                    note.id,
                    note.scope,
                    note.note_type,
                    redaction::safe_terminal(&note.title),
                    note.confidence
                );
            }
        }
        MemoryCommand::Search { query, scope } => {
            let entries = memory::search(root, &query, &scope)?;
            for note in &entries {
                println!(
                    "{}\t{}\t{}\t{}",
                    note.id,
                    note.scope,
                    note.note_type,
                    redaction::safe_terminal(&note.title)
                );
            }
            println!("{} result(s). Search is local only.", entries.len());
        }
        MemoryCommand::Show { id } => {
            let note = memory::show(root, &id)?;
            let rendered = memory::render_markdown(&note)?;
            print!("{}", redaction::safe_terminal(&rendered));
        }
        MemoryCommand::Save {
            note_type,
            title,
            problem,
            decision,
            reason,
            evidence,
            rejected,
            limitations,
            confidence,
            scope,
            confirm,
        } => {
            let note = memory::save(
                root,
                &note_type,
                &title,
                &problem,
                &decision,
                &reason,
                rejected,
                limitations,
                evidence,
                confidence,
                &scope,
                confirm,
            )?;
            println!(
                "Saved user-confirmed memory {} to {} scope. Never stored unconfirmed model thoughts.",
                note.id, note.scope
            );
        }
        MemoryCommand::Edit { id } => {
            let note = memory::edit(root, &id)?;
            println!("Edited and reindexed memory {}.", note.id);
        }
        MemoryCommand::Remove { id, approve } => {
            memory::remove(root, &id, approve)?;
            println!("Memory {id} deleted locally after approval.");
        }
        MemoryCommand::Verify { id } => {
            let note = memory::verify(root, &id)?;
            println!(
                "Memory {} marked verified at {}. This records your review; it does not independently verify factual claims.",
                note.id,
                note.last_verified_at.unwrap_or_default()
            );
        }
        MemoryCommand::Reindex { scope } => {
            println!("Reindexed {} note(s).", memory::reindex(root, &scope)?)
        }
        MemoryCommand::Export { path, scope } => println!(
            "Exported {} note(s) to {}.",
            memory::export(root, &path, &scope)?,
            redaction::safe_terminal(&path.display().to_string())
        ),
        MemoryCommand::Import { path, confirm } => println!(
            "Imported {} user-confirmed note(s).",
            memory::import(root, &path, confirm)?
        ),
        MemoryCommand::Reset { scope, confirm } => println!(
            "Deleted {} note(s) after explicit confirmation.",
            memory::reset(root, &scope, confirm)?
        ),
    }
    Ok(())
}

fn decisions_command(root: &Path, command: DecisionHistoryCommand) -> Result<()> {
    match command {
        DecisionHistoryCommand::List => {
            let records = decision_arena::list(root)?;
            println!("{} Decision Arena record(s)", records.len());
            for record in records {
                println!(
                    "{}\t{}\t{}\t{}",
                    record.id,
                    record.created_at,
                    if record.live_model_used {
                        "model-assisted"
                    } else {
                        "offline"
                    },
                    redaction::safe_terminal(&record.decision)
                );
            }
        }
        DecisionHistoryCommand::Show { id } => {
            let record = decision_arena::get(root, &id)?;
            let mut output =
                serde_json::to_value(record).map_err(|e| DocodeError::Message(e.to_string()))?;
            redaction::redact_json(&mut output);
            println!(
                "{}",
                serde_json::to_string_pretty(&output)
                    .map_err(|e| DocodeError::Message(e.to_string()))?
            );
        }
    }
    Ok(())
}

fn approvals_command(root: &Path, command: Option<ApprovalsCommand>, json: bool) -> Result<()> {
    let home = storage::ensure_project_home(root)?;
    let path = home.join("approvals.json");
    let load = || -> Result<risk::ApprovalMemory> {
        if path.exists() {
            risk::ApprovalMemory::from_json(&storage::read_bounded_regular(&path, 1024 * 1024)?)
        } else {
            Ok(risk::ApprovalMemory::default())
        }
    };
    match command.unwrap_or(ApprovalsCommand::Show) {
        ApprovalsCommand::Show => {
            let memory = load()?;
            let summary = risk::summarize(&memory.records);
            if json {
                let records = serde_json::to_value(&memory.records)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                let summary = serde_json::to_value(&summary)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                print_json(json!({"records": records, "summary": summary}))?;
            } else if summary.is_empty() {
                println!(
                    "No remembered approvals. Risky actions always ask; reviewable actions remember at the scope you chose."
                );
            } else {
                println!("Remembered approvals:");
                for (action, count) in &summary {
                    println!("  - {action}: {count} record(s)");
                }
                println!(
                    "Dangerous and critical actions are never remembered and always ask fresh."
                );
            }
        }
        ApprovalsCommand::Allow { action } => {
            let mut memory = load()?;
            memory.remember(&action, risk::ApprovalScope::Project, None)?;
            storage::write_atomic(&path, &memory.to_json()?, true)?;
            audit::append(
                root,
                "approval.remembered",
                "succeeded",
                BTreeMap::from([
                    ("action".into(), json!(action)),
                    ("scope".into(), json!("project")),
                ]),
            )?;
            if json {
                print_json(json!({"action": action, "scope": "project", "remembered": true}))?;
            } else {
                println!(
                    "Approved for this project: '{action}' will not ask again. Reviewable actions remember; dangerous ones always ask fresh. Forget it with `docode approvals remove {action}`."
                );
            }
        }
        ApprovalsCommand::Remove { action } => {
            let mut memory = load()?;
            risk::ApprovalMemory::remove(&action, &mut memory.records);
            storage::write_atomic(&path, &memory.to_json()?, true)?;
            audit::append(
                root,
                "approval.forgotten",
                "succeeded",
                BTreeMap::from([("action".into(), json!(action))]),
            )?;
            if json {
                print_json(json!({"action": action, "remembered": false}))?;
            } else {
                println!("All remembered approvals for '{action}' were forgotten in this project.");
            }
        }
    }
    Ok(())
}

fn lessons_command(root: &Path, command: LessonsCommand) -> Result<()> {
    match command {
        LessonsCommand::Propose {
            mission_id,
            title,
            lesson,
            keywords,
            scope,
        } => {
            let record =
                compounding::propose_lesson(root, &scope, &title, &lesson, &mission_id, &keywords)?;
            audit::append(
                root,
                "lesson.proposed",
                "succeeded",
                BTreeMap::from([
                    ("lessonId".into(), json!(record.id)),
                    ("scope".into(), json!(scope)),
                    ("sourceMission".into(), json!(mission_id)),
                ]),
            )?;
            println!(
                "Lesson proposed: {}\nStatus: proposed (nothing is saved to playbooks until you approve)\nReview with: docode lessons list --scope {scope}\nApprove with: docode lessons approve {} --scope {scope}",
                record.id, record.id
            );
        }
        LessonsCommand::List { scope } => {
            let lessons = compounding::list_lessons(root, &scope)?;
            if lessons.is_empty() {
                println!(
                    "No lessons in the {scope} store yet. Propose one after completing a mission."
                );
            }
            for lesson in &lessons {
                println!(
                    "{} [{}] {}\n    {}",
                    lesson.id,
                    format!("{:?}", lesson.status).to_lowercase(),
                    redaction::safe_terminal(&lesson.title),
                    redaction::safe_terminal(&lesson.lesson)
                );
            }
        }
        LessonsCommand::Approve { id, scope } => {
            let lesson = compounding::approve_lesson(root, &scope, &id)?;
            audit::append(
                root,
                "lesson.approved",
                "succeeded",
                BTreeMap::from([
                    ("lessonId".into(), json!(id)),
                    ("scope".into(), json!(scope)),
                ]),
            )?;
            println!(
                "Lesson approved and saved as playbook {}.md in the {scope} memory vault. Future missions matching its keywords will be briefed with it.",
                lesson.id
            );
        }
        LessonsCommand::Reject { id, scope } => {
            compounding::reject_lesson(root, &scope, &id)?;
            println!(
                "Lesson {id} rejected. It stays in the store marked rejected and never becomes a playbook."
            );
        }
        LessonsCommand::Archive { id, scope } => {
            compounding::archive_lesson(root, &scope, &id)?;
            println!("Lesson {id} archived (cold tier). The active playbook was removed.");
        }
    }
    Ok(())
}

fn evidence_command(root: &Path, command: EvidenceCommand, json: bool) -> Result<()> {
    match command {
        EvidenceCommand::List { mission_id } => {
            let entries = evidence::list(root, &mission_id)?;
            if json {
                let value = serde_json::to_value(&entries)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                print_json(
                    json!({"mission_id": mission_id, "records": value, "count": entries.len()}),
                )?;
                return Ok(());
            }
            println!(
                "{} evidence record(s) for mission {}",
                entries.len(),
                mission_id
            );
            for item in entries {
                println!(
                    "{}\t{}\t{}\t{} bytes\tverified={}\tredacted={}\tsha256={}",
                    item.id,
                    redaction::safe_terminal(&item.kind),
                    redaction::safe_terminal(&item.media_type),
                    item.byte_length,
                    item.verified,
                    item.redacted,
                    item.sha256
                );
            }
        }
        EvidenceCommand::Show { mission_id, id } => {
            let (manifest, bytes) = evidence::read(root, &mission_id, &id)?;
            if json {
                let content = match String::from_utf8(bytes) {
                    Ok(text) => Some(redaction::safe_terminal(&redaction::redact(&text))),
                    Err(_) => None,
                };
                let manifest_value = serde_json::to_value(&manifest)
                    .map_err(|e| DocodeError::Message(e.to_string()))?;
                print_json(json!({
                    "manifest": manifest_value,
                    "integrity": "PASS",
                    "content": content,
                }))?;
                return Ok(());
            }
            println!(
                "Evidence: {}\nMission: {}\nKind: {}\nProducer: {}\nSHA-256: {}\nBytes: {}\nIntegrity: PASS (hash/length verified; truth not established)\nRedacted on write: {}",
                manifest.id,
                manifest.mission_id,
                redaction::safe_terminal(&manifest.kind),
                redaction::safe_terminal(&manifest.produced_by),
                manifest.sha256,
                manifest.byte_length,
                manifest.redacted
            );
            match String::from_utf8(bytes) {
                Ok(text) => {
                    println!(
                        "\nCONTENT (credential-like values masked; source text remains untrusted):"
                    );
                    print!("{}", redaction::safe_terminal(&redaction::redact(&text)));
                    if !text.ends_with('\n') {
                        println!();
                    }
                }
                Err(_) => println!(
                    "\nBinary evidence verified and retained; content is not rendered to the terminal."
                ),
            }
        }
    }
    Ok(())
}

async fn pilot_command(root: &Path, args: DecisionArgs) -> Result<()> {
    if !["low", "medium", "high"].contains(&args.risk.as_str())
        || !["low", "medium", "high"].contains(&args.uncertainty.as_str())
    {
        return Err(DocodeError::Message(
            "--risk and --uncertainty must be low, medium, or high.".into(),
        ));
    }
    decision_arena::validate_decision(&args.decision, &args.options)?;
    let signals = decision_arena::DecisionSignals {
        explicit_request: true,
        comparison_requested: !args.options.is_empty(),
        risk: args.risk,
        prior_failures: args.prior_failures,
        architecture_alternatives: args.architecture_options.max(args.options.len() as u32),
        security_sensitive: args.security,
        privacy_sensitive: args.privacy,
        financial_impact: args.financial,
        production_impact: args.production,
        strategic_importance: args.strategic,
        uncertainty: args.uncertainty,
    };
    let trigger = decision_arena::trigger(&signals);
    if args.live {
        let cfg = config::load(root)?.config;
        if !args.approve_context_sharing {
            return Err(DocodeError::Safety(
                "live Decision Arena requires --approve-context-sharing. No prompt was sent."
                    .into(),
            ));
        }
        let record = decision_arena::live_brief(
            root,
            &cfg,
            &args.decision,
            &args.options,
            &trigger,
            true,
            true,
        )
        .await?;
        println!(
            "Decision record: {}\nProvider: {}; model: {}\nNo repository or memory was attached.\n\n{}",
            record.id,
            record.provider.as_deref().unwrap_or("unknown"),
            record.model.as_deref().unwrap_or("unknown"),
            redaction::safe_terminal(&redaction::redact(&record.response))
        );
    } else {
        let text = decision_arena::offline_brief(&args.decision, &args.options, &trigger);
        let record = decision_arena::save_offline(
            root,
            &args.decision,
            &args.options,
            trigger,
            text.clone(),
        )?;
        println!(
            "Saved offline Decision Arena record: {}\n{}",
            record.id, text
        );
        println!(
            "No model call, web research, repository context, memory, option ranking, or predicted USD cost was used."
        );
    }
    Ok(())
}
