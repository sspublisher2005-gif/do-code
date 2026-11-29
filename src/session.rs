//! Line-mode session: the interactive surface a coding agent needs.
//!
//! One task per line, the same single-agent loop as `docode agent`, a diff the
//! user can read, and an explicit `y` before a patch is written. Direct file
//! tools (`workspace.write/delete/rename`) exist only when the session was
//! started with `--allow-writes`; they have no diff preview and say so.

use crate::{
    agent_loop,
    error::{DocodeError, Result},
    patches,
};
use std::io::{BufRead, Write};
use std::path::Path;

const HELP: &str = "/help  show this help
/quit  leave the session (also /exit)
anything else is a task";

pub async fn run(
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
            "session requires --live and --approve-context-sharing: each task sends its text and the selected repository files to the configured provider. No prompt was sent.".into(),
        ));
    }
    let root = std::fs::canonicalize(root).map_err(|e| crate::error::io_error(root, e))?;
    println!("Do Code session. One task per line. /help for commands, /quit to exit.");
    let tier = crate::evidence::EvidenceTier::current();
    println!(
        "Evidence tier: {} ({}).\nTests run only when you ask: `docode record-test <mission> -- <command>` records a real run as LOCAL_UNSANDBOXED (not sandboxed). Until then every patch is UNVERIFIED.\n",
        tier.as_str(),
        tier.meaning()
    );

    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        print!("docode> ");
        flush_stdout()?;
        let line = match lines.next() {
            Some(Ok(line)) => line,
            Some(Err(error)) => return Err(crate::error::io_error(Path::new("<stdin>"), error)),
            None => {
                println!();
                break;
            }
        };
        let task = line.trim();
        match task {
            "" => continue,
            "/quit" | "/exit" => break,
            "/help" => {
                println!("{HELP}");
                continue;
            }
            _ => {}
        }
        let outcome = match agent_loop::agent_with(
            &root,
            task,
            live,
            approve_context_sharing,
            allow_unverified_proposal,
            parallel,
            allow_writes,
            unlock_tests,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(error) => {
                // A failed task must not end the session: the user can retry
                // or ask something narrower without losing the process.
                println!("error: {error}\n");
                continue;
            }
        };
        println!(
            "Mission {} · status {:?} · {} model request(s) · tools: {}",
            outcome.mission_id,
            outcome.status,
            outcome.model_requests,
            if outcome.tools_called.is_empty() {
                "(none)".to_owned()
            } else {
                outcome.tools_called.join(", ")
            }
        );
        let Some(preview) = &outcome.patch_preview else {
            // A tool write is not a patch: say what actually happened instead of
            // claiming nothing was written.
            let mutated = outcome.tools_called.iter().any(|tool| {
                tool.starts_with("workspace.")
                    && tool != "workspace.read"
                    && tool != "workspace.list"
                    && tool != "workspace.search"
            });
            if mutated {
                println!(
                    "No patch proposed. File tools ran above and changed the workspace directly; there is no diff preview for that path.\n"
                );
            } else {
                println!("No patch proposed. Nothing was written.\n");
            }
            continue;
        };
        if outcome.unverified {
            println!("\nPATCH PROPOSAL (UNVERIFIED - no test was executed)\n{preview}");
        } else {
            println!("\nPATCH PROPOSAL (stored; not applied)\n{preview}");
        }
        print!("apply this patch? [y/N] ");
        flush_stdout()?;
        let answer = match lines.next() {
            Some(Ok(answer)) => answer,
            Some(Err(error)) => return Err(crate::error::io_error(Path::new("<stdin>"), error)),
            None => break,
        };
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!(
                "Not applied. Preview again: docode apply {}\n",
                outcome.mission_id
            );
            continue;
        }
        match patches::apply(&root, &outcome.mission_id, true, unlock_tests) {
            Ok((Some(checkpoint), paths)) => {
                println!("Applied {} file(s). Checkpoint: {checkpoint}", paths.len());
                println!(
                    "Undo: docode undo {} {checkpoint} --approve",
                    outcome.mission_id
                );
                println!("No test was run, so this change remains unverified.\n");
            }
            Ok((None, _)) => println!("Nothing was applied.\n"),
            Err(error) => println!("apply failed: {error}\n"),
        }
    }
    Ok(())
}

fn flush_stdout() -> Result<()> {
    std::io::stdout()
        .flush()
        .map_err(|e| DocodeError::Message(format!("could not write to stdout: {e}")))
}
