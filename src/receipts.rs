//! Truthful per-turn receipt built only from persisted mission records.
//!
//! Missing facts are reported as "not recorded"; this is a local record, not a
//! safety certification. Shell-command side effects are not covered by undo.
use crate::{
    audit,
    error::{DocodeError, Result},
    evidence, message_store,
    mission_store::MissionStore,
    patches, redaction, workflow,
    workspace::MutationJournal,
};
use serde::Serialize;
use std::{collections::BTreeSet, fmt::Write as _, path::Path};

#[derive(Clone, Debug, Serialize)]
pub struct CommandRecord {
    pub command: String,
    pub exit_code: Option<i64>,
    pub timed_out: Option<bool>,
    pub approval: String,
    pub evidence_id: String,
    pub tier: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub provider_reported_cost_usd: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TurnReceipt {
    pub schema_version: u8,
    pub mission_id: String,
    pub status: String,
    pub prompt: Option<String>,
    pub files_changed: Option<Vec<String>>,
    pub commands: Vec<CommandRecord>,
    pub commands_recorded: bool,
    pub tool_failures: Option<Vec<String>>,
    pub verdict: String,
    pub evidence_tier: String,
    pub evidence_tier_meaning: String,
    pub completion_allowed: bool,
    pub provider_usage: ProviderUsage,
    pub usage_recorded: bool,
    pub notes: Vec<String>,
    pub claims: Vec<String>,
}

fn bounded(text: &str, max: usize) -> String {
    let clean = redaction::safe_terminal(&redaction::redact(text)).replace(['\r', '\n'], " ");
    if clean.len() <= max {
        return clean;
    }
    let mut end = max;
    while end > 0 && !clean.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &clean[..end])
}

fn test_log_details(
    root: &Path,
    mission_id: &str,
    manifest: &evidence::EvidenceManifest,
) -> (String, Option<i64>, Option<bool>) {
    let mut command = manifest
        .metadata
        .get("command")
        .and_then(|value| value.as_str())
        .map(|value| bounded(value, 400));
    let mut exit_code = manifest.metadata.get("exitCode").and_then(|v| v.as_i64());
    let mut timed_out = manifest.metadata.get("timedOut").and_then(|v| v.as_bool());
    if (command.is_none() || exit_code.is_none())
        && let Ok((_, content)) = evidence::read(root, mission_id, &manifest.id)
        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&content)
    {
        if command.is_none() {
            command = value.get("argv").and_then(|v| v.as_array()).map(|items| {
                bounded(
                    &items
                        .iter()
                        .filter_map(|item| item.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                    400,
                )
            });
        }
        if exit_code.is_none() {
            exit_code = value.get("exit_code").and_then(|v| v.as_i64());
        }
        if timed_out.is_none() {
            timed_out = value.get("timed_out").and_then(|v| v.as_bool());
        }
    }
    (
        command.unwrap_or_else(|| "not recorded".into()),
        exit_code,
        timed_out,
    )
}

pub fn build(root: &Path, mission_id: Option<&str>, last: bool) -> Result<TurnReceipt> {
    let store = MissionStore::open(root)?;
    let mission = match mission_id {
        Some(id) => store.get(id)?,
        None if last => {
            let mut missions = store.list()?;
            missions.sort_by(|left, right| left.updated_at.cmp(&right.updated_at));
            missions.pop().ok_or_else(|| {
                DocodeError::Message("no missions are recorded; no receipt is available.".into())
            })?
        }
        None => {
            return Err(DocodeError::Message(
                "pass a mission id or --last to choose a mission for the receipt.".into(),
            ));
        }
    };

    let prompt = (!mission.objective.trim().is_empty()).then(|| bounded(&mission.objective, 2_000));

    let mut files = BTreeSet::new();
    let mut files_recorded = false;
    if let Ok(patch) = patches::load_patch(root, &mission.id) {
        files_recorded = true;
        for file in patch.files {
            files.insert(file.path);
        }
    }
    if let Ok(journal) = MutationJournal::for_mission(root, &mission.id)
        && let Ok(mutations) = journal.read_all()
    {
        if !mutations.is_empty() {
            files_recorded = true;
        }
        for mutation in mutations {
            files.insert(mutation.path);
        }
    }
    let files_changed = files_recorded.then(|| files.into_iter().collect());

    let manifests = evidence::list(root, &mission.id)?;
    let test_logs = manifests
        .iter()
        .filter(|manifest| manifest.kind == "test_log")
        .collect::<Vec<_>>();
    let commands_recorded = !test_logs.is_empty();
    let commands = test_logs
        .iter()
        .map(|manifest| {
            let (command, exit_code, timed_out) = test_log_details(root, &mission.id, manifest);
            CommandRecord {
                command,
                exit_code,
                timed_out,
                approval: "not recorded".into(),
                evidence_id: manifest.id.clone(),
                tier: manifest.tier().as_str().to_owned(),
            }
        })
        .collect::<Vec<_>>();

    let tool_failures = match audit::tail(root, 5_000) {
        Ok(events) => {
            let mission_events = events
                .into_iter()
                .filter(|event| {
                    event
                        .details
                        .get("missionId")
                        .and_then(|value| value.as_str())
                        == Some(mission.id.as_str())
                })
                .collect::<Vec<_>>();
            if mission_events.is_empty() {
                None
            } else {
                Some(
                    mission_events
                        .into_iter()
                        .filter(|event| {
                            event.event.starts_with("agent.tool")
                                && event.outcome != "succeeded"
                                && event.outcome != "info"
                        })
                        .map(|event| {
                            bounded(
                                &format!("{} [{}] {}", event.event, event.outcome, event.at),
                                240,
                            )
                        })
                        .collect(),
                )
            }
        }
        Err(_) => None,
    };

    let report = workflow::verification_report(root, &mission.id)?;
    let failed = commands.iter().any(|command| {
        command.timed_out.unwrap_or(false)
            || command.exit_code.is_some_and(|exit_code| exit_code != 0)
    });
    let verdict = if report.completion_allowed {
        "VERIFIED"
    } else if failed {
        "FAILED"
    } else {
        "NOT_TESTED"
    };

    let messages = message_store::list(root, &mission.id).unwrap_or_default();
    let mut input_tokens: Option<u64> = None;
    let mut output_tokens: Option<u64> = None;
    let mut cost_usd: Option<f64> = None;
    for message in messages {
        if let Some(usage) = message.usage {
            if let Some(value) = usage.input_tokens {
                input_tokens = Some(input_tokens.unwrap_or(0).saturating_add(value));
            }
            if let Some(value) = usage.output_tokens {
                output_tokens = Some(output_tokens.unwrap_or(0).saturating_add(value));
            }
            if let Some(value) = usage.provider_reported_cost_usd.filter(|v| v.is_finite()) {
                cost_usd = Some(cost_usd.unwrap_or(0.0) + value);
            }
        }
    }
    let usage_recorded = input_tokens.is_some() || output_tokens.is_some() || cost_usd.is_some();

    Ok(TurnReceipt {
        schema_version: 1,
        mission_id: mission.id.clone(),
        status: format!("{:?}", mission.status),
        prompt,
        files_changed,
        commands,
        commands_recorded,
        tool_failures,
        verdict: verdict.to_owned(),
        evidence_tier: report.evidence_tier.clone(),
        evidence_tier_meaning: report.evidence_tier_meaning.clone(),
        completion_allowed: report.completion_allowed,
        provider_usage: ProviderUsage {
            input_tokens,
            output_tokens,
            provider_reported_cost_usd: cost_usd,
        },
        usage_recorded,
        notes: vec![
            "Shell-command side effects are not covered by undo.".into(),
            "Built from persisted local records only; not a safety certification.".into(),
        ],
        claims: vec![
            "local_record_only".into(),
            "not_safety_certification".into(),
        ],
    })
}

impl TurnReceipt {
    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "Do Code turn receipt (persisted local records only)");
        let _ = writeln!(out, "Mission: {}", self.mission_id);
        let _ = writeln!(out, "Status: {}", self.status);
        let _ = writeln!(
            out,
            "Prompt: {}",
            self.prompt.as_deref().unwrap_or("not recorded")
        );
        let _ = writeln!(
            out,
            "Files changed: {}",
            match &self.files_changed {
                Some(files) if files.is_empty() => "none recorded".to_owned(),
                Some(files) => files.join(", "),
                None => "not recorded".to_owned(),
            }
        );
        let _ = writeln!(
            out,
            "Commands: {}",
            if self.commands_recorded {
                ""
            } else {
                "not recorded"
            }
        );
        for command in &self.commands {
            let _ = writeln!(
                out,
                "  - {} | exit {} | timed_out {} | approval {} | tier {} | evidence {}",
                command.command,
                command
                    .exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "not recorded".into()),
                command
                    .timed_out
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "not recorded".into()),
                command.approval,
                command.tier,
                command.evidence_id
            );
        }
        let _ = writeln!(
            out,
            "Tool failures: {}",
            match &self.tool_failures {
                Some(items) if items.is_empty() => "none recorded".to_owned(),
                Some(items) => items.join("; "),
                None => "not recorded".to_owned(),
            }
        );
        let _ = writeln!(out, "Verdict: {}", self.verdict);
        let _ = writeln!(
            out,
            "Evidence tier: {} ({})",
            self.evidence_tier, self.evidence_tier_meaning
        );
        let _ = writeln!(out, "Completion allowed: {}", self.completion_allowed);
        let _ = writeln!(
            out,
            "Provider usage: input {} | output {} | cost {}",
            self.provider_usage
                .input_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "not recorded".into()),
            self.provider_usage
                .output_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "not recorded".into()),
            self.provider_usage
                .provider_reported_cost_usd
                .map(|value| format!("{value:.6}"))
                .unwrap_or_else(|| "not recorded".into())
        );
        let _ = writeln!(out, "Claims: {}", self.claims.join(", "));
        for note in &self.notes {
            let _ = writeln!(out, "Note: {note}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_reports_not_recorded_instead_of_inventing_facts() {
        let root = tempfile::tempdir().unwrap();
        let store = MissionStore::open(root.path()).unwrap();
        let mission = store.create("Fix the average function").unwrap();
        let receipt = build(root.path(), Some(&mission.id), false).unwrap();
        assert_eq!(receipt.mission_id, mission.id);
        assert_eq!(receipt.prompt.as_deref(), Some("Fix the average function"));
        assert!(receipt.files_changed.is_none());
        assert!(!receipt.commands_recorded);
        assert_eq!(receipt.verdict, "NOT_TESTED");
        assert_eq!(
            receipt.claims,
            vec!["local_record_only", "not_safety_certification"]
        );
        let markdown = receipt.render_markdown();
        assert!(markdown.contains("Files changed: not recorded"));
        assert!(markdown.contains("Commands: not recorded"));
        assert!(markdown.contains("Shell-command side effects are not covered by undo."));
        let last = build(root.path(), None, true).unwrap();
        assert_eq!(last.mission_id, mission.id);
        assert!(build(root.path(), None, false).is_err());
    }
}
