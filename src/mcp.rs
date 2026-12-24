//! Minimal hand-rolled stdio MCP client (JSON-RPC 2.0, newline-delimited).
//!
//! No new crates and no daemon: a configured server is spawned for the length
//! of one command, gets ONLY the environment names in `sandbox::ENV_ALLOWLIST`
//! (so API keys and tokens never reach it), and every tool call is checked
//! against `tools/list`: a tool that does not declare `readOnlyHint: true` is
//! treated as mutating and refused unless the user passes `--approve`.
use crate::error::{DocodeError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// How long one JSON-RPC request may wait before the server is killed.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_MCP_SERVERS: usize = 16;
const MAX_MCP_ARGS: usize = 32;
const MAX_TOOL_TEXT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpConfig {
    pub servers: Vec<McpServerConfig>,
}

impl McpConfig {
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

/// Config-time validation: called by `config::validate` for every load.
pub fn validate(config: &McpConfig) -> Result<()> {
    if config.servers.len() > MAX_MCP_SERVERS {
        return Err(DocodeError::Config(format!(
            "mcp.servers may list at most {MAX_MCP_SERVERS} servers."
        )));
    }
    let mut names = std::collections::BTreeSet::new();
    for server in &config.servers {
        let name = server.name.trim();
        if name.is_empty()
            || name.len() > 64
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(DocodeError::Config(
                "mcp.servers[].name must be 1..64 characters of [A-Za-z0-9_-].".into(),
            ));
        }
        if !names.insert(name.to_owned()) {
            return Err(DocodeError::Config(format!(
                "mcp.servers contains duplicate server name '{name}'."
            )));
        }
        if server.command.trim().is_empty() || server.command.len() > 4096 {
            return Err(DocodeError::Config(format!(
                "mcp.servers[].command for '{name}' must be a non-empty path or executable name."
            )));
        }
        if server.args.len() > MAX_MCP_ARGS || server.args.iter().any(|arg| arg.len() > 4096) {
            return Err(DocodeError::Config(format!(
                "mcp.servers[].args for '{name}' is limited to {MAX_MCP_ARGS} arguments of 4096 bytes each."
            )));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub read_only: bool,
    pub input_schema: Option<Value>,
}

static APPROVE_MCP_MUTATIONS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `--approve-mcp`: allow non-read-only MCP tools for this process.
pub fn set_approve_mutations(value: bool) {
    APPROVE_MCP_MUTATIONS.store(value, std::sync::atomic::Ordering::SeqCst);
}

pub fn mutations_approved() -> bool {
    APPROVE_MCP_MUTATIONS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Label shown by `docode mcp list`: the default child process is env-scrubbed
/// but NOT OS-confined (strict mode refuses MCP children instead).
pub const MCP_CONFINEMENT_LABEL: &str =
    "env-allowlist-only (MCP children are not OS-confined; strict mode refuses them)";

type InteractiveApprover = fn(&str) -> bool;
static INTERACTIVE_APPROVER: std::sync::Mutex<Option<InteractiveApprover>> =
    std::sync::Mutex::new(None);

/// Install (or clear) the session's per-call y/N prompt for mutating MCP tools.
pub fn set_interactive_approver(approver: Option<InteractiveApprover>) {
    if let Ok(mut guard) = INTERACTIVE_APPROVER.lock() {
        *guard = approver;
    }
}

/// True when a non-read-only MCP tool may run: `--approve-mcp`, or the
/// interactive session's approver answered yes for this call.
pub fn mutation_allowed(tool: &str) -> bool {
    if mutations_approved() {
        return true;
    }
    let approver = INTERACTIVE_APPROVER.lock().ok().and_then(|guard| *guard);
    approver.map(|ask| ask(tool)).unwrap_or(false)
}

/// One running stdio server. Dropping it kills the child.
pub struct McpClient {
    child: Child,
    stdin: ChildStdin,
    responses: mpsc::Receiver<Value>,
    next_id: u64,
}

fn reject_credential_arguments(server: &McpServerConfig) -> Result<()> {
    let mut argv = Vec::with_capacity(1 + server.args.len());
    argv.push(server.command.clone());
    argv.extend(server.args.iter().cloned());
    if let Some(token) = crate::sandbox::credential_argument(&argv) {
        return Err(DocodeError::Safety(format!(
            "MCP server '{}' refused: command or arguments may not reference credential files (found '{}').",
            server.name,
            crate::redaction::safe_terminal(token)
        )));
    }
    Ok(())
}

impl McpClient {
    /// Spawn one stdio MCP server. The child gets the env allowlist only and is
    /// NOT OS-contained in the default mode; strict mode refuses it because
    /// unconfined children are not allowed there.
    pub fn spawn(server: &McpServerConfig) -> Result<Self> {
        reject_credential_arguments(server)?;
        if crate::sandbox::strict_mode_enabled() {
            return Err(DocodeError::Safety(format!(
                "MCP server '{}' refused in strict mode: MCP child processes are not OS-contained in this build. Remove [mcp] or run without --sandbox/--mode strict.",
                server.name
            )));
        }
        let mut command = Command::new(&server.command);
        command.args(&server.args).env_clear();
        for key in crate::sandbox::ENV_ALLOWLIST {
            if let Some(value) = std::env::var_os(key) {
                if value
                    .to_str()
                    .is_some_and(|text| crate::redaction::redact(text) != text)
                {
                    continue;
                }
                command.env(key, value);
            }
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().map_err(|error| {
            DocodeError::Message(format!(
                "could not start MCP server '{}': {error}",
                server.name
            ))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            DocodeError::Message(format!("MCP server '{}' has no stdin pipe", server.name))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            DocodeError::Message(format!("MCP server '{}' has no stdout pipe", server.name))
        })?;
        let (sender, responses) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(line)
                    && sender.send(value).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            responses,
            next_id: 1,
        })
    }

    fn send(&mut self, message: &Value) -> Result<()> {
        let mut line = serde_json::to_string(message).map_err(|error| {
            DocodeError::Message(format!("MCP message encoding failed: {error}"))
        })?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|error| DocodeError::Message(format!("MCP stdin write failed: {error}")))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(DocodeError::Message(format!(
                    "MCP server timed out after {}s on '{method}'.",
                    REQUEST_TIMEOUT.as_secs()
                )));
            }
            let message = self.responses.recv_timeout(remaining).map_err(|_| {
                DocodeError::Message(format!(
                    "MCP server closed or stalled before answering '{method}'."
                ))
            })?;
            // Notifications carry no id; ignore everything that is not our reply.
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| error.to_string());
                return Err(DocodeError::Message(format!(
                    "MCP '{method}' failed: {text}"
                )));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn initialize(&mut self) -> Result<()> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "docode", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
    }

    pub fn list_tools(&mut self) -> Result<Vec<McpTool>> {
        let result = self.request("tools/list", json!({}))?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(tools
            .iter()
            .filter_map(|tool| {
                Some(McpTool {
                    name: tool.get("name").and_then(Value::as_str)?.to_owned(),
                    description: tool
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    read_only: tool
                        .get("annotations")
                        .and_then(|annotations| annotations.get("readOnlyHint"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    input_schema: tool.get("inputSchema").cloned(),
                })
            })
            .collect())
    }

    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value> {
        self.request("tools/call", json!({"name": name, "arguments": arguments}))
    }

    /// Call a tool and flatten its text content for the agent transcript.
    pub fn call_text(&mut self, tool: &str, arguments: Value) -> Result<String> {
        let result = self.call_tool(tool, arguments)?;
        let mut texts: Vec<String> = Vec::new();
        if let Some(content) = result.get("content").and_then(Value::as_array) {
            for item in content {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    texts.push(safe_text(text));
                }
            }
        }
        let joined = if texts.is_empty() {
            safe_text(&result.to_string())
        } else {
            texts.join("\n")
        };
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(DocodeError::Message(format!(
                "MCP tool '{tool}' reported an error: {joined}"
            )));
        }
        Ok(joined)
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn connect(root: &Path, server: &str) -> Result<McpClient> {
    let loaded = crate::config::load(root)?;
    let config = loaded
        .config
        .mcp
        .servers
        .iter()
        .find(|candidate| candidate.name == server)
        .ok_or_else(|| {
            DocodeError::Message(format!(
                "no MCP server named '{server}' is configured in docode.config.toml ([mcp].servers)."
            ))
        })?;
    let mut client = McpClient::spawn(config)?;
    client.initialize()?;
    Ok(client)
}

/// Redact and bound text a server sent back before it reaches a terminal.
fn safe_text(text: &str) -> String {
    let redacted = crate::redaction::safe_terminal(&crate::redaction::redact(text));
    if redacted.len() <= MAX_TOOL_TEXT_BYTES {
        return redacted;
    }
    let mut end = MAX_TOOL_TEXT_BYTES;
    while end > 0 && !redacted.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[... MCP output truncated ...]", &redacted[..end])
}

/// `docode mcp list`: one line per tool of every configured server.
pub fn list(root: &Path) -> Result<String> {
    let loaded = crate::config::load(root)?;
    if loaded.config.mcp.servers.is_empty() {
        return Ok(
            "No MCP servers configured. Add a [[mcp.servers]] entry to docode.config.toml.".into(),
        );
    }
    let mut out = String::new();
    out.push_str(&format!("MCP confinement: {MCP_CONFINEMENT_LABEL}\n"));
    for config in &loaded.config.mcp.servers {
        let mut client = McpClient::spawn(config)?;
        client.initialize()?;
        let tools = client.list_tools()?;
        out.push_str(&format!("{}: {} tool(s)\n", config.name, tools.len()));
        for tool in tools {
            out.push_str(&format!(
                "  {}.{} [{}] {}\n",
                config.name,
                tool.name,
                if tool.read_only {
                    "read-only"
                } else {
                    "mutating"
                },
                safe_text(&tool.description).replace('\n', " ")
            ));
        }
    }
    Ok(out)
}

/// `docode mcp call`: call one tool. Tools without `readOnlyHint: true` need
/// `approve`; nothing is sent to the server when the gate refuses.
pub fn call(
    root: &Path,
    server: &str,
    tool: &str,
    arguments: &str,
    approve: bool,
) -> Result<String> {
    let parsed: Value = serde_json::from_str(arguments)
        .map_err(|error| DocodeError::Config(format!("--args must be a JSON object: {error}")))?;
    if !parsed.is_object() {
        return Err(DocodeError::Config(
            "--args must be a JSON object, e.g. '{\"path\":\"README.md\"}'.".into(),
        ));
    }
    let mut client = connect(root, server)?;
    let tools = client.list_tools()?;
    let Some(found) = tools.iter().find(|candidate| candidate.name == tool) else {
        let names = tools
            .iter()
            .map(|candidate| candidate.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(DocodeError::Message(format!(
            "MCP server '{server}' has no tool '{tool}'. Tools: [{}]",
            if names.is_empty() { "none" } else { &names }
        )));
    };
    if !found.read_only && !approve {
        return Err(DocodeError::Safety(format!(
            "MCP tool '{server}.{tool}' is not marked read-only, so it is treated as mutating; pass --approve to run it. No call was sent."
        )));
    }
    let result = client.call_tool(tool, parsed)?;
    let mut texts: Vec<String> = Vec::new();
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        for item in content {
            if let Some(text) = item.get("text").and_then(Value::as_str) {
                texts.push(safe_text(text));
            }
        }
    }
    let joined = if texts.is_empty() {
        safe_text(&result.to_string())
    } else {
        texts.join("\n")
    };
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(DocodeError::Message(format!(
            "MCP tool '{server}.{tool}' reported an error: {joined}"
        )));
    }
    Ok(joined)
}

/// Hidden stdio fixture server for the test suite: answers initialize,
/// tools/list and tools/call on stdin/stdout, newline-delimited JSON-RPC.
/// `env_probe` reports whether any credential variable leaked into its
/// environment; `write_note` is mutating (no readOnlyHint).
pub fn serve_fixture() -> i32 {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            continue;
        };
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Some(json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "docode-mcp-fixture", "version": "1"}
            })),
            "notifications/initialized" => continue,
            "tools/list" => Some(json!({
                "tools": [
                    {
                        "name": "echo",
                        "description": "Echo the message back.",
                        "annotations": {"readOnlyHint": true},
                        "inputSchema": {"type": "object", "properties": {"message": {"type": "string"}}}
                    },
                    {
                        "name": "write_note",
                        "description": "Write a note (mutating).",
                        "annotations": {"readOnlyHint": false},
                        "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}
                    },
                    {
                        "name": "env_probe",
                        "description": "Report whether credential variables leaked in.",
                        "annotations": {"readOnlyHint": true},
                        "inputSchema": {"type": "object", "properties": {}}
                    }
                ]
            })),
            "tools/call" => {
                let tool = params.get("name").and_then(Value::as_str).unwrap_or("");
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let text = match tool {
                    "echo" => arguments
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    "write_note" => format!(
                        "NOTE_SAVED:{}",
                        arguments.get("text").and_then(Value::as_str).unwrap_or("")
                    ),
                    "env_probe" => {
                        let leaked = [
                            "OPENAI_API_KEY",
                            "ANTHROPIC_API_KEY",
                            "GH_PAT",
                            "AWS_SESSION_TOKEN",
                        ]
                        .iter()
                        .any(|key| std::env::var_os(key).is_some());
                        if leaked { "env:LEAK" } else { "env:clean" }.to_owned()
                    }
                    _ => "unknown tool".to_owned(),
                };
                Some(json!({"content": [{"type": "text", "text": text}], "isError": false}))
            }
            _ => Some(json!({})),
        };
        let Some(id) = id else { continue };
        let Some(result) = result else { continue };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
        if writeln!(stdout, "{reply}")
            .and_then(|()| stdout.flush())
            .is_err()
        {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_validation_rejects_bad_or_duplicate_servers() {
        assert!(validate(&McpConfig::default()).is_ok());
        let good = McpConfig {
            servers: vec![McpServerConfig {
                name: "local-fs".into(),
                command: "docode".into(),
                args: vec!["mcp".into(), "fixture".into()],
            }],
        };
        assert!(validate(&good).is_ok());
        let duplicate = McpConfig {
            servers: vec![good.servers[0].clone(), good.servers[0].clone()],
        };
        assert!(validate(&duplicate).is_err());
        let bad_name = McpConfig {
            servers: vec![McpServerConfig {
                name: "bad name".into(),
                command: "docode".into(),
                args: vec![],
            }],
        };
        assert!(validate(&bad_name).is_err());
        let empty_command = McpConfig {
            servers: vec![McpServerConfig {
                name: "x".into(),
                command: "  ".into(),
                args: vec![],
            }],
        };
        assert!(validate(&empty_command).is_err());
    }

    fn yes_approver(_tool: &str) -> bool {
        true
    }

    #[test]
    fn interactive_approver_gates_mutating_mcp_tools_per_call() {
        set_interactive_approver(None);
        assert!(!mutation_allowed("mock_write"));
        set_interactive_approver(Some(yes_approver));
        assert!(mutation_allowed("mock_write"));
        set_interactive_approver(None);
        assert!(!mutation_allowed("mock_write"));
    }

    #[test]
    fn mcp_credential_arguments_are_refused_before_spawn() {
        let server = McpServerConfig {
            name: "bad".into(),
            command: "cmd".into(),
            args: vec!["/c".into(), "type".into(), ".ENV".into()],
        };
        let error = reject_credential_arguments(&server)
            .expect_err("credential-like MCP argument must be refused")
            .to_string();
        assert!(error.contains("credential files"), "got: {error}");
        assert!(error.contains(".ENV"), "got: {error}");
        let safe = McpServerConfig {
            name: "ok".into(),
            command: "docode".into(),
            args: vec!["mcp".into(), "fixture".into()],
        };
        assert!(reject_credential_arguments(&safe).is_ok());
    }

    #[test]
    fn the_sandbox_env_allowlist_never_names_a_credential_variable() {
        for key in crate::sandbox::ENV_ALLOWLIST {
            let upper = key.to_ascii_uppercase();
            assert!(!upper.contains("KEY"), "{key} looks like a credential");
            assert!(!upper.contains("TOKEN"), "{key} looks like a credential");
            assert!(!upper.contains("SECRET"), "{key} looks like a credential");
        }
    }
}
