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
    error::Result,
    localtest,
    mission::MissionStatus,
    patches, redaction,
    tui::{Theme, Ui, display_path},
    workflow,
};
use std::io::IsTerminal;
use std::path::Path;

const HELP: &str = "/help              show this help
/status            where this mission stands, and the next step
/diff              show the working-tree diff (git) or the last proposal's diff
/test <command>    run that command here, keep its output as evidence, and say
                   whether it passed. No shell: /test cargo test --quiet
/rewind            list this mission's checkpoints
/rewind <id>       restore one checkpoint after y/N (same restore as docode undo)
/undo [id]         alias for /rewind
/commit [message]  commit the current working-tree changes after y/N (never pushes)
/theme dark        low-glare palette (default)
/theme contrast    high-contrast palette
/quit              leave the session (also /exit)

Anything else is a task. A task only proposes a patch; nothing is written until
you answer y. Test files stay locked unless the session was started with
--unlock-tests, and the file-write tools exist only with --allow-writes.";

/// Mission states in words a user can act on, instead of the enum's spelling.
fn plain_status(status: MissionStatus) -> &'static str {
    match status {
        MissionStatus::Draft => "draft",
        MissionStatus::AwaitingApproval => "waiting for your approval",
        MissionStatus::Ready => "ready, nothing applied yet",
        MissionStatus::Running => "running",
        MissionStatus::Verifying => "verifying",
        MissionStatus::NeedsReview => "needs review: run the test",
        MissionStatus::Completed => "completed",
        MissionStatus::Failed => "failed",
        MissionStatus::Cancelled => "cancelled",
        MissionStatus::Interrupted => "interrupted",
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn run(
    root: &Path,
    live: bool,
    approve_context_sharing: bool,
    allow_unverified_proposal: bool,
    parallel: usize,
    allow_writes: bool,
    unlock_tests: Option<&str>,
    resume: Option<&str>,
    continue_session: bool,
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
        resume,
        continue_session,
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
    resume: Option<&str>,
    continue_session: bool,
    ui: &mut Ui,
) -> Result<()> {
    let root = std::fs::canonicalize(root).map_err(|e| crate::error::io_error(root, e))?;
    ui.banner(
        crate::evidence::EvidenceTier::current(),
        &display_path(&root),
    );
    // The mission `/test` and `/status` refer to. Only a completed task turn
    // sets it, so a failed turn cannot attach evidence to the wrong mission.
    let mut last_mission: Option<String> = None;
    let in_project = crate::config::is_project_dir(&root);
    let mut chat_history: Vec<(String, String)> = Vec::new();
    let mut session_id = crate::session_store::new_id();
    if resume.is_some() || continue_session {
        let record = match resume {
            Some(id) => crate::session_store::load(&root, id)?,
            None => crate::session_store::latest(&root)?.ok_or_else(|| {
                crate::error::DocodeError::Message(
                    "no saved session for this workspace to continue; start a new session first."
                        .into(),
                )
            })?,
        };
        session_id = record.id.clone();
        let pairs = record
            .messages
            .chunks(2)
            .filter(|chunk| {
                chunk.len() == 2 && chunk[0].role == "user" && chunk[1].role == "assistant"
            })
            .map(|chunk| (chunk[0].content.clone(), chunk[1].content.clone()))
            .collect::<Vec<_>>();
        let start = pairs.len().saturating_sub(10);
        chat_history = pairs[start..].to_vec();
        ui.line(&format!(
            "Resumed session {} ({} recorded message(s)).\n",
            record.id,
            record.messages.len()
        ));
    }
    if !in_project {
        ui.line("No project here — chat answers only. Run `docode init` to start a project.\n");
    }

    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if interactive {
        crate::mcp::set_interactive_approver(Some(prompt_mcp_approval));
    }
    let safety = if !in_project {
        crate::dashboard::Safety::ChatOnly
    } else if crate::sandbox::strict_mode_enabled() {
        crate::dashboard::Safety::Strict
    } else {
        crate::dashboard::Safety::for_runtime(
            crate::sandbox::is_qualified(),
            crate::sandbox::workspace_exec_enabled(),
            in_project,
        )
    };
    let model = crate::config::load(&root)
        .map(|loaded| loaded.config.model.model)
        .unwrap_or_default();
    let mut dashboard =
        crate::dashboard::DashboardState::new(display_path(&root), model, safety, ui.uses_color());
    let mut last_checkpoint: Option<(String, String)> = None;
    let mut input_history: Vec<String> = Vec::new();
    loop {
        let prompt_label = if allow_writes {
            "docode [writes]> "
        } else {
            "docode> "
        };
        if !interactive {
            ui.prompt(allow_writes)?;
        }
        let line = match read_answer(
            &root,
            interactive,
            &mut input_history,
            &mut dashboard,
            if interactive { prompt_label } else { "" },
        )? {
            Some(line) => line,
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
            "/status" => {
                match &last_mission {
                    Some(id) => match workflow::verify(&root, id) {
                        Ok(report) => ui.line(&report),
                        Err(error) => ui.error(&format!("status unavailable: {error}")),
                    },
                    None => ui.line(
                        "No task has run in this session yet, so there is no mission to report on.",
                    ),
                }
                continue;
            }
            _ => {}
        }
        if task == "/test" || task.starts_with("/test ") {
            // Whitespace splitting is the documented contract: no shell, so a
            // quoted string would be passed as one literal argument.
            let argv: Vec<String> = task["/test".len()..]
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let Some(mission_id) = last_mission.clone() else {
                ui.line(
                    "No task has run in this session yet, so there is no mission to attach a test result to.",
                );
                continue;
            };
            if argv.is_empty() {
                ui.line("Usage: /test <command>   e.g. /test cargo test --quiet");
                continue;
            }
            ui.line(&format!(
                "Running in {} with no shell: {}",
                display_path(&root),
                argv.join(" ")
            ));
            match localtest::record(&root, &mission_id, &argv, 900) {
                Ok(report) => {
                    ui.line(&report);
                    ui.line(&format!(
                        "Next: docode complete {mission_id}   (it refuses unless the run above passed)\n"
                    ));
                }
                Err(error) => ui.error(&format!("test not recorded: {error}\n")),
            }
            continue;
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
        if task == "/commit" || task.starts_with("/commit ") {
            if !root.join(".git").exists() {
                ui.line("Not a git repository; nothing to commit.");
                continue;
            }
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["status", "--short"])
                .output();
            let status_text = match status {
                Ok(output) if output.status.success() => {
                    String::from_utf8_lossy(&output.stdout).trim().to_owned()
                }
                Ok(output) => {
                    ui.error(&format!(
                        "git status failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                    continue;
                }
                Err(error) => {
                    ui.error(&format!("could not run git: {error}"));
                    continue;
                }
            };
            if status_text.is_empty() {
                ui.line("Nothing to commit.");
                continue;
            }
            ui.line(&format!("Changes to commit:\n{status_text}"));
            let typed = task["/commit".len()..].trim();
            let message = if typed.is_empty() {
                "docode: session changes"
            } else {
                typed
            };
            let answer = match read_answer(
                &root,
                interactive,
                &mut input_history,
                &mut dashboard,
                &format!("commit these changes with message \"{message}\"? [y/N] "),
            )? {
                Some(answer) => answer,
                None => break,
            };
            if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                ui.line("Not committed.\n");
                continue;
            }
            let add = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["add", "-A"])
                .output();
            match add {
                Ok(output) if output.status.success() => {}
                Ok(output) => {
                    ui.error(&format!(
                        "git add failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                    continue;
                }
                Err(error) => {
                    ui.error(&format!("could not run git add: {error}"));
                    continue;
                }
            }
            match std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["commit", "-m", message])
                .output()
            {
                Ok(output) if output.status.success() => {
                    let summary = String::from_utf8_lossy(&output.stdout);
                    ui.line(summary.trim());
                    ui.line("Committed locally. Nothing was pushed.\n");
                }
                Ok(output) => ui.error(&format!(
                    "git commit failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )),
                Err(error) => ui.error(&format!("could not run git commit: {error}")),
            }
            continue;
        }
        if task == "/diff" {
            let mut printed = false;
            if root.join(".git").exists()
                && let Ok(output) = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(["diff", "--no-color"])
                    .output()
            {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                if !text.is_empty() {
                    ui.line(&ui.diff(&text));
                    printed = true;
                }
            }
            if !printed {
                match &last_mission {
                    Some(mission_id) => match patches::load_patch(&root, mission_id) {
                        Ok(patch) => {
                            let diff = redaction::safe_terminal(&redaction::redact(
                                &patches::unified_diff(&root, &patch),
                            ));
                            if diff.trim().is_empty() {
                                ui.line("No diff: the proposal matches the files on disk.");
                            } else {
                                ui.line("DIFF (unified)");
                                ui.line(&ui.diff(diff.trim_end_matches('\n')));
                            }
                        }
                        Err(error) => ui.error(&format!("diff unavailable: {error}")),
                    },
                    None => {
                        ui.line("No changes to show (not a git repository and no mission yet).");
                    }
                }
            }
            continue;
        }
        if task == "/rewind"
            || task.starts_with("/rewind ")
            || task == "/undo"
            || task.starts_with("/undo ")
        {
            let prefix = if task.starts_with("/rewind") {
                "/rewind"
            } else {
                "/undo"
            };
            let rest = task[prefix.len()..].trim().to_owned();
            let Some(mission_id) = last_mission.clone() else {
                ui.line("no mission yet");
                continue;
            };
            if rest.is_empty() {
                match patches::checkpoints(&root, &mission_id) {
                    Ok(ids) if ids.is_empty() => ui.line(&format!(
                        "No checkpoint exists for mission {mission_id}: nothing was applied in this session."
                    )),
                    Ok(ids) => {
                        ui.line(&format!(
                            "Checkpoints for mission {mission_id} (oldest first):"
                        ));
                        for (index, id) in ids.iter().enumerate() {
                            ui.line(&format!("  turn {}  {id}", index + 1));
                        }
                        ui.line("Restore one: /rewind <turn> or /rewind <checkpoint-id>");
                    }
                    Err(error) => ui.error(&format!("checkpoints unavailable: {error}")),
                }
                continue;
            }
            // A plain number is a turn in the checkpoints already stored for
            // this mission; anything else is treated as a checkpoint id.
            let checkpoint_id = if rest.chars().all(|c| c.is_ascii_digit()) {
                let Some(turn) = rest.parse::<usize>().ok() else {
                    ui.error(&format!("rewind failed: invalid turn number {rest}"));
                    continue;
                };
                match patches::checkpoint_for_turn(&root, &mission_id, turn) {
                    Ok(id) => id,
                    Err(error) => {
                        ui.error(&format!("rewind failed: {error}"));
                        continue;
                    }
                }
            } else {
                rest
            };
            match patches::checkpoint_preview(&root, &mission_id, &checkpoint_id) {
                Ok(text) => ui.line(&text),
                Err(error) => {
                    ui.error(&format!("rewind failed: {error}"));
                    continue;
                }
            }
            let answer = match read_answer(
                &root,
                interactive,
                &mut input_history,
                &mut dashboard,
                "restore this checkpoint? [y/N] ",
            )? {
                Some(answer) => answer,
                None => break,
            };
            if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                ui.line("Not restored.\n");
                continue;
            }
            // The same restore the `undo` subcommand runs: no model call.
            match patches::undo(&root, &mission_id, Some(&checkpoint_id), true) {
                Ok(paths) => ui.line(&format!(
                    "Restored {} file(s): {}\n",
                    paths.len(),
                    paths.join(", ")
                )),
                Err(error) => ui.error(&format!("restore failed: {error}\n")),
            }
            continue;
        }
        if task.starts_with('/') {
            let command = task.split_whitespace().next().unwrap_or(task);
            ui.error(&format!(
                "error: unknown command {command}. /help lists the commands."
            ));
            continue;
        }
        // Chat-first: greetings and plain questions get a text answer — no
        // mission, no patch, no test gate. Outside a project folder every
        // message is chat so $HOME is never scanned as a repository.
        if !in_project {
            if !live || !approve_context_sharing {
                ui.error(
                    "error: chat needs --live and --approve-context-sharing: it sends the message to the configured provider.\nRun: docode session --live --approve-context-sharing",
                );
                continue;
            }
            if std::io::stderr().is_terminal() {
                eprintln!("thinking...");
            }
            let history: String = chat_history
                .iter()
                .map(|(user, answer)| format!("User: {user}\nAssistant: {answer}\n"))
                .collect();
            match crate::chat::reply(&root, task, &history, live, approve_context_sharing).await {
                Ok(answer) => {
                    ui.line(&answer);
                    chat_history.push((task.to_owned(), answer.clone()));
                    if chat_history.len() > 10 {
                        chat_history.remove(0);
                    }
                    if let Err(error) =
                        crate::session_store::append_turn(&root, &session_id, task, &answer)
                    {
                        ui.error(&format!("session transcript not saved: {error}\n"));
                    }
                }
                Err(error) => ui.error(&format!("error: {error}\n")),
            }
            continue;
        }
        // Only a task that would contact the model needs consent: the banner and
        // local commands above work without it.
        if !live || !approve_context_sharing {
            ui.error(
                "error: a task needs --live and --approve-context-sharing: it sends its text and the selected repository files to the configured provider. No prompt was sent.\nRun: docode session --live --approve-context-sharing",
            );
            continue;
        }
        // One line of liveness on a real terminal: a single task can take
        // minutes, and silence reads as a hang. stderr keeps stdout's pipe
        // contract untouched.
        if std::io::stderr().is_terminal() {
            eprintln!("working... one task can take several minutes. Ctrl-C ends the session.");
        }
        let started = std::time::Instant::now();
        dashboard.apply_event(&crate::dashboard::AgentEvent::StepChanged {
            current: 1,
            total: 1,
            label: "working".into(),
        });
        let outcome = match agent_loop::interactive_with(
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
                reset_dashboard_step(&mut dashboard);
                ui.error(&format!("error: {error}\n"));
                let reason = crate::agent_loop::classify_terminal_error(&error);
                if reason != crate::agent_loop::TerminalReason::Unknown {
                    ui.line(&format!("terminal_reason: {}\n", reason.as_str()));
                }
                continue;
            }
        };
        last_mission = Some(outcome.mission_id.clone());
        if let Some(text) = outcome
            .answer
            .as_deref()
            .or(outcome.summary.as_deref())
            .filter(|text| !text.trim().is_empty())
            && let Err(error) = crate::session_store::append_turn(&root, &session_id, task, text)
        {
            ui.error(&format!("session transcript not saved: {error}\n"));
        }
        if let Some(answer) = &outcome.answer {
            dashboard.apply_event(&crate::dashboard::AgentEvent::TurnFinished {
                ok: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
            reset_dashboard_step(&mut dashboard);
            ui.line(answer);
            chat_history.push((task.to_owned(), answer.clone()));
            if chat_history.len() > 10 {
                chat_history.remove(0);
            }
            continue;
        }
        let elapsed = started.elapsed();
        dashboard.apply_event(&crate::dashboard::AgentEvent::TurnFinished {
            ok: true,
            elapsed_ms: elapsed.as_millis() as u64,
        });
        ui.status(
            crate::evidence::EvidenceTier::current(),
            &outcome.mission_id,
            plain_status(outcome.status),
            outcome.model_requests,
            elapsed,
            &if outcome.tools_called.is_empty() {
                "none".to_owned()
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
            reset_dashboard_step(&mut dashboard);
            if let Some(summary) = outcome
                .summary
                .as_deref()
                .map(|text| redaction::safe_terminal(&redaction::redact(text)))
                .filter(|text| !text.trim().is_empty())
            {
                ui.line(&summary);
                ui.line("");
            }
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
        let loaded_patch = patches::load_patch(&root, &outcome.mission_id).ok();
        let diff = loaded_patch
            .as_ref()
            .map(|patch| {
                redaction::safe_terminal(&redaction::redact(&patches::unified_diff(&root, patch)))
            })
            .unwrap_or_default();
        if outcome.unverified {
            ui.unverified("PATCH PROPOSAL (UNVERIFIED - no test was executed)");
            ui.line(&preview);
        } else {
            ui.line("\nPATCH PROPOSAL (stored; not applied)");
            ui.line(&preview);
        }
        if !diff.is_empty() {
            ui.line("\nDIFF (unified)");
            ui.line(&ui.diff(diff.trim_end_matches('\n')));
        }
        let action = if interactive {
            let files = loaded_patch
                .as_ref()
                .map(|patch| patch_file_stats(patch, &diff))
                .unwrap_or_default();
            dashboard.apply_event(&crate::dashboard::AgentEvent::PatchProposed {
                files,
                summary: loaded_patch
                    .as_ref()
                    .map(|patch| patch.summary.clone())
                    .unwrap_or_default(),
                diff: diff.lines().map(str::to_owned).collect(),
            });
            match crate::inline_tui::confirm_with_dashboard(&mut dashboard) {
                Ok(action) => action,
                Err(error) => {
                    reset_dashboard_step(&mut dashboard);
                    ui.error(&format!("confirmation failed: {error}\n"));
                    continue;
                }
            }
        } else {
            let answer = match read_answer(
                &root,
                interactive,
                &mut input_history,
                &mut dashboard,
                "apply this patch? [y/N] ",
            )? {
                Some(answer) => answer,
                None => break,
            };
            if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                crate::dashboard::DashboardAction::Save
            } else {
                crate::dashboard::DashboardAction::Cancel
            }
        };
        match action {
            crate::dashboard::DashboardAction::Save => {}
            crate::dashboard::DashboardAction::Undo => {
                match last_checkpoint.clone() {
                    Some((mission, checkpoint)) => {
                        match patches::undo(&root, &mission, Some(&checkpoint), true) {
                            Ok(paths) => ui.line(&format!(
                                "Restored {} file(s): {}\n",
                                paths.len(),
                                paths.join(", ")
                            )),
                            Err(error) => ui.error(&format!("undo failed: {error}\n")),
                        }
                    }
                    None => ui.line("No applied checkpoint in this session to undo.\n"),
                }
                reset_dashboard_step(&mut dashboard);
                ui.line(&format!(
                    "Not applied. Preview again: docode apply {}\n",
                    outcome.mission_id
                ));
                continue;
            }
            _ => {
                reset_dashboard_step(&mut dashboard);
                ui.line(&format!(
                    "Not applied. Preview again: docode apply {}\n",
                    outcome.mission_id
                ));
                continue;
            }
        }
        reset_dashboard_step(&mut dashboard);
        // Same test gate as the one-shot prompt flow: baseline before the patch,
        // auto-detected/configured tests after it, one truthful status badge.
        let configured_tests = crate::config::load(&root)
            .map(|loaded| loaded.config.tests.command.clone())
            .unwrap_or_default();
        let declared = crate::verify_flow::declared_tests(&root, &configured_tests);
        if !declared.is_empty() {
            ui.line(&format!(
                "Running baseline tests (before the change): {}",
                declared.join(" ")
            ));
        }
        let baseline =
            match crate::verify_flow::record_baseline(&root, &outcome.mission_id, &declared) {
                Ok(baseline) => baseline,
                Err(error) => {
                    ui.error(&format!("baseline tests failed to run: {error}\n"));
                    continue;
                }
            };
        if baseline.ran {
            ui.line(&format!(
                "Baseline: {}",
                if baseline.failed {
                    format!(
                        "failing ({} failing test(s) recorded)",
                        baseline.failing.len()
                    )
                } else {
                    "passing".to_string()
                }
            ));
        }
        match patches::apply(&root, &outcome.mission_id, true, unlock_tests) {
            Ok((Some(checkpoint), paths)) => {
                last_checkpoint = Some((outcome.mission_id.clone(), checkpoint.clone()));
                ui.applied(&format!(
                    "Applied {} file(s). Checkpoint: {checkpoint}",
                    paths.len()
                ));
                if declared.is_empty() {
                    match crate::verify_flow::verify_after_apply(
                        &root,
                        &outcome.mission_id,
                        &declared,
                        &baseline,
                    ) {
                        Ok(verification) => {
                            ui.line(&format!(
                                "\nStatus: {} ({})",
                                verification.badge.label(),
                                verification.badge.detail_line()
                            ));
                            ui.line(
                                "Receipt: change applied with the workspace-allowlisted driver; no tests were declared or auto-detected.",
                            );
                        }
                        Err(error) => ui.error(&format!("verification failed: {error}\n")),
                    }
                } else {
                    ui.line(&format!("Running tests: {}", declared.join(" ")));
                    match crate::verify_flow::verify_after_apply(
                        &root,
                        &outcome.mission_id,
                        &declared,
                        &baseline,
                    ) {
                        Ok(verification) => {
                            ui.line(&format!(
                                "\nStatus: {} ({})",
                                verification.badge.label(),
                                verification.badge.detail_line()
                            ));
                            if let Some(receipt) = &verification.receipt {
                                ui.line(&format!(
                                    "Receipt: {receipt} (LOCAL_UNSANDBOXED; driver WORKSPACE_ALLOWLISTED)"
                                ));
                            }
                            if let crate::verify_flow::Badge::Failed { tail, .. } =
                                &verification.badge
                                && !tail.is_empty()
                            {
                                ui.error(tail);
                            }
                        }
                        Err(error) => ui.error(&format!("verification failed: {error}\n")),
                    }
                }
                ui.line(&format!(
                    "Undo: docode undo {} {checkpoint} --approve\n",
                    outcome.mission_id
                ));
            }
            Ok((None, _)) => ui.line("Nothing was applied.\n"),
            Err(error) => ui.error(&format!("apply failed: {error}\n")),
        }
    }
    if interactive {
        crate::mcp::set_interactive_approver(None);
    }
    Ok(())
}

/// Per-call y/N prompt for a mutating MCP tool (interactive session only).
fn prompt_mcp_approval(tool: &str) -> bool {
    use std::io::Write;
    let _ = writeln!(
        std::io::stdout(),
        "\nMCP tool {tool} is not read-only and may change state outside the workspace."
    );
    let _ = write!(std::io::stdout(), "Allow this MCP call? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn reset_dashboard_step(dashboard: &mut crate::dashboard::DashboardState) {
    dashboard.apply_event(&crate::dashboard::AgentEvent::StepChanged {
        current: 0,
        total: 0,
        label: String::new(),
    });
}

/// Per-file `+added / -removed` counts from the unified diff, in patch order.
fn patch_file_stats(
    patch: &patches::ProposedPatch,
    diff: &str,
) -> Vec<crate::dashboard::PatchFile> {
    let mut stats = vec![(0usize, 0usize); patch.files.len()];
    let mut current: Option<usize> = None;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("--- a/") {
            current = patch.files.iter().position(|file| file.path == rest);
        } else if let Some(rest) = line.strip_prefix("+++ b/") {
            if let Some(index) = patch
                .files
                .iter()
                .position(|file| file.new_path.as_deref() == Some(rest) || file.path == rest)
            {
                current = Some(index);
            }
        } else if let Some(index) = current {
            if line.starts_with('+') && !line.starts_with("+++") {
                stats[index].0 += 1;
            } else if line.starts_with('-') && !line.starts_with("---") {
                stats[index].1 += 1;
            }
        }
    }
    patch
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| crate::dashboard::PatchFile {
            path: file.new_path.clone().unwrap_or_else(|| file.path.clone()),
            added: stats[index].0,
            removed: stats[index].1,
        })
        .collect()
}

fn read_answer(
    root: &Path,
    interactive: bool,
    history: &mut Vec<String>,
    dashboard: &mut crate::dashboard::DashboardState,
    prompt: &str,
) -> Result<Option<String>> {
    if interactive {
        return crate::inline_tui::read_line(root, prompt, history, dashboard);
    }
    use std::io::Write;
    let _ = write!(std::io::stdout(), "{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let read = std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| crate::error::io_error(Path::new("<stdin>"), error))?;
    if read == 0 { Ok(None) } else { Ok(Some(line)) }
}
