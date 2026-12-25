//! End-to-end: the agent tool loop drives its own sequence against a scripted
//! local fixture provider — no network, no real model. Proves fail-closed
//! behavior: schema validation rejects a traversal before execution, policy
//! denies process.run, no test ever runs, so two `final` responses are rejected
//! and the mission fails with "no test was executed" — no patch is proposed,
//! nothing is applied, and the audit trail records every denial.
//! A second test covers `--allow-unverified-proposal`: the proposal is stored
//! but stamped UNVERIFIED everywhere, and completion still refuses.

use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    sync::Arc,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
};
use tempfile::tempdir;

fn docode() -> Command {
    Command::new(env!("CARGO_BIN_EXE_docode"))
}

fn spawn_sequence_fixture(
    stop: Arc<AtomicBool>,
    responses: Vec<String>,
) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let responses = Arc::new(responses);
    let counter = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = Arc::clone(&bodies);
    thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let Ok((stream, _)) = listener.accept() else {
                thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let counter = Arc::clone(&counter);
            let responses = Arc::clone(&responses);
            let recorded = Arc::clone(&recorded);
            thread::spawn(move || {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut received: Vec<u8> = Vec::new();
                let mut chunk = [0_u8; 8192];
                let mut expected: Option<usize> = None;
                let mut complete = false;
                loop {
                    if expected.is_some_and(|total| received.len() >= total) {
                        complete = expected.is_some();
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
                // Only a connection that delivered a full request consumes a
                // canned slot; a dropped body consumes none so provider retries
                // cannot starve the scripted sequence (synthetic 500 still
                // unblocks the client and triggers that retry).
                if complete {
                    recorded
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(&received).into_owned());
                }
                let respond = if complete {
                    let index = counter.fetch_add(1, Ordering::SeqCst);
                    responses.get(index).cloned().unwrap_or_else(|| {
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                    })
                } else {
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                };
                let _ = stream.write_all(respond.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    (format!("http://{address}/v1"), bodies)
}

fn chat_response(content: &serde_json::Value) -> String {
    let body = serde_json::json!({
        "id": "fixture-req",
        "model": "fixture-model",
        "choices": [{"message": {"content": content.to_string()}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 20}
    })
    .to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

/// A 200 reply whose message carries no text: the reasoning-model failure that
/// used to kill a mission on the first occurrence.
fn empty_response() -> String {
    let body = serde_json::json!({
        "id": "fixture-empty",
        "model": "fixture-model",
        "choices": [{
            "message": {"role": "assistant", "content": null},
            "finish_reason": "length"
        }],
        "usage": {"prompt_tokens": 10, "completion_tokens": 4096}
    })
    .to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

#[test]
fn agent_tool_loop_fails_closed_without_test_evidence() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.list", "arguments": {"path": ".", "max_files": 50}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "../outside.txt"}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["cmd.exe", "/c", "echo hi"]}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "add.py"}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
        // Second final: the first is rejected by the false-success gate; this
        // one makes the CLI emit the real "no test was executed" error.
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
    ];
    let (base_url, _bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    let original =
        "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    pass  # TODO: implement\n";
    fs::write(root.path().join("add.py"), original).unwrap();
    fs::write(
        root.path().join("outside.txt"),
        "outside-sentinel-must-not-leak",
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

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    // The mission fails closed: no qualified test ran, so both `final`
    // responses were rejected and the CLI reports the real gate error.
    assert!(
        !output.status.success(),
        "agent should fail closed: {stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("no test was executed and this run did not allow an unverified proposal"),
        "missing fail-closed error: {stdout}\n{stderr}"
    );

    // 1. No patch was proposed and nothing was applied.
    assert!(
        !stdout.contains("PATCH PROPOSAL"),
        "unexpected proposal: {stdout}"
    );
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original
    );

    // 2. The outside sentinel was never read by the traversal-rejected tool call.
    assert!(!stdout.contains("outside-sentinel-must-not-leak"));

    // 3. Audit trail recorded the denial and the denied tool name.
    let audit = docode()
        .args(["--root", root_str, "audit", "--tail", "50"])
        .output()
        .unwrap();
    let audit_log = String::from_utf8_lossy(&audit.stdout).into_owned();
    assert!(
        audit_log.contains("agent.tool_denied"),
        "missing denial in audit: {audit_log}"
    );
    assert!(
        audit_log.contains("process.run"),
        "missing denied tool name: {audit_log}"
    );

    // 4. The run failed, and it still left a transcript behind. Each model turn
    // is written before it is acted on, so a crash, a rate limit or a closed
    // console cannot erase what the agent had decided. Before this existed the
    // loop never called `message_store` and `docode messages` returned nothing.
    let transcript_dir = root.path().join(".docode").join("transcripts");
    let recorded = fs::read_dir(&transcript_dir)
        .unwrap_or_else(|e| panic!("no transcript directory at {transcript_dir:?}: {e}"))
        .filter_map(|entry| entry.ok())
        .map(|entry| fs::read_to_string(entry.path()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!recorded.is_empty(), "the transcript file is empty");
    assert!(
        recorded.contains("workspace.list"),
        "the first model turn is missing: {recorded}"
    );
    assert!(
        recorded.contains("process.run"),
        "the turn that asked for a denied tool is missing: {recorded}"
    );
}

/// The agent asks the provider for the operator's configured output budget.
/// A hardcoded 4096 made a reasoning model spend the whole budget thinking and
/// return no text, and the operator could not raise a number that was ignored.
#[test]
fn agent_sends_the_configured_output_budget() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![chat_response(&serde_json::json!({
        "final": {"summary": "done", "files": [{"path": "add.py", "content": "x = 1\n", "reason": "r"}]}
    }))];
    let (base_url, bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(root.path().join("add.py"), "x = 0\n").unwrap();
    assert!(
        docode()
            .args(["--root", root_str, "init"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace(
            "base_url = \"https://api.openai.com/v1\"",
            &format!("base_url = \"{base_url}\""),
        )
        .replace("max_output_tokens = 4096", "max_output_tokens = 12345");
    fs::write(&config_path, config).unwrap();

    let _ = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "set x to 1",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);

    let bodies = bodies.lock().unwrap();
    assert_eq!(bodies.len(), 1, "expected exactly one model request");
    assert!(
        bodies[0].contains("\"max_tokens\":12345"),
        "the configured budget was not sent: {}",
        bodies[0]
    );
}

/// T2–T5 + companion guard: with `--allow-unverified-proposal`, a `final` that
/// follows only a denied `process.run` is stored as a patch, stamped UNVERIFIED
/// on stdout, evidence provenance, audit, and the implement step — and both
/// `docode complete` and `apply --approve --remember` still refuse.
#[test]
fn agent_unverified_proposal_is_stamped_and_never_completes() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["cmd.exe", "/c", "echo hi"]}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "add.py"}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
    ];
    let (base_url, _bodies) = spawn_sequence_fixture(stop.clone(), canned);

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

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    // T2: accepted with exit 0 and the host-printed UNVERIFIED banner.
    assert!(
        output.status.success(),
        "unverified proposal should be accepted: {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("PATCH PROPOSAL (UNVERIFIED - no test was executed)"),
        "missing UNVERIFIED banner: {stdout}"
    );
    let mission_id = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Mission: "))
        .expect("mission id in agent output")
        .trim()
        .to_owned();

    // T2: a patch is stored (dry-run apply prints the preview) and nothing was written.
    let preview = docode()
        .args(["--root", root_str, "apply", &mission_id])
        .output()
        .unwrap();
    assert!(preview.status.success(), "{stderr}");
    let preview_out = String::from_utf8_lossy(&preview.stdout).into_owned();
    assert!(
        preview_out.contains("add.py") && preview_out.contains("Dry run only"),
        "missing stored patch preview: {preview_out}"
    );
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original
    );

    // T3: completion stays impossible.
    let complete = docode()
        .args(["--root", root_str, "complete", &mission_id])
        .output()
        .unwrap();
    assert!(!complete.status.success(), "complete must refuse");
    let complete_err = String::from_utf8_lossy(&complete.stderr).into_owned();
    assert!(
        complete_err.contains("passing test evidence=0"),
        "unexpected complete error: {complete_err}"
    );

    // T4: verify reports the gate closed.
    let verify = docode()
        .args(["--root", root_str, "verify", &mission_id])
        .output()
        .unwrap();
    assert!(verify.status.success());
    let verify_out = String::from_utf8_lossy(&verify.stdout).into_owned();
    assert!(
        verify_out.contains("Completion allowed: false"),
        "verify opened the gate: {verify_out}"
    );

    // T5a: evidence provenance is the unverified producer.
    let evidence_list = docode()
        .args(["--root", root_str, "evidence", "list", &mission_id])
        .output()
        .unwrap();
    let list_out = String::from_utf8_lossy(&evidence_list.stdout).into_owned();
    let patch_id = list_out
        .lines()
        .find_map(|line| {
            let mut fields = line.split('\t');
            let id = fields.next()?;
            (fields.next() == Some("patch")).then(|| id.to_owned())
        })
        .unwrap_or_else(|| panic!("no patch evidence: {list_out}"));
    let evidence_show = docode()
        .args([
            "--root",
            root_str,
            "evidence",
            "show",
            &mission_id,
            &patch_id,
        ])
        .output()
        .unwrap();
    let show_out = String::from_utf8_lossy(&evidence_show.stdout).into_owned();
    assert!(
        show_out.contains("Producer: docode-agent-proposal-unverified"),
        "wrong evidence producer: {show_out}"
    );

    // T5b: audit carries the dedicated event, and process.run stayed denied.
    let audit = docode()
        .args(["--root", root_str, "audit", "--tail", "50"])
        .output()
        .unwrap();
    let audit_out = String::from_utf8_lossy(&audit.stdout).into_owned();
    assert!(
        audit_out.contains("agent.patch_proposed_unverified"),
        "missing unverified audit event: {audit_out}"
    );
    assert!(
        audit_out.contains("agent.tool_denied") && audit_out.contains("process.run"),
        "process.run must stay denied: {audit_out}"
    );

    // T5c: the implement step carries the failure code.
    let mission_show = docode()
        .args(["--root", root_str, "mission", "show", &mission_id])
        .output()
        .unwrap();
    let mission_out = String::from_utf8_lossy(&mission_show.stdout).into_owned();
    assert!(
        mission_out.contains("\"failure_code\": \"UNVERIFIED_NO_TEST_EXECUTION\""),
        "missing implement failure code: {mission_out}"
    );
    // `resume` prints the same code in `failure=` form.
    let resume = docode()
        .args(["--root", root_str, "resume", &mission_id])
        .output()
        .unwrap();
    let resume_out = String::from_utf8_lossy(&resume.stdout).into_owned();
    assert!(
        resume_out.contains("failure=UNVERIFIED_NO_TEST_EXECUTION"),
        "missing resume failure code: {resume_out}"
    );

    // Companion guard: no approval memory from an unverified mission.
    let remember = docode()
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
    assert!(!remember.status.success(), "remember must be refused");
    let remember_err = String::from_utf8_lossy(&remember.stderr).into_owned();
    assert!(
        remember_err.contains("Refusing --remember"),
        "unexpected remember error: {remember_err}"
    );
    let approvals = root.path().join(".docode").join("approvals.json");
    if approvals.exists() {
        let stored = fs::read_to_string(&approvals).unwrap();
        assert!(
            !stored.contains("patch.apply"),
            "approval memory was created: {stored}"
        );
    }
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original
    );

    // T6 (Tier B): only a recorded PASSING run opens the gate, and it is
    // labelled unsandboxed — never sandbox-verified.
    let shell = if cfg!(windows) { "cmd.exe" } else { "sh" };
    let flag = if cfg!(windows) { "/c" } else { "-c" };

    // An unknown mission must refuse before executing anything.
    let unknown = docode()
        .args([
            "--root",
            root_str,
            "record-test",
            "00000000-0000-0000-0000-000000000000",
            "--",
            shell,
            flag,
            "exit 0",
        ])
        .output()
        .unwrap();
    assert!(!unknown.status.success(), "an unknown mission must refuse");
    let unknown_err = String::from_utf8_lossy(&unknown.stderr).into_owned();
    assert!(
        unknown_err.contains("does not exist in this project"),
        "unexpected unknown-mission error: {unknown_err}"
    );

    let failing = docode()
        .args([
            "--root",
            root_str,
            "record-test",
            &mission_id,
            "--",
            shell,
            flag,
            "exit 1",
        ])
        .output()
        .unwrap();
    assert!(
        failing.status.success(),
        "a failing run must still be recorded: {}",
        String::from_utf8_lossy(&failing.stderr)
    );
    let failing_out = String::from_utf8_lossy(&failing.stdout).into_owned();
    assert!(
        failing_out.contains("exit code 1 (failing)") && failing_out.contains("LOCAL_UNSANDBOXED"),
        "missing failing-run verdict: {failing_out}"
    );
    let still_closed = docode()
        .args(["--root", root_str, "verify", &mission_id])
        .output()
        .unwrap();
    let still_closed_out = String::from_utf8_lossy(&still_closed.stdout).into_owned();
    assert!(
        still_closed_out.contains("Completion allowed: false"),
        "a failing run opened the gate: {still_closed_out}"
    );

    let passing = docode()
        .args([
            "--root",
            root_str,
            "record-test",
            &mission_id,
            "--",
            shell,
            flag,
            "exit 0",
        ])
        .output()
        .unwrap();
    assert!(passing.status.success());
    let passing_out = String::from_utf8_lossy(&passing.stdout).into_owned();
    assert!(
        passing_out.contains("exit code 0 (passing)"),
        "missing passing-run verdict: {passing_out}"
    );

    let opened = docode()
        .args(["--root", root_str, "verify", &mission_id])
        .output()
        .unwrap();
    let opened_out = String::from_utf8_lossy(&opened.stdout).into_owned();
    assert!(
        opened_out.contains("Completion allowed: true")
            && opened_out.contains("local unsandboxed: 1")
            && opened_out.contains("Strongest evidence tier: LOCAL_UNSANDBOXED"),
        "a passing local run must open the gate and say which tier: {opened_out}"
    );
    assert!(
        opened_out.contains("sandbox-qualified: 0"),
        "a local run must never count as sandbox-qualified: {opened_out}"
    );

    let completed = docode()
        .args(["--root", root_str, "complete", &mission_id])
        .output()
        .unwrap();
    assert!(
        completed.status.success(),
        "complete should accept a passing recorded run: {}",
        String::from_utf8_lossy(&completed.stderr)
    );
    let completed_out = String::from_utf8_lossy(&completed.stdout).into_owned();
    assert!(
        completed_out.contains("LOCAL_UNSANDBOXED")
            && completed_out.contains("sandbox-qualified: 0"),
        "completion must name the tier it rests on: {completed_out}"
    );
    // The agent itself still cannot run anything.
    let audit_after = docode()
        .args(["--root", root_str, "audit", "--tail", "100"])
        .output()
        .unwrap();
    let audit_after_out = String::from_utf8_lossy(&audit_after.stdout).into_owned();
    assert!(
        audit_after_out.contains("agent.tool_denied") && audit_after_out.contains("process.run"),
        "process.run must stay denied for the agent: {audit_after_out}"
    );
}

/// A reply with no text is retried once instead of killing the mission. The
/// fixture proves it: the first slot is empty, and the run still reaches the
/// scripted `final` because the loop asked again.
#[test]
fn an_empty_reply_is_retried_once_instead_of_failing_the_mission() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        empty_response(),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "add.py"}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
    ];
    let (base_url, bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("add.py"),
        "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    pass  # TODO: implement\n",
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

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    assert!(
        output.status.success(),
        "one empty reply must not end the mission: {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("PATCH PROPOSAL (UNVERIFIED - no test was executed)"),
        "the retry must reach the scripted final: {stdout}"
    );
    assert!(
        !stderr.contains("did not contain a supported text field"),
        "the empty reply must not surface as a fatal provider error: {stderr}"
    );
    assert_eq!(
        bodies.lock().unwrap().len(),
        3,
        "expected empty, read, final: the empty reply must consume one request and be retried"
    );
}

/// Policy, validation and approval denials are not failed executions. A model
/// that mixes two denied calls with one real failure must still be allowed to
/// execute the next valid call instead of losing the mission to a shared budget.
#[test]
fn validation_and_policy_denials_do_not_exhaust_the_execution_repair_budget() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["cmd.exe", "/c", "echo", "hi"]}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "missing.py"}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "add.py"}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
    ];
    let (base_url, bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("add.py"),
        "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    pass  # TODO: implement\n",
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

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    assert!(
        output.status.success(),
        "two denied calls must not exhaust the execution repair budget: {stdout}\n{stderr}"
    );
    assert!(
        !stderr.contains("repair budget exhausted"),
        "the loop must continue after denials and one failure: {stderr}"
    );
    assert!(
        stdout.contains("PATCH PROPOSAL (UNVERIFIED - no test was executed)"),
        "the loop must reach the scripted final: {stdout}"
    );
    assert_eq!(
        bodies.lock().unwrap().len(),
        5,
        "expected invalid, denied, failed read, good read, final: every turn must reach the provider"
    );
}

/// Denied calls still have their own bounded budget: three in a row end the loop.
#[test]
fn three_rejected_tool_calls_exhaust_the_rejected_repair_budget() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {}}
        })),
    ];
    let (base_url, bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("add.py"),
        "def add(a, b):\n    return a + b\n",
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

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    assert!(
        !output.status.success(),
        "three rejected calls must end the loop: {stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("repair budget exhausted after 3 consecutive rejected tool calls"),
        "the rejection budget must still be bounded: {stderr}"
    );
    assert!(
        !stdout.contains("PATCH PROPOSAL"),
        "no proposal may be produced after the budget is exhausted: {stdout}"
    );
    assert_eq!(
        bodies.lock().unwrap().len(),
        3,
        "the loop must stop after the third rejected call without asking again"
    );
}

/// The whole promise of the unvetted opt-in: the agent runs the command the
/// project declared, the run is recorded, and the mission can be completed.
/// Windows only: `run_in_project` is the containment driver.
#[cfg(windows)]
#[test]
fn agent_runs_the_declared_test_and_the_mission_can_complete() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["cargo", "--version"]}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "add.py"}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
    ];
    let (base_url, _bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("add.py"),
        "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    pass  # TODO: implement\n",
    )
    .unwrap();
    assert!(
        docode()
            .args(["--root", root_str, "init"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    // The human declares the test command; this is the trust anchor. `init`
    // already writes an empty [tests] section, so replace its value.
    let declared = config.replace(
        "[tests]\ncommand = []",
        "[tests]\ncommand = [\"cargo\", \"--version\"]",
    );
    assert!(
        declared.contains("command = [\"cargo\", \"--version\"]"),
        "init must write an empty [tests] section to replace: {config}"
    );
    fs::write(&config_path, declared).unwrap();

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-untested-sandbox",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "the declared run should be accepted: {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("the agent ran at least one command"),
        "the summary must say a command ran, not that nothing did: {stdout}"
    );
    let mission_id = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Mission: "))
        .expect("mission id in agent output")
        .trim()
        .to_owned();

    // The run is recorded as execution evidence, and completion opens.
    let verify = docode()
        .args(["--root", root_str, "verify", &mission_id])
        .output()
        .unwrap();
    let verify_out = String::from_utf8_lossy(&verify.stdout).into_owned();
    assert!(
        verify_out.contains("LOCAL_UNSANDBOXED")
            && verify_out.contains("Required test step satisfied: true"),
        "the declared run must be recorded and satisfy the test gate: {verify_out}"
    );
    let complete = docode()
        .args(["--root", root_str, "complete", &mission_id])
        .output()
        .unwrap();
    assert!(
        complete.status.success(),
        "complete must accept a passing declared run: {}\n{}",
        String::from_utf8_lossy(&complete.stdout),
        String::from_utf8_lossy(&complete.stderr)
    );
}

/// The other half of the rule: with the opt-in on but no declared command, a
/// passing run is feedback only, so the agent still cannot complete.
#[cfg(windows)]
#[test]
fn an_undeclared_passing_run_is_feedback_and_never_completes() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["hostname"]}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add per the task"
                }]
            }
        })),
    ];
    let (base_url, _bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(root.path().join("add.py"), "def add(a, b):\n    pass\n").unwrap();
    assert!(
        docode()
            .args(["--root", root_str, "init"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    fs::write(&config_path, config).unwrap();

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-untested-sandbox",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{stdout}");
    let mission_id = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Mission: "))
        .expect("mission id in agent output")
        .trim()
        .to_owned();

    let complete = docode()
        .args(["--root", root_str, "complete", &mission_id])
        .output()
        .unwrap();
    assert!(
        !complete.status.success(),
        "an undeclared command must never satisfy the gate: {}",
        String::from_utf8_lossy(&complete.stdout)
    );
}

/// A subagent is a child mission, not a second opinion on the same one. The
/// parent must get text back, the child must own its own evidence namespace,
/// and the parent's gate must not count anything the child produced.
#[test]
fn a_delegated_subtask_runs_as_its_own_mission_and_cannot_satisfy_the_parent_gate() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        // 1: the parent delegates one self-contained subtask.
        chat_response(&serde_json::json!({
            "subagent": {"task": "read add.py and report what it does"}
        })),
        // 2: the child closes with a report instead of a patch.
        chat_response(&serde_json::json!({
            "report": {"summary": "add.py defines add() that returns None; tests would fail"}
        })),
        // 3 and 4: the parent tries to finish on a proposal with no test run,
        // which the false-success gate rejects twice and then fails closed.
        chat_response(&serde_json::json!({
            "final": {"summary": "done", "files": [{"path": "add.py", "content": "def add(a, b):\n    return a + b\n", "reason": "r"}]}
        })),
        chat_response(&serde_json::json!({
            "final": {"summary": "done", "files": [{"path": "add.py", "content": "def add(a, b):\n    return a + b\n", "reason": "r"}]}
        })),
    ];
    let (base_url, _bodies) = spawn_sequence_fixture(stop.clone(), canned);

    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(
        root.path().join("add.py"),
        "def add(a, b):\n    \"\"\"Add.\"\"\"\n    pass\n",
    )
    .unwrap();
    assert!(
        docode()
            .args(["--root", root_str, "init"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    fs::write(&config_path, config).unwrap();

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let text = format!("{stdout}{stderr}");

    // The parent still fails closed: a child's report is not evidence.
    assert!(!output.status.success(), "parent must fail closed: {text}");

    // The child's report reached the parent as untrusted text, never as proof.
    let transcripts = root.path().join(".docode").join("transcripts");
    let recorded = fs::read_dir(&transcripts)
        .unwrap_or_else(|e| panic!("no transcripts at {transcripts:?}: {e}"))
        .filter_map(|entry| entry.ok())
        .map(|entry| fs::read_to_string(entry.path()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");

    // The child ran, opened its own mission and audited the delegation.
    let audit = docode()
        .args(["--root", root_str, "audit", "--tail", "80"])
        .output()
        .unwrap();
    let audit_log = String::from_utf8_lossy(&audit.stdout).into_owned();
    assert!(
        audit_log.contains("agent.delegate"),
        "missing delegation in audit: {audit_log}\n{recorded}"
    );
    assert!(
        audit_log.contains("childMissionId"),
        "the audit must name the child mission: {audit_log}\n{recorded}"
    );

    let mission_dirs = fs::read_dir(root.path().join(".docode").join("missions"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .count();
    assert!(
        mission_dirs >= 2,
        "the child must be its own mission, saw {mission_dirs}"
    );

    assert!(
        recorded.contains("SUBAGENT"),
        "the parent transcript must show the delegation: {recorded}"
    );
    assert!(
        recorded.contains("untrusted report"),
        "the report must be labelled untrusted: {recorded}"
    );
}

/// B-019: repeating the exact same failing tool call stops on the second
/// occurrence instead of re-running it, and the message names the guard.
#[cfg(windows)]
#[test]
fn an_identical_failing_tool_call_stops_instead_of_repeating() {
    let stop = Arc::new(AtomicBool::new(false));
    let canned = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["cmd.exe", "/c", "exit 1"]}}
        })),
        chat_response(&serde_json::json!({
            "tool_call": {"name": "process.run", "arguments": {"argv": ["cmd.exe", "/c", "exit 1"]}}
        })),
    ];
    let (base_url, bodies) = spawn_sequence_fixture(stop.clone(), canned);
    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    fs::write(root.path().join("add.py"), "def add(a, b):\n    pass\n").unwrap();
    assert!(
        docode()
            .args(["--root", root_str, "init"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config_path = root.path().join("docode.config.toml");
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    let declared = config.replace(
        "[tests]\ncommand = []",
        "[tests]\ncommand = [\"cmd.exe\", \"/c\", \"exit 1\"]",
    );
    assert!(
        declared.contains("command = [\"cmd.exe\", \"/c\", \"exit 1\"]"),
        "init must write an empty [tests] section to replace: {config}"
    );
    fs::write(&config_path, declared).unwrap();

    let output = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-untested-sandbox",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        !output.status.success(),
        "two identical failures must stop the loop: {stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("identical failing tool call repeated 2 times"),
        "missing identical-failure guard: {stdout}\n{stderr}"
    );
    assert!(!stdout.contains("PATCH PROPOSAL"), "{stdout}");
    assert_eq!(
        bodies.lock().unwrap().len(),
        2,
        "the identical failing call must not be sent a third time"
    );
}

/// B-008: resuming an existing mission re-enters the same mission, seeds the
/// persisted transcript into the opening prompt and creates no duplicate
/// mission or file side effect.
#[test]
fn resume_continue_reuses_the_mission_and_its_persisted_transcript() {
    let root = tempdir().unwrap();
    let root_str = root.path().to_str().unwrap();
    let original =
        "def add(a, b):\n    \"\"\"Add two numbers.\"\"\"\n    pass  # TODO: implement\n";
    fs::write(root.path().join("add.py"), original).unwrap();
    assert!(
        docode()
            .args(["--root", root_str, "init"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config_path = root.path().join("docode.config.toml");

    // First run: one stored unverified proposal leaves the mission resumable.
    let stop = Arc::new(AtomicBool::new(false));
    let first = vec![
        chat_response(&serde_json::json!({
            "tool_call": {"name": "workspace.read", "arguments": {"path": "add.py"}}
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add ZEBRA-7731",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add"
                }]
            }
        })),
    ];
    let (base_url, _first_bodies) = spawn_sequence_fixture(stop.clone(), first);
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "base_url = \"https://api.openai.com/v1\"",
        &format!("base_url = \"{base_url}\""),
    );
    fs::write(&config_path, config).unwrap();
    let first_out = docode()
        .args([
            "--root",
            root_str,
            "agent",
            "implement add in add.py",
            "--live",
            "--approve-context-sharing",
            "--allow-unverified-proposal",
        ])
        .output()
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    let first_stdout = String::from_utf8_lossy(&first_out.stdout).into_owned();
    let first_stderr = String::from_utf8_lossy(&first_out.stderr).into_owned();
    assert!(
        first_out.status.success(),
        "first run failed: {first_stdout}\n{first_stderr}"
    );
    let mission_id = first_stdout
        .lines()
        .find_map(|line| line.strip_prefix("Mission: "))
        .expect("mission id in agent output")
        .trim()
        .to_owned();

    let missions_dir = root.path().join(".docode").join("missions");
    let mission_count = fs::read_dir(&missions_dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .count();

    // Second run resumes the same mission; the provider's same final is
    // rejected twice because resume never allows an unverified proposal.
    let stop2 = Arc::new(AtomicBool::new(false));
    let second = vec![
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add ZEBRA-7731",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add"
                }]
            }
        })),
        chat_response(&serde_json::json!({
            "final": {
                "summary": "implement add ZEBRA-7731",
                "files": [{
                    "path": "add.py",
                    "content": "def add(a, b):\n    return a + b\n",
                    "reason": "implement add"
                }]
            }
        })),
    ];
    let (base_url2, second_bodies) = spawn_sequence_fixture(stop2.clone(), second);
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace(&base_url, &base_url2);
    fs::write(&config_path, config).unwrap();
    let resumed = docode()
        .args([
            "--root",
            root_str,
            "resume",
            &mission_id,
            "--continue",
            "--live",
            "--approve-context-sharing",
        ])
        .output()
        .unwrap();
    stop2.store(true, Ordering::SeqCst);
    let resumed_stdout = String::from_utf8_lossy(&resumed.stdout).into_owned();
    let resumed_stderr = String::from_utf8_lossy(&resumed.stderr).into_owned();
    assert!(
        !resumed.status.success(),
        "continued run must fail closed without test evidence: {resumed_stdout}\n{resumed_stderr}"
    );
    assert!(
        resumed_stderr.contains("no test was executed and this run did not allow an unverified"),
        "unexpected continue error: {resumed_stdout}\n{resumed_stderr}"
    );

    // Same mission only: no second mission was created.
    let mission_count_after = fs::read_dir(&missions_dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .count();
    assert_eq!(
        mission_count_after, mission_count,
        "resume created a duplicate mission"
    );
    assert!(missions_dir.join(format!("{mission_id}.json")).exists());

    // No duplicate file side effect: nothing was applied to add.py.
    assert_eq!(
        fs::read_to_string(root.path().join("add.py")).unwrap(),
        original
    );

    // The persisted transcript was seeded as opening context: the unique
    // marker from the first run's final answer is in the second run's prompt.
    let bodies = second_bodies.lock().unwrap();
    assert!(!bodies.is_empty(), "resume sent no model request");
    assert!(
        bodies[0].contains("ZEBRA-7731"),
        "prior persisted turn missing from opening prompt: {}",
        bodies[0]
    );
}
