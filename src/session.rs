//! Line-mode session: the interactive surface a coding agent needs.
//!
//! One task per line, the same single-agent loop as `docode agent`, a diff the
//! user can read, and an explicit `y` before a patch is written. Direct file
//! tools (`workspace.write/delete/rename`) exist only when the session was
//! started with `--allow-writes`; they have no diff preview and say so.
//!
//! All output goes through `tui::Ui`, so the same loop serves a pipe (plain
//! text, unchanged) and a real terminal (colour, theme command).
use crate::{
    agent_loop,
    error::{DocodeError, Result},
    patches, redaction,
    tui::{Theme, Ui},
};
use std::io::BufRead;
use std::path::Path;

const HELP: &str = "/help            show this help
/theme dark      low-glare palette (default)
/theme contrast  high-contrast palette
/quit            leave the session (also /exit)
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
    let mut ui = Ui::plain();
    run_with(
        root,
        live,
        approve_context_sharing,
        allow_unverified_proposal,
        parallel,
        allow_writes,
        unlock_tests,
        &mut ui,
    )
    .await
}

/// The loop itself. `tui::run` passes a coloured `Ui`; `run` passes a plain one.
#[allow(clippy::too_many_arguments)]
pub async fn run_with(
    root: &Path,
    live: bool,
    approve_context_sharing: bool,
    allow_unverified_proposal: bool,
    parallel: usize,
    allow_writes: bool,
    unlock_tests: Option<&str>,
    ui: &mut Ui,
) -> Result<()> {
    if !live || !approve_context_sharing {
        return Err(DocodeError::Safety(
            "session requires --live and --approve-context-sharing: each task sends its text and the selected repository files to the configured provider. No prompt was sent.".into(),
        ));
    }
    let root = std::fs::canonicalize(root).map_err(|e| crate::error::io_error(root, e))?;
    ui.banner(crate::evidence::EvidenceTier::current());

    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        ui.prompt()?;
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
                ui.line(HELP);
                continue;
            }
            _ => {}
        }
        if let Some(rest) = task.strip_prefix("/theme") {
            match Theme::parse(rest) {
                Some(theme) => {
                    ui.set_theme(theme);
                    ui.line(&format!("Theme: {}", theme.name()));
                }
                None => ui.line("Usage: /theme dark | /theme contrast"),
            }
            continue;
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
                ui.error(&format!("error: {error}\n"));
                continue;
            }
        };
        ui.status(
            crate::evidence::EvidenceTier::current(),
            &outcome.mission_id,
            &format!("{:?}", outcome.status),
            outcome.model_requests,
            &if outcome.tools_called.is_empty() {
                "(none)".to_owned()
            } else {
                outcome.tools_called.join(", ")
            },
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
                ui.line(
                    "No patch proposed. File tools ran above and changed the workspace directly; there is no diff preview for that path.\n",
                );
            } else {
                ui.line("No patch proposed. Nothing was written.\n");
            }
            continue;
        };
        let preview = redaction::safe_terminal(&redaction::redact(preview));
        if outcome.unverified {
            ui.unverified(&format!(
                "PATCH PROPOSAL (UNVERIFIED - no test was executed)\n{preview}"
            ));
        } else {
            ui.line(&format!(
                "\nPATCH PROPOSAL (stored; not applied)\n{preview}"
            ));
        }
        print!("apply this patch? [y/N] ");
        ui.flush()?;
        let answer = match lines.next() {
            Some(Ok(answer)) => answer,
            Some(Err(error)) => return Err(crate::error::io_error(Path::new("<stdin>"), error)),
            None => break,
        };
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            ui.line(&format!(
                "Not applied. Preview again: docode apply {}\n",
                outcome.mission_id
            ));
            continue;
        }
        match patches::apply(&root, &outcome.mission_id, true, unlock_tests) {
            Ok((Some(checkpoint), paths)) => {
                ui.applied(&format!(
                    "Applied {} file(s). Checkpoint: {checkpoint}",
                    paths.len()
                ));
                ui.line(&format!(
                    "Undo: docode undo {} {checkpoint} --approve",
                    outcome.mission_id
                ));
                ui.line("No test was run, so this change remains unverified.\n");
            }
            Ok((None, _)) => ui.line("Nothing was applied.\n"),
            Err(error) => ui.error(&format!("apply failed: {error}\n")),
        }
    }
    Ok(())
}
