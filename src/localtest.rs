//! User-invoked, unsandboxed test execution — the original producer of
//! `LOCAL_UNSANDBOXED` evidence.
//!
//! This module is reachable only from an explicit CLI subcommand the human
//! types. The agent can now also produce `LOCAL_UNSANDBOXED` evidence, but only
//! for the command declared in `docode.config.toml` `[tests].command`, and only
//! through the containment driver (`agent_loop::run_evidence`).

use crate::{
    error::{DocodeError, Result, io_error},
    evidence::{self, EvidenceTier},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// `evidence::put_with_tier` caps a single record at 2 MiB; keep the log under
/// that so a chatty test run cannot make the record unwritable.
const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;

pub struct LocalTestOutcome {
    pub log: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub truncated: bool,
    pub elapsed_ms: u128,
}

/// Run one command in the project root, capture its combined output, and stop
/// it after `timeout_s`. Output goes to a temp file rather than a pipe so a
/// large test log cannot deadlock on a full pipe buffer.
pub fn run(root: &Path, argv: &[String], timeout_s: u64) -> Result<LocalTestOutcome> {
    let (program, args) = argv.split_first().ok_or_else(|| {
        DocodeError::Safety("record-test needs a command after --, e.g. -- cargo test".into())
    })?;
    if timeout_s == 0 {
        return Err(DocodeError::Safety("--timeout must be at least 1".into()));
    }
    // Unique per call: tests run in parallel threads of one process.
    let log_path: PathBuf = std::env::temp_dir().join(format!(
        "docode-test-{}-{}.log",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let file = std::fs::File::create(&log_path).map_err(|e| io_error(&log_path, e))?;
    let errfile = file.try_clone().map_err(|e| io_error(&log_path, e))?;
    let mut child = Command::new(program)
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(file))
        .stderr(Stdio::from(errfile))
        .spawn()
        .map_err(|e| DocodeError::Message(format!("could not start '{program}': {e}")))?;
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| DocodeError::Message(format!("waiting for '{program}' failed: {e}")))?
        {
            break Some(status);
        }
        if started.elapsed() >= Duration::from_secs(timeout_s) {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let raw = std::fs::read(&log_path).map_err(|e| io_error(&log_path, e))?;
    let _ = std::fs::remove_file(&log_path);
    let truncated = raw.len() > MAX_LOG_BYTES;
    let kept = &raw[raw.len().saturating_sub(MAX_LOG_BYTES)..];
    Ok(LocalTestOutcome {
        log: String::from_utf8_lossy(kept).into_owned(),
        exit_code: status.and_then(|s| s.code()),
        timed_out,
        truncated,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

/// Execute, then store the result as a `test_log` record stamped
/// `LOCAL_UNSANDBOXED`. A failing run is recorded too: refusing to store it
/// would let a mission look cleaner than it is.
pub fn record(root: &Path, mission_id: &str, argv: &[String], timeout_s: u64) -> Result<String> {
    // Fail closed before running anything: a typo'd mission id must not
    // execute a command and then leave an orphan record behind.
    crate::mission_store::MissionStore::open(root)?.get(mission_id)?;
    let command = argv.join(" ");
    let outcome = run(root, argv, timeout_s)?;
    let mut metadata = BTreeMap::new();
    metadata.insert("command".into(), json!(command));
    metadata.insert("exitCode".into(), json!(outcome.exit_code));
    metadata.insert("timedOut".into(), json!(outcome.timed_out));
    metadata.insert("truncated".into(), json!(outcome.truncated));
    metadata.insert("durationMs".into(), json!(outcome.elapsed_ms as u64));
    metadata.insert("sandboxed".into(), json!(false));
    // Bind the record to the binary that produced it, so a receipt cannot be
    // replayed as evidence for a different build. Absent only if the running
    // executable is unreadable.
    let binary_sha256 = std::env::current_exe()
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .map(|bytes| evidence::hash(&bytes));
    if let Some(sha) = &binary_sha256 {
        metadata.insert("binarySha256".into(), json!(sha));
    }
    if let Some(patch_hash) = crate::patches::stored_patch_sha256(root, mission_id) {
        metadata.insert("patchHash".into(), json!(patch_hash));
    }
    let log = if outcome.log.trim().is_empty() {
        "(the command produced no output)\n".to_string()
    } else {
        outcome.log.clone()
    };
    let manifest = evidence::put_with_tier(
        root,
        mission_id,
        "test_log",
        "docode record-test (typed by the user; ran outside the sandbox)",
        log.as_bytes(),
        "text/plain",
        metadata,
        EvidenceTier::LocalUnsandboxed,
    )?;
    let verdict = match (outcome.timed_out, outcome.exit_code) {
        (true, _) => format!("it timed out after {timeout_s}s and was stopped"),
        (false, Some(0)) => "exit code 0 (passing)".to_string(),
        (false, Some(code)) => format!("exit code {code} (failing)"),
        (false, None) => "the process ended without an exit code (failing)".to_string(),
    };
    Ok(format!(
        "Ran `{command}`\nResult: {verdict}\n\
         Evidence: {} ({})\n\
         Tier: LOCAL_UNSANDBOXED — this ran on your machine, not in a sandbox. It is \
         execution evidence, not isolation evidence.\n\
         Binary: {}\n\
         Only a passing run from this command satisfies the completion gate.\n\
         Log: {} bytes{}",
        manifest.id,
        manifest.sha256,
        binary_sha256.as_deref().unwrap_or("not recorded"),
        manifest.byte_length,
        if outcome.truncated {
            " (tail only; the run produced more than 2 MiB)"
        } else {
            ""
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow_command() -> Vec<String> {
        if cfg!(windows) {
            ["cmd.exe", "/c", "ping -n 6 127.0.0.1 >nul"]
                .map(String::from)
                .to_vec()
        } else {
            ["sh", "-c", "sleep 5"].map(String::from).to_vec()
        }
    }

    #[test]
    fn a_command_over_the_timeout_is_killed_and_reported() {
        let root = std::env::temp_dir();
        let outcome = run(&root, &slow_command(), 1).unwrap();
        assert!(outcome.timed_out, "the slow command should have timed out");
        assert!(outcome.elapsed_ms >= 900);
        assert!(outcome.exit_code.is_none() || outcome.exit_code != Some(0));
    }

    #[test]
    fn a_fast_success_reports_exit_zero_and_captures_output() {
        let root = std::env::temp_dir();
        let argv: Vec<String> = if cfg!(windows) {
            ["cmd.exe", "/c", "echo sandbox-free"]
                .map(String::from)
                .to_vec()
        } else {
            ["sh", "-c", "echo sandbox-free"].map(String::from).to_vec()
        };
        let outcome = run(&root, &argv, 30).unwrap();
        assert_eq!(outcome.exit_code, Some(0));
        assert!(!outcome.timed_out);
        assert!(outcome.log.contains("sandbox-free"));
    }
}
