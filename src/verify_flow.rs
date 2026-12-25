//! Apply-time verification shared by `docode "<task>"` and the interactive
//! session: record the pre-patch baseline, run the detected/configured tests
//! after the patch, store evidence, and return one truthful badge
//! (`VERIFIED` / `NOT_TESTED` / `FAILED`).
use crate::error::Result;
use crate::mission::MissionStatus;
use crate::mission_store::MissionStore;
use crate::{config, evidence, sandbox, workflow};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Default)]
pub struct Baseline {
    pub ran: bool,
    pub failed: bool,
    pub failing: Vec<String>,
}

#[derive(Debug)]
pub enum Badge {
    Verified { detail: String },
    NotTested,
    Failed { exit_code: u32, tail: String },
}

impl Badge {
    pub fn label(&self) -> &'static str {
        match self {
            Badge::Verified { .. } => "VERIFIED",
            Badge::NotTested => "NOT_TESTED",
            Badge::Failed { .. } => "FAILED",
        }
    }

    /// Human line without the `Status: ` prefix.
    pub fn detail_line(&self) -> String {
        match self {
            Badge::Verified { detail } => detail.clone(),
            Badge::NotTested => "no test runner configured".into(),
            Badge::Failed { exit_code, .. } => {
                format!("configured tests failed, exit code {exit_code}")
            }
        }
    }
}

#[derive(Debug)]
pub struct Verification {
    pub badge: Badge,
    pub receipt: Option<String>,
}

/// Configured tests win; otherwise auto-detect from the project manifest.
pub fn declared_tests(root: &Path, configured: &[String]) -> Vec<String> {
    if configured.is_empty() {
        config::detect_test_command(root).unwrap_or_default()
    } else {
        configured.to_vec()
    }
}

/// Run and record the pre-patch baseline so a repo that was already red does
/// not block completion when the patch introduces no new failure.
pub fn record_baseline(root: &Path, mission_id: &str, declared: &[String]) -> Result<Baseline> {
    if declared.is_empty() {
        return Ok(Baseline::default());
    }
    let baseline = sandbox::run_in_project(root, declared, 300_000)?;
    let failed = baseline.exit_code != 0 || baseline.timed_out;
    let failing: Vec<String> = workflow::extract_failing_tests(&baseline.output)
        .into_iter()
        .collect();
    let mut metadata = BTreeMap::new();
    metadata.insert("command".into(), serde_json::json!(declared.join(" ")));
    metadata.insert("exitCode".into(), serde_json::json!(baseline.exit_code));
    metadata.insert("timedOut".into(), serde_json::json!(baseline.timed_out));
    metadata.insert("failingTests".into(), serde_json::json!(failing));
    metadata.insert("sandboxed".into(), serde_json::json!(false));
    metadata.insert("driver".into(), serde_json::json!("WORKSPACE_ALLOWLISTED"));
    if let Some(patch_hash) = crate::patches::stored_patch_sha256(root, mission_id) {
        metadata.insert("patchHash".into(), serde_json::json!(patch_hash));
    }
    let log = if baseline.output.trim().is_empty() {
        "(the command produced no output)\n".to_string()
    } else {
        baseline.output.clone()
    };
    let _ = evidence::put_with_tier(
        root,
        mission_id,
        "test_baseline",
        "docode baseline test run (before the first patch)",
        log.as_bytes(),
        "text/plain",
        metadata,
        evidence::EvidenceTier::LocalUnsandboxed,
    )?;
    Ok(Baseline {
        ran: true,
        failed,
        failing,
    })
}

/// Run the post-apply test gate. A test failure is returned as `Badge::Failed`
/// (the patch stays applied, the mission stays open); only infrastructure
/// errors (evidence write failure) are `Err`.
pub fn verify_after_apply(
    root: &Path,
    mission_id: &str,
    declared: &[String],
    baseline: &Baseline,
) -> Result<Verification> {
    if declared.is_empty() {
        let store = MissionStore::open(root)?;
        let mission = store.get(mission_id)?;
        if mission.status != MissionStatus::Completed {
            if !matches!(
                mission.status,
                MissionStatus::NeedsReview | MissionStatus::Verifying
            ) {
                store.transition(mission_id, MissionStatus::NeedsReview)?;
            }
            store.transition(mission_id, MissionStatus::Completed)?;
        }
        return Ok(Verification {
            badge: Badge::NotTested,
            receipt: None,
        });
    }
    let outcome = sandbox::run_in_project(root, declared, 300_000)?;
    let post_failing: Vec<String> = workflow::extract_failing_tests(&outcome.output)
        .into_iter()
        .collect();
    let mut metadata = BTreeMap::new();
    metadata.insert("failingTests".into(), serde_json::json!(post_failing));
    metadata.insert("command".into(), serde_json::json!(declared.join(" ")));
    metadata.insert("exitCode".into(), serde_json::json!(outcome.exit_code));
    metadata.insert("timedOut".into(), serde_json::json!(outcome.timed_out));
    metadata.insert("sandboxed".into(), serde_json::json!(false));
    metadata.insert("driver".into(), serde_json::json!("WORKSPACE_ALLOWLISTED"));
    if let Some(patch_hash) = crate::patches::stored_patch_sha256(root, mission_id) {
        metadata.insert("patchHash".into(), serde_json::json!(patch_hash));
    }
    if let Some(sha) = std::env::current_exe()
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .map(|bytes| evidence::hash(&bytes))
    {
        metadata.insert("binarySha256".into(), serde_json::json!(sha));
    }
    let log = if outcome.output.trim().is_empty() {
        "(the command produced no output)\n".to_string()
    } else {
        outcome.output.clone()
    };
    let manifest = evidence::put_with_tier(
        root,
        mission_id,
        "test_log",
        "docode prompt flow (workspace-allowlisted driver)",
        log.as_bytes(),
        "text/plain",
        metadata,
        evidence::EvidenceTier::LocalUnsandboxed,
    )?;
    let receipt = Some(manifest.id.clone());
    if outcome.exit_code == 0 && !outcome.timed_out {
        let _ = workflow::complete(root, mission_id)?;
        return Ok(Verification {
            badge: Badge::Verified {
                detail: format!("tests passed: {}", declared.join(" ")),
            },
            receipt,
        });
    }
    let baseline_set: std::collections::BTreeSet<String> =
        baseline.failing.iter().cloned().collect();
    let post_set: std::collections::BTreeSet<String> = post_failing.into_iter().collect();
    if workflow::baseline_absorbs_failures(baseline.failed, &baseline_set, &post_set) {
        let _ = workflow::complete(root, mission_id)?;
        return Ok(Verification {
            badge: Badge::Verified {
                detail: format!(
                    "no new test failures; baseline already had {} failing test(s)",
                    baseline.failing.len()
                ),
            },
            receipt,
        });
    }
    let tail = log
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Verification {
        badge: Badge::Failed {
            exit_code: outcome.exit_code,
            tail,
        },
        receipt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_labels_and_details_are_truthful() {
        let verified = Badge::Verified {
            detail: "tests passed: cargo test".into(),
        };
        assert_eq!(verified.label(), "VERIFIED");
        assert_eq!(verified.detail_line(), "tests passed: cargo test");

        let not_tested = Badge::NotTested;
        assert_eq!(not_tested.label(), "NOT_TESTED");
        assert_eq!(not_tested.detail_line(), "no test runner configured");

        let failed = Badge::Failed {
            exit_code: 101,
            tail: "boom".into(),
        };
        assert_eq!(failed.label(), "FAILED");
        assert!(failed.detail_line().contains("exit code 101"));
        assert!(!failed.detail_line().contains("passed"));
    }

    #[test]
    fn configured_tests_win_and_empty_config_autodetects() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let configured = vec!["cargo test --quiet".to_string()];
        assert_eq!(declared_tests(root.path(), &configured), configured);
        let detected = declared_tests(root.path(), &[]);
        assert!(detected.iter().any(|part| part == "cargo"), "{detected:?}");
    }
}
