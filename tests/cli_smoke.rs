use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};
use tempfile::tempdir;

fn docode() -> Command {
    Command::new(env!("CARGO_BIN_EXE_docode"))
}

#[test]
fn help_and_version_work() {
    let version = docode().arg("--version").output().expect("launch docode");
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).contains("0.7.0-rs.1"));
    let help = docode().arg("--help").output().expect("launch docode");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Do Code"));
}

#[test]
fn init_is_local_and_preserves_existing_files() {
    let root = tempdir().unwrap();
    let output = docode()
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Network: not used"));
    let config_before = fs::read(root.path().join("docode.config.toml")).unwrap();
    let memory_before = fs::read(root.path().join("DOCODE.md")).unwrap();
    let second = docode()
        .args(["init", "--root", root.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert_eq!(
        fs::read(root.path().join("docode.config.toml")).unwrap(),
        config_before
    );
    assert_eq!(
        fs::read(root.path().join("DOCODE.md")).unwrap(),
        memory_before
    );
}

#[test]
fn files_are_read_only_and_sensitive_paths_are_denied() {
    let root = tempdir().unwrap();
    fs::write(
        root.path().join("hello.txt"),
        "hello marker\napi_key=read-secret-value-123\n",
    )
    .unwrap();
    fs::write(root.path().join(".env"), "API_KEY=never-read").unwrap();
    let read = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "files",
            "read",
            "hello.txt",
        ])
        .output()
        .unwrap();
    assert!(read.status.success());
    let display = String::from_utf8_lossy(&read.stdout);
    assert!(display.contains("hello marker"));
    assert!(
        !display.contains("read-secret-value-123"),
        "terminal output must redact common secret assignments"
    );
    assert!(display.contains("[REDACTED]"));
    let denied = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "files",
            "read",
            ".env",
        ])
        .output()
        .unwrap();
    assert!(!denied.status.success());
    assert!(!String::from_utf8_lossy(&denied.stdout).contains("never-read"));
}

#[test]
fn model_test_is_network_silent_without_live_flag() {
    let root = tempdir().unwrap();
    let init = docode()
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());
    let model = docode()
        .args(["--root", root.path().to_str().unwrap(), "model", "test"])
        .output()
        .unwrap();
    assert!(model.status.success());
    assert!(String::from_utf8_lossy(&model.stdout).contains("no model request was sent"));
}

#[test]
fn live_request_requires_context_sharing_approval() {
    let root = tempdir().unwrap();
    let init = docode()
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());
    let model = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "model",
            "test",
            "--live",
        ])
        .output()
        .unwrap();
    assert!(!model.status.success());
    assert!(String::from_utf8_lossy(&model.stderr).contains("--approve-context-sharing"));
}

#[test]
fn json_output_flag_is_accepted_and_apply_json_requires_approve() {
    // `--json` is global so the eval harness can parse one object. It must
    // reach the handler (not a clap error) and must never emit a dry-run
    // preview that is not JSON.
    let root = tempdir().unwrap();
    let init = docode()
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());
    let apply = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "--json",
            "apply",
            "00000000-0000-0000-0000-000000000000",
        ])
        .output()
        .unwrap();
    assert!(!apply.status.success());
    let stderr = String::from_utf8_lossy(&apply.stderr);
    assert!(stderr.contains("requires --approve"), "{stderr}");
}

#[test]
fn session_requires_consent_and_exits_on_quit() {
    // The session is the interactive surface: without it the product is a
    // batch script. It must still refuse to send anything without the two
    // consent flags, and must be drivable over a pipe (that is what makes it
    // testable at all).
    let root = tempdir().unwrap();
    let init = docode()
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());

    // A task must still refuse to send anything without the two consent flags.
    // The banner and local commands are reachable without them, and the loop
    // stays drivable over a pipe (that is what makes it testable at all).
    let mut refused = docode()
        .args(["--root", root.path().to_str().unwrap(), "session"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    refused
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"add a feature\n/quit\n")
        .unwrap();
    let refused = refused.wait_with_output().unwrap();
    assert!(
        refused.status.success(),
        "a refused task must not end the session: {}",
        String::from_utf8_lossy(&refused.stderr)
    );
    let refused_text = format!(
        "{}{}",
        String::from_utf8_lossy(&refused.stdout),
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(
        refused_text.contains("--approve-context-sharing"),
        "{refused_text}"
    );
    assert!(
        refused_text.contains("No prompt was sent"),
        "{refused_text}"
    );

    let mut child = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "session",
            "--live",
            "--approve-context-sharing",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"/help\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("docode>"), "{stdout}");
    assert!(stdout.contains("/quit"), "{stdout}");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn session_help_and_status_work_without_a_model_or_a_mission() {
    // The commands a stuck user types first. They must answer without any
    // model call, must name the commands that exist, and must stay plain text
    // on a pipe (the same rule the whole session follows).
    let root = tempdir().unwrap();
    assert!(
        docode()
            .args(["--root", root.path().to_str().unwrap(), "init"])
            .output()
            .unwrap()
            .status
            .success()
    );

    let mut child = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "session",
            "--live",
            "--approve-context-sharing",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"/help\n/status\n/test cargo test\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("/test <command>"), "{stdout}");
    assert!(stdout.contains("/status"), "{stdout}");
    // /status before any task, and /test with no mission, must say so instead
    // of failing or inventing a mission.
    assert!(stdout.contains("no mission to report on"), "{stdout}");
    assert!(stdout.contains("no mission to attach"), "{stdout}");
    assert!(
        !stdout.contains("\x1b["),
        "a pipe must get no ANSI: {stdout}"
    );

    // The mode has to be visible somewhere that does not scroll away: with
    // --allow-writes the prompt says so, because the model can then edit files
    // with no diff to approve.
    let mut writes = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "session",
            "--live",
            "--approve-context-sharing",
            "--allow-writes",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writes
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"/quit\n")
        .unwrap();
    let writes_out = writes.wait_with_output().unwrap();
    let writes_stdout = String::from_utf8_lossy(&writes_out.stdout);
    assert!(writes_out.status.success(), "{writes_stdout}");
    assert!(
        writes_stdout.contains("docode [writes]>"),
        "{writes_stdout}"
    );
}

#[test]
fn bare_docode_points_at_the_session() {
    // A user who types just `docode` must learn how to use it, not read a
    // clap error about a missing subcommand.
    let output = docode().output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("docode session"), "{stdout}");
    assert!(output.status.success());
}

#[test]
fn cost_prediction_and_cost_budget_flags_are_not_exposed() {
    let help = docode().arg("--help").output().unwrap();
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(!text.contains("--max-cost-usd"));
    assert!(!text.contains("--estimated-cost"));
}

#[test]
fn memory_propose_previews_without_writing_until_explicit_confirmation() {
    let root = tempdir().unwrap();
    let args = [
        "--root",
        root.path().to_str().unwrap(),
        "memory",
        "propose",
        "--type",
        "decision",
        "--title",
        "Use bounded parsing",
        "--problem",
        "Inputs can be large",
        "--decision",
        "Reject oversized input",
        "--reason",
        "Bounded parsing limits resource use",
        "--confidence",
        "0.9",
        "--scope",
        "project",
    ];
    let preview = docode().args(args).output().unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let text = String::from_utf8_lossy(&preview.stdout);
    assert!(text.contains("MEMORY PROPOSAL"));
    assert!(text.contains("Not saved"));
    assert!(
        !root.path().join(".docode").exists(),
        "preview must not create Do Code state"
    );

    let saved = docode().args(args).arg("--confirm").output().unwrap();
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert!(String::from_utf8_lossy(&saved.stdout).contains("Saved reviewed memory proposal"));
    let notes = root.path().join(".docode/memory/project/notes");
    assert_eq!(fs::read_dir(notes).unwrap().count(), 1);
}

#[test]
fn memory_open_displays_vault_paths_without_creating_state() {
    let root = tempdir().unwrap();
    let output = docode()
        .args(["--root", root.path().to_str().unwrap(), "memory", "open"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Project memory vault:"));
    assert!(text.contains("Global memory vault:"));
    assert!(text.contains("no external application was launched"));
    assert!(!root.path().join(".docode").exists());
}

/// Serves the same fixture OpenAI-compatible chat-completion response to every request it
/// receives, on a background thread, until `stop` is set. Returns the local base URL.
fn spawn_patch_fixture_server(stop: std::sync::Arc<AtomicBool>) -> String {
    let patch_json = serde_json::json!({
        "summary": "Implement add(a, b) in add.py",
        "files": [{
            "path": "add.py",
            "content": "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    return a + b\n",
            "reason": "Replace the TODO stub with a real implementation per the task."
        }]
    })
    .to_string();
    spawn_fixture_server(stop, move |request| {
        let content = if request.contains("Tester role") {
            "1. Run pytest to verify add() returns 3".to_owned()
        } else {
            patch_json.clone()
        };
        let body = serde_json::json!({
            "id": "fixture-req",
            "model": "fixture-model",
            "choices": [{"message": {"content": content}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 20}
        })
        .to_string();
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
    })
}

/// Serves a sustained rate-limit response: every request gets a 429 with
/// Retry-After: 0 so retries exhaust quickly and the mission must pause.
fn spawn_rate_limit_fixture_server(stop: std::sync::Arc<AtomicBool>) -> String {
    spawn_fixture_server(stop, |_| {
        "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 0\r\nConnection: close\r\n\r\n"
            .to_string()
    })
}

/// Generic fixture: one thread per connection, drains the full request,
/// then answers with `respond(request)`. Returns the local base URL.
fn spawn_fixture_server(
    stop: std::sync::Arc<AtomicBool>,
    respond: impl Fn(&str) -> String + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let respond = std::sync::Arc::new(respond);
    thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let Ok((stream, _)) = listener.accept() else {
                thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let respond = std::sync::Arc::clone(&respond);
            // One thread per connection: a slow or partial request can never
            // delay or disturb the next response.
            thread::spawn(move || {
                let mut stream = stream;
                // Windows hands the accepted socket the listener's non-blocking
                // mode. Without this the read below returns WouldBlock, the
                // fixture answers before the request body arrives, and the
                // client's upload fails with "connection closed before message
                // completed" instead of seeing the 429 (a real 1-in-4 flake).
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut received: Vec<u8> = Vec::new();
                let mut expected: Option<usize> = None;
                let mut chunk = [0_u8; 8192];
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
                let request_text = String::from_utf8_lossy(&received).into_owned();
                let response = respond(&request_text);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
                // Half-close our side so the client sees EOF after the body
                // instead of racing its connection teardown.
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    format!("http://{address}/v1")
}

/// End-to-end: init -> run (6-role workflow against a local fixture provider) -> preview apply
/// -> approve apply -> verify (must honestly refuse completion; no sandbox ran) -> preview undo
/// -> approve undo -> file content and hash are restored exactly to their pre-patch state.
#[test]
fn mission_lifecycle_run_apply_verify_undo_round_trips_file_content() {
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let base_url = spawn_patch_fixture_server(stop.clone());

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    let original =
        "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    pass  # TODO: implement\n";
    fs::write(root.path().join("add.py"), original).unwrap();

    let init = docode()
        .args(["--root", root_str, "init"])
        .output()
        .unwrap();
    assert!(init.status.success());

    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path).unwrap();
    let config = config.replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    fs::write(&config_path, config).unwrap();

    let run = docode()
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args([
            "--root",
            root_str,
            "run",
            "Implement the add function in add.py",
            "--live",
            "--approve-context-sharing",
        ])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "run failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let run_out = String::from_utf8_lossy(&run.stdout).to_string();
    assert!(run_out.contains("not yet applied") || run_out.contains("Patch is not yet applied"));
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original,
        "run() must only propose a patch, never write files directly"
    );

    let mission_id = run_out
        .lines()
        .find_map(|l| l.strip_prefix("Mission: "))
        .expect("mission id in run output")
        .trim()
        .to_owned();

    let preview = docode()
        .args(["--root", root_str, "apply", &mission_id])
        .output()
        .unwrap();
    assert!(preview.status.success());
    assert!(String::from_utf8_lossy(&preview.stdout).contains("Dry run only"));
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original,
        "preview apply without --approve must not write files"
    );

    let apply = docode()
        .args([
            "--root",
            root_str,
            "apply",
            &mission_id,
            "--approve",
            "--remember",
        ])
        .output()
        .unwrap();
    assert!(
        apply.status.success(),
        "apply failed: {}",
        String::from_utf8_lossy(&apply.stderr)
    );
    let apply_out = String::from_utf8_lossy(&apply.stdout).to_string();
    let checkpoint_id = apply_out
        .lines()
        .find_map(|l| l.split("Checkpoint: ").nth(1))
        .expect("checkpoint id in apply output")
        .trim()
        .to_owned();
    let applied_content = fs::read_to_string(root.path().join("add.py")).unwrap();
    assert!(applied_content.contains("return a + b"));
    assert_ne!(applied_content, original);
    // A `run` mission is not an unverified agent proposal, so --remember must
    // still work. The earlier blanket guard made it unreachable everywhere.
    assert!(
        apply_out.contains("Approval remembered for this project"),
        "expected --remember to succeed: {apply_out}"
    );
    assert!(
        root.path().join(".docode").join("approvals.json").exists(),
        "--remember must persist project approval memory"
    );

    let verify = docode()
        .args(["--root", root_str, "verify", &mission_id])
        .output()
        .unwrap();
    assert!(verify.status.success());
    let verify_out = String::from_utf8_lossy(&verify.stdout).to_string();
    assert!(verify_out.contains("Completion allowed: false"));
    assert!(verify_out.contains("Passing test evidence: 0"));
    assert!(verify_out.contains("records a test run only when it exited 0"));
    // The tier must be visible on the real command, not only in unit tests.
    // Presence is asserted, not the value: a qualified build legitimately prints
    // a different tier, and that is a fact about the binary, not the code path.
    let verify_json = docode()
        .args(["--root", root_str, "--json", "verify", &mission_id])
        .output()
        .unwrap();
    assert!(verify_json.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&verify_json.stdout).unwrap();
    assert_eq!(parsed["mission_id"], mission_id);
    assert_eq!(parsed["completion_allowed"], false);
    assert_eq!(parsed["passing_test_evidence"], 0);
    assert_eq!(parsed["required_test_step_satisfied"], false);
    assert!(parsed["evidence_tier"].is_string());
    let receipt = docode()
        .args([
            "--root",
            root_str,
            "receipts",
            &mission_id,
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(receipt.status.success());
    let receipt_json: serde_json::Value = serde_json::from_slice(&receipt.stdout).unwrap();
    assert_eq!(receipt_json["mission_id"], mission_id);
    assert_eq!(receipt_json["verdict"], "NOT_TESTED");
    assert_eq!(receipt_json["commands_recorded"], false);
    assert_eq!(receipt_json["claims"][0], "local_record_only");
    assert!(
        receipt_json["notes"]
            .as_array()
            .is_some_and(|notes| notes.iter().any(|note| note
                .as_str()
                .is_some_and(|text| text.contains("Shell-command side effects"))))
    );
    assert!(
        verify_out.contains("Strongest evidence tier: "),
        "verify must print the evidence tier: {verify_out}"
    );

    let undo_preview = docode()
        .args(["--root", root_str, "undo", &mission_id, &checkpoint_id])
        .output()
        .unwrap();
    assert!(!undo_preview.status.success());
    assert!(String::from_utf8_lossy(&undo_preview.stderr).contains("--approve"));
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        applied_content,
        "undo preview without --approve must not restore files"
    );

    let undo = docode()
        .args([
            "--root",
            root_str,
            "undo",
            &mission_id,
            &checkpoint_id,
            "--approve",
        ])
        .output()
        .unwrap();
    assert!(
        undo.status.success(),
        "undo failed: {}",
        String::from_utf8_lossy(&undo.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original,
        "undo must restore the exact original file content"
    );

    stop.store(true, Ordering::SeqCst);
}

/// A sustained provider rate limit must PAUSE the mission (status stays
/// Interrupted with all state preserved), never fail it and never leak the
/// provider's error body. Mirrors the OpenCode 2.1.2 lesson: no work is
/// destroyed by a 429.
#[test]
fn sustained_rate_limit_pauses_mission_instead_of_failing_it() {
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let base_url = spawn_rate_limit_fixture_server(stop.clone());

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("add.py"),
        "def add(a, b):\n    pass  # TODO: implement\n",
    )
    .unwrap();

    let init = docode()
        .args(["--root", root_str, "init"])
        .output()
        .unwrap();
    assert!(init.status.success());

    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path).unwrap();
    let config = config.replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    fs::write(&config_path, config).unwrap();

    let run = docode()
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args([
            "--root",
            root_str,
            "run",
            "Implement the add function in add.py",
            "--live",
            "--approve-context-sharing",
        ])
        .output()
        .unwrap();
    assert!(
        !run.status.success(),
        "a sustained rate limit must surface as an error"
    );
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        combined.contains("RATE_LIMITED"),
        "error must identify the rate limit: {combined}"
    );

    // The mission is paused, not failed.
    let list = docode()
        .args(["--root", root_str, "mission", "list"])
        .output()
        .unwrap();
    let listing = String::from_utf8_lossy(&list.stdout).to_ascii_lowercase();
    assert!(
        listing.contains("interrupted"),
        "mission must be Interrupted after a rate limit: {listing}"
    );
    assert!(
        !listing.contains("failed"),
        "a rate limit must not fail the mission: {listing}"
    );

    stop.store(true, Ordering::SeqCst);
}

#[cfg(windows)]
#[test]
fn sandbox_self_test_reports_a_real_sandboxed_launch() {
    let root = tempfile::tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    let out = docode()
        .args(["--root", root_str, "sandbox", "self-test"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "self-test failed: {stdout}\n{stderr}");
    assert!(stdout.contains("sandbox self-test: PASS"), "{stdout}");
    assert!(stdout.contains("[receipt]"), "missing receipt: {stdout}");
    assert!(
        stdout.contains("NOT a qualification"),
        "self-test must not imply qualification: {stdout}"
    );
}

/// `approvals allow` is the only way to grant a mutation the risk engine scores
/// as "ask" (delete / overwrite), so the command must persist and be listable.
#[test]
fn approvals_allow_persists_a_project_approval() {
    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();

    let allow = docode()
        .args(["--root", root_str, "approvals", "allow", "workspace.delete"])
        .output()
        .unwrap();
    assert!(
        allow.status.success(),
        "{}",
        String::from_utf8_lossy(&allow.stderr)
    );

    let show = docode()
        .args(["--root", root_str, "approvals", "show"])
        .output()
        .unwrap();
    let listing = String::from_utf8_lossy(&show.stdout);
    assert!(listing.contains("workspace.delete"), "{listing}");

    let remove = docode()
        .args([
            "--root",
            root_str,
            "approvals",
            "remove",
            "workspace.delete",
        ])
        .output()
        .unwrap();
    assert!(remove.status.success());

    let after = docode()
        .args(["--root", root_str, "approvals", "show"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&after.stdout).contains("No remembered approvals"),
        "remove must forget the approval"
    );
}

/// The ACP server is the editor surface: every byte on stdout must be one
/// JSON-RPC message, because an editor parses that stream and nothing else.
#[test]
fn acp_speaks_json_rpc_on_a_pipe_and_keeps_stdout_clean() {
    let root = tempdir().unwrap();
    let init = docode()
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());

    let refused = docode()
        .args(["--root", root.path().to_str().unwrap(), "acp"])
        .output()
        .unwrap();
    assert!(!refused.status.success(), "acp must refuse without consent");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("--approve-context-sharing"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );

    let mut child = docode()
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "acp",
            "--live",
            "--approve-context-sharing",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for line in [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/tmp","mcpServers":[]}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"session/load","params":{}}"#,
        ] {
            stdin.write_all(line.as_bytes()).unwrap();
            stdin.write_all(b"\n").unwrap();
        }
        stdin.flush().unwrap();
    }
    // Closing stdin ends the server; a client that stops reading is not an error.
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let messages: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| {
            serde_json::from_str(line).unwrap_or_else(|_| {
                panic!("stdout must contain only JSON-RPC messages, got: {line:?}")
            })
        })
        .collect();
    assert_eq!(messages.len(), 3, "{stdout}");
    assert_eq!(messages[0]["result"]["protocolVersion"], 1);
    assert_eq!(messages[0]["result"]["agentInfo"]["name"], "docode");
    let session_id = messages[1]["result"]["sessionId"].as_str().unwrap();
    assert!(
        uuid::Uuid::parse_str(session_id).is_ok(),
        "session id must be a uuid: {session_id}"
    );
    // session/load is not advertised, so it must be a method-not-found error.
    assert_eq!(messages[2]["error"]["code"], -32601);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn json_mode_emits_one_parseable_object_for_inspection_commands() {
    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("app.py"),
        "def add(a, b):\n    return a + b\n",
    )
    .unwrap();
    let run = |args: &[&str]| -> serde_json::Value {
        let output = docode()
            .arg("--root")
            .arg(root_str)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
            panic!(
                "{args:?} did not print one JSON object: {e}: {}",
                String::from_utf8_lossy(&output.stdout)
            )
        })
    };
    let init = run(&["init"]);
    assert_eq!(init["network_used"], false);
    assert!(init["config_created"].is_boolean());
    let doctor = run(&["doctor"]);
    assert!(doctor["telemetry"].is_string());
    assert!(doctor["sandbox_qualified"].is_boolean());
    let listed = run(&["files", "list", "."]);
    assert!(
        listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "app.py")
    );
    let read = run(&["files", "read", "app.py"]);
    assert!(read["content"].as_str().unwrap().contains("def add"));
    let search = run(&["files", "search", "def add", "."]);
    assert_eq!(search["count"], 1);
    let index = run(&["index"]);
    assert!(index["indexed_files"].as_u64().unwrap() >= 1);
    let context_pack = run(&["context", "fix add in app.py"]);
    assert!(context_pack["files"].as_array().is_some());
    let agents = run(&["agents"]);
    assert!(agents["roles"].as_array().is_some());
    let outline = run(&["outline"]);
    assert!(outline["outline"].is_string());
    let risk = run(&["risk", "git push --force origin main"]);
    assert_eq!(risk["risk"], "critical");
    let approvals = run(&["approvals", "show"]);
    assert!(approvals["records"].is_array());
    let approved = run(&["approvals", "allow", "workspace.delete"]);
    assert_eq!(approved["remembered"], true);
    let removed = run(&["approvals", "remove", "workspace.delete"]);
    assert_eq!(removed["remembered"], false);
    let sessions = run(&["sessions"]);
    assert!(sessions["sessions"].is_array());
    let audit = run(&["audit", "--tail", "5"]);
    assert!(audit.is_array());
    let mission_list = run(&["mission", "list"]);
    assert!(mission_list["missions"].is_array());
}

#[test]
fn default_help_shows_only_the_four_first_run_commands() {
    let help = docode().arg("--help").output().unwrap();
    let text = String::from_utf8_lossy(&help.stdout);
    for visible in ["init", "doctor", "session"] {
        assert!(
            text.contains(&format!("  {visible} ")),
            "missing {visible}: {text}"
        );
    }
    for legacy in [
        "plan",
        "run",
        "agent",
        "mcp",
        "pilot",
        "freeze",
        "receipt-verify",
    ] {
        let line = text
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{legacy} ")));
        assert!(
            line.is_none(),
            "legacy command {legacy} leaked into --help: {text}"
        );
    }
}
