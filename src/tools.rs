//! P1 typed tool registry — the model proposes, typed code enforces.
//!
//! Every model-proposed tool call is validated against strict, hand-checked
//! schemas before anything executes. `process.run` and any unknown tool are
//! policy-denied here and always; read tools share the same bounded,
//! redacting floor as the rest of the CLI. Nothing in this module runs a
//! shell or a build. Tool output is untrusted data, bounded and redacted.

use crate::{
    error::{DocodeError, Result},
    files, redaction, testlock,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

/// Hard cap on what a tool may return into the model prompt, in bytes.
pub const MAX_TOOL_OUTPUT_BYTES: usize = 32 * 1024;

/// Keep both ends of a long tool output. The first compiler error is usually the
/// cause and the last lines are the summary; keeping only one end threw the
/// other away, so a failing build could hide its own root cause from the model.
/// `saved` names a log the caller already streamed, so nothing new is written.
pub(crate) fn clip_keeping_ends(
    root: &Path,
    name: &str,
    text: &str,
    saved: Option<&str>,
) -> String {
    if text.len() <= MAX_TOOL_OUTPUT_BYTES {
        return text.to_owned();
    }
    let head_end = boundary_before(text, MAX_TOOL_OUTPUT_BYTES / 4);
    let tail_start = boundary_after(text, text.len() - (MAX_TOOL_OUTPUT_BYTES - head_end));
    let saved = match saved {
        Some(relative) => format!("; full output: {relative}"),
        None => match save_full_output(root, name, text) {
            Some(relative) => format!("; full output: {relative}"),
            None => String::new(),
        },
    };
    format!(
        "{}\n[... {} bytes elided{} ...]\n{}",
        &text[..head_end],
        tail_start - head_end,
        saved,
        &text[tail_start..]
    )
}

/// A cap must never split a UTF-8 character: the replacement glyph that would
/// produce is a silent corruption in the prompt.
fn boundary_before(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// FNV-1a low byte: a stable 2-hex-digit anchor for one line. It only tells a
/// model "this is the line you read"; the file on disk is never changed.
pub(crate) fn line_anchor(line: &str) -> String {
    format!("{:02x}", line_hash(line))
}

fn line_hash(line: &str) -> u8 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in line.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    (hash & 0xff) as u8
}

/// Render a read as `line:2hex | content` so the model can cite a line by its
/// number and hash instead of counting newlines.
fn annotate_read(text: &str) -> String {
    annotate_read_from(text, 1)
}

fn annotate_read_from(text: &str, start_line: usize) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 16);
    for (index, line) in text.lines().enumerate() {
        let line_no = start_line + index;
        out.push_str(&format!("{}:{:02x} | {}\n", line_no, line_hash(line), line));
    }
    out
}

/// Fast compiler/type-check command for the project at `root`, or None.
pub(crate) fn detect_check_command(root: &Path) -> Option<Vec<String>> {
    if root.join("Cargo.toml").is_file() {
        return Some(vec![
            "cargo".into(),
            "check".into(),
            "--message-format=short".into(),
        ]);
    }
    if root.join("tsconfig.json").is_file() {
        return Some(vec!["tsc".into(), "--noEmit".into()]);
    }
    if root.join("go.mod").is_file() {
        return Some(vec!["go".into(), "vet".into(), "./...".into()]);
    }
    if root.join("pyproject.toml").is_file() || root.join("setup.py").is_file() {
        return Some(vec![
            "python".into(),
            "-m".into(),
            "compileall".into(),
            "-q".into(),
            ".".into(),
        ]);
    }
    None
}

/// Reverse of `annotate_read`. Strips `line:2hex | ` prefixes only when every
/// non-empty line carries one, so a model that copies read output into a patch
/// or write still matches the raw file; mixed or plain text is returned as-is.
pub(crate) fn strip_read_anchors(text: &str) -> String {
    fn anchor_len(line: &str) -> Option<usize> {
        let (number, rest) = line.split_once(':')?;
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (hash, rest) = rest.split_once(" | ")?;
        if hash.len() != 2 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let _ = rest;
        Some(line.len() - rest.len())
    }
    let lines: Vec<&str> = text.lines().collect();
    let non_empty: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !line.is_empty())
        .collect();
    if non_empty.is_empty() || !non_empty.iter().all(|line| anchor_len(line).is_some()) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for line in &lines {
        match anchor_len(line) {
            Some(prefix) => out.push_str(&line[prefix..]),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    if !text.ends_with('\n') {
        out.pop();
    }
    out
}

fn boundary_after(text: &str, mut index: usize) -> usize {
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// The elided middle stays readable to whoever debugs the run later, and
/// `.docode` is already skipped by the workspace scan so this cannot be mistaken
/// for project content or re-read by the agent.
fn save_full_output(root: &Path, name: &str, text: &str) -> Option<String> {
    let directory = root.join(".docode").join("tool-output");
    fs::create_dir_all(&directory).ok()?;
    let file = directory.join(format!(
        "{}-{}.log",
        name.replace('.', "-"),
        uuid::Uuid::new_v4()
    ));
    fs::write(&file, text).ok()?;
    Some(format!(
        ".docode/tool-output/{}",
        file.file_name()?.to_string_lossy()
    ))
}

/// Hard cap on a single `workspace.write` body, in bytes.
pub const MAX_WRITE_BYTES: usize = 1_048_576;

/// Files this process has read or written. A write, delete or rename of an
/// existing path requires its entry, so the agent cannot destroy content it
/// never looked at.
///
/// shortcut: the ledger is per process, not per mission, so a file read in an
/// earlier mission of the same session counts as seen. Tighten when mutations
/// move into a mission-scoped context.
fn seen_paths() -> &'static Mutex<BTreeSet<PathBuf>> {
    static SEEN: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(BTreeSet::new()))
}

fn lock_seen() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    seen_paths().lock().unwrap_or_else(|e| e.into_inner())
}

fn mark_seen(path: &Path) {
    lock_seen().insert(path.to_path_buf());
}

fn was_seen(path: &Path) -> bool {
    lock_seen().contains(path)
}

fn forget_seen(path: &Path) {
    lock_seen().remove(path);
}

fn sha256_hex(bytes: &[u8]) -> String {
    crate::storage::sha256(bytes)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolResult {
    pub tool: String,
    pub ok: bool,
    pub output: String,
    pub error_code: Option<String>,
    pub bytes: usize,
    pub duration_ms: u64,
}

impl ToolResult {
    fn ok(tool: &str, output: String, started: std::time::Instant) -> Self {
        Self {
            tool: tool.to_owned(),
            ok: true,
            output,
            error_code: None,
            bytes: 0,
            duration_ms: started.elapsed().as_millis() as u64,
        }
    }
    fn err(tool: &str, code: &str, message: String, started: std::time::Instant) -> Self {
        Self {
            tool: tool.to_owned(),
            ok: false,
            output: message,
            error_code: Some(code.to_owned()),
            bytes: 0,
            duration_ms: started.elapsed().as_millis() as u64,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolPolicy {
    /// Safe local read; may execute after schema validation.
    Execute,
    /// Never execute in any configuration of this build.
    Deny,
}

/// Policy table. Process execution needs either a qualified sandbox driver or
/// the explicit per-run opt-in, so an unqualified build stays fail-closed.
pub fn tool_policy(name: &str) -> ToolPolicy {
    tool_policy_with(name, crate::sandbox::exec_enabled())
}

/// Pure form of [`tool_policy`]: no globals, so the decision is testable
/// without changing process-wide state that other tests share.
pub fn tool_policy_with(name: &str, exec_enabled: bool) -> ToolPolicy {
    match name {
        "workspace.list" | "workspace.read" | "workspace.search" | "load_skill" => {
            ToolPolicy::Execute
        }
        // Mutations are policy-allowed, but `execute` also requires
        // `allow_writes` (off by default) before it touches the disk.
        "workspace.write" | "workspace.delete" | "workspace.rename" => ToolPolicy::Execute,
        "process.run" if exec_enabled => ToolPolicy::Execute,
        "workspace.check" if exec_enabled => ToolPolicy::Execute,
        _ => ToolPolicy::Deny,
    }
}

/// Validate a proposed tool call against the tool's strict schema.
/// Unknown tools and wrong argument types are rejected BEFORE any side effect.
pub fn validate_tool_call(name: &str, args: &Value) -> Result<Value> {
    let obj = args.as_object().ok_or_else(|| {
        DocodeError::Message(format!("tool '{name}' arguments must be a JSON object"))
    })?;
    let value = match name {
        "workspace.list" => {
            let path = opt_rel_path(obj, "path")?.unwrap_or_else(|| ".".to_owned());
            let recursive = opt_bool(obj, "recursive")?.unwrap_or(true);
            let max_files = opt_bounded_u64(obj, "max_files", 200, 10_000)?;
            serde_json::json!({"path": path, "recursive": recursive, "max_files": max_files})
        }
        "workspace.read" => {
            let path = req_rel_path(obj, "path")?;
            let mut out = serde_json::json!({"path": path});
            if let Some(value) = obj.get("symbol") {
                let text = value.as_str().ok_or_else(|| {
                    DocodeError::Message("tool 'workspace.read' symbol must be a string".into())
                })?;
                let text = text.trim();
                if text.is_empty()
                    || text.len() > 128
                    || !text
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == ':')
                {
                    return Err(DocodeError::Message(
                        "tool 'workspace.read' symbol must be 1..128 characters of [A-Za-z0-9_:]."
                            .into(),
                    ));
                }
                out["symbol"] = serde_json::json!(text);
            }
            out
        }
        "workspace.check" => serde_json::json!({}),
        "load_skill" => {
            let name = req_string(obj, "name", 128)?;
            serde_json::json!({"name": name})
        }
        "workspace.search" => {
            let query = req_string(obj, "query", 500)?;
            if query.trim().is_empty() {
                return Err(DocodeError::Message(
                    "tool 'workspace.search' query must not be empty.".into(),
                ));
            }
            let path = opt_rel_path(obj, "path")?.unwrap_or_else(|| ".".to_owned());
            let max_matches = opt_bounded_u64(obj, "max_matches", 50, 1_000)?;
            serde_json::json!({"query": query, "path": path, "max_matches": max_matches})
        }
        "process.run" => {
            let argv_value = obj.get("argv").ok_or_else(|| {
                DocodeError::Message(
                    "tool 'process.run' requires 'argv' (array of strings).".into(),
                )
            })?;
            let argv = argv_value.as_array().ok_or_else(|| {
                DocodeError::Message("tool 'process.run' argv must be an array of strings.".into())
            })?;
            if argv.is_empty() || argv.len() > 128 {
                return Err(DocodeError::Message(
                    "tool 'process.run' argv must be 1..=128 items.".into(),
                ));
            }
            let argv: Vec<String> = argv
                .iter()
                .map(|entry| {
                    entry.as_str().map(str::to_owned).ok_or_else(|| {
                        DocodeError::Message(
                            "tool 'process.run' argv items must be strings.".into(),
                        )
                    })
                })
                .collect::<Result<_>>()?;
            for item in &argv {
                if item.is_empty() || item.len() > 4_096 {
                    return Err(DocodeError::Message(
                        "tool 'process.run' argv items must be 1..=4096 bytes.".into(),
                    ));
                }
            }
            let cwd = opt_rel_path(obj, "cwd")?.unwrap_or_else(|| ".".to_owned());
            serde_json::json!({"argv": argv, "cwd": cwd})
        }
        "workspace.write" => {
            let path = req_rel_path(obj, "path")?;
            let content = req_text(obj, "content", MAX_WRITE_BYTES)?;
            serde_json::json!({"path": path, "content": content})
        }
        "workspace.delete" => {
            let path = req_rel_path(obj, "path")?;
            serde_json::json!({"path": path})
        }
        "workspace.rename" => {
            let path = req_rel_path(obj, "path")?;
            let new_path = req_rel_path(obj, "new_path")?;
            serde_json::json!({"path": path, "new_path": new_path})
        }
        other => {
            return Err(DocodeError::Message(format!(
                "unknown tool '{other}'; available tools: workspace.list, workspace.read, workspace.search, workspace.write, workspace.delete, workspace.rename, and process.run only when the sandbox is qualified."
            )));
        }
    };
    Ok(value)
}

/// Execute validated, policy-granted calls and return results in the same
/// order as the calls. Independent read-only calls may run on separate
/// threads (bounded by `parallel`); anything that touches a process stays
/// serial because ordering is part of its meaning.
pub fn execute_batch(
    root: &Path,
    calls: &[(String, Value)],
    parallel: usize,
    max_read_bytes: u64,
    allow_writes: bool,
    unlock_tests: Option<&str>,
    mutation: Option<&MutationContext>,
) -> Vec<ToolResult> {
    let read_only = is_read_only_tool;
    if parallel <= 1 || calls.len() < 2 || !calls.iter().all(|(name, _)| read_only(name)) {
        return calls
            .iter()
            .map(|(name, args)| {
                execute_with(
                    root,
                    name,
                    args,
                    max_read_bytes,
                    allow_writes,
                    unlock_tests,
                    mutation,
                )
            })
            .collect();
    }
    let mut out = Vec::with_capacity(calls.len());
    for chunk in calls.chunks(parallel) {
        let results = std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(name, args)| {
                    let (name, args) = (name.clone(), args.clone());
                    scope.spawn(move || {
                        execute_with(
                            root,
                            &name,
                            &args,
                            max_read_bytes,
                            allow_writes,
                            unlock_tests,
                            mutation,
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle.join().unwrap_or_else(|_| {
                        ToolResult::err(
                            "unknown",
                            "tool_thread_panicked",
                            "a read-only tool thread panicked; the call was not executed.".into(),
                            std::time::Instant::now(),
                        )
                    })
                })
                .collect::<Vec<_>>()
        });
        out.extend(results);
    }
    out
}

/// True only for tools with no side effect. Anything else - including every
/// mutation and any process call - takes the serial path, because ordering is
/// part of its meaning.
pub fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        "workspace.list" | "workspace.read" | "workspace.search" | "load_skill"
    )
}

/// Execute a validated, policy-granted tool call. Denied tools never reach here.
/// Test-only locked convenience wrapper; the product calls `execute_with`.
#[cfg(test)]
pub fn execute(
    root: &Path,
    name: &str,
    args: &Value,
    _max_read_bytes: u64,
    allow_writes: bool,
) -> ToolResult {
    execute_with(root, name, args, _max_read_bytes, allow_writes, None, None)
}

pub fn execute_with(
    root: &Path,
    name: &str,
    args: &Value,
    max_read_bytes: u64,
    allow_writes: bool,
    unlock_tests: Option<&str>,
    mutation: Option<&MutationContext>,
) -> ToolResult {
    let started = std::time::Instant::now();
    if tool_policy(name) != ToolPolicy::Execute {
        return ToolResult::err(
            name,
            "policy_denied",
            format!(
                "tool '{name}' is denied by policy in this build (no execution driver qualified)."
            ),
            started,
        );
    }
    let mut saved_log: Option<String> = None;
    let result: Result<String> = match name {
        "workspace.list" => {
            let path = args["path"].as_str().unwrap_or(".");
            let recursive = args["recursive"].as_bool().unwrap_or(true);
            let max_files = args["max_files"].as_u64().unwrap_or(200) as usize;
            let listed = if files::has_glob_metacharacters(path) {
                files::expand_glob(root, path, max_files)
            } else {
                files::list(root, path, recursive, max_files)
            };
            listed.map(|entries| {
                entries
                    .iter()
                    .map(|entry| format!("{} {} {}B", entry.path, entry.kind, entry.size_bytes))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        }
        "workspace.read" => {
            let path = args["path"].as_str().unwrap_or("");
            let symbol = args.get("symbol").and_then(Value::as_str);
            files::read(root, path, max_read_bytes)
                .and_then(|text| match symbol {
                    None => Ok(annotate_read(&text)),
                    Some(symbol) => {
                        let ext = path.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
                        if let Some((start, end)) =
                            crate::outline::symbol_span(&text, ext, symbol)
                        {
                            let slice = text
                                .lines()
                                .skip(start - 1)
                                .take(end - start + 1)
                                .collect::<Vec<_>>()
                                .join("\n");
                            Ok(format!(
                                "{path} (symbol {symbol}, lines {start}..{end})\n{}",
                                annotate_read_from(&slice, start)
                            ))
                        } else {
                            Err(crate::error::DocodeError::Message(format!(
                                "symbol '{symbol}' not found in '{path}'; search or read the whole file."
                            )))
                        }
                    }
                })
                .inspect(|_| {
                    if let Ok(resolved) = files::resolve_workspace_file(root, path) {
                        mark_seen(&resolved);
                    }
                })
        }
        "workspace.check" => {
            let Some(argv) = detect_check_command(root) else {
                return ToolResult::err(
                    name,
                    "no_check_command",
                    "no recognised project manifest found for workspace.check (Cargo.toml, tsconfig.json, go.mod, pyproject.toml).".into(),
                    started,
                );
            };
            match crate::sandbox::run_in_project(root, &argv, 120_000) {
                Ok(outcome) => {
                    saved_log = outcome.log.clone();
                    if !outcome.output.is_empty() {
                        Ok(format!("{}\n[receipt] {}", outcome.output, outcome.receipt))
                    } else {
                        Ok(format!("[receipt] {}", outcome.receipt))
                    }
                }
                Err(error) => Err(error),
            }
        }
        "load_skill" => crate::skills::load(root, args["name"].as_str().unwrap_or("")),
        "workspace.search" => files::search(
            root,
            args["query"].as_str().unwrap_or(""),
            args["path"].as_str().unwrap_or("."),
            1_048_576,
            5_000,
            args["max_matches"].as_u64().unwrap_or(50) as usize,
        )
        .map(|matches| {
            matches
                .iter()
                .map(|m| format!("{}:{}: {}", m.path, m.line, m.text.trim()))
                .collect::<Vec<_>>()
                .join("\n")
        }),
        "workspace.write" | "workspace.delete" | "workspace.rename" => {
            if !allow_writes {
                return ToolResult::err(
                    name,
                    "writes_disabled",
                    format!(
                        "tool '{name}' is disabled: this run did not pass --allow-writes, so no file is changed outside the patch review path."
                    ),
                    started,
                );
            }
            match name {
                "workspace.write" => write_tool(
                    root,
                    args["path"].as_str().unwrap_or(""),
                    &strip_read_anchors(args["content"].as_str().unwrap_or("")),
                    unlock_tests,
                    mutation,
                ),
                "workspace.delete" => delete_tool(
                    root,
                    args["path"].as_str().unwrap_or(""),
                    unlock_tests,
                    mutation,
                ),
                _ => rename_tool(
                    root,
                    args["path"].as_str().unwrap_or(""),
                    args["new_path"].as_str().unwrap_or(""),
                    unlock_tests,
                    mutation,
                ),
            }
        }
        "process.run" => {
            let argv_value = args.get("argv").cloned().unwrap_or(Value::Array(vec![]));
            let argv: Vec<String> = match argv_value.as_array() {
                Some(items) => {
                    let mut out = Vec::with_capacity(items.len());
                    for entry in items {
                        match entry.as_str() {
                            Some(s) => out.push(s.to_owned()),
                            None => {
                                return ToolResult::err(
                                    name,
                                    "tool_error",
                                    "tool 'process.run' argv items must be strings.".into(),
                                    started,
                                );
                            }
                        }
                    }
                    out
                }
                None => {
                    return ToolResult::err(
                        name,
                        "tool_error",
                        "tool 'process.run' argv must be an array of strings.".into(),
                        started,
                    );
                }
            };
            let cwd = args.get("cwd").and_then(Value::as_str).unwrap_or(".");
            let declared_test = crate::config::load(root)
                .map(|loaded| loaded.config.tests.command)
                .unwrap_or_default();
            match crate::risk::evaluate_invocation(&argv, cwd, &declared_test) {
                crate::risk::InvocationDecision::Allow(_) => {
                    match crate::sandbox::run_in_project_in(root, &argv, 300_000, cwd) {
                        Ok(outcome) => {
                            // The driver streamed the untruncated output before the run
                            // finished; point the elision marker at that log.
                            saved_log = outcome.log.clone();
                            if !outcome.output.is_empty() {
                                Ok(format!("{}\n[receipt] {}", outcome.output, outcome.receipt))
                            } else {
                                Ok(format!("[receipt] {}", outcome.receipt))
                            }
                        }
                        Err(error) => Err(error),
                    }
                }
                crate::risk::InvocationDecision::Ask(reason) => Err(DocodeError::Safety(format!(
                    "approval required: invocation policy needs explicit approval for `{}` ({reason}); process.run cannot ask interactively, so no command was run.",
                    redaction::redact(&redaction::safe_terminal(&argv.join(" ")))
                ))),
                crate::risk::InvocationDecision::Deny(reason) => Err(DocodeError::Safety(format!(
                    "invocation refused by policy for `{}`: {reason}. No command was run.",
                    redaction::redact(&redaction::safe_terminal(&argv.join(" ")))
                ))),
            }
        }
        _ => Err(DocodeError::Message(format!(
            "tool '{name}' is not executable."
        ))),
    };
    match result {
        Ok(output) => {
            let output = clip_keeping_ends(
                root,
                name,
                &redaction::redact(&output),
                saved_log.as_deref(),
            );
            let mut tool = ToolResult::ok(name, output, started);
            tool.bytes = tool.output.len();
            tool
        }
        Err(error) => {
            let message = format!("{error}");
            let code = match &error {
                // A refused mutation names its reason; keep it distinguishable
                // from a disk error so a caller (and a test) can tell them apart.
                DocodeError::Safety(text)
                    if text.contains("was not read in this session")
                        || text.contains("approval required:") =>
                {
                    "approval_required"
                }
                DocodeError::Safety(text) if text.contains("Tests are locked") => "tests_locked",
                DocodeError::Safety(_) => "safety_denied",
                DocodeError::Io { .. } | DocodeError::Message(_) => "tool_error",
                _ => "tool_error",
            };
            ToolResult::err(name, code, message, started)
        }
    }
}

/// Who is mutating the workspace. Supplied by the caller that knows the
/// mission, so a mutation can be scored, approved and journaled. `None` is for
/// callers without a mission: the patch path records its own checkpoint and
/// journal entries, and file-tool tests do not need one.
pub struct MutationContext<'a> {
    pub mission_id: &'a str,
    pub agent: &'a str,
    pub approvals: &'a crate::risk::ApprovalMemory,
}

/// Refuse a mutation the risk engine says must ask, and name the exact command
/// that grants it. A prompt cannot be shown from inside a tool call, so "ask"
/// is fail-closed: nothing is written until the approval is remembered.
fn require_mutation_approval(context: Option<&MutationContext>, kind: &str) -> Result<()> {
    let Some(context) = context else {
        return Ok(());
    };
    let assessment = crate::risk::score_mutation(kind);
    let action = format!("workspace.{kind}");
    match context
        .approvals
        .evaluate(&assessment, &action, Some(context.mission_id))
    {
        crate::risk::Decision::Allow(_) => Ok(()),
        crate::risk::Decision::Ask(reason) => Err(DocodeError::Safety(format!(
            "approval required: this call will {kind} ({reason}). Nothing was changed. Grant it with `docode approvals allow {action}` and retry."
        ))),
        crate::risk::Decision::Deny(reason) => Err(DocodeError::Safety(format!(
            "denied by risk policy: {reason}. Nothing was changed."
        ))),
    }
}

/// Append one record to the mission's mutation journal. The journal is a
/// ledger, so a journal failure is audited and never undoes a completed
/// mutation (the same rule the patch path follows).
fn journal_mutation(
    root: &Path,
    context: Option<&MutationContext>,
    kind: &str,
    path: &str,
    before_hash: &str,
    after_hash: &str,
) {
    let Some(context) = context else {
        return;
    };
    let result = crate::workspace::MutationJournal::for_mission(root, context.mission_id).and_then(
        |mut journal| {
            // `reversible: false` - a tool mutation has no checkpoint to undo.
            journal.record(
                context.mission_id,
                context.agent,
                &format!("file_{kind}"),
                path,
                before_hash,
                after_hash,
                "tools",
                false,
            )
        },
    );
    if let Err(error) = result {
        let _ = crate::audit::append(
            root,
            "workspace.journal_error",
            "failed",
            std::collections::BTreeMap::from([
                ("missionId".into(), serde_json::json!(context.mission_id)),
                ("path".into(), serde_json::json!(path)),
                ("error".into(), serde_json::json!(error.to_string())),
            ]),
        );
    }
}

/// Create or replace one file. Replacing requires that the file was read in
/// this session, so the agent cannot destroy content it never looked at.
fn write_tool(
    root: &Path,
    requested: &str,
    content: &str,
    unlock_tests: Option<&str>,
    context: Option<&MutationContext>,
) -> Result<String> {
    if content.len() > MAX_WRITE_BYTES {
        return Err(DocodeError::Safety(format!(
            "workspace.write body exceeds the {MAX_WRITE_BYTES}-byte limit."
        )));
    }
    let after = sha256_hex(content.as_bytes());
    let existing = match files::resolve_workspace_file(root, requested) {
        Ok(path) => Some(path),
        // Only "the file is not there" may fall through to create. A refusal
        // (symlink, sensitive path, escape, hardlink) must not be retried as a
        // create: the second resolver would answer a question the first one
        // already refused.
        Err(DocodeError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            None
        }
        Err(other) => return Err(other),
    };
    match existing {
        Some(path) => {
            testlock::require_mutable(root, &path, unlock_tests)?;
            if !was_seen(&path) {
                return Err(DocodeError::Safety(format!(
                    "write refused: '{requested}' was not read in this session; read it first, or change it through a patch proposal."
                )));
            }
            let meta = fs::symlink_metadata(&path).map_err(|e| crate::error::io_error(&path, e))?;
            if !meta.is_file() {
                return Err(DocodeError::Safety(
                    "workspace.write refuses non-regular files.".into(),
                ));
            }
            let before =
                sha256_hex(&fs::read(&path).map_err(|e| crate::error::io_error(&path, e))?);
            require_mutation_approval(context, "overwrite")?;
            fs::write(&path, content).map_err(|e| crate::error::io_error(&path, e))?;
            mark_seen(&path);
            journal_mutation(root, context, "overwrite", requested, &before, &after);
            Ok(format!(
                "replaced {requested} bytes={} sha256_before={before} sha256_after={after}",
                content.len()
            ))
        }
        None => {
            let path = files::resolve_new_workspace_file(root, requested)?;
            testlock::require_mutable(root, &path, unlock_tests)?;
            require_mutation_approval(context, "create")?;
            fs::write(&path, content).map_err(|e| crate::error::io_error(&path, e))?;
            // Record the canonical path that read/delete/rename will look up, so
            // the agent can clean up a file it just created even if it spells
            // the path differently (case or separator).
            let canonical =
                files::resolve_workspace_file(root, requested).unwrap_or_else(|_| path.clone());
            mark_seen(&canonical);
            journal_mutation(root, context, "create", requested, "none", &after);
            Ok(format!(
                "created {requested} bytes={} sha256_before=none sha256_after={after}",
                content.len()
            ))
        }
    }
}

fn delete_tool(
    root: &Path,
    requested: &str,
    unlock_tests: Option<&str>,
    context: Option<&MutationContext>,
) -> Result<String> {
    let path = files::resolve_workspace_file(root, requested)?;
    testlock::require_mutable(root, &path, unlock_tests)?;
    let meta = fs::symlink_metadata(&path).map_err(|e| crate::error::io_error(&path, e))?;
    if !meta.is_file() {
        return Err(DocodeError::Safety(
            "workspace.delete refuses directories and non-regular files.".into(),
        ));
    }
    if !was_seen(&path) {
        return Err(DocodeError::Safety(format!(
            "delete refused: '{requested}' was not read in this session; read it first."
        )));
    }
    let before = sha256_hex(&fs::read(&path).map_err(|e| crate::error::io_error(&path, e))?);
    require_mutation_approval(context, "delete")?;
    fs::remove_file(&path).map_err(|e| crate::error::io_error(&path, e))?;
    forget_seen(&path);
    journal_mutation(root, context, "delete", requested, &before, "none");
    Ok(format!("deleted {requested} sha256_before={before}"))
}

fn rename_tool(
    root: &Path,
    requested: &str,
    new_requested: &str,
    unlock_tests: Option<&str>,
    context: Option<&MutationContext>,
) -> Result<String> {
    let from = files::resolve_workspace_file(root, requested)?;
    let meta = fs::symlink_metadata(&from).map_err(|e| crate::error::io_error(&from, e))?;
    if !meta.is_file() {
        return Err(DocodeError::Safety(
            "workspace.rename refuses directories and non-regular files.".into(),
        ));
    }
    if !was_seen(&from) {
        return Err(DocodeError::Safety(format!(
            "rename refused: '{requested}' was not read in this session; read it first."
        )));
    }
    let to = files::resolve_new_workspace_file(root, new_requested)?;
    // Both sides: moving a source file into tests/ or a test out of it changes
    // what a later test run proves.
    testlock::require_mutable(root, &from, unlock_tests)?;
    testlock::require_mutable(root, &to, unlock_tests)?;
    let before = sha256_hex(&fs::read(&from).map_err(|e| crate::error::io_error(&from, e))?);
    require_mutation_approval(context, "rename")?;
    fs::rename(&from, &to).map_err(|e| crate::error::io_error(&from, e))?;
    forget_seen(&from);
    let canonical = files::resolve_workspace_file(root, new_requested).unwrap_or(to);
    mark_seen(&canonical);
    // A rename touches two paths: the old name loses its bytes, the new one
    // gains them. Journal both so the ledger cannot show a file with no origin.
    journal_mutation(root, context, "rename", requested, &before, "none");
    journal_mutation(root, context, "rename", new_requested, "none", &before);
    Ok(format!(
        "renamed {requested} -> {new_requested} sha256_before={before} sha256_after={before}"
    ))
}

/// Workspace-relative path only: no absolute paths, no drive letters, no `..`.
fn require_rel_path(path: &str) -> Result<()> {
    if path.is_empty() || path.len() > 4_096 {
        return Err(DocodeError::Safety(
            "tool path must be 1..=4096 bytes.".into(),
        ));
    }
    if path.starts_with('\\') || path.starts_with("//") {
        return Err(DocodeError::Safety(
            "tool paths must be workspace-relative; UNC and root-relative paths are refused."
                .into(),
        ));
    }
    let parsed = std::path::Path::new(path);
    if parsed.is_absolute() || path.contains(':') {
        return Err(DocodeError::Safety(
            "tool paths must be workspace-relative; absolute paths and drive letters are refused."
                .into(),
        ));
    }
    for segment in parsed.components() {
        if matches!(segment, std::path::Component::ParentDir) {
            return Err(DocodeError::Safety(
                "tool paths may not contain '..' segments.".into(),
            ));
        }
    }
    Ok(())
}

fn req_string(obj: &Map<String, Value>, key: &str, max_len: usize) -> Result<String> {
    let value = obj.get(key).ok_or_else(|| {
        DocodeError::Message(format!("tool argument '{key}' (string) is required."))
    })?;
    let text = value
        .as_str()
        .ok_or_else(|| DocodeError::Message(format!("tool argument '{key}' must be a string.")))?;
    if text.is_empty() || text.len() > max_len {
        return Err(DocodeError::Message(format!(
            "tool argument '{key}' must be 1..={max_len} bytes."
        )));
    }
    Ok(text.to_owned())
}

fn req_text(obj: &Map<String, Value>, key: &str, max_len: usize) -> Result<String> {
    let value = obj.get(key).ok_or_else(|| {
        DocodeError::Message(format!("tool argument '{key}' (string) is required."))
    })?;
    let text = value
        .as_str()
        .ok_or_else(|| DocodeError::Message(format!("tool argument '{key}' must be a string.")))?;
    if text.len() > max_len {
        return Err(DocodeError::Message(format!(
            "tool argument '{key}' must be 0..={max_len} bytes."
        )));
    }
    Ok(text.to_owned())
}

fn opt_rel_path(obj: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match obj.get(key) {
        None => Ok(None),
        Some(value) => {
            let text = value.as_str().ok_or_else(|| {
                DocodeError::Message(format!("tool argument '{key}' must be a string."))
            })?;
            require_rel_path(text)?;
            Ok(Some(text.to_owned()))
        }
    }
}

fn req_rel_path(obj: &Map<String, Value>, key: &str) -> Result<String> {
    opt_rel_path(obj, key)?
        .ok_or_else(|| DocodeError::Message(format!("tool argument '{key}' is required.")))
}

fn opt_bool(obj: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match obj.get(key) {
        None => Ok(None),
        Some(value) => value.as_bool().map(Some).ok_or_else(|| {
            DocodeError::Message(format!("tool argument '{key}' must be a boolean."))
        }),
    }
}

fn opt_bounded_u64(obj: &Map<String, Value>, key: &str, default: u64, max: u64) -> Result<u64> {
    let value = match obj.get(key) {
        None => return Ok(default),
        Some(value) => value.as_u64().ok_or_else(|| {
            DocodeError::Message(format!(
                "tool argument '{key}' must be a non-negative integer."
            ))
        })?,
    };
    if value == 0 || value > max {
        return Err(DocodeError::Safety(format!(
            "tool argument '{key}' must be 1..={max}."
        )));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The opt-in is process-wide, so the two tests that observe it must not
    /// overlap; tests run in parallel threads by default.
    static GATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_long_tool_output_keeps_its_first_error_and_its_last_summary() {
        let dir = tempfile::tempdir().unwrap();
        // A real failing build: the cause is the first line, the verdict is the
        // last. Tail-only truncation dropped the cause.
        let mut text = String::from("error[E0308]: expected i32, found &str\n");
        text.push_str(&"note: middle of the log\n".repeat(4_000));
        text.push_str("error: could not compile `app`\n");
        let clipped = clip_keeping_ends(dir.path(), "process.run", &text, None);
        assert!(
            clipped.len() < MAX_TOOL_OUTPUT_BYTES + 256,
            "{}",
            clipped.len()
        );
        assert!(clipped.contains("E0308"), "the root cause was dropped");
        assert!(
            clipped.contains("could not compile"),
            "the verdict was dropped"
        );
        assert!(clipped.contains("bytes elided"), "{}", clipped);
        assert!(
            clipped.contains(".docode/tool-output/"),
            "the elided middle must be reachable on disk: {clipped}"
        );
        let saved = fs::read_dir(dir.path().join(".docode").join("tool-output"))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .count();
        assert_eq!(saved, 1, "the full output was not written once");
    }

    #[test]
    fn a_short_output_is_returned_untouched_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            clip_keeping_ends(dir.path(), "process.run", "ok\n", None),
            "ok\n"
        );
        assert!(
            !dir.path().join(".docode").exists(),
            "a short output must not create a log file"
        );
    }

    #[test]
    fn a_cap_never_splits_a_character() {
        let dir = tempfile::tempdir().unwrap();
        // Two bytes per character, so a naive byte cap lands mid-character.
        let text = "é".repeat(MAX_TOOL_OUTPUT_BYTES);
        let clipped = clip_keeping_ends(dir.path(), "workspace.read", &text, None);
        assert!(
            !clipped.contains('\u{FFFD}'),
            "the cap split a multi-byte character"
        );
    }

    #[test]
    fn a_streamed_log_is_named_in_the_marker_and_not_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let text = "first error\n".to_string() + &"middle\n".repeat(10_000) + "last verdict\n";
        let path = ".docode/tool-output/process-abc.log";
        let clipped = clip_keeping_ends(dir.path(), "process.run", &text, Some(path));
        assert!(clipped.contains(path), "{}", clipped);
        assert!(clipped.contains("first error"), "the head was dropped");
        assert!(clipped.contains("last verdict"), "the tail was dropped");
        assert!(
            !dir.path().join(".docode").exists(),
            "the caller streamed the log; it must not be written twice"
        );
    }

    #[cfg(windows)]
    #[test]
    fn opt_in_runs_a_command_through_the_containment_driver() {
        let _guard = GATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sandbox::set_untested_exec_allowed(true);
        let args = serde_json::json!({"argv": ["hostname"]});
        let normalized = validate_tool_call("process.run", &args).expect("schema parses");
        let dir = tempfile::tempdir().unwrap();
        let result = execute(dir.path(), "process.run", &normalized, 1024, false);
        crate::sandbox::set_untested_exec_allowed(false);
        assert!(result.ok, "{}", result.output);
        // The receipt is the proof the command ran, not the output text.
        assert!(result.output.contains("[receipt] "), "{}", result.output);
    }

    #[cfg(windows)]
    #[test]
    fn invocation_policy_refuses_destructive_and_shell_calls_before_spawn() {
        let _guard = GATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sandbox::set_untested_exec_allowed(true);
        let dir = tempfile::tempdir().unwrap();
        let destructive = validate_tool_call(
            "process.run",
            &serde_json::json!({"argv": ["cmd.exe", "/c", "del /f x"]}),
        )
        .unwrap();
        let refused = execute(dir.path(), "process.run", &destructive, 1024, false);
        assert!(!refused.ok);
        assert_eq!(
            refused.error_code.as_deref(),
            Some("safety_denied"),
            "{}",
            refused.output
        );
        let shell = validate_tool_call(
            "process.run",
            &serde_json::json!({"argv": ["cmd.exe", "/c", "echo hi"]}),
        )
        .unwrap();
        let asked = execute(dir.path(), "process.run", &shell, 1024, false);
        assert!(!asked.ok);
        assert_eq!(
            asked.error_code.as_deref(),
            Some("approval_required"),
            "{}",
            asked.output
        );
        // A validated workspace-relative cwd is honoured and recorded in the receipt.
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        let with_cwd = validate_tool_call(
            "process.run",
            &serde_json::json!({"argv": ["hostname"], "cwd": "sub"}),
        )
        .unwrap();
        let ran = execute(dir.path(), "process.run", &with_cwd, 1024, false);
        crate::sandbox::set_untested_exec_allowed(false);
        assert!(ran.ok, "{}", ran.output);
        assert!(
            ran.output.contains("sub") && ran.output.contains("\"cwd\":"),
            "{}",
            ran.output
        );
    }

    #[test]
    fn unknown_tool_is_rejected() {
        let args = serde_json::json!({});
        assert!(validate_tool_call("evil.tool", &args).is_err());
    }

    #[test]
    fn wrong_types_are_rejected() {
        let args = serde_json::json!({"path": 42});
        assert!(validate_tool_call("workspace.read", &args).is_err());
        let args = serde_json::json!({"recursive": "yes"});
        assert!(validate_tool_call("workspace.list", &args).is_err());
    }

    #[test]
    fn traversal_paths_are_rejected() {
        let args = serde_json::json!({"path": "../outside.txt"});
        assert!(validate_tool_call("workspace.read", &args).is_err());
        let args = serde_json::json!({"path": "C:\\Windows\\System32"});
        assert!(validate_tool_call("workspace.read", &args).is_err());
    }

    #[test]
    fn process_run_validates_but_is_policy_denied() {
        let _guard = GATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let args = serde_json::json!({"argv": ["cmd.exe", "/c", "echo hi"]});
        let normalized = validate_tool_call("process.run", &args).expect("schema parses");
        assert_eq!(
            tool_policy("process.run"),
            if crate::sandbox::is_qualified() {
                ToolPolicy::Execute
            } else {
                ToolPolicy::Deny
            }
        );
        let result = execute(Path::new("."), "process.run", &normalized, 1024, false);
        assert!(!result.ok);
        assert_eq!(result.error_code.as_deref(), Some("policy_denied"));
    }

    #[test]
    fn process_run_needs_a_qualified_driver_or_an_explicit_opt_in() {
        // Other tests flip the process-global exec flags; serialize with them
        // so the two calls below observe the same state under parallel test runs.
        let _guard = GATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(tool_policy_with("process.run", false), ToolPolicy::Deny);
        assert_eq!(tool_policy_with("process.run", true), ToolPolicy::Execute);
        // The live gate must follow the process-wide state, never a wish.
        assert_eq!(
            tool_policy("process.run"),
            tool_policy_with("process.run", crate::sandbox::exec_enabled())
        );
        // Reads never need either.
        assert_eq!(
            tool_policy_with("workspace.read", false),
            ToolPolicy::Execute
        );
    }

    #[test]
    fn read_tools_are_policy_allowed() {
        assert_eq!(tool_policy("workspace.read"), ToolPolicy::Execute);
        assert_eq!(tool_policy("workspace.list"), ToolPolicy::Execute);
        assert_eq!(tool_policy("workspace.search"), ToolPolicy::Execute);
        assert_eq!(tool_policy("workspace.write"), ToolPolicy::Execute);
        assert_eq!(tool_policy("workspace.delete"), ToolPolicy::Execute);
        assert_eq!(tool_policy("workspace.rename"), ToolPolicy::Execute);
        // Mutations are policy-allowed but never read-only, so --parallel can
        // never run one on a worker thread.
        assert!(!is_read_only_tool("workspace.write"));
        assert!(!is_read_only_tool("workspace.delete"));
        assert!(!is_read_only_tool("workspace.rename"));
    }

    #[test]
    fn a_model_supplied_read_size_cannot_override_the_configured_limit() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("big.txt"), "x".repeat(5_000)).unwrap();
        // A model asking for 700 bytes used to make every real file unreadable.
        let args = serde_json::json!({"path": "big.txt", "max_bytes": 700});
        let normalized = validate_tool_call("workspace.read", &args).unwrap();
        assert!(
            normalized.get("max_bytes").is_none(),
            "the model must not choose the read size: {normalized}"
        );
        // The configured limit is the cap, and it is enforced.
        let ok = execute(dir.path(), "workspace.read", &args, 8_192, false);
        assert!(ok.ok, "{}", ok.output);
        let too_big = execute(dir.path(), "workspace.read", &args, 1_024, false);
        assert!(!too_big.ok);
        assert!(too_big.output.contains("1024-byte read limit"));
    }

    #[test]
    fn tool_output_is_redacted_before_it_reaches_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let secret = "sk-test-secret-1234567890abcdef";
        std::fs::write(
            dir.path().join("notes.txt"),
            format!("OPENAI_API_KEY={secret}\nvisible line\n"),
        )
        .unwrap();
        let args = serde_json::json!({"path": "notes.txt"});
        let normalized = validate_tool_call("workspace.read", &args).unwrap();
        let result = execute(dir.path(), "workspace.read", &normalized, 4096, false);
        assert!(result.ok, "{}", result.output);
        assert!(
            !result.output.contains(secret),
            "secret leaked to the model: {}",
            result.output
        );
        assert!(result.output.contains("[REDACTED"), "{}", result.output);
        let args = serde_json::json!({"query": "sk-test"});
        let normalized = validate_tool_call("workspace.search", &args).unwrap();
        let result = execute(dir.path(), "workspace.search", &normalized, 4096, false);
        assert!(result.ok, "{}", result.output);
        assert!(
            !result.output.contains(secret),
            "search leaked the secret: {}",
            result.output
        );
    }

    #[test]
    fn out_of_range_numbers_are_rejected() {
        let args = serde_json::json!({"path": ".", "max_files": 0});
        assert!(validate_tool_call("workspace.list", &args).is_err());
        let args = serde_json::json!({"query": "needle", "max_matches": 999_999});
        assert!(validate_tool_call("workspace.search", &args).is_err());
    }

    #[test]
    fn parallel_reads_keep_call_order_and_match_serial_results() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"alpha").unwrap();
        std::fs::write(dir.path().join("b.txt"), b"beta").unwrap();
        let calls = vec![
            (
                "workspace.read".to_owned(),
                serde_json::json!({"path": "a.txt"}),
            ),
            ("workspace.list".to_owned(), serde_json::json!({})),
            (
                "workspace.read".to_owned(),
                serde_json::json!({"path": "b.txt"}),
            ),
        ];
        let serial: Vec<_> = calls
            .iter()
            .map(|(name, args)| execute(dir.path(), name, args, 4096, false))
            .collect();
        let batched = execute_batch(dir.path(), &calls, 3, 4096, false, None, None);
        assert_eq!(batched.len(), 3);
        for (index, (parallel, serial)) in batched.iter().zip(serial.iter()).enumerate() {
            assert_eq!(parallel.tool, serial.tool, "call {index} was reordered");
            assert_eq!(parallel.ok, serial.ok);
            assert_eq!(parallel.output, serial.output);
            assert_eq!(parallel.bytes, serial.bytes);
        }
        assert!(batched[0].output.contains("alpha"));
        assert!(batched[2].output.contains("beta"));
    }

    #[test]
    fn parallel_batch_does_not_run_process_calls_concurrently() {
        // The opt-in test flips the process-global exec flag under GATE_LOCK;
        // take the same lock so this test never sees that window.
        let _guard = GATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // process.run is policy-denied on an unqualified build; the point of
        // this test is that a mixed batch takes the serial path and never
        // spawns a process on another thread.
        let dir = tempfile::tempdir().unwrap();
        let calls = vec![
            (
                "workspace.list".to_owned(),
                serde_json::json!({"path": "."}),
            ),
            (
                "process.run".to_owned(),
                serde_json::json!({"argv": ["cmd.exe", "/c", "echo hi"]}),
            ),
        ];
        let results = execute_batch(dir.path(), &calls, 4, 1024, false, None, None);
        assert_eq!(results.len(), 2);
        assert!(results[0].ok);
        assert!(!results[1].ok);
        assert_eq!(results[1].error_code.as_deref(), Some("policy_denied"));
    }

    fn write_args(path: &str, content: &str) -> Value {
        serde_json::json!({"path": path, "content": content})
    }

    #[test]
    fn write_creates_file_inside_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let args = validate_tool_call("workspace.write", &write_args("new.txt", "hello"))
            .expect("schema accepts write");
        let result = execute(dir.path(), "workspace.write", &args, 4096, true);
        assert!(result.ok, "{result:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("new.txt")).unwrap(),
            "hello"
        );
        assert!(
            result.output.contains("created new.txt"),
            "{}",
            result.output
        );
        assert!(
            result.output.contains("sha256_before=none"),
            "{}",
            result.output
        );
    }

    #[test]
    fn write_is_refused_without_the_allow_writes_flag() {
        let dir = tempfile::tempdir().unwrap();
        let args = validate_tool_call("workspace.write", &write_args("new.txt", "hello")).unwrap();
        let result = execute(dir.path(), "workspace.write", &args, 4096, false);
        assert!(!result.ok);
        assert_eq!(result.error_code.as_deref(), Some("writes_disabled"));
        assert!(!dir.path().join("new.txt").exists());
    }

    #[test]
    fn delete_removes_file_inside_workspace() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("gone.txt"), b"old").unwrap();
        let args = serde_json::json!({"path": "gone.txt"});

        let refused = execute(dir.path(), "workspace.delete", &args, 4096, true);
        assert!(!refused.ok, "delete without a read must be refused");
        assert_eq!(refused.error_code.as_deref(), Some("approval_required"));
        assert!(dir.path().join("gone.txt").exists());

        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "gone.txt"}),
            4096,
            true,
        );
        assert!(read.ok);

        let deleted = execute(dir.path(), "workspace.delete", &args, 4096, true);
        assert!(deleted.ok, "{deleted:?}");
        assert!(!dir.path().join("gone.txt").exists());
        assert!(
            deleted.output.contains("sha256_before="),
            "{}",
            deleted.output
        );
    }

    #[test]
    fn rename_moves_file_and_preserves_content() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"alpha").unwrap();
        let args = serde_json::json!({"path": "a.txt", "new_path": "b.txt"});

        let refused = execute(dir.path(), "workspace.rename", &args, 4096, true);
        assert_eq!(refused.error_code.as_deref(), Some("approval_required"));

        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "a.txt"}),
            4096,
            true,
        );
        assert!(read.ok);

        let renamed = execute(dir.path(), "workspace.rename", &args, 4096, true);
        assert!(renamed.ok, "{renamed:?}");
        assert!(!dir.path().join("a.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
            "alpha"
        );
    }

    #[test]
    fn write_refuses_parent_dir_escape() {
        let dir = tempfile::tempdir().unwrap();
        let escape = dir.path().parent().unwrap().join("escape.txt");
        let _ = std::fs::remove_file(&escape);

        assert!(validate_tool_call("workspace.write", &write_args("../escape.txt", "x")).is_err());
        assert!(
            validate_tool_call("workspace.write", &write_args("sub/../../escape.txt", "x"))
                .is_err()
        );
        assert!(!escape.exists(), "a rejected path must write nothing");
    }

    #[test]
    fn write_refuses_absolute_and_unc_paths() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "C:\\Windows\\evil.txt",
            "\\\\server\\share\\evil.txt",
            "\\evil.txt",
        ] {
            let err = validate_tool_call("workspace.write", &write_args(bad, "x"))
                .expect_err("must be refused");
            let text = err.to_string();
            assert!(text.contains("refused"), "{bad}: {text}");
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "nothing may be created"
        );
    }

    #[test]
    fn write_refuses_unread_overwrite_without_approval() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("existing.txt"), b"original").unwrap();
        let args =
            validate_tool_call("workspace.write", &write_args("existing.txt", "pwned")).unwrap();

        let refused = execute(dir.path(), "workspace.write", &args, 4096, true);
        assert!(!refused.ok, "overwriting an unread file must be refused");
        assert_eq!(refused.error_code.as_deref(), Some("approval_required"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("existing.txt")).unwrap(),
            "original"
        );

        // Once the agent has actually seen the content, it may replace it.
        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "existing.txt"}),
            4096,
            true,
        );
        assert!(read.ok);
        let replaced = execute(dir.path(), "workspace.write", &args, 4096, true);
        assert!(replaced.ok, "{replaced:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("existing.txt")).unwrap(),
            "pwned"
        );
        assert!(
            replaced.output.contains("sha256_before="),
            "{}",
            replaced.output
        );
    }

    #[test]
    fn test_files_are_locked_until_the_run_is_unlocked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("tests")).unwrap();
        std::fs::write(dir.path().join("tests/x.rs"), "fn old() {}\n").unwrap();
        let args = write_args("tests/x.rs", "fn weakened() {}\n");

        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "tests/x.rs"}),
            4096,
            true,
        );
        assert!(read.ok);

        let refused = execute(dir.path(), "workspace.write", &args, 4096, true);
        assert_eq!(
            refused.error_code.as_deref(),
            Some("tests_locked"),
            "{refused:?}"
        );
        assert!(refused.output.contains("Tests are locked"), "{refused:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("tests/x.rs")).unwrap(),
            "fn old() {}\n",
            "a refused write must change nothing"
        );

        let allowed = execute_with(
            dir.path(),
            "workspace.write",
            &args,
            4096,
            true,
            Some("the fixture names the wrong symbol"),
            None,
        );
        assert!(allowed.ok, "{allowed:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("tests/x.rs")).unwrap(),
            "fn weakened() {}\n"
        );
    }

    #[test]
    fn mutating_tools_ask_before_deleting_or_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let view = crate::risk::ApprovalMemory::default();
        let context = MutationContext {
            mission_id: "msn_ask",
            agent: "test",
            approvals: &view,
        };
        let created = execute_with(
            dir.path(),
            "workspace.write",
            &write_args("a.txt", "one"),
            4096,
            true,
            None,
            Some(&context),
        );
        assert!(
            created.ok,
            "creating a new file is ordinary work: {created:?}"
        );
        let read = execute_with(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "a.txt"}),
            4096,
            true,
            None,
            Some(&context),
        );
        assert!(read.ok, "{read:?}");

        let refused = execute_with(
            dir.path(),
            "workspace.write",
            &write_args("a.txt", "two"),
            4096,
            true,
            None,
            Some(&context),
        );
        assert!(!refused.ok, "overwrite must ask: {refused:?}");
        assert_eq!(refused.error_code.as_deref(), Some("approval_required"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "one",
            "a refused overwrite must change nothing"
        );

        let mut approved = crate::risk::ApprovalMemory::default();
        approved
            .remember(
                "workspace.overwrite",
                crate::risk::ApprovalScope::Project,
                None,
            )
            .unwrap();
        let context = MutationContext {
            mission_id: "msn_ask",
            agent: "test",
            approvals: &approved,
        };
        let overwrite = execute_with(
            dir.path(),
            "workspace.write",
            &write_args("a.txt", "two"),
            4096,
            true,
            None,
            Some(&context),
        );
        assert!(overwrite.ok, "approved overwrite must run: {overwrite:?}");

        let refused = execute_with(
            dir.path(),
            "workspace.delete",
            &serde_json::json!({"path": "a.txt"}),
            4096,
            true,
            None,
            Some(&context),
        );
        assert!(!refused.ok, "delete must ask: {refused:?}");
        assert_eq!(refused.error_code.as_deref(), Some("approval_required"));
        assert!(
            dir.path().join("a.txt").exists(),
            "a refused delete must leave the file in place"
        );
    }

    #[test]
    fn mutations_are_journaled_with_before_and_after_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let mut memory = crate::risk::ApprovalMemory::default();
        for action in ["workspace.overwrite", "workspace.delete"] {
            memory
                .remember(action, crate::risk::ApprovalScope::Project, None)
                .unwrap();
        }
        let context = MutationContext {
            mission_id: "msn_journal",
            agent: "test",
            approvals: &memory,
        };
        let call = |name: &str, args: Value| {
            execute_with(dir.path(), name, &args, 4096, true, None, Some(&context))
        };

        assert!(call("workspace.write", write_args("a.txt", "one")).ok);
        assert!(
            call("workspace.read", serde_json::json!({"path": "a.txt"})).ok,
            "the overwrite below needs a prior read"
        );
        assert!(call("workspace.write", write_args("a.txt", "two")).ok);
        assert!(
            call(
                "workspace.rename",
                serde_json::json!({"path": "a.txt", "new_path": "b.txt"})
            )
            .ok
        );
        assert!(
            call("workspace.delete", serde_json::json!({"path": "b.txt"})).ok,
            "the rename re-marks the new path as read"
        );

        let records = crate::workspace::MutationJournal::for_mission(dir.path(), "msn_journal")
            .expect("journal opens")
            .read_all()
            .expect("journal reads");
        let seen: Vec<(&str, &str, &str, &str)> = records
            .iter()
            .map(|record| {
                (
                    record.kind.as_str(),
                    record.path.as_str(),
                    record.before_hash.as_str(),
                    record.after_hash.as_str(),
                )
            })
            .collect();
        let one = sha256_hex(b"one");
        let two = sha256_hex(b"two");
        assert_eq!(
            seen,
            vec![
                ("file_create", "a.txt", "none", one.as_str()),
                ("file_overwrite", "a.txt", one.as_str(), two.as_str()),
                ("file_rename", "a.txt", two.as_str(), "none"),
                ("file_rename", "b.txt", "none", two.as_str()),
                ("file_delete", "b.txt", two.as_str(), "none"),
            ],
            "every mutation records the real before/after sha256"
        );
        assert!(
            records
                .iter()
                .all(|record| record.mission_id == "msn_journal")
        );
    }

    #[test]
    fn moving_a_file_into_tests_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("tests")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "a.txt"}),
            4096,
            true,
        );
        assert!(read.ok);

        let args = serde_json::json!({"path": "a.txt", "new_path": "tests/a.txt"});
        let refused = execute(dir.path(), "workspace.rename", &args, 4096, true);
        assert_eq!(
            refused.error_code.as_deref(),
            Some("tests_locked"),
            "{refused:?}"
        );
        assert!(
            dir.path().join("a.txt").exists(),
            "a refused rename keeps the source"
        );
        assert!(!dir.path().join("tests/a.txt").exists());
    }

    #[test]
    fn deleting_a_test_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("tests")).unwrap();
        std::fs::write(dir.path().join("tests/x.rs"), "fn old() {}\n").unwrap();
        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "tests/x.rs"}),
            4096,
            true,
        );
        assert!(read.ok);

        let args = serde_json::json!({"path": "tests/x.rs"});
        let refused = execute(dir.path(), "workspace.delete", &args, 4096, true);
        assert_eq!(
            refused.error_code.as_deref(),
            Some("tests_locked"),
            "{refused:?}"
        );
        assert!(
            dir.path().join("tests/x.rs").exists(),
            "a refused delete must keep the file"
        );
    }

    // Acceptance: the schema validator is not the product. These two run the
    // escape and create paths through execute(), which is what a model reaches.
    #[test]
    fn acceptance_escape_paths_are_refused_through_execute() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "../escape.txt",
            "sub/../../escape.txt",
            "C:\\Windows\\evil.txt",
            "\\\\server\\share\\evil.txt",
            "\\evil.txt",
        ] {
            let refused = execute_with(
                dir.path(),
                "workspace.write",
                &write_args(bad, "x"),
                4096,
                true,
                None,
                None,
            );
            assert!(!refused.ok, "{bad} must be refused by execute()");
            assert!(
                !refused.output.contains("created"),
                "{bad} must not report a create: {}",
                refused.output
            );
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "no refused write may leave a file"
        );
    }

    // Windows-only: the alternate data stream `::$DATA` and the trailing
    // dot/space rules do not exist on Linux or macOS.
    #[cfg(windows)]
    #[test]
    fn acceptance_win32_name_variants_do_not_bypass_the_sensitive_floor() {
        // Windows strips a trailing dot or space from a file name, so ".env "
        // opens ".env". The sensitive-name floor matches the raw request, so
        // this must be refused after normalisation, not silently allowed.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".env"), "SECRET=1\n").unwrap();
        for variant in [".env ", ".env.", "./.env ", ".env::$DATA"] {
            let refused = execute_with(
                dir.path(),
                "workspace.read",
                &serde_json::json!({"path": variant}),
                4096,
                false,
                None,
                None,
            );
            assert!(!refused.ok, "{variant:?} must not read .env: {refused:?}");
            assert!(
                !refused.output.contains("SECRET"),
                "{variant:?} leaked the file body: {}",
                refused.output
            );
        }
        // Only the stream syntax reaches the file through a verbatim path; the
        // others never open it. `.env ` is refused by the short-name policy
        // (`require_on_disk_name`), the rest are NotFound because Rust opens
        // `\\?\` paths literally. The stream case was a real read of .env before
        // it was refused by policy.
        let stream = execute_with(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": ".env::$DATA"}),
            4096,
            false,
            None,
            None,
        );
        assert_eq!(
            stream.error_code.as_deref(),
            Some("safety_denied"),
            "{stream:?}"
        );
    }

    #[test]
    fn acceptance_short_name_aliases_are_refused_and_literal_tilde_names_are_not() {
        // 8.3 name generation is disabled on this host (`dir /x` shows no short
        // name; `fsutil 8dot3name query` needs admin), so no alias can be
        // created here. The policy is still testable: an alias-shaped component
        // is resolved and must be spelled the way it exists on disk, so
        // `DOCD~1` can never stand in for `.docode` on a volume that has 8.3 on.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes~1.txt"), "hello\n").unwrap();
        std::fs::write(dir.path().join("draft~"), "backup\n").unwrap();
        for (path, body) in [("notes~1.txt", "hello"), ("draft~", "backup")] {
            let literal = execute_with(
                dir.path(),
                "workspace.read",
                &serde_json::json!({"path": path}),
                4096,
                false,
                None,
                None,
            );
            assert!(
                literal.ok,
                "a file really named {path} must stay readable: {literal:?}"
            );
            assert!(literal.output.contains(body), "{literal:?}");
        }

        for variant in [
            "./DOCD~1/config.json",
            "PROGRA~1/x.txt",
            "secrets~1.yml",
            ".env ",
        ] {
            let refused = execute_with(
                dir.path(),
                "workspace.read",
                &serde_json::json!({"path": variant}),
                4096,
                false,
                None,
                None,
            );
            assert!(!refused.ok, "{variant:?} must be refused: {refused:?}");
            assert_eq!(
                refused.error_code.as_deref(),
                Some("safety_denied"),
                "{variant:?} must be refused by policy, not by the filesystem"
            );
        }

        // The create resolver walks existing parents through the same guard, so
        // an alias cannot be used to land a file inside private state either.
        let created = execute_with(
            dir.path(),
            "workspace.write",
            &write_args("DOCD~1/injected.txt", "x"),
            4096,
            true,
            None,
            None,
        );
        assert!(!created.ok, "{created:?}");
        assert_eq!(created.error_code.as_deref(), Some("safety_denied"));
        assert!(!dir.path().join("DOCD~1").exists());
    }

    #[test]
    fn acceptance_create_goes_through_the_new_file_resolver() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();

        let created = execute_with(
            dir.path(),
            "workspace.write",
            &write_args("sub/new.txt", "hi"),
            4096,
            true,
            None,
            None,
        );
        assert!(created.ok, "{created:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("sub/new.txt")).unwrap(),
            "hi"
        );

        // A missing parent is refused, not created: the resolver proves
        // containment of an existing parent or answers no.
        let missing = execute_with(
            dir.path(),
            "workspace.write",
            &write_args("nodir/new.txt", "hi"),
            4096,
            true,
            None,
            None,
        );
        assert!(!missing.ok, "{missing:?}");
        assert!(!dir.path().join("nodir").exists());
    }

    #[test]
    fn read_output_carries_line_hash_anchors_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let raw = "fn main() {\n    println!(\"hi\");\n}\n";
        std::fs::write(dir.path().join("a.rs"), raw).unwrap();
        let read = execute(
            dir.path(),
            "workspace.read",
            &serde_json::json!({"path": "a.rs"}),
            8_192,
            false,
        );
        assert!(read.ok, "{}", read.output);
        let lines: Vec<&str> = read.output.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("1:"), "{}", lines[0]);
        assert!(lines[0].ends_with(" | fn main() {"), "{}", lines[0]);
        assert_eq!(lines[1].split(" | ").nth(1), Some("    println!(\"hi\");"));
        // The anchor is two lowercase hex digits between number and bar.
        let anchor = lines[0].split(' ').next().unwrap();
        let (number, hash) = anchor.split_once(':').unwrap();
        assert_eq!(number, "1");
        assert_eq!(hash.len(), 2);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        // A model copying read output straight into a patch/write is stripped
        // back to the exact raw bytes, and plain text is never touched.
        assert_eq!(strip_read_anchors(&read.output), raw);
        assert_eq!(strip_read_anchors(raw), raw);
        assert_eq!(
            strip_read_anchors("1:ab | mixed\nplain line\n"),
            "1:ab | mixed\nplain line\n"
        );
    }
}

#[cfg(test)]
mod feature81_tests {
    use super::*;

    #[test]
    fn read_with_symbol_returns_only_that_range_and_keeps_line_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let source = "fn alpha() {\n    let _ = 1;\n}\n\nfn beta() {\n    let _ = 2;\n}\n";
        std::fs::write(dir.path().join("a.rs"), source).unwrap();
        let bad = validate_tool_call(
            "workspace.read",
            &serde_json::json!({"path": "a.rs", "symbol": "bad symbol!"}),
        );
        assert!(bad.is_err());
        let args = validate_tool_call(
            "workspace.read",
            &serde_json::json!({"path": "a.rs", "symbol": "beta"}),
        )
        .unwrap();
        let out = execute(dir.path(), "workspace.read", &args, 8_192, false);
        assert!(out.ok, "{}", out.output);
        assert!(out.output.contains("fn beta"), "{}", out.output);
        assert!(!out.output.contains("fn alpha"), "{}", out.output);
        assert!(
            out.output.contains("5:"),
            "line numbers must be real: {}",
            out.output
        );
        assert!(
            out.output.contains("(symbol beta, lines 5..7)"),
            "{}",
            out.output
        );
    }

    #[test]
    fn check_command_detection_covers_the_supported_manifests() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(detect_check_command(dir.path()), None);
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname=\"p\"\n").unwrap();
        assert_eq!(
            detect_check_command(dir.path()),
            Some(vec![
                "cargo".into(),
                "check".into(),
                "--message-format=short".into()
            ])
        );
        std::fs::remove_file(dir.path().join("Cargo.toml")).unwrap();
        std::fs::write(dir.path().join("go.mod"), "module m\n").unwrap();
        assert_eq!(
            detect_check_command(dir.path()),
            Some(vec!["go".into(), "vet".into(), "./...".into()])
        );
        std::fs::remove_file(dir.path().join("go.mod")).unwrap();
        std::fs::write(dir.path().join("tsconfig.json"), "{}").unwrap();
        assert_eq!(
            detect_check_command(dir.path()),
            Some(vec!["tsc".into(), "--noEmit".into()])
        );
        std::fs::remove_file(dir.path().join("tsconfig.json")).unwrap();
        std::fs::write(dir.path().join("pyproject.toml"), "[project]\n").unwrap();
        assert_eq!(
            detect_check_command(dir.path()),
            Some(vec![
                "python".into(),
                "-m".into(),
                "compileall".into(),
                "-q".into(),
                ".".into()
            ])
        );
    }
}
