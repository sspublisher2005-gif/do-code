//! CLI coverage for the single-step prompt flow, test auto-detection,
//! NOT_TESTED / VERIFIED badges, strict mode, smart tests/ lock and /diff.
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

/// One HTTP response per request, chosen by request count.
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
    format!("http://{address}/v1")
}

fn final_edit(path: &str, old: &str, new: &str) -> String {
    serde_json::json!({
        "final": {
            "summary": "Update the file.",
            "files": [{"path": path, "reason": "requested change", "op": "edit", "old": old, "new": new}]
        }
    })
    .to_string()
}

fn run_prompt(
    root: &std::path::Path,
    _url: &str,
    extra: &[&str],
    prompt: &str,
) -> std::process::Output {
    Command::new(bin())
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args(["--root", root.to_str().unwrap()])
        .args(extra)
        .arg(prompt)
        .output()
        .unwrap()
}

fn cargo_project(root: &std::path::Path, lib_source: &str) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/lib.rs"), lib_source).unwrap();
}

#[test]
fn single_step_prompt_detects_cargo_tests_applies_and_reports_verified() {
    let root = tempdir().unwrap();
    cargo_project(
        root.path(),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n}\n",
    );
    let url = spawn_fixture(vec![final_edit("src/lib.rs", "    a - b", "    a + b")]);
    init(root.path());
    point_provider_at(root.path(), &url);
    // init auto-detected the cargo test command into the config.
    let config = std::fs::read_to_string(root.path().join("docode.config.toml")).unwrap();
    assert!(
        config.contains("cargo"),
        "tests.command not auto-detected: {config}"
    );
    let output = run_prompt(root.path(), &url, &["--yes"], "Fix add in src/lib.rs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(text.contains("DIFF (unified)"), "{text}");
    assert!(text.contains("+    a + b"), "{text}");
    assert!(text.contains("Status: VERIFIED"), "{text}");
    assert!(
        std::fs::read_to_string(root.path().join("src/lib.rs"))
            .unwrap()
            .contains("a + b")
    );
}

#[test]
fn single_step_prompt_without_a_test_runner_applies_and_reports_not_tested() {
    let root = tempdir().unwrap();
    std::fs::write(root.path().join("notes.txt"), "old note\n").unwrap();
    let url = spawn_fixture(vec![final_edit("notes.txt", "old note\n", "new note\n")]);
    init(root.path());
    point_provider_at(root.path(), &url);
    let output = run_prompt(
        root.path(),
        &url,
        &["--yes"],
        "Update the note in notes.txt",
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(text.contains("DIFF (unified)"), "{text}");
    assert!(
        text.contains("Status: NOT_TESTED (no test runner configured)"),
        "{text}"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("notes.txt")).unwrap(),
        "new note\n"
    );
}

#[test]
fn single_step_prompt_fails_cleanly_when_configured_tests_fail() {
    let root = tempdir().unwrap();
    // The baseline passes; the wrong "fix" below introduces the failure.
    cargo_project(
        root.path(),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n}\n",
    );
    // A wrong "fix" that breaks the passing test.
    let url = spawn_fixture(vec![final_edit("src/lib.rs", "    a + b", "    a * b")]);
    init(root.path());
    point_provider_at(root.path(), &url);
    let output = run_prompt(root.path(), &url, &["--yes"], "Fix add in src/lib.rs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains("Status: FAILED (configured tests failed"),
        "{text}"
    );
    assert!(
        std::fs::read_to_string(root.path().join("src/lib.rs"))
            .unwrap()
            .contains("a * b")
    );
}

#[test]
fn pre_existing_failing_test_does_not_block_completion() {
    let root = tempdir().unwrap();
    // The add test already fails before any patch; the agent changes greet.
    cargo_project(
        root.path(),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n\npub fn greet() -> &'static str {\n    \"hi\"\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n\n    #[test]\n    fn greets() {\n        assert_eq!(super::greet(), \"hello\");\n    }\n}\n",
    );
    let url = spawn_fixture(vec![final_edit("src/lib.rs", "\"hi\"", "\"hello\"")]);
    init(root.path());
    point_provider_at(root.path(), &url);
    let output = run_prompt(root.path(), &url, &["--yes"], "Update greet in src/lib.rs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(text.contains("no new test failures"), "{text}");
    assert!(
        std::fs::read_to_string(root.path().join("src/lib.rs"))
            .unwrap()
            .contains("\"hello\"")
    );
}

#[test]
fn a_newly_broken_test_still_blocks_completion() {
    let root = tempdir().unwrap();
    // adds already fails; greets passes. The patch breaks greets too.
    cargo_project(
        root.path(),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n\npub fn greet() -> &'static str {\n    \"hello\"\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n\n    #[test]\n    fn greets() {\n        assert_eq!(super::greet(), \"hello\");\n    }\n}\n",
    );
    let url = spawn_fixture(vec![final_edit(
        "src/lib.rs",
        "    \"hello\"\n}\n\n#[cfg(test)]",
        "    \"bye\"\n}\n\n#[cfg(test)]",
    )]);
    init(root.path());
    point_provider_at(root.path(), &url);
    let output = run_prompt(root.path(), &url, &["--yes"], "Update greet in src/lib.rs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains("Status: FAILED (configured tests failed"),
        "{text}"
    );
}

#[test]
fn strict_sandbox_mode_never_auto_applies_the_prompt_flow() {
    let root = tempdir().unwrap();
    std::fs::write(root.path().join("notes.txt"), "old note\n").unwrap();
    let url = spawn_fixture(vec![final_edit("notes.txt", "old note\n", "new note\n")]);
    init(root.path());
    point_provider_at(root.path(), &url);
    let output = run_prompt(
        root.path(),
        &url,
        &["--sandbox", "--yes"],
        "Update the note in notes.txt",
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(text.contains("Strict mode"), "{text}");
    assert!(text.contains("docode --root <project> apply"), "{text}");
    assert_eq!(
        std::fs::read_to_string(root.path().join("notes.txt")).unwrap(),
        "old note\n",
        "strict mode must not apply a change automatically"
    );
}

#[test]
fn slash_diff_shows_the_last_proposal_diff() {
    let root = tempdir().unwrap();
    std::fs::write(root.path().join("notes.txt"), "old note\n").unwrap();
    let url = spawn_fixture(vec![final_edit("notes.txt", "old note\n", "new note\n")]);
    init(root.path());
    point_provider_at(root.path(), &url);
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
        .write_all(b"Update the note in notes.txt\nn\n/diff\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    // The proposal preview prints the unified diff; /diff prints it again.
    assert!(text.matches("DIFF (unified)").count() >= 2, "{text}");
    assert!(text.contains("+new note"), "{text}");
}

#[test]
fn default_session_allows_a_new_test_file_but_blocks_editing_an_existing_one() {
    let root = tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("tests")).unwrap();
    std::fs::write(root.path().join("tests/existing.rs"), "fn old() {}\n").unwrap();
    std::fs::write(root.path().join("notes.txt"), "old note\n").unwrap();
    init(root.path());
    let url = spawn_fixture(vec![
        // First read the existing test (so overwrite approval is not the blocker).
        r#"{"tool_call":{"name":"workspace.read","arguments":{"path":"tests/existing.rs"}}}"#.into(),
        // Creating a brand-new test file is allowed in the default mode.
        r#"{"tool_call":{"name":"workspace.write","arguments":{"path":"tests/new_case.rs","content":"fn fresh() {}\n"}}}"#.into(),
        // Editing the existing test file must be refused by the test lock.
        r#"{"tool_call":{"name":"workspace.write","arguments":{"path":"tests/existing.rs","content":"fn weakened() {}\n"}}}"#.into(),
        r#"{"final":{"summary":"Added a test.","files":[]}}"#.into(),
    ]);
    point_provider_at(root.path(), &url);
    let mut child = Command::new(bin())
        .env("OPENAI_API_KEY", "fixture-not-a-real-key")
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "session",
            "--live",
            "--approve-context-sharing",
            "--allow-writes",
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
        .write_all(b"Add a test for the note update\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert_eq!(
        std::fs::read_to_string(root.path().join("tests/new_case.rs")).unwrap(),
        "fn fresh() {}\n",
        "a brand-new test file must be writable in the default mode: {text}"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("tests/existing.rs")).unwrap(),
        "fn old() {}\n",
        "an existing test file must stay locked: {text}"
    );
    let audit = Command::new(bin())
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "audit",
            "--tail",
            "50",
        ])
        .output()
        .unwrap();
    let audit_text = String::from_utf8_lossy(&audit.stdout);
    assert!(
        audit_text.contains("Tests are locked") || audit_text.contains("testlock"),
        "expected the test-lock refusal in the audit trail: {audit_text}"
    );
}

#[test]
fn session_apply_runs_tests_and_reports_the_same_verified_badge_as_one_shot() {
    let root = tempdir().unwrap();
    cargo_project(
        root.path(),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n}\n",
    );
    let url = spawn_fixture(vec![final_edit("src/lib.rs", "    a - b", "    a + b")]);
    init(root.path());
    point_provider_at(root.path(), &url);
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
        .write_all(b"Fix add in src/lib.rs\ny\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("Status: VERIFIED (tests passed:"),
        "session apply must run the auto-detected tests and print the same badge: {text}"
    );
    assert!(
        std::fs::read_to_string(root.path().join("src/lib.rs"))
            .unwrap()
            .contains("a + b"),
        "{text}"
    );
}
