//! CLI coverage for the stage-4 additions: turn-numbered /rewind and
//! `resume --continue`. Existing cli_smoke assertions are untouched.
use std::{
    io::Write,
    process::{Command, Stdio},
};
use tempfile::tempdir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_docode")
}

#[test]
fn session_rewind_turn_without_a_mission_says_so() {
    let root = tempdir().unwrap();
    let mut child = Command::new(bin())
        .args(["--root", root.path().to_str().unwrap(), "session"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("launch docode session");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"/rewind\n/rewind 2\n/quit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        text.matches("no mission yet").count(),
        2,
        "both /rewind and /rewind <turn> must answer without a mission: {text}"
    );
}

#[test]
fn resume_help_advertises_continue() {
    let output = Command::new(bin())
        .args(["resume", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("--continue"), "{text}");
    assert!(text.contains("--approve-context-sharing"), "{text}");
}

#[test]
fn resume_continue_requires_consent_then_reports_a_missing_mission() {
    let root = tempdir().unwrap();
    let init = Command::new(bin())
        .args(["--root", root.path().to_str().unwrap(), "init"])
        .output()
        .unwrap();
    assert!(init.status.success());

    let id = "3f7c1d2e-0000-4000-8000-000000000000";
    let refused = Command::new(bin())
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "resume",
            id,
            "--continue",
        ])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    let refused_text = format!(
        "{}{}",
        String::from_utf8_lossy(&refused.stdout),
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(
        refused_text.contains("requires --live and --approve-context-sharing"),
        "{refused_text}"
    );

    let missing = Command::new(bin())
        .args([
            "--root",
            root.path().to_str().unwrap(),
            "resume",
            id,
            "--continue",
            "--live",
            "--approve-context-sharing",
        ])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    let missing_text = format!(
        "{}{}",
        String::from_utf8_lossy(&missing.stdout),
        String::from_utf8_lossy(&missing.stderr)
    );
    assert!(missing_text.contains("does not exist"), "{missing_text}");
}
