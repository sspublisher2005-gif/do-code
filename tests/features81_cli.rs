//! CLI coverage for the 81d1d42 features: in-loop MCP tools with the
//! --approve-mcp gate. Uses the hidden fixture MCP server in src/mcp.rs and a
//! local HTTP fixture provider, so no model or network is required.
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
};
use tempfile::tempdir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_docode")
}

fn spawn_fixture(contents: Vec<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let counter = AtomicUsize::new(0);
    let stop = Arc::new(AtomicBool::new(false));
    let contents = Arc::new(contents);
    thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let mut received = Vec::new();
            let mut chunk = [0_u8; 8192];
            let mut expected: Option<usize> = None;
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            loop {
                if expected.is_some_and(|total| received.len() >= total) {
                    break;
                }
                let Ok(n) = stream.read(&mut chunk) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                received.extend_from_slice(&chunk[..n]);
                if expected.is_none()
                    && let Some(pos) = received.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let headers = String::from_utf8_lossy(&received[..pos]);
                    expected = headers.lines().find_map(|line| {
                        let mut parts = line.splitn(2, ':');
                        match parts.next()?.trim().to_ascii_lowercase().as_str() {
                            "content-length" => {
                                Some(pos + 4 + parts.next()?.trim().parse::<usize>().ok()?)
                            }
                            _ => None,
                        }
                    });
                }
            }
            let index = counter.fetch_add(1, Ordering::SeqCst);
            let content = contents
                .get(index)
                .or_else(|| contents.last())
                .cloned()
                .unwrap_or_default();
            let body = serde_json::json!({
                "id": "fixture",
                "model": "fixture-model",
                "choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1}
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    });
    format!("http://{address}/v1")
}

fn prepare(root: &std::path::Path, url: &str) {
    let init = Command::new(bin())
        .args(["--root", root.to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());
    std::fs::write(root.join("notes.txt"), "old note\n").unwrap();
    let path = root.join("docode.config.toml");
    let config = std::fs::read_to_string(&path).unwrap();
    let config = config.replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{url}\""),
    );
    let config = format!(
        "{config}\n[mcp]\nservers = [{{ name = \"mock\", command = '{}', args = [\"mcp\", \"fixture\"] }}]\n",
        bin()
    );
    std::fs::write(&path, config).unwrap();
}

fn final_edit() -> String {
    serde_json::json!({
        "final": {
            "summary": "Update the note.",
            "files": [{"path": "notes.txt", "reason": "requested", "op": "edit", "old": "old note\n", "new": "new note\n"}]
        }
    })
    .to_string()
}

fn run_agent(root: &std::path::Path, extra: &[&str]) -> std::process::Output {
    Command::new(bin())
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args([
            "--root",
            root.to_str().unwrap(),
            "agent",
            "Update the note in notes.txt",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .args(extra)
        .output()
        .unwrap()
}

fn audit_tail(root: &std::path::Path) -> String {
    let out = Command::new(bin())
        .args(["--root", root.to_str().unwrap(), "audit", "--tail", "60"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn read_only_mcp_tool_runs_inside_the_agent_loop() {
    let url = spawn_fixture(vec![
        r#"{"tool_call":{"name":"mock_echo","arguments":{"message":"mcp-live-ok"}}}"#.into(),
        final_edit(),
    ]);
    let root = tempdir().unwrap();
    prepare(root.path(), &url);
    let output = run_agent(root.path(), &[]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("mock_echo"),
        "MCP tool must be recorded as used: {text}"
    );
    let audit = audit_tail(root.path());
    assert!(
        audit.contains("agent.tool_call") && audit.contains("mock_echo"),
        "MCP call must be audited: {audit}"
    );
}

#[test]
fn mutating_mcp_tool_is_denied_without_flag_and_allowed_with_approve_mcp() {
    // Denied without --approve-mcp.
    let url = spawn_fixture(vec![
        r#"{"tool_call":{"name":"mock_write_note","arguments":{"text":"x"}}}"#.into(),
        final_edit(),
    ]);
    let root = tempdir().unwrap();
    prepare(root.path(), &url);
    let denied = run_agent(root.path(), &[]);
    let denied_text = format!(
        "{}{}",
        String::from_utf8_lossy(&denied.stdout),
        String::from_utf8_lossy(&denied.stderr)
    );
    assert!(denied.status.success(), "{denied_text}");
    let audit = audit_tail(root.path());
    assert!(
        audit.contains("mcp_mutation_needs_approval"),
        "mutating MCP tool must be denied by default: {audit}"
    );

    // Allowed with --approve-mcp.
    let url = spawn_fixture(vec![
        r#"{"tool_call":{"name":"mock_write_note","arguments":{"text":"x"}}}"#.into(),
        final_edit(),
    ]);
    let root = tempdir().unwrap();
    prepare(root.path(), &url);
    let allowed = run_agent(root.path(), &["--approve-mcp"]);
    let allowed_text = format!(
        "{}{}",
        String::from_utf8_lossy(&allowed.stdout),
        String::from_utf8_lossy(&allowed.stderr)
    );
    assert!(allowed.status.success(), "{allowed_text}");
    let audit = audit_tail(root.path());
    assert!(
        !audit.contains("mcp_mutation_needs_approval"),
        "approved run must not log a denial: {audit}"
    );
    assert!(allowed_text.contains("mock_write_note"), "{allowed_text}");
}

#[test]
fn no_patch_agent_output_shows_the_model_answer_in_text_and_json() {
    for json_mode in [false, true] {
        let url = spawn_fixture(vec![
            r#"{"tool_call":{"name":"workspace.write","arguments":{"path":"created.txt","content":"hello\n"}}}"#.into(),
            r#"{"final":{"summary":"Created created.txt directly.","files":[]}}"#.into(),
        ]);
        let root = tempdir().unwrap();
        prepare(root.path(), &url);
        let extra: &[&str] = if json_mode {
            &["--allow-writes", "--json"]
        } else {
            &["--allow-writes"]
        };
        let output = run_agent(root.path(), extra);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "{text}");
        assert_eq!(
            std::fs::read_to_string(root.path().join("created.txt")).unwrap(),
            "hello\n"
        );
        if json_mode {
            let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(value["answer"], "Created created.txt directly.");
        } else {
            assert!(
                text.contains("Created created.txt directly."),
                "no-patch text output must show the model's answer: {text}"
            );
        }
    }
}
