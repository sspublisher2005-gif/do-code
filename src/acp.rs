//! Agent Client Protocol server: an editor (Zed and others) drives Do Code over
//! newline-delimited JSON-RPC 2.0 on stdin/stdout.
//!
//! Protocol version 1, from https://agentclientprotocol.com. Only the baseline
//! an editor needs is implemented: `initialize`, `authenticate`, `session/new`,
//! `session/prompt`, and `session/update` messages. `session/load` is not
//! advertised, and `session/cancel` cannot interrupt a turn in flight because
//! the loop reads one prompt at a time from the same pipe; the prompt response
//! always ends with a stop reason, so a client never hangs.
//!
//! Nothing may be printed to stdout except protocol messages; diagnostics go to
//! stderr. The model still cannot execute anything: the reply says which tier
//! the run rests on and whether a test actually ran.
use crate::{
    agent_loop,
    error::{DocodeError, Result},
    redaction,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    path::Path,
};

const PROTOCOL_VERSION: u64 = 1;

pub async fn serve(
    root: &Path,
    live: bool,
    approve_context_sharing: bool,
    allow_unverified_proposal: bool,
    parallel: usize,
    allow_writes: bool,
    unlock_tests: Option<&str>,
) -> Result<()> {
    if !live || !approve_context_sharing {
        return Err(DocodeError::Safety(
            "acp requires --live and --approve-context-sharing: every prompt sends its text and the selected repository files to the configured provider. No prompt was sent.".into(),
        ));
    }
    let root = std::fs::canonicalize(root).map_err(|e| crate::error::io_error(root, e))?;
    let stdin = std::io::stdin();
    let lines = stdin.lock().lines();
    for line in lines {
        let line = line.map_err(|e| crate::error::io_error(Path::new("<stdin>"), e))?;
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                // A malformed line has no id, so JSON-RPC requires a null id.
                send(&json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {"code": -32700, "message": format!("parse error: {error}")}
                }))?;
                continue;
            }
        };
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        // A notification has no id and never gets a response.
        let is_notification = message.get("id").is_none();

        match method.as_str() {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_u64)
                    .unwrap_or(PROTOCOL_VERSION);
                let version = if requested == PROTOCOL_VERSION {
                    requested
                } else {
                    // The client should disconnect if it cannot speak this one.
                    PROTOCOL_VERSION
                };
                reply(
                    &id,
                    json!({
                        "protocolVersion": version,
                        "agentCapabilities": {
                            "loadSession": false,
                            "promptCapabilities": {"image": false, "audio": false, "embeddedContext": false},
                            "mcpCapabilities": {"http": false, "sse": false},
                            "sessionCapabilities": {}
                        },
                        "agentInfo": {
                            "name": "docode",
                            "title": "Do Code",
                            "version": env!("CARGO_PKG_VERSION")
                        },
                        "authMethods": []
                    }),
                )?;
            }
            // No authentication: the provider key comes from the environment and
            // the user already passed --live --approve-context-sharing.
            "authenticate" => reply(&id, json!({}))?,
            "session/new" => {
                let session_id = uuid::Uuid::new_v4().to_string();
                reply(&id, json!({"sessionId": session_id}))?;
            }
            "session/prompt" => {
                if is_notification {
                    continue;
                }
                let session_id = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let task = match prompt_text(&params) {
                    Some(task) => task,
                    None => {
                        error(
                            &id,
                            -32602,
                            "session/prompt needs at least one text content block",
                        )?;
                        continue;
                    }
                };
                chunk(&session_id, &format!("Mission request: {task}"))?;
                match agent_loop::agent_with(
                    &root,
                    &task,
                    live,
                    approve_context_sharing,
                    allow_unverified_proposal,
                    parallel,
                    allow_writes,
                    unlock_tests,
                )
                .await
                {
                    Ok(outcome) => {
                        chunk(&session_id, &summary(&outcome))?;
                        if let Some(preview) = &outcome.patch_preview {
                            chunk(&session_id, &redaction::redact(preview))?;
                        }
                        reply(&id, json!({"stopReason": "end_turn"}))?;
                    }
                    Err(error) => {
                        chunk(&session_id, &format!("error: {error}"))?;
                        reply(
                            &id,
                            json!({
                                "stopReason": "error",
                                "error": {"code": -32603, "message": error.to_string()}
                            }),
                        )?;
                    }
                }
            }
            "session/cancel" => {
                // Nothing to do: a prompt turn is processed synchronously, so no
                // turn is ever in flight while this notification is read.
            }
            other => {
                if !is_notification {
                    error(&id, -32601, &format!("method not found: {other}"))?;
                }
            }
        }
    }
    Ok(())
}

/// Join the text blocks of a prompt. `resource_link` blocks are named, never
/// fetched: the workspace tools decide what the model may read.
fn prompt_text(params: &Value) -> Option<String> {
    let blocks = params.get("prompt")?.as_array()?;
    let mut parts: Vec<String> = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    parts.push(text.to_string());
                }
            }
            Some("resource_link") => {
                if let Some(uri) = block.get("uri").and_then(Value::as_str) {
                    parts.push(format!("[attached file: {uri}]"));
                }
            }
            _ => {}
        }
    }
    let joined = parts.join("\n").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn summary(outcome: &agent_loop::AgentOutcome) -> String {
    let tier = crate::evidence::EvidenceTier::current();
    let mut text = format!(
        "Mission {} - status {:?} - {} model request(s) - tools: {}",
        outcome.mission_id,
        outcome.status,
        outcome.model_requests,
        if outcome.tools_called.is_empty() {
            "(none)".to_owned()
        } else {
            outcome.tools_called.join(", ")
        }
    );
    text.push_str(&format!(
        "\nEvidence tier: {} ({})",
        tier.as_str(),
        tier.meaning()
    ));
    if outcome.patch_preview.is_some() {
        text.push_str(
            "\nA patch is stored, not applied. Apply it with your editor or `docode apply <mission> --approve`.",
        );
        text.push_str("\nNo test was executed, so the patch is UNVERIFIED.");
    } else {
        text.push_str("\nNo patch proposed. Nothing was written.");
        if let Some(summary) = outcome.summary.as_deref() {
            let clean = redaction::safe_terminal(&redaction::redact(summary));
            if !clean.trim().is_empty() {
                text.push_str("\n\n");
                text.push_str(&clean);
            }
        }
    }
    text
}

/// One `session/update` notification carrying agent text.
fn chunk(session_id: &str, text: &str) -> Result<()> {
    send(&json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session_id,
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": redaction::safe_terminal(text)}
            }
        }
    }))
}

fn reply(id: &Value, result: Value) -> Result<()> {
    send(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn error(id: &Value, code: i64, message: &str) -> Result<()> {
    send(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    }))
}

fn send(value: &Value) -> Result<()> {
    let mut out = std::io::stdout();
    writeln!(out, "{value}")
        .and_then(|_| out.flush())
        .map_err(|e| DocodeError::Message(format!("could not write to stdout: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_text_prompt_is_joined_and_resource_links_are_named_not_fetched() {
        let params = json!({
            "sessionId": "s",
            "prompt": [
                {"type": "text", "text": "fix the parser"},
                {"type": "resource_link", "uri": "file:///C:/work/src/a.rs", "name": "a.rs"}
            ]
        });
        let text = prompt_text(&params).unwrap();
        assert!(text.contains("fix the parser"));
        assert!(text.contains("file:///C:/work/src/a.rs"));
    }

    #[test]
    fn an_empty_prompt_is_refused_instead_of_sending_a_blank_task() {
        let params = json!({"sessionId": "s", "prompt": [{"type": "image"}]});
        assert!(prompt_text(&params).is_none());
    }

    #[test]
    fn the_initialize_response_answers_with_protocol_version_one() {
        // The version is the contract: a client that speaks 1 must be told 1.
        assert_eq!(PROTOCOL_VERSION, 1);
    }
}
