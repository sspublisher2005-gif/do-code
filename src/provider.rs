use crate::{
    audit,
    config::{self, DocodeConfig},
    error::{DocodeError, Result},
    redaction,
};
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const DIAGNOSTIC_PROMPT: &str = "Reply exactly: DOCODE_MODEL_TEST_OK";

#[derive(Clone, Debug, serde::Serialize)]
pub struct UsageReport {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Only populated when the selected provider explicitly reports a USD-denominated cost.
    pub provider_reported_cost_usd: Option<f64>,
}
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// OpenAI-compatible function-calling tool definitions. Kept minimal and
/// aligned with `tools::validate_tool_call` schemas.
///
/// `process.run` is advertised whenever execution is enabled: a qualified
/// driver, or the explicit unvetted opt-in. Telling a model about a tool that
/// policy denies makes it burn turns on guaranteed denials; hiding an
/// executable tool makes the verification path unreachable.
/// One flag keeps the advertisement equal to the policy.
pub fn tool_schemas(process_run_enabled: bool, allow_writes: bool) -> Vec<Value> {
    let mut schemas = vec![
        json!({"type":"function","function":{
            "name":"workspace.list","description":"List files in the workspace. Use to discover the repo structure.",
            "parameters":{"type":"object","properties":{
                "path":{"type":"string","description":"relative path, or a glob (*, ?, ** across folders), default '.'"},
                "recursive":{"type":"boolean"},
                "max_files":{"type":"integer"}
            }}
        }}),
        json!({"type":"function","function":{
            "name":"workspace.read","description":"Read a bounded workspace file (or one symbol's line range with symbol) as line:hash | content. Returns redacted text. Size is capped by the project's configured read limit.",
            "parameters":{"type":"object","properties":{
                "path":{"type":"string","description":"relative file path"},
                "symbol":{"type":"string","description":"optional symbol name: return only that function/struct/class line range"}
            },"required":["path"]}
        }}),
        json!({"type":"function","function":{
            "name":"workspace.search","description":"Search text in workspace files.",
            "parameters":{"type":"object","properties":{
                "query":{"type":"string"},
                "path":{"type":"string"},
                "max_matches":{"type":"integer"}
            },"required":["query"]}
        }}),
    ];
    if allow_writes {
        schemas.push(json!({"type":"function","function":{
            "name":"workspace.write",
            "description":"Create a file, or replace one you have already read. Returns before/after sha256. Prefer a final patch for large or multi-file changes.",
            "parameters":{"type":"object","properties":{
                "path":{"type":"string","description":"workspace-relative file path"},
                "content":{"type":"string","description":"complete file contents"}
            },"required":["path","content"]}
        }}));
        schemas.push(json!({"type":"function","function":{
            "name":"workspace.delete",
            "description":"Delete one file you have already read. Directories are refused.",
            "parameters":{"type":"object","properties":{
                "path":{"type":"string","description":"workspace-relative file path"}
            },"required":["path"]}
        }}));
        schemas.push(json!({"type":"function","function":{
            "name":"workspace.rename",
            "description":"Move one file you have already read to a new workspace-relative path. The target must not exist.",
            "parameters":{"type":"object","properties":{
                "path":{"type":"string","description":"current workspace-relative file path"},
                "new_path":{"type":"string","description":"new workspace-relative file path"}
            },"required":["path","new_path"]}
        }}));
    }
    if process_run_enabled {
        schemas.push(json!({"type":"function","function":{
            "name":"process.run",
            "description":"Run a command in the project workspace inside the containment driver. Returns bounded output and a JSON receipt with the exit code. Use it to run the project's tests and see the failure.",
            "parameters":{"type":"object","properties":{
                "argv":{"type":"array","items":{"type":"string"},"description":"command and arguments, e.g. [\"cargo\",\"test\"]"}
            },"required":["argv"]}
        }}));
    }
    schemas
}

#[derive(Clone, Debug)]
pub struct ModelResponse {
    pub text: String,
    #[allow(dead_code)]
    pub tool_calls: Vec<ToolCall>,
    pub provider: String,
    pub model: String,
    pub request_id: Option<String>,
    pub duration_ms: u128,
    pub usage: UsageReport,
}

pub async fn test_model(
    root: &Path,
    config: &DocodeConfig,
    live: bool,
    approve_context_sharing: bool,
) -> Result<()> {
    let parsed_url = config::validate_base_url(&config.model.base_url)?;
    println!(
        "Provider: {}",
        redaction::safe_terminal(&redaction::redact(&config.model.provider))
    );
    println!(
        "Model: {}",
        redaction::safe_terminal(&redaction::redact(&config.model.model))
    );
    println!("Endpoint: {}", parsed_url.origin().ascii_serialization());
    if !live {
        println!("Configuration check only: no model request was sent.");
        println!("Use --live --approve-context-sharing to send a fixed diagnostic prompt.");
        audit::append(
            root,
            "model.test_configuration",
            "info",
            details([
                ("provider", json!(config.model.provider)),
                ("networkUsed", json!(false)),
            ]),
        )?;
        return Ok(());
    }
    if !approve_context_sharing {
        return Err(DocodeError::Safety("live model test blocked: both --live and --approve-context-sharing are required. No request was sent.".into()));
    }
    if config::is_local_only(config) && !config::is_loopback(&parsed_url) {
        return Err(DocodeError::Safety(
            "local-only mode (config or --offline); remote endpoint is blocked. No request was sent."
                .into(),
        ));
    }
    let api_key = std::env::var(&config.model.api_key_env)
        .ok()
        .filter(|value| !value.trim().is_empty());
    let local_endpoint = config::is_loopback(&parsed_url);
    if api_key.is_none() && !local_endpoint {
        return Err(DocodeError::Provider(format!(
            "set {} in the current shell; Do Code does not save API keys to disk. No request was sent.",
            config.model.api_key_env
        )));
    }
    println!(
        "Live request approved for {}. Only a fixed diagnostic prompt is sent; no workspace, DOCODE.md, or memory is attached. Provider billing and retention policies may apply.",
        parsed_url.origin().ascii_serialization()
    );
    let response = generate_text(root, config, "You are testing a model connection. Do not request or reveal secrets. Reply with the exact text DOCODE_MODEL_TEST_OK and nothing else.", DIAGNOSTIC_PROMPT, 32.min(config.model.max_output_tokens), true, true, None).await?;
    let passed = response.text.trim() == "DOCODE_MODEL_TEST_OK";
    println!(
        "Model test: {}",
        if passed {
            "PASS"
        } else {
            "response received; unexpected diagnostic text"
        }
    );
    println!(
        "Provider: {}; model: {}; duration: {} ms",
        redaction::safe_terminal(&redaction::redact(&response.provider)),
        redaction::safe_terminal(&redaction::redact(&response.model)),
        response.duration_ms
    );
    println!(
        "Token usage: input={}, output={}; provider-reported cost={}",
        display_u64(response.usage.input_tokens),
        display_u64(response.usage.output_tokens),
        display_cost(response.usage.provider_reported_cost_usd)
    );
    let mut extra = details([
        ("provider", json!(response.provider)),
        ("model", json!(response.model)),
        ("durationMs", json!(response.duration_ms)),
        ("inputTokens", optional_number(response.usage.input_tokens)),
        (
            "outputTokens",
            optional_number(response.usage.output_tokens),
        ),
        (
            "providerReportedCostUsd",
            response
                .usage
                .provider_reported_cost_usd
                .map(Value::from)
                .unwrap_or(Value::String("unknown".into())),
        ),
        ("outputMatched", json!(passed)),
        ("networkUsed", json!(true)),
        ("repoOrMemoryAttached", json!(false)),
    ]);
    if let Some(id) = response.request_id {
        extra.insert(
            "providerRequestId".into(),
            Value::String(redaction::redact(&id)),
        );
    }
    audit::append(
        root,
        "model.test",
        if passed { "succeeded" } else { "failed" },
        extra,
    )?;
    if !passed {
        return Err(DocodeError::Provider(
            "provider responded, but the fixed diagnostic response did not match.".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
async fn generate_diagnostic(
    config: &DocodeConfig,
    api_key: Option<&str>,
) -> Result<ModelResponse> {
    let base = config::validate_base_url(&config.model.base_url)?;
    let endpoint = format!("{}/chat/completions", base.as_str().trim_end_matches('/'));
    let client = Client::builder()
        .timeout(Duration::from_millis(config.model.timeout_ms))
        .redirect(Policy::none())
        .build()
        .map_err(|_| DocodeError::Provider("could not initialize HTTPS provider client.".into()))?;
    let body = json!({
        "model": config.model.model,
        "messages": [
            {"role":"system", "content":"You are testing a model connection. Do not request or reveal secrets. Reply with the exact text DOCODE_MODEL_TEST_OK and nothing else."},
            {"role":"user", "content":DIAGNOSTIC_PROMPT}
        ],
        "max_tokens": 32,
        "stream": false
    });
    let mut request = client
        .post(&endpoint)
        .header("content-type", "application/json")
        .json(&body);
    if let Some(key) = api_key {
        request = request.bearer_auth(key);
    }
    let started = Instant::now();
    let mut response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            DocodeError::Provider("provider request timed out.".into())
        } else {
            DocodeError::Provider("provider endpoint could not be reached.".into())
        }
    })?;
    let status = response.status();
    if !status.is_success() {
        // Deliberately do not print response bodies; they may echo credentials or private data.
        return Err(DocodeError::Provider(format!(
            "provider returned HTTP {status}; response body was not logged."
        )));
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_RESPONSE_BYTES as u64)
    {
        return Err(DocodeError::Provider(
            "provider response exceeded the 2 MiB safety limit.".into(),
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| DocodeError::Provider("provider response stream failed.".into()))?
    {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(DocodeError::Provider(
                "provider response exceeded the 2 MiB safety limit.".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    let payload: Value = serde_json::from_slice(&bytes)
        .map_err(|_| DocodeError::Provider("provider response was not valid JSON.".into()))?;
    let text = payload
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            DocodeError::Provider(
                "provider response did not contain text completion content.".into(),
            )
        })?
        .to_owned();
    let token_usage = normalize_usage(&payload);
    Ok(ModelResponse {
        text,
        tool_calls: Vec::new(),
        provider: config.model.provider.clone(),
        model: payload
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(&config.model.model)
            .to_owned(),
        request_id: payload
            .get("id")
            .and_then(Value::as_str)
            .map(redaction::redact),
        duration_ms: started.elapsed().as_millis(),
        usage: token_usage,
    })
}

/// Send an explicitly consented user prompt through one of Do Code's configured provider adapters.
/// This is deliberately a text API; tool execution, browser access and file writes are not exposed here.
#[allow(clippy::too_many_arguments)]
pub async fn generate_text(
    root: &Path,
    config: &DocodeConfig,
    system_prompt: &str,
    user_prompt: &str,
    max_output_tokens: usize,
    live: bool,
    approve_context_sharing: bool,
    tools: Option<&[Value]>,
) -> Result<ModelResponse> {
    let api_key = std::env::var(&config.model.api_key_env)
        .ok()
        .filter(|value| !value.trim().is_empty());
    generate_text_with_key(
        root,
        config,
        system_prompt,
        user_prompt,
        max_output_tokens,
        live,
        approve_context_sharing,
        api_key.as_deref(),
        tools,
    )
    .await
}

/// Extract text from an OpenAI-compatible response message. Text is suppressed
/// only when there is at least one native tool call; an empty `tool_calls` array
/// must not discard textual content (the JSON-text fallback).
/// Describe a payload that carried no usable text, without echoing any model
/// content. Field names and `finish_reason` are enough to tell "the model hit
/// the output cap while reasoning" from "the gateway returned an error body".
fn describe_missing_text(payload: &Value, provider: &str) -> String {
    let choice = payload
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|items| items.first());
    if let Some(choice) = choice {
        let finish = choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .unwrap_or("missing");
        let fields = choice
            .get("message")
            .and_then(Value::as_object)
            .map(|msg| msg.keys().cloned().collect::<Vec<_>>().join(","))
            .unwrap_or_else(|| "missing".into());
        let hint = if finish == "length" {
            " The model used the whole output budget; raise model.max_output_tokens."
        } else {
            ""
        };
        return format!(
            "provider={provider} finish_reason={finish} message_fields=[{fields}].{hint}"
        );
    }
    let fields = payload
        .as_object()
        .map(|obj| obj.keys().cloned().collect::<Vec<_>>().join(","))
        .unwrap_or_else(|| "not an object".into());
    format!("provider={provider} top_level_fields=[{fields}]")
}

/// The one provider failure a second identical request can plausibly fix: a
/// reply that carried no usable text (an empty reasoning turn, a gateway blip).
const MISSING_TEXT: &str = "provider response did not contain a supported text field";

/// True for the missing-text failure, by the message prefix the provider sets.
pub fn is_missing_text(error: &crate::error::DocodeError) -> bool {
    matches!(error, crate::error::DocodeError::Provider(message) if message.starts_with(MISSING_TEXT))
}

/// Provider failures classified before retry/compaction. Only a context
/// overflow is a compaction candidate; refusal and permanent errors must not
/// be retried into a fake success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderErrorClass {
    ContextOverflow,
    RateLimit,
    QuotaExhausted,
    PayloadTooLarge,
    Refusal,
    Auth,
    Transient,
    Other,
}

fn contains_any(lower: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| lower.contains(needle))
}

const PAYLOAD_MARKERS: &[&str] = &[
    "request entity too large",
    "payload too large",
    "request too large",
    "request body is too large",
    "exceeds the body size limit",
    "use a smaller request size",
];
const QUOTA_MARKERS: &[&str] = &[
    "insufficient_quota",
    "usage_not_included",
    "billing_error",
    "quota exceeded",
    "credit limit",
    "out of credits",
];
const RATE_MARKERS: &[&str] = &["rate limit", "too many requests", "throttl"];
const OVERFLOW_MARKERS: &[&str] = &[
    "prompt is too long",
    "input is too long",
    "context window",
    "context length",
    "context_length_exceeded",
    "maximum context",
    "too many tokens",
    "token limit exceeded",
    "reduce the length of the messages",
    "exceeds the model",
];
const AUTH_MARKERS: &[&str] = &[
    "invalid api key",
    "incorrect api key",
    "unauthorized",
    "authentication",
];

pub fn classify_provider_error(status: Option<u16>, body: &str) -> ProviderErrorClass {
    let lower = body.to_ascii_lowercase();
    if status == Some(413) || contains_any(&lower, PAYLOAD_MARKERS) {
        return ProviderErrorClass::PayloadTooLarge;
    }
    if status == Some(402) || contains_any(&lower, QUOTA_MARKERS) {
        return ProviderErrorClass::QuotaExhausted;
    }
    if status == Some(429) || contains_any(&lower, RATE_MARKERS) {
        return ProviderErrorClass::RateLimit;
    }
    if matches!(status, Some(401 | 403)) || contains_any(&lower, AUTH_MARKERS) {
        return ProviderErrorClass::Auth;
    }
    if contains_any(&lower, &["content_filter", "refusal"]) {
        return ProviderErrorClass::Refusal;
    }
    if contains_any(&lower, OVERFLOW_MARKERS) {
        return ProviderErrorClass::ContextOverflow;
    }
    if matches!(status, Some(500 | 502 | 503 | 504)) {
        return ProviderErrorClass::Transient;
    }
    ProviderErrorClass::Other
}

/// True for failures another model route cannot fix.
pub fn is_permanent_provider_error(message: &str) -> bool {
    [
        "REFUSAL:",
        "CONTEXT_OVERFLOW:",
        "PAYLOAD_TOO_LARGE:",
        "QUOTA_EXHAUSTED:",
        "PROVIDER_AUTH:",
    ]
    .iter()
    .any(|prefix| message.starts_with(prefix))
}

fn refusal_reason(payload: &Value, provider: &str) -> Option<String> {
    match provider {
        "anthropic" => {
            if payload.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                return Some("stop_reason=refusal".into());
            }
            if payload
                .get("content")
                .and_then(Value::as_array)
                .is_some_and(|parts| {
                    parts
                        .iter()
                        .any(|part| part.get("type").and_then(Value::as_str) == Some("refusal"))
                })
            {
                return Some("content_type=refusal".into());
            }
        }
        "google" => {
            if let Some(reason) = payload
                .get("promptFeedback")
                .and_then(|feedback| feedback.get("blockReason"))
                .and_then(Value::as_str)
            {
                return Some(format!("blockReason={reason}"));
            }
            if let Some(reason) = payload
                .get("candidates")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("finishReason"))
                .and_then(Value::as_str)
                && matches!(
                    reason,
                    "SAFETY" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" | "RECITATION"
                )
            {
                return Some(format!("finishReason={reason}"));
            }
        }
        _ => {
            let choice = payload
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|items| items.first());
            if let Some(choice) = choice {
                if choice
                    .get("message")
                    .and_then(|message| message.get("refusal"))
                    .and_then(Value::as_str)
                    .is_some_and(|refusal| !refusal.trim().is_empty())
                {
                    return Some("message.refusal".into());
                }
                if choice.get("finish_reason").and_then(Value::as_str) == Some("content_filter") {
                    return Some("finish_reason=content_filter".into());
                }
            }
        }
    }
    None
}

fn extract_openai_text(payload: &Value) -> Option<String> {
    payload
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("message"))
        .and_then(|msg| {
            let has_native = msg
                .get("tool_calls")
                .and_then(Value::as_array)
                .is_some_and(|arr| !arr.is_empty());
            if has_native {
                Some(String::new())
            } else {
                msg.get("content")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }
        })
}

/// Parse OpenAI-compatible `tool_calls` from a provider payload into typed calls.
/// Returns an empty vector for other providers or when no tool_calls are present.
fn parse_native_tool_calls(payload: &Value, provider: &str) -> Vec<ToolCall> {
    if provider != "openai-compatible" && provider != "ollama" {
        return Vec::new();
    }
    payload
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("message"))
        .and_then(|msg| msg.get("tool_calls"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|tc| {
                    Some(ToolCall {
                        id: tc.get("id").and_then(Value::as_str)?.to_owned(),
                        name: tc
                            .get("function")?
                            .get("name")
                            .and_then(Value::as_str)?
                            .to_owned(),
                        arguments: tc
                            .get("function")?
                            .get("arguments")
                            .and_then(Value::as_str)?
                            .to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// No-tools prompt fallback: appended to the system prompt whenever tools are
/// offered, so a model without native function calling can still call tools.
const TOOL_CALL_FALLBACK_HINT: &str = "Tool fallback: if you cannot use native tool calls, emit each tool call as <tool_call>{\"name\":\"<tool name>\",\"arguments\":{...}}</tool_call> (one block per call).";

/// Parse `<tool_call>{"name":"...","arguments":{...}}</tool_call>` blocks that
/// small local models emit when native tool calling is unavailable. Valid
/// blocks are removed from the text and become typed calls; malformed blocks
/// stay in the text so nothing is silently lost.
fn xml_tool_calls(text: &str) -> (String, Vec<ToolCall>) {
    const OPEN: &str = "<tool_call>";
    const CLOSE: &str = "</tool_call>";
    let mut remaining = String::with_capacity(text.len());
    let mut calls = Vec::new();
    let mut cursor = text;
    while let Some(open) = cursor.find(OPEN) {
        let after_open = &cursor[open + OPEN.len()..];
        let Some(close) = after_open.find(CLOSE) else {
            break;
        };
        let end = open + OPEN.len() + close + CLOSE.len();
        let raw = after_open[..close].trim();
        let raw = raw
            .strip_prefix("```json")
            .or_else(|| raw.strip_prefix("```"))
            .unwrap_or(raw);
        let body = raw.strip_suffix("```").unwrap_or(raw).trim();
        let parsed = serde_json::from_str::<Value>(body).ok().and_then(|value| {
            let name = value.get("name").and_then(Value::as_str)?.to_owned();
            let arguments = match value.get("arguments").or_else(|| value.get("parameters")) {
                Some(Value::String(text)) => text.clone(),
                Some(other) => other.to_string(),
                None => "{}".to_owned(),
            };
            Some((name, arguments))
        });
        if let Some((name, arguments)) = parsed {
            remaining.push_str(&cursor[..open]);
            calls.push(ToolCall {
                id: format!("xml-{}", calls.len() + 1),
                name,
                arguments,
            });
        } else {
            remaining.push_str(&cursor[..end]);
        }
        cursor = &cursor[end..];
    }
    remaining.push_str(cursor);
    (remaining.trim().to_owned(), calls)
}

/// Pure parser for OpenAI-compatible SSE frames. Assembles text and tool-call
/// fragments from raw bytes; the live path still requests `stream: false`.
#[allow(dead_code)]
fn parse_sse_chunks(raw: &[u8]) -> (String, Vec<ToolCall>) {
    let mut text = String::new();
    let mut calls: BTreeMap<usize, ToolCall> = BTreeMap::new();
    for line in String::from_utf8_lossy(raw).lines() {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        if data.is_empty() {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let Some(delta) = payload
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("delta"))
        else {
            continue;
        };
        if let Some(content) = delta.get("content").and_then(Value::as_str) {
            text.push_str(content);
        }
        if let Some(fragments) = delta.get("tool_calls").and_then(Value::as_array) {
            for (position, fragment) in fragments.iter().enumerate() {
                let index = fragment
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(position);
                let call = calls.entry(index).or_insert_with(|| ToolCall {
                    id: String::new(),
                    name: String::new(),
                    arguments: String::new(),
                });
                if let Some(id) = fragment
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                {
                    call.id = id.to_owned();
                }
                if let Some(function) = fragment.get("function") {
                    if let Some(name) = function
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                    {
                        call.name = name.to_owned();
                    }
                    if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                        call.arguments.push_str(arguments);
                    }
                }
            }
        }
    }
    let calls = calls
        .into_values()
        .filter(|call| !call.id.is_empty() || !call.name.is_empty() || !call.arguments.is_empty())
        .collect();
    (text, calls)
}

/// Internal core makes provider adapters testable against loopback fixtures without
/// changing process environment variables or requiring a real credential.
// Internal provider-dispatch core; each argument is a distinct required call parameter.
#[allow(clippy::too_many_arguments)]
async fn generate_text_with_key(
    root: &Path,
    config: &DocodeConfig,
    system_prompt: &str,
    user_prompt: &str,
    max_output_tokens: usize,
    live: bool,
    approve_context_sharing: bool,
    key: Option<&str>,
    tools: Option<&[Value]>,
) -> Result<ModelResponse> {
    generate_text_with_key_mode(
        root,
        config,
        system_prompt,
        user_prompt,
        max_output_tokens,
        live,
        approve_context_sharing,
        key,
        tools,
        true,
    )
    .await
}

/// Streaming is only requested for OpenAI-compatible chat completions on a TTY;
/// pipes keep the byte-identical non-streaming JSON path.
fn openai_stream_enabled(provider: &str, stdout_is_terminal: bool) -> bool {
    stdout_is_terminal && matches!(provider, "openai-compatible" | "ollama")
}

#[allow(clippy::too_many_arguments)]
async fn generate_text_with_key_mode(
    root: &Path,
    config: &DocodeConfig,
    system_prompt: &str,
    user_prompt: &str,
    max_output_tokens: usize,
    live: bool,
    approve_context_sharing: bool,
    key: Option<&str>,
    tools: Option<&[Value]>,
    allow_stream: bool,
) -> Result<ModelResponse> {
    if !live || !approve_context_sharing {
        return Err(DocodeError::Safety("model request blocked: pass both --live and --approve-context-sharing. No prompt was sent.".into()));
    }
    if crate::redaction::redact(system_prompt) != system_prompt
        || crate::redaction::redact(user_prompt) != user_prompt
    {
        return Err(DocodeError::Safety("prompt appears to contain a credential. Remove it before a live request; no prompt was sent. Secret detection is heuristic.".into()));
    }
    let base = config::validate_base_url(&config.model.base_url)?;
    if config::is_local_only(config) && !config::is_loopback(&base) {
        return Err(DocodeError::Safety(
            "local-only mode (config or --offline); remote model requests are blocked. No prompt was sent."
                .into(),
        ));
    }
    if !(1..=config.model.max_output_tokens).contains(&max_output_tokens) {
        return Err(DocodeError::Config(
            "requested output token limit must be between 1 and the configured maximum.".into(),
        ));
    }
    let is_local = config::is_loopback(&base);
    if key.is_none() && !is_local && config.model.provider != "ollama" {
        return Err(DocodeError::Provider(format!(
            "set {} in the current shell; Do Code never writes API keys to disk. No prompt was sent.",
            config.model.api_key_env
        )));
    }
    let model_name = validate_model_name(&config.model.model)?;

    // No-tools prompt fallback: providers here add the protocol hint whenever
    // tools are offered, so models without native function calling still call
    // tools through <tool_call> blocks instead of stalling.
    let prompted_system;
    let system_prompt = match tools {
        Some(_) => {
            prompted_system = format!("{system_prompt}\n\n{TOOL_CALL_FALLBACK_HINT}");
            prompted_system.as_str()
        }
        None => system_prompt,
    };

    let (endpoint, mut body) = match config.model.provider.as_str() {
        "openai-compatible" | "ollama" => {
            let mut body = json!({
                "model": model_name,
                "messages": [
                    {"role":"system", "content": system_prompt},
                    {"role":"user", "content": user_prompt}
                ],
                "max_tokens": max_output_tokens,
                "stream": false
            });
            if let Some(tools) = tools {
                body["tools"] = json!(tools);
                body["tool_choice"] = json!("auto");
            }
            (append_endpoint(&base, "chat/completions")?, body)
        }
        "anthropic" => (
            append_endpoint(&base, "messages")?,
            json!({
                "model": model_name,
                "system": system_prompt,
                "messages": [{"role":"user", "content": user_prompt}],
                "max_tokens": max_output_tokens,
                "stream": false
            }),
        ),
        "google" => {
            // Google uses /models/{model}:generateContent and receives its key in a header.
            let clean = base.as_str().trim_end_matches('/');
            let endpoint = url::Url::parse(&format!("{clean}/models/{model_name}:generateContent"))
                .map_err(|_| {
                    DocodeError::Config(
                        "could not construct Google Generative Language endpoint.".into(),
                    )
                })?;
            (
                endpoint,
                json!({
                    "systemInstruction": {"parts": [{"text": system_prompt}]},
                    "contents": [{"role": "user", "parts": [{"text": user_prompt}]}],
                    "generationConfig": {"maxOutputTokens": max_output_tokens, "temperature": 0.2}
                }),
            )
        }
        provider => {
            return Err(DocodeError::Config(format!(
                "unsupported model provider '{provider}'."
            )));
        }
    };
    let streaming = allow_stream
        && openai_stream_enabled(
            &config.model.provider,
            std::io::IsTerminal::is_terminal(&std::io::stdout()),
        );
    if streaming {
        body["stream"] = json!(true);
    }

    let client = Client::builder()
        .timeout(Duration::from_millis(config.model.timeout_ms))
        .redirect(Policy::none())
        .build()
        .map_err(|_| {
            DocodeError::Provider("could not initialize a bounded provider client.".into())
        })?;
    let mut request = client
        .post(endpoint.clone())
        .header("content-type", "application/json");
    match config.model.provider.as_str() {
        "anthropic" => {
            let key = key.ok_or_else(|| {
                DocodeError::Provider(
                    "Anthropic provider requires an API key; no request was sent.".into(),
                )
            })?;
            let value = reqwest::header::HeaderValue::from_str(key).map_err(|_| {
                DocodeError::Provider(
                    "API key contains invalid header characters; no request was sent.".into(),
                )
            })?;
            request = request
                .header("x-api-key", value)
                .header("anthropic-version", "2023-06-01");
        }
        "google" => {
            let key = key.ok_or_else(|| {
                DocodeError::Provider(
                    "Google provider requires an API key; no request was sent.".into(),
                )
            })?;
            let value = reqwest::header::HeaderValue::from_str(key).map_err(|_| {
                DocodeError::Provider(
                    "API key contains invalid header characters; no request was sent.".into(),
                )
            })?;
            request = request.header("x-goog-api-key", value);
        }
        "openai-compatible" => {
            if let Some(key) = key {
                request = request.bearer_auth(key);
            }
        }
        "ollama" => {
            if let Some(key) = key {
                request = request.bearer_auth(key);
            }
        }
        _ => {}
    }
    let started = Instant::now();
    // Unified retry policy (one bound for every transient failure): a
    // connection reset/closed-before-response, or a retryable HTTP status
    // (429/500/502/503/504), is retried up to MAX_PROVIDER_RETRIES times
    // with exponential backoff honoring Retry-After. Non-retryable
    // statuses (401/403/404/400...) and timeouts never retry. A sustained
    // 429 surfaces as RATE_LIMITED so the workflow can pause the mission
    // with all state preserved instead of failing it (no work is lost).
    const MAX_PROVIDER_RETRIES: u32 = 3;
    // Free/compatible endpoints commonly throttle per minute. A 429 gets more
    // patient retries than a 5xx blip so a transient rate limit does not fail a
    // mission (and a Retry-After header is honored up to 60 s).
    const MAX_RATE_LIMIT_RETRIES: u32 = 6;
    let prepared = request.json(&body);
    let mut response = None;
    for attempt in 0..=MAX_RATE_LIMIT_RETRIES {
        let attempt_request = prepared.try_clone().ok_or_else(|| {
            DocodeError::Provider("could not prepare the provider request.".into())
        })?;
        match attempt_request.send().await {
            Ok(sent) => {
                let status = sent.status().as_u16();
                let retry_limit = if status == 429 {
                    MAX_RATE_LIMIT_RETRIES
                } else {
                    MAX_PROVIDER_RETRIES
                };
                if is_retryable_status(status) && attempt < retry_limit {
                    let retry_after_ms = sent
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.trim().parse::<u64>().ok())
                        .map(|secs| secs.saturating_mul(1_000));
                    let delay = if status == 429 {
                        rate_limit_delay_ms(attempt, retry_after_ms)
                    } else {
                        backoff_delay_ms(attempt, retry_after_ms)
                    };
                    tokio::time::sleep(Duration::from_millis(jittered_delay_ms(delay))).await;
                    continue;
                }
                response = Some(sent);
                break;
            }
            Err(error)
                if attempt < MAX_PROVIDER_RETRIES && (error.is_connect() || error.is_request()) =>
            {
                tokio::time::sleep(Duration::from_millis(jittered_delay_ms(backoff_delay_ms(
                    attempt, None,
                ))))
                .await;
            }
            Err(error) => {
                if error.is_timeout() {
                    return Err(DocodeError::Provider("provider request timed out.".into()));
                }
                return Err(DocodeError::Provider(
                    "provider endpoint could not be reached; endpoint details were not logged."
                        .into(),
                ));
            }
        }
    }
    let mut response = response
        .ok_or_else(|| DocodeError::Provider("provider request could not be completed.".into()))?;
    let status = response.status();
    if !status.is_success() {
        let mut error_bytes = Vec::new();
        while let Ok(Some(chunk)) = response.chunk().await {
            if error_bytes.len().saturating_add(chunk.len()) > 64 * 1024 {
                break;
            }
            error_bytes.extend_from_slice(&chunk);
        }
        let error_body = String::from_utf8_lossy(&error_bytes);
        return Err(match classify_provider_error(Some(status.as_u16()), &error_body) {
            ProviderErrorClass::ContextOverflow => DocodeError::Provider(
                "CONTEXT_OVERFLOW: provider rejected the prompt as too long; no response was accepted."
                    .into(),
            ),
            ProviderErrorClass::PayloadTooLarge => DocodeError::Provider(
                "PAYLOAD_TOO_LARGE: provider rejected the request size; no response was accepted."
                    .into(),
            ),
            ProviderErrorClass::QuotaExhausted => DocodeError::Provider(
                "QUOTA_EXHAUSTED: provider quota or billing limit reached; no response was accepted."
                    .into(),
            ),
            ProviderErrorClass::RateLimit => DocodeError::Provider(
                "RATE_LIMITED: provider rate limit persisted after retries; response body was not logged. Mission state is preserved."
                    .into(),
            ),
            ProviderErrorClass::Auth => DocodeError::Provider(format!(
                "PROVIDER_AUTH: provider rejected authentication (HTTP {status}); response body was not logged."
            )),
            ProviderErrorClass::Refusal => DocodeError::Provider(
                "REFUSAL: provider refused the request; no response was accepted.".into(),
            ),
            ProviderErrorClass::Transient | ProviderErrorClass::Other => {
                DocodeError::Provider(format!(
                    "provider returned HTTP {status}; response body was not logged."
                ))
            }
        });
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_RESPONSE_BYTES as u64)
    {
        return Err(DocodeError::Provider(
            "provider response exceeded the 2 MiB safety limit.".into(),
        ));
    }
    if streaming {
        match read_streaming_response(
            root,
            config,
            system_prompt,
            user_prompt,
            response,
            model_name,
            started,
        )
        .await?
        {
            StreamingResult::Response(reply) => return Ok(reply),
            StreamingResult::Fallback => {
                return Box::pin(generate_text_with_key_mode(
                    root,
                    config,
                    system_prompt,
                    user_prompt,
                    max_output_tokens,
                    live,
                    approve_context_sharing,
                    key,
                    tools,
                    false,
                ))
                .await;
            }
        }
    }
    let mut stream = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream
        .chunk()
        .await
        .map_err(|_| DocodeError::Provider("provider response stream failed.".into()))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(DocodeError::Provider(
                "provider response exceeded the 2 MiB safety limit.".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    let payload: Value = serde_json::from_slice(&bytes)
        .map_err(|_| DocodeError::Provider("provider response was not valid JSON.".into()))?;
    if let Some(reason) = refusal_reason(&payload, &config.model.provider) {
        return Err(DocodeError::Provider(format!(
            "REFUSAL: provider refused the request ({reason}); no completion was recorded."
        )));
    }
    let text = match config.model.provider.as_str() {
        "anthropic" => payload
            .get("content")
            .and_then(Value::as_array)
            .and_then(|parts| {
                parts
                    .iter()
                    .find(|part| part.get("type").and_then(Value::as_str) == Some("text"))
            })
            .and_then(|part| part.get("text"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        "google" => payload
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("content"))
            .and_then(|content| content.get("parts"))
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("")
            }),
        _ => extract_openai_text(&payload),
    }
    .ok_or_else(|| {
        // Say *why* there was no text: a reasoning model that spent the whole
        // output budget (`finish_reason=length`) otherwise looks like a broken
        // provider, and the operator has no way to tell.
        DocodeError::Provider(format!(
            "{MISSING_TEXT} ({}).",
            describe_missing_text(&payload, &config.model.provider)
        ))
    })?;
    if text.len() > MAX_RESPONSE_BYTES {
        return Err(DocodeError::Provider(
            "provider text exceeded the response safety limit.".into(),
        ));
    }
    let usage_json = match config.model.provider.as_str() {
        "anthropic" => json!({
            "input_tokens": payload.get("usage").and_then(|u| u.get("input_tokens")).cloned().unwrap_or(Value::Null),
            "output_tokens": payload.get("usage").and_then(|u| u.get("output_tokens")).cloned().unwrap_or(Value::Null),
            "cost_usd": payload.get("usage").and_then(|u| u.get("cost_usd")).cloned().unwrap_or(Value::Null)
        }),
        "google" => json!({
            "input_tokens": payload.get("usageMetadata").and_then(|u| u.get("promptTokenCount")).cloned().unwrap_or(Value::Null),
            "output_tokens": payload.get("usageMetadata").and_then(|u| u.get("candidatesTokenCount")).cloned().unwrap_or(Value::Null)
        }),
        _ => payload.get("usage").cloned().unwrap_or(Value::Null),
    };
    let token_usage = UsageReport {
        input_tokens: usage_json
            .get("prompt_tokens")
            .or_else(|| usage_json.get("input_tokens"))
            .and_then(Value::as_u64),
        output_tokens: usage_json
            .get("completion_tokens")
            .or_else(|| usage_json.get("output_tokens"))
            .and_then(Value::as_u64),
        provider_reported_cost_usd: usage_json
            .get("cost_usd")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n >= 0.0),
    };
    let model = payload
        .get("model")
        .or_else(|| payload.get("modelVersion"))
        .and_then(Value::as_str)
        .unwrap_or(model_name)
        .to_owned();
    let request_id = payload
        .get("id")
        .or_else(|| payload.get("responseId"))
        .and_then(Value::as_str)
        .map(redaction::redact);
    audit::append(
        root,
        "model.generate",
        "succeeded",
        details([
            ("provider", json!(config.model.provider)),
            ("model", json!(model)),
            ("durationMs", json!(started.elapsed().as_millis())),
            ("inputTokens", optional_number(token_usage.input_tokens)),
            ("outputTokens", optional_number(token_usage.output_tokens)),
            (
                "providerReportedCostUsd",
                token_usage
                    .provider_reported_cost_usd
                    .map(Value::from)
                    .unwrap_or(Value::String("unknown".into())),
            ),
            ("promptBytes", json!(user_prompt.len())),
            ("systemBytes", json!(system_prompt.len())),
            ("networkUsed", json!(true)),
        ]),
    )?;
    let mut text = text;
    let mut tool_calls = parse_native_tool_calls(&payload, &config.model.provider);
    if tool_calls.is_empty() {
        let (without, parsed) = xml_tool_calls(&text);
        if !parsed.is_empty() {
            text = without;
            tool_calls = parsed;
        }
    }

    Ok(ModelResponse {
        text,
        tool_calls,
        provider: config.model.provider.clone(),
        model,
        request_id,
        duration_ms: started.elapsed().as_millis(),
        usage: token_usage,
    })
}

enum StreamingResult {
    Response(ModelResponse),
    Fallback,
}

/// Read an OpenAI-compatible SSE response on a TTY. Text deltas are shown as
/// they arrive; once anything was shown the request is never silently retried.
/// A failure before any output returns `Fallback` so the caller makes one
/// non-streaming attempt with a visible stderr note.
async fn read_streaming_response(
    root: &Path,
    config: &DocodeConfig,
    system_prompt: &str,
    user_prompt: &str,
    response: reqwest::Response,
    model_name: &str,
    started: Instant,
) -> Result<StreamingResult> {
    let mut response = response;
    use std::io::Write as _;
    let timeout_ms = config.model.timeout_ms.max(1);
    let mut bytes = Vec::new();
    let mut line_buf = String::new();
    let mut shown = false;
    loop {
        let chunk = match tokio::time::timeout(Duration::from_millis(timeout_ms), response.chunk())
            .await
        {
            Ok(Ok(Some(chunk))) => chunk,
            Ok(Ok(None)) => break,
            Ok(Err(_)) | Err(_) => {
                if shown {
                    return Err(DocodeError::Provider(
                        "INTERRUPTED: streaming output was already shown before the stream failed; no retry was sent."
                            .into(),
                    ));
                }
                eprintln!(
                    "streaming response failed before any output; falling back to non-streaming once."
                );
                return Ok(StreamingResult::Fallback);
            }
        };
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(DocodeError::Provider(
                if shown {
                    "INTERRUPTED: streaming output was already shown before the response limit was reached; no retry was sent."
                } else {
                    "provider response exceeded the 2 MiB safety limit."
                }
                .into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
        line_buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(position) = line_buf.find('\n') {
            let line = line_buf[..position].trim_end_matches('\r').to_owned();
            line_buf.drain(..=position);
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                continue;
            };
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if let Some(content) = value
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("delta"))
                .and_then(|delta| delta.get("content"))
                .and_then(Value::as_str)
                && !content.is_empty()
            {
                shown = true;
                print!("{}", redaction::safe_terminal(&redaction::redact(content)));
                let _ = std::io::stdout().flush();
            }
        }
    }
    let (text, tool_calls) = parse_sse_chunks(&bytes);
    if text.is_empty() && tool_calls.is_empty() {
        if shown {
            return Err(DocodeError::Provider(
                "INTERRUPTED: streaming output was shown but no complete response arrived; no retry was sent."
                    .into(),
            ));
        }
        eprintln!(
            "streaming response contained no usable SSE deltas; falling back to non-streaming once."
        );
        return Ok(StreamingResult::Fallback);
    }
    if shown {
        println!();
    }
    let usage = UsageReport {
        input_tokens: None,
        output_tokens: None,
        provider_reported_cost_usd: None,
    };
    let model = model_name.to_owned();
    audit::append(
        root,
        "model.generate",
        "succeeded",
        details([
            ("provider", json!(config.model.provider)),
            ("model", json!(model)),
            ("durationMs", json!(started.elapsed().as_millis())),
            ("inputTokens", Value::Null),
            ("outputTokens", Value::Null),
            ("providerReportedCostUsd", json!("unknown")),
            ("promptBytes", json!(user_prompt.len())),
            ("systemBytes", json!(system_prompt.len())),
            ("networkUsed", json!(true)),
            ("streamed", json!(true)),
        ]),
    )?;
    let mut text = text;
    let mut tool_calls = tool_calls;
    if tool_calls.is_empty() {
        let (without, parsed) = xml_tool_calls(&text);
        if !parsed.is_empty() {
            text = without;
            tool_calls = parsed;
        }
    }
    Ok(StreamingResult::Response(ModelResponse {
        text,
        tool_calls,
        provider: config.model.provider.clone(),
        model,
        request_id: None,
        duration_ms: started.elapsed().as_millis(),
        usage,
    }))
}

/// Transient HTTP statuses worth one more attempt: rate limiting and
/// classic upstream blips. Auth/config/client errors are never retried.
fn is_retryable_status(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}

/// Exponential backoff with a 5 s ceiling: 250 ms -> 500 ms -> 1 s ...
/// An explicit Retry-After (in ms here) wins but is still capped.
fn backoff_delay_ms(attempt: u32, retry_after_ms: Option<u64>) -> u64 {
    const CAP_MS: u64 = 5_000;
    let backoff = 250_u64.saturating_mul(1_u64 << attempt.min(16)).min(CAP_MS);
    match retry_after_ms {
        Some(delay) => delay.min(CAP_MS),
        None => backoff,
    }
}

/// Rate-limit retry delay (HTTP 429): honor a numeric Retry-After up to 60 s;
/// otherwise 1 s, 2 s, 4 s ... capped at 30 s. More patient than the 5xx
/// backoff because free endpoints commonly throttle per minute.
fn rate_limit_delay_ms(attempt: u32, retry_after_ms: Option<u64>) -> u64 {
    const RETRY_AFTER_CAP_MS: u64 = 60_000;
    const BACKOFF_CAP_MS: u64 = 30_000;
    let backoff = 1_000_u64
        .saturating_mul(1_u64 << attempt.min(6))
        .min(BACKOFF_CAP_MS);
    match retry_after_ms {
        Some(delay) => delay.min(RETRY_AFTER_CAP_MS),
        None => backoff,
    }
}

/// Add 0..25% positive jitter so parallel clients on a free endpoint do not
/// retry in lockstep. Derived from the clock without a rand dependency; a zero
/// base (explicit Retry-After: 0) stays zero.
fn jittered_delay_ms(base_ms: u64) -> u64 {
    const MAX_JITTER_PERCENT: u64 = 25;
    if base_ms == 0 {
        return 0;
    }
    let spread = (base_ms / 100).saturating_mul(MAX_JITTER_PERCENT).max(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    base_ms.saturating_add(nanos % spread)
}

/// Provider model IDs commonly contain `/` (e.g. `deepseek/deepseek-v4.1-flash`).
/// Reject only characters that are unsafe in any downstream context; a slash is
/// not a path separator here because the router parses targets with `split_once('/')`.
fn validate_model_name(model_name: &str) -> Result<&str> {
    let name = model_name.trim();
    if name.is_empty() || name.len() > 256 || name.contains('\\') || name.contains('\0') {
        return Err(DocodeError::Config(
            "model identifier is empty, oversized, or contains an unsafe character.".into(),
        ));
    }
    Ok(name)
}

fn append_endpoint(base: &url::Url, suffix: &str) -> Result<url::Url> {
    let value = format!(
        "{}/{}",
        base.as_str().trim_end_matches('/'),
        suffix.trim_start_matches('/')
    );
    url::Url::parse(&value).map_err(|_| {
        DocodeError::Config("configured provider endpoint could not be constructed.".into())
    })
}

// NOTE: generic usage-normalization helper used only by the #[cfg(test)] fixture path
// (generate_diagnostic/tests below); the production path in generate_text() above has since
// grown provider-specific (anthropic/google) field mapping inline and does not call this.
// Not a missing wire-up -- kept for test coverage of the generic-provider usage shape.
#[allow(dead_code)]
pub fn normalize_usage(payload: &Value) -> UsageReport {
    let usage = payload.get("usage").unwrap_or(&Value::Null);
    UsageReport {
        input_tokens: usage
            .get("prompt_tokens")
            .or_else(|| usage.get("input_tokens"))
            .and_then(Value::as_u64),
        output_tokens: usage
            .get("completion_tokens")
            .or_else(|| usage.get("output_tokens"))
            .and_then(Value::as_u64),
        provider_reported_cost_usd: usage
            .get("cost_usd")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0),
    }
}
fn details<const N: usize>(pairs: [(&str, Value); N]) -> BTreeMap<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}
fn display_u64(value: Option<u64>) -> String {
    value
        .map(|n| n.to_string())
        .unwrap_or_else(|| "unknown".into())
}
fn optional_number(value: Option<u64>) -> Value {
    value
        .map(Value::from)
        .unwrap_or(Value::String("unknown".into()))
}
fn display_cost(value: Option<f64>) -> String {
    value
        .map(|n| format!("${n:.6} (provider-reported)"))
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DocodeConfig;

    #[test]
    fn model_ids_with_slash_are_valid() {
        // TokenRouter/OpenRouter/Together style IDs use a slash.
        assert_eq!(
            validate_model_name("deepseek/deepseek-v4.1-flash-1017-free").unwrap(),
            "deepseek/deepseek-v4.1-flash-1017-free"
        );
        assert_eq!(
            validate_model_name("  deepseek-flash  ").unwrap(),
            "deepseek-flash"
        );
    }

    #[test]
    fn unsafe_model_ids_are_rejected() {
        assert!(validate_model_name("").is_err());
        assert!(validate_model_name("   ").is_err());
        assert!(validate_model_name("bad\\name").is_err());
        assert!(validate_model_name("bad\0name").is_err());
        assert!(validate_model_name(&"x".repeat(257)).is_err());
    }

    #[test]
    fn a_response_without_text_says_why() {
        let spent_budget = json!({
            "choices": [{"finish_reason": "length", "message": {"role": "assistant", "content": null, "reasoning_content": "SECRET-REASONING"}}]
        });
        let why = describe_missing_text(&spent_budget, "openai-compatible");
        assert!(why.contains("finish_reason=length"), "{why}");
        assert!(why.contains("reasoning_content"), "{why}");
        assert!(why.contains("raise model.max_output_tokens"), "{why}");
        // Nothing of the model's own text leaks into the message.
        assert!(!why.contains("SECRET-REASONING"), "{why}");

        let error_body = json!({"error": {"message": "no such model"}});
        let why = describe_missing_text(&error_body, "openai-compatible");
        assert_eq!(why, "provider=openai-compatible top_level_fields=[error]");
    }

    #[test]
    fn parses_native_tool_calls() {
        let payload = json!({
            "choices": [{"message": {"role":"assistant", "content": null, "tool_calls": [
                {"id":"call_1","type":"function","function":{"name":"workspace.read","arguments":"{\"path\":\"src/main.rs\"}"}},
                {"id":"call_2","type":"function","function":{"name":"workspace.list","arguments":"{}"}}
            ]}}]
        });
        let calls = parse_native_tool_calls(&payload, "openai-compatible");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].name, "workspace.read");
        assert!(calls[0].arguments.contains("src/main.rs"));
        assert_eq!(calls[1].name, "workspace.list");
    }

    #[test]
    fn empty_tool_calls_preserves_text_content() {
        // Regression: a provider emitting textual JSON with an empty tool_calls
        // array must NOT lose its answer (the JSON-text fallback path).
        let payload = json!({
            "choices": [{"message": {
                "role":"assistant",
                "content":"{\"final\":{\"summary\":\"x\",\"files\":[]}}",
                "tool_calls":[]
            }}]
        });
        assert_eq!(
            extract_openai_text(&payload).as_deref(),
            Some("{\"final\":{\"summary\":\"x\",\"files\":[]}}")
        );
        assert!(parse_native_tool_calls(&payload, "openai-compatible").is_empty());
    }

    #[test]
    fn native_tool_calls_empty_for_other_providers() {
        let payload = json!({"choices": [{"message": {"tool_calls": [{"id":"x","function":{"name":"f","arguments":"{}"}}]}}]});
        assert!(parse_native_tool_calls(&payload, "anthropic").is_empty());
        assert!(parse_native_tool_calls(&payload, "google").is_empty());
    }

    fn sse_frame(delta: Value) -> String {
        format!("data: {{\"choices\":[{{\"delta\":{delta}}}]}}\n\n")
    }

    #[test]
    fn sse_text_deltas_assemble_in_order() {
        let raw = [
            sse_frame(json!({"content": "Hé"})),
            sse_frame(json!({"content": "llo, "})),
            "data: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\r\n\r\n".to_owned(),
            "data: [DONE]\n\n".to_owned(),
            sse_frame(json!({"content": "after done"})),
        ]
        .concat();
        let (text, calls) = parse_sse_chunks(raw.as_bytes());
        assert_eq!(text, "Héllo, world");
        assert!(calls.is_empty());
    }

    #[test]
    fn sse_tool_call_fragments_assemble_across_chunks() {
        let raw = [
            sse_frame(json!({"tool_calls": [{
                "index": 0, "id": "call_1", "type": "function",
                "function": {"name": "workspace.read", "arguments": ""}
            }]})),
            sse_frame(json!({"tool_calls": [{
                "index": 1, "id": "call_2", "type": "function",
                "function": {"name": "workspace.list", "arguments": "{}"}
            }]})),
            sse_frame(json!({"tool_calls": [{"index": 0,
                "function": {"arguments": "{\"path\":"}}]})),
            sse_frame(json!({"tool_calls": [{"index": 0,
                "function": {"arguments": "\"src/main.rs\"}"}}]})),
            "data: [DONE]\n\n".to_owned(),
        ]
        .concat();
        let (text, calls) = parse_sse_chunks(raw.as_bytes());
        assert_eq!(text, "");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].name, "workspace.read");
        assert_eq!(calls[0].arguments, "{\"path\":\"src/main.rs\"}");
        assert_eq!(calls[1].id, "call_2");
        assert_eq!(calls[1].name, "workspace.list");
        assert_eq!(calls[1].arguments, "{}");
    }

    #[test]
    fn sse_tool_calls_without_index_keep_array_order() {
        let raw = [
            ": keepalive\n\n".to_owned(),
            "data: not-json\n\n".to_owned(),
            sse_frame(json!({"tool_calls": [
                {"id": "a", "function": {"name": "one", "arguments": "{"}},
                {"id": "b", "function": {"name": "two", "arguments": "}"}}
            ]})),
        ]
        .concat();
        let (_, calls) = parse_sse_chunks(raw.as_bytes());
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "one");
        assert_eq!(calls[1].name, "two");
    }

    #[test]
    fn tool_schemas_match_policy_exactly() {
        let unqualified = crate::provider::tool_schemas(false, false);
        assert_eq!(unqualified.len(), 3);
        assert_eq!(unqualified[0]["function"]["name"], "workspace.list");
        assert_eq!(unqualified[1]["function"]["name"], "workspace.read");
        assert_eq!(unqualified[2]["function"]["name"], "workspace.search");

        let writes = crate::provider::tool_schemas(false, true);
        assert_eq!(writes.len(), 6);
        assert_eq!(writes[3]["function"]["name"], "workspace.write");
        assert_eq!(writes[4]["function"]["name"], "workspace.delete");
        assert_eq!(writes[5]["function"]["name"], "workspace.rename");
        assert_eq!(
            writes[3]["function"]["parameters"]["required"][1],
            "content"
        );

        let qualified = crate::provider::tool_schemas(true, false);
        assert_eq!(qualified.len(), 4);
        assert_eq!(qualified[3]["function"]["name"], "process.run");
        assert_eq!(
            qualified[3]["function"]["parameters"]["required"][0],
            "argv"
        );

        let all = crate::provider::tool_schemas(true, true);
        assert_eq!(all.len(), 7);
        assert_eq!(all[6]["function"]["name"], "process.run");
    }
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    /// Serves one queued response per connection, in order. Used to test
    /// retry behavior (429/5xx then success) without flaky timing.
    async fn local_server_sequence(responses: Vec<String>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });
        format!("http://{address}/v1")
    }

    #[test]
    fn retryable_statuses_are_exactly_the_transient_set() {
        assert!(is_retryable_status(429));
        assert!(is_retryable_status(500));
        assert!(is_retryable_status(502));
        assert!(is_retryable_status(503));
        assert!(is_retryable_status(504));
        assert!(!is_retryable_status(401));
        assert!(!is_retryable_status(403));
        assert!(!is_retryable_status(404));
        assert!(!is_retryable_status(400));
        assert!(!is_retryable_status(200));
    }

    #[test]
    fn backoff_honors_retry_after_and_caps_at_five_seconds() {
        assert_eq!(backoff_delay_ms(0, Some(0)), 0);
        assert_eq!(backoff_delay_ms(0, Some(2_000)), 2_000);
        assert_eq!(backoff_delay_ms(1, None), 500);
        assert_eq!(backoff_delay_ms(2, None), 1_000);
        assert_eq!(backoff_delay_ms(5, None), 5_000);
        assert_eq!(backoff_delay_ms(6, None), 5_000);
        assert_eq!(backoff_delay_ms(9, Some(999_000)), 5_000);
    }

    #[test]
    fn backoff_jitter_stays_between_base_and_quarter_more() {
        assert_eq!(jittered_delay_ms(0), 0);
        for base in [1_u64, 250, 1_000, 4_000, 5_000] {
            let spread = (base / 100 * 25).max(1);
            for _ in 0..20 {
                let delay = jittered_delay_ms(base);
                assert!(delay >= base, "{delay} < {base}");
                assert!(delay <= base + spread, "{delay} > {base}+{spread}");
            }
        }
    }

    #[test]
    fn rate_limit_backoff_is_more_patient_and_honors_retry_after() {
        assert_eq!(rate_limit_delay_ms(0, None), 1_000);
        assert_eq!(rate_limit_delay_ms(1, None), 2_000);
        assert_eq!(rate_limit_delay_ms(10, None), 30_000);
        assert_eq!(rate_limit_delay_ms(0, Some(10_000)), 10_000);
        assert_eq!(rate_limit_delay_ms(0, Some(300_000)), 60_000);
        assert_eq!(rate_limit_delay_ms(0, Some(0)), 0);
    }

    #[tokio::test]
    async fn rate_limit_is_retried_with_backoff_then_succeeds() {
        let body = r#"{"choices":[{"message":{"content":"RETRY_OK"}}],"usage":{"prompt_tokens":1,"completion_tokens":2}}"#;
        let base_url = local_server_sequence(vec![
            http_response("429 Too Many Requests", "slow down", "Retry-After: 0\r\n"),
            http_response("503 Service Unavailable", "try again", "Retry-After: 0\r\n"),
            http_response("200 OK", body, ""),
        ])
        .await;
        let mut config = local_config(base_url);
        config.model.provider = "openai-compatible".into();
        config.model.model = "fixture".into();
        let result = generate_text_with_key(
            std::path::Path::new("."),
            &config,
            "sys",
            "user",
            128,
            true,
            true,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.text, "RETRY_OK");
    }

    #[tokio::test]
    async fn sustained_rate_limit_reports_rate_limited_without_body_leak() {
        let limited = http_response(
            "429 Too Many Requests",
            "secret-queue-details",
            "Retry-After: 0\r\n",
        );
        // One per attempt: MAX_RATE_LIMIT_RETRIES = 6 means seven attempts.
        let base_url = local_server_sequence(vec![limited; 7]).await;
        let mut config = local_config(base_url);
        config.model.provider = "openai-compatible".into();
        config.model.model = "fixture".into();
        let error = generate_text_with_key(
            std::path::Path::new("."),
            &config,
            "sys",
            "user",
            128,
            true,
            true,
            None,
            None,
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("RATE_LIMITED"), "got: {error}");
        assert!(!error.contains("secret-queue-details"));
    }

    fn http_response(status: &str, body: &str, extra_headers: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}",
            body.len()
        )
    }

    async fn local_server(response: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });
        format!("http://{address}/v1")
    }

    fn local_config(base_url: String) -> DocodeConfig {
        let mut config = DocodeConfig::default();
        config.model.base_url = base_url;
        config.model.timeout_ms = 1_000;
        config
    }

    async fn local_server_capture_headers(
        response: String,
    ) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut collected = vec![0_u8; 16 * 1024];
            let n = stream.read(&mut collected).await.unwrap_or(0);
            collected.truncate(n);
            stream.write_all(response.as_bytes()).await.unwrap();
            let _ = stream.flush().await;
            String::from_utf8_lossy(&collected).into_owned()
        });
        (format!("http://{address}/v1"), server)
    }

    #[tokio::test]
    async fn diagnostic_success_parses_text_tokens_and_provider_reported_cost() {
        let body = r#"{"id":"req-fixture","model":"fixture-model","choices":[{"message":{"content":"DOCODE_MODEL_TEST_OK"}}],"usage":{"prompt_tokens":3,"completion_tokens":4,"cost_usd":0.0002}}"#;
        let base_url = local_server(http_response("200 OK", body, "")).await;
        let result = generate_diagnostic(&local_config(base_url), None)
            .await
            .unwrap();
        assert_eq!(result.text, "DOCODE_MODEL_TEST_OK");
        assert_eq!(result.model, "fixture-model");
        assert_eq!(result.request_id.as_deref(), Some("req-fixture"));
        assert_eq!(result.usage.input_tokens, Some(3));
        assert_eq!(result.usage.output_tokens, Some(4));
        assert_eq!(result.usage.provider_reported_cost_usd, Some(0.0002));
    }

    #[tokio::test]
    async fn sends_configured_bearer_token_in_authorization_header() {
        let body = r#"{"choices":[{"message":{"content":"DOCODE_MODEL_TEST_OK"}}]}"#;
        let (base_url, server) =
            local_server_capture_headers(http_response("200 OK", body, "")).await;
        let result = generate_diagnostic(&local_config(base_url), Some("fixture-api-key-not-real"))
            .await
            .unwrap();
        let headers = server.await.unwrap().to_ascii_lowercase();
        assert_eq!(result.text, "DOCODE_MODEL_TEST_OK");
        assert!(
            headers.contains("authorization: bearer fixture-api-key-not-real"),
            "provider authorization header missing"
        );
    }

    #[tokio::test]
    async fn non_success_status_does_not_expose_provider_body() {
        let base_url = local_server(http_response(
            "401 Unauthorized",
            "private-provider-error-secret",
            "",
        ))
        .await;
        let error = generate_diagnostic(&local_config(base_url), None)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("HTTP 401"));
        assert!(!error.contains("private-provider-error-secret"));
    }

    #[tokio::test]
    async fn malformed_json_response_is_rejected() {
        let base_url = local_server(http_response("200 OK", "not-json", "")).await;
        let error = generate_diagnostic(&local_config(base_url), None)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("not valid JSON"));
    }

    #[tokio::test]
    async fn oversized_content_length_is_rejected_before_body_read() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    MAX_RESPONSE_BYTES + 1
                );
                let _ = stream.write_all(headers.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });
        let error = generate_diagnostic(&local_config(format!("http://{address}/v1")), None)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("2 MiB safety limit"));
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_address = target_listener.local_addr().unwrap();
        let target_body = r#"{"choices":[{"message":{"content":"DOCODE_MODEL_TEST_OK"}}]}"#;
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = target_listener.accept().await {
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                let response = http_response("200 OK", target_body, "");
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });
        let location = format!("Location: http://{target_address}/redirected\r\n");
        let base_url = local_server(http_response("302 Found", "", &location)).await;
        let error = generate_diagnostic(&local_config(base_url), None)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("HTTP 302"),
            "redirect was followed or error was unexpected: {error}"
        );
    }

    #[tokio::test]
    async fn provider_request_timeout_is_enforced() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
        let error = generate_diagnostic(&local_config(format!("http://{address}/v1")), None)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("timed out"),
            "expected timeout, got: {error}"
        );
    }

    #[tokio::test]
    async fn anthropic_adapter_sets_key_header_and_parses_text_usage() {
        let body = r#"{"id":"msg_fixture","model":"claude-fixture","content":[{"type":"text","text":"hello from anthropic"}],"usage":{"input_tokens":7,"output_tokens":11}}"#;
        let (base_url, server) =
            local_server_capture_headers(http_response("200 OK", body, "")).await;
        let mut config = local_config(base_url);
        config.model.provider = "anthropic".into();
        config.model.model = "claude-fixture".into();
        let root = tempfile::tempdir().unwrap();
        let result = generate_text_with_key(
            root.path(),
            &config,
            "system",
            "user task",
            100,
            true,
            true,
            Some("fixture-key-not-real"),
            None,
        )
        .await
        .unwrap();
        let request = server.await.unwrap().to_ascii_lowercase();
        assert!(
            request.starts_with("post /v1/messages "),
            "wrong Anthropic endpoint: {request}"
        );
        assert!(
            request.contains("x-api-key: fixture-key-not-real"),
            "Anthropic key header missing"
        );
        assert!(
            request.contains("anthropic-version: 2023-06-01"),
            "Anthropic version header missing"
        );
        assert_eq!(result.text, "hello from anthropic");
        assert_eq!(result.usage.input_tokens, Some(7));
        assert_eq!(result.usage.output_tokens, Some(11));
        assert_eq!(result.usage.provider_reported_cost_usd, None);
    }

    #[tokio::test]
    async fn google_adapter_uses_key_header_and_parses_candidate_parts() {
        let body = r#"{"modelVersion":"gemini-fixture","candidates":[{"content":{"parts":[{"text":"hello"},{"text":" world"}]}}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":6}}"#;
        let (base_url, server) =
            local_server_capture_headers(http_response("200 OK", body, "")).await;
        let mut config = local_config(base_url);
        config.model.provider = "google".into();
        config.model.model = "gemini-fixture".into();
        let root = tempfile::tempdir().unwrap();
        let result = generate_text_with_key(
            root.path(),
            &config,
            "system",
            "user task",
            100,
            true,
            true,
            Some("fixture-key-not-real"),
            None,
        )
        .await
        .unwrap();
        let request = server.await.unwrap().to_ascii_lowercase();
        assert!(
            request.starts_with("post /v1/models/gemini-fixture:generatecontent "),
            "wrong Google endpoint: {request}"
        );
        assert!(
            request.contains("x-goog-api-key: fixture-key-not-real"),
            "Google key header missing"
        );
        assert_eq!(result.text, "hello world");
        assert_eq!(result.model, "gemini-fixture");
        assert_eq!(result.usage.input_tokens, Some(5));
        assert_eq!(result.usage.output_tokens, Some(6));
        assert_eq!(result.usage.provider_reported_cost_usd, None);
    }

    #[test]
    fn cost_is_unknown_unless_provider_returns_explicit_usd_field() {
        let payload = json!({"usage":{"prompt_tokens":12,"completion_tokens":9,"cost":0.001}});
        let usage = normalize_usage(&payload);
        assert_eq!(usage.input_tokens, Some(12));
        assert_eq!(usage.output_tokens, Some(9));
        assert_eq!(usage.provider_reported_cost_usd, None);
        let payload2 = json!({"usage":{"cost_usd":0.001}});
        assert_eq!(
            normalize_usage(&payload2).provider_reported_cost_usd,
            Some(0.001)
        );
    }
    #[test]
    fn no_cost_budget_fields_exist_in_rust_config() {
        let value = toml::to_string(&DocodeConfig::default()).unwrap();
        assert!(!value.contains("max_cost"));
        assert!(!value.contains("estimated_cost"));
        let mission = crate::mission::Mission {
            schema_version: 1,
            id: "m".into(),
            project_id: "p".into(),
            repo_root: "/repo".into(),
            objective: "test".into(),
            status: crate::mission::MissionStatus::Ready,
            created_at: "now".into(),
            updated_at: "now".into(),
            steps: vec![],
            acceptance_criteria: vec![],
            max_duration_ms: 1000,
            dry_run: true,
            approved_capabilities: vec![],
            evidence_ids: vec![],
        };
        let serialized = serde_json::to_string(&mission).unwrap();
        assert!(!serialized.contains("cost"));
        assert!(!serialized.contains("budget"));
    }

    #[test]
    fn xml_tool_call_blocks_become_typed_calls_and_leave_the_text() {
        let text = "Let me read the file.\n<tool_call>{\"name\":\"workspace.read\",\"arguments\":{\"path\":\"src/main.rs\"}}</tool_call>";
        let (remaining, calls) = xml_tool_calls(text);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "workspace.read");
        assert_eq!(calls[0].arguments, "{\"path\":\"src/main.rs\"}");
        assert_eq!(calls[0].id, "xml-1");
        assert_eq!(remaining, "Let me read the file.");
    }

    #[test]
    fn xml_tool_calls_support_multiple_blocks_fences_and_string_arguments() {
        let text = "```json\n<tool_call>\n{\"name\":\"workspace.list\",\"arguments\":{\"path\":\".\"}}\n</tool_call>\n<tool_call>{\"name\":\"process.run\",\"arguments\":\"{\\\"argv\\\":[\\\"cargo\\\",\\\"test\\\"]}\"}</tool_call>\n```";
        let (_, calls) = xml_tool_calls(text);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "workspace.list");
        assert_eq!(calls[0].id, "xml-1");
        assert_eq!(calls[1].name, "process.run");
        assert_eq!(calls[1].arguments, "{\"argv\":[\"cargo\",\"test\"]}");
        assert_eq!(calls[1].id, "xml-2");
    }

    #[test]
    fn a_malformed_xml_tool_call_stays_in_the_text() {
        let text = "before <tool_call>{not json}</tool_call> after";
        let (remaining, calls) = xml_tool_calls(text);
        assert!(calls.is_empty());
        assert_eq!(remaining, text);
        // Plain text and an unclosed block are untouched.
        let (remaining, calls) = xml_tool_calls("just text <tool_call>{\"name\":\"x\"");
        assert!(calls.is_empty());
        assert_eq!(remaining, "just text <tool_call>{\"name\":\"x\"");
    }

    #[test]
    fn streaming_is_enabled_only_for_openai_compatible_on_a_tty() {
        assert!(openai_stream_enabled("openai-compatible", true));
        assert!(openai_stream_enabled("ollama", true));
        assert!(!openai_stream_enabled("openai-compatible", false));
        assert!(!openai_stream_enabled("anthropic", true));
        assert!(!openai_stream_enabled("google", true));
    }

    #[test]
    fn provider_error_classes_distinguish_permanent_and_transient_failures() {
        assert_eq!(
            classify_provider_error(Some(400), "prompt is too long for this model"),
            ProviderErrorClass::ContextOverflow
        );
        assert_eq!(
            classify_provider_error(Some(429), "rate limit reached"),
            ProviderErrorClass::RateLimit
        );
        assert_eq!(
            classify_provider_error(Some(402), "insufficient_quota"),
            ProviderErrorClass::QuotaExhausted
        );
        assert_eq!(
            classify_provider_error(Some(413), "request entity too large"),
            ProviderErrorClass::PayloadTooLarge
        );
        assert_eq!(
            classify_provider_error(Some(401), "invalid api key"),
            ProviderErrorClass::Auth
        );
        assert_eq!(
            classify_provider_error(Some(503), "service unavailable"),
            ProviderErrorClass::Transient
        );
        assert_eq!(
            classify_provider_error(Some(400), "content_filter refusal"),
            ProviderErrorClass::Refusal
        );
        assert!(is_permanent_provider_error(
            "REFUSAL: provider refused the request"
        ));
        assert!(!is_permanent_provider_error("RATE_LIMITED: later"));
    }

    #[tokio::test]
    async fn context_overflow_is_classified_without_echoing_body_or_retrying() {
        let base_url = local_server(http_response(
            "400 Bad Request",
            r#"{"error":{"message":"secret-marker prompt is too long for this model"}}"#,
            "",
        ))
        .await;
        let mut config = local_config(base_url);
        config.model.provider = "openai-compatible".into();
        config.model.model = "fixture".into();
        let error = generate_text_with_key(
            std::path::Path::new("."),
            &config,
            "sys",
            "user",
            128,
            true,
            true,
            None,
            None,
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("CONTEXT_OVERFLOW"), "got: {error}");
        assert!(!error.contains("secret-marker"), "got: {error}");
    }

    #[tokio::test]
    async fn structured_refusal_is_a_non_success_provider_error() {
        let base_url = local_server(http_response(
            "200 OK",
            r#"{"choices":[{"message":{"content":"","refusal":"blocked"},"finish_reason":"stop"}]}"#,
            "",
        ))
        .await;
        let mut config = local_config(base_url);
        config.model.provider = "openai-compatible".into();
        config.model.model = "fixture".into();
        let error = generate_text_with_key(
            std::path::Path::new("."),
            &config,
            "sys",
            "user",
            128,
            true,
            true,
            None,
            None,
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("REFUSAL"), "got: {error}");
    }
}
