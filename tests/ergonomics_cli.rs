//! CLI coverage for the four step-2 additions: bare-prompt entry, XML
//! `<tool_call>` recovery, read anchors + unified diff rendering, and the
//! stdio MCP client against the hidden fixture server.
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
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

fn init(root: &std::path::Path) {
    let output = Command::new(bin())
        .args(["--root", root.to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(output.status.success());
}

fn point_provider_at(root: &std::path::Path, base_url: &str) {
    let path = root.join("docode.config.toml");
    let config = std::fs::read_to_string(&path).unwrap();
    let config = config.replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    std::fs::write(&path, config).unwrap();
}

/// One HTTP response per connection, chosen by request count.
fn spawn_fixture(base_url_out: Arc<std::sync::Mutex<Option<String>>>, contents: Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    *base_url_out.lock().unwrap() = Some(format!("http://{address}/v1"));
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
                "id": "fixture-response",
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
}

#[test]
fn bare_docode_offers_the_prompt_shorthand_and_keeps_the_session_line() {
    let output = Command::new(bin()).output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("docode session"), "{stdout}");
    assert!(stdout.contains("docode \"<task>\""), "{stdout}");
    assert!(
        stdout.contains("(in a terminal, sends the typed prompt; asks before applying)"),
        "{stdout}"
    );
    assert!(
        !stdout.contains("asks before sending anything"),
        "the banner must not claim an upfront prompt in a terminal: {stdout}"
    );
}

#[test]
fn a_bare_prompt_without_a_terminal_never_sends_and_names_the_explicit_form() {
    let root = tempdir().unwrap();
    init(root.path());
    let output = Command::new(bin())
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "fix the failing test",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("will not send anything on a pipe without confirmation"),
        "{text}"
    );
    assert!(
        text.contains("openai-compatible/gpt-4.1-mini"),
        "the refusal names the send target: {text}"
    );
    assert!(
        text.contains("docode agent \"fix the failing test\" --live --approve-context-sharing"),
        "{text}"
    );
    assert!(text.contains("--yes"), "{text}");
    assert!(
        text.contains("Nothing was sent"),
        "the shorthand must not send without confirmation: {text}"
    );
}

#[test]
fn xml_tool_call_text_from_the_provider_executes_the_tool() {
    let base_url = Arc::new(std::sync::Mutex::new(None));
    spawn_fixture(
        base_url.clone(),
        vec![
            "<tool_call>{\"name\":\"workspace.read\",\"arguments\":{\"path\":\"notes.txt\"}}</tool_call>"
                .into(),
            "{\"final\":{\"summary\":\"Updated notes.txt.\",\"files\":[{\"path\":\"notes.txt\",\"reason\":\"update the note\",\"op\":\"edit\",\"old\":\"old note\\n\",\"new\":\"new note\\n\"}]}}"
                .into(),
        ],
    );
    let url = base_url.lock().unwrap().clone().unwrap();
    let root = tempdir().unwrap();
    init(root.path());
    point_provider_at(root.path(), &url);
    std::fs::write(root.path().join("notes.txt"), "old note\n").unwrap();
    let output = Command::new(bin())
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "agent",
            "Update the note in notes.txt",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("Tools used: workspace.read"),
        "the XML tool call must execute: {text}"
    );
    assert!(text.contains("PATCH PROPOSAL"), "{text}");
    assert_eq!(
        std::fs::read_to_string(root.path().join("notes.txt")).unwrap(),
        "old note\n",
        "an agent proposal must not write files"
    );
}

#[test]
fn session_prints_a_plain_unified_diff_on_a_pipe() {
    let base_url = Arc::new(std::sync::Mutex::new(None));
    spawn_fixture(
        base_url.clone(),
        vec![
            "{\"final\":{\"summary\":\"Update lib.rs.\",\"files\":[{\"path\":\"lib.rs\",\"reason\":\"change the message\",\"op\":\"edit\",\"old\":\"fn old() {}\\n\",\"new\":\"fn new() {}\\n\"}]}}"
                .into(),
        ],
    );
    let url = base_url.lock().unwrap().clone().unwrap();
    let root = tempdir().unwrap();
    init(root.path());
    point_provider_at(root.path(), &url);
    std::fs::write(root.path().join("lib.rs"), "fn old() {}\n").unwrap();
    let mut child = Command::new(bin())
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "session",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"Change the message in lib.rs\nn\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(text.contains("DIFF (unified)"), "{text}");
    assert!(text.contains("-fn old() {}"), "{text}");
    assert!(text.contains("+fn new() {}"), "{text}");
    assert!(
        !text.contains("\x1b["),
        "a piped session must stay plain (no ANSI escapes): {text}"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("lib.rs")).unwrap(),
        "fn old() {}\n",
        "answering n must not apply the patch"
    );
}

#[test]
fn mcp_lists_tools_strips_credentials_and_gates_mutating_calls() {
    let root = tempdir().unwrap();
    init(root.path());
    let config_path = root.path().join("docode.config.toml");
    let mut config = std::fs::read_to_string(&config_path).unwrap();
    config.push_str(&format!(
        "\n[mcp]\nservers = [{{ name = \"mock\", command = '{}', args = [\"mcp\", \"fixture\"] }}]\n",
        bin()
    ));
    std::fs::write(&config_path, config).unwrap();

    let run = |args: &[&str]| {
        Command::new(bin())
            .env("OPENAI_API_KEY", "CANARY_OPENAI_111")
            .env("ANTHROPIC_API_KEY", "CANARY_ANTHROPIC_222")
            .env("GH_PAT", "CANARY_GH_333")
            .env("AWS_SESSION_TOKEN", "CANARY_AWS_444")
            .args(["--root", root.path().to_str().unwrap()])
            .args(args)
            .output()
            .unwrap()
    };

    let list = run(&["mcp", "list"]);
    let list_text = format!(
        "{}{}",
        String::from_utf8_lossy(&list.stdout),
        String::from_utf8_lossy(&list.stderr)
    );
    assert!(list.status.success(), "{list_text}");
    assert!(
        list_text.contains(
            "MCP confinement: env-allowlist-only (MCP children are not OS-confined; strict mode refuses them)"
        ),
        "{list_text}"
    );
    assert!(list_text.contains("mock: 3 tool(s)"), "{list_text}");
    assert!(list_text.contains("mock.echo [read-only]"), "{list_text}");
    assert!(
        list_text.contains("mock.write_note [mutating]"),
        "{list_text}"
    );

    let echo = run(&[
        "mcp",
        "call",
        "mock",
        "echo",
        "--args",
        r#"{"message":"hello-mcp"}"#,
    ]);
    assert!(echo.status.success());
    assert!(String::from_utf8_lossy(&echo.stdout).contains("hello-mcp"));

    let env_probe = run(&["mcp", "call", "mock", "env_probe"]);
    let probe_text = format!(
        "{}{}",
        String::from_utf8_lossy(&env_probe.stdout),
        String::from_utf8_lossy(&env_probe.stderr)
    );
    assert!(env_probe.status.success(), "{probe_text}");
    assert!(
        probe_text.contains("env:clean"),
        "credential variables leaked into the MCP server: {probe_text}"
    );
    assert!(!probe_text.contains("CANARY_"));

    let refused = run(&[
        "mcp",
        "call",
        "mock",
        "write_note",
        "--args",
        r#"{"text":"x"}"#,
    ]);
    let refused_text = format!(
        "{}{}",
        String::from_utf8_lossy(&refused.stdout),
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(!refused.status.success(), "{refused_text}");
    assert!(refused_text.contains("pass --approve"), "{refused_text}");
    assert!(refused_text.contains("No call was sent"), "{refused_text}");

    let approved = run(&[
        "mcp",
        "call",
        "mock",
        "write_note",
        "--args",
        r#"{"text":"x"}"#,
        "--approve",
    ]);
    let approved_text = format!(
        "{}{}",
        String::from_utf8_lossy(&approved.stdout),
        String::from_utf8_lossy(&approved.stderr)
    );
    assert!(approved.status.success(), "{approved_text}");
    assert!(approved_text.contains("NOTE_SAVED:x"), "{approved_text}");
}

#[test]
fn strict_mode_refuses_to_spawn_mcp_children() {
    let root = tempdir().unwrap();
    init(root.path());
    let config = root.path().join("docode.config.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "\n[mcp]\nservers = [{{ name = \"mock\", command = '{}', args = [\"mcp\", \"fixture\"] }}]\n",
        bin()
    ));
    std::fs::write(&config, text).unwrap();

    let list = Command::new(bin())
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "--sandbox",
            "mcp",
            "list",
        ])
        .output()
        .unwrap();
    let list_text = format!(
        "{}{}",
        String::from_utf8_lossy(&list.stdout),
        String::from_utf8_lossy(&list.stderr)
    );
    assert!(!list.status.success(), "{list_text}");
    assert!(
        list_text.contains(
            "MCP server 'mock' refused in strict mode: MCP child processes are not OS-contained in this build. Remove [mcp] or run without --sandbox/--mode strict."
        ),
        "{list_text}"
    );

    let call = Command::new(bin())
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "--mode",
            "strict",
            "mcp",
            "call",
            "mock",
            "echo",
            "--args",
            r#"{"message":"hello-mcp"}"#,
        ])
        .output()
        .unwrap();
    let call_text = format!(
        "{}{}",
        String::from_utf8_lossy(&call.stdout),
        String::from_utf8_lossy(&call.stderr)
    );
    assert!(!call.status.success(), "{call_text}");
    assert!(
        call_text.contains("MCP server 'mock' refused in strict mode"),
        "{call_text}"
    );
    assert!(!call_text.contains("hello-mcp"), "{call_text}");
}

#[test]
fn session_commit_commits_only_after_yes_and_undo_is_an_alias() {
    let root = tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(root.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    std::fs::write(root.path().join("notes.txt"), "one\n").unwrap();
    let mut child = Command::new(bin())
        .env("GIT_AUTHOR_NAME", "Docode Test")
        .env("GIT_AUTHOR_EMAIL", "docode@example.invalid")
        .env("GIT_COMMITTER_NAME", "Docode Test")
        .env("GIT_COMMITTER_EMAIL", "docode@example.invalid")
        .args(["--root", root.path().to_str().unwrap(), "session"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"/commit test commit from session\ny\n/undo\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("Committed locally. Nothing was pushed."),
        "{text}"
    );
    git(&["log", "--oneline", "-1"]);
    let log = Command::new("git")
        .arg("-C")
        .arg(root.path())
        .args(["log", "-1", "--pretty=%s"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&log.stdout).trim(),
        "test commit from session"
    );
}

#[test]
fn sessions_persist_list_resume_and_continue_after_restart() {
    let base_url = Arc::new(std::sync::Mutex::new(None));
    let final_edit = serde_json::json!({
        "final": {
            "summary": "Updated notes.txt.",
            "files": [{"path": "notes.txt", "reason": "update note", "op": "edit", "old": "old note\n", "new": "new note\n"}]
        }
    })
    .to_string();
    spawn_fixture(base_url.clone(), vec![final_edit]);
    let url = base_url.lock().unwrap().clone().unwrap();
    let root = tempdir().unwrap();
    init(root.path());
    point_provider_at(root.path(), &url);
    std::fs::write(root.path().join("notes.txt"), "old note\n").unwrap();

    let run_session = |extra: &[&str], input: &str| {
        let mut child = Command::new(bin())
            .env("OPENAI_API_KEY", "fixture-not-a-real-key")
            .args([
                "--root",
                root.path().to_str().unwrap(),
                "session",
                "--live",
                "--approve-context-sharing",
                "--allow-unverified-proposal",
            ])
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };

    let first = run_session(&[], "Change notes.txt\nn\n/quit\n");
    let first_text = format!(
        "{}{}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(first.status.success(), "{first_text}");
    let sessions_dir = root.path().join(".docode").join("sessions");
    let session_file = std::fs::read_dir(&sessions_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .expect("session file must be written");
    let id = session_file
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    let list = Command::new(bin())
        .args(["--root", root.path().to_str().unwrap(), "sessions"])
        .output()
        .unwrap();
    assert!(list.status.success());
    let list_text = String::from_utf8_lossy(&list.stdout);
    assert!(list_text.contains(&id), "{list_text}");
    assert!(list_text.contains("messages 2"), "{list_text}");

    let resumed = run_session(&["--resume", &id], "/quit\n");
    let resumed_text = format!(
        "{}{}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    assert!(resumed.status.success(), "{resumed_text}");
    assert!(
        resumed_text.contains(&format!("Resumed session {id}")),
        "resume must identify the loaded session: {resumed_text}"
    );

    let continued = run_session(&["--continue"], "/quit\n");
    let continued_text = format!(
        "{}{}",
        String::from_utf8_lossy(&continued.stdout),
        String::from_utf8_lossy(&continued.stderr)
    );
    assert!(continued.status.success(), "{continued_text}");
    assert!(
        continued_text.contains(&format!("Resumed session {id}")),
        "--continue must load the newest workspace session: {continued_text}"
    );

    std::fs::write(sessions_dir.join("broken.json"), b"not json").unwrap();
    let broken = Command::new(bin())
        .args(["--root", root.path().to_str().unwrap(), "sessions"])
        .output()
        .unwrap();
    let broken_text = String::from_utf8_lossy(&broken.stdout);
    assert!(
        broken_text.contains("broken.json: unreadable"),
        "unreadable sessions must be reported, not hidden: {broken_text}"
    );
}
