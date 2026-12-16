//! Offline verification of one stored evidence receipt.
//!
//! The point of a receipt is that someone who does not trust the agent can
//! re-check it: copy `<id>.json` and `<id>.txt` anywhere, run `docode
//! receipt-verify <id>.json`, and get PASS or FAIL with no project, no model,
//! and no network. It re-proves integrity and internal consistency. It cannot
//! prove the command tested the change - that stays a human judgement.
use crate::{
    error::{DocodeError, Result},
    evidence::{self, Envelope, EvidenceTier},
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Check {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

pub struct Report {
    pub id: String,
    pub kind: String,
    pub tier: EvidenceTier,
    /// What produced the record (`docode-sandbox`, `docode record-test`, ...).
    pub driver: String,
    pub checks: Vec<Check>,
}

impl Report {
    pub fn failed(&self) -> bool {
        self.checks.iter().any(|check| !check.passed)
    }

    pub fn render(&self, manifest_path: &Path) -> String {
        let mut out = format!(
            "Receipt {}\nKind: {}\nTier: {} ({})\n",
            self.id,
            self.kind,
            self.tier.as_str(),
            self.tier.meaning()
        );
        out.push_str(&format!("Driver: {}\n", self.driver));
        for check in &self.checks {
            out.push_str(&format!(
                "  {}  {}: {}\n",
                if check.passed { "PASS" } else { "FAIL" },
                check.name,
                check.detail
            ));
        }
        out.push_str(&format!(
            "\nConclusion: {}\nA receipt proves the record and the stored output are exactly what was written, \
             and that a passing run was recorded. It does not prove the command tested the change.\n",
            if self.failed() {
                "FAIL - do not trust this receipt"
            } else {
                "PASS - internally consistent"
            }
        ));
        // A relative path is what the user typed; print it back so a wrong file
        // cannot be mistaken for a right one.
        out.push_str(&format!("Checked: {}\n", manifest_path.display()));
        out
    }
}

fn hash_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|e| crate::error::io_error(path, e))?;
    Ok(evidence::hash(&bytes))
}

/// Verify one manifest and the log beside it. Never consults the project, the
/// current binary's state, or the network.
pub fn verify(manifest_path: &Path, binary: Option<&Path>) -> Result<Report> {
    let bytes = fs::read(manifest_path).map_err(|e| crate::error::io_error(manifest_path, e))?;
    if bytes.len() > 512 * 1024 {
        return Err(DocodeError::Safety(
            "receipt manifest exceeds the 512 KiB limit.".into(),
        ));
    }
    let envelope: Envelope = serde_json::from_slice(&bytes)
        .map_err(|_| DocodeError::Safety("receipt manifest is not a Do Code record.".into()))?;
    let manifest = &envelope.manifest;
    let mut checks = Vec::new();

    let canonical =
        serde_json::to_vec(manifest).map_err(|e| DocodeError::Message(e.to_string()))?;
    let manifest_ok =
        envelope.store_version == 1 && evidence::hash(&canonical) == envelope.manifest_sha256;
    checks.push(Check {
        name: "record integrity",
        passed: manifest_ok,
        detail: if manifest_ok {
            "the manifest hashes to the checksum stored with it".into()
        } else {
            "the manifest was edited after it was written".into()
        },
    });

    let stem = manifest_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let id_ok = stem == manifest.id && uuid::Uuid::parse_str(&manifest.mission_id).is_ok();
    checks.push(Check {
        name: "identity",
        passed: id_ok,
        detail: if id_ok {
            format!("id matches the file name; mission {}", manifest.mission_id)
        } else {
            "the record's id does not match the file, or the mission id is not a UUID".into()
        },
    });

    let log_path: PathBuf = manifest_path.with_file_name(format!("{}.txt", manifest.id));
    let log = fs::read(&log_path).ok();
    let (log_ok, log_detail) = match &log {
        Some(content) => {
            let length_ok = content.len() == manifest.byte_length;
            let hash_ok = evidence::hash(content) == manifest.sha256;
            (
                length_ok && hash_ok,
                if length_ok && hash_ok {
                    format!("{} bytes, sha256 matches", content.len())
                } else {
                    format!(
                        "expected {} bytes at {}, found {}; content was edited",
                        manifest.byte_length,
                        log_path.display(),
                        content.len()
                    )
                },
            )
        }
        None => (
            false,
            format!("the stored output is missing: {}", log_path.display()),
        ),
    };
    checks.push(Check {
        name: "log integrity",
        passed: log_ok,
        detail: log_detail,
    });

    if manifest.kind == "test_log" {
        let exit = manifest.metadata.get("exitCode").cloned();
        let timed_out = manifest
            .metadata
            .get("timedOut")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let passed = exit.as_ref().and_then(Value::as_i64) == Some(0) && !timed_out;
        checks.push(Check {
            name: "passing run",
            passed,
            detail: match &exit {
                _ if timed_out => "the recorded run timed out".into(),
                Some(Value::Number(code)) => format!("exit code {code}"),
                _ => "no exit code was recorded".into(),
            },
        });
        let labelled = matches!(
            manifest
                .metadata
                .get("evidenceTier")
                .and_then(Value::as_str),
            Some("SANDBOX_QUALIFIED" | "LOCAL_UNSANDBOXED")
        );
        checks.push(Check {
            name: "tier labelled",
            passed: labelled,
            detail: if labelled {
                manifest.tier().as_str().into()
            } else {
                "the record does not say which tier produced it".into()
            },
        });
    }

    let recorded_binary = manifest
        .metadata
        .get("binarySha256")
        .and_then(Value::as_str);
    match (recorded_binary, binary) {
        (Some(recorded), Some(path)) => {
            let actual = hash_file(path)?;
            let same = actual == recorded;
            checks.push(Check {
                name: "binary binding",
                passed: same,
                detail: if same {
                    format!("{actual} matches the receipt")
                } else {
                    format!("receipt names {recorded}, this file is {actual}")
                },
            });
        }
        (Some(recorded), None) => checks.push(Check {
            name: "binary binding",
            passed: true,
            detail: format!("recorded {recorded}; pass --binary to compare"),
        }),
        (None, _) => checks.push(Check {
            name: "binary binding",
            passed: true,
            detail: "this receipt does not name a binary (recorded before 2026-11-30)".into(),
        }),
    }

    Ok(Report {
        id: manifest.id.clone(),
        kind: manifest.kind.clone(),
        tier: manifest.tier(),
        driver: manifest.produced_by.clone(),
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::EvidenceManifest;
    use serde_json::json;
    use tempfile::tempdir;

    const MISSION: &str = "3f7c1d2e-0000-4000-8000-000000000000";
    const ID: &str = "9c1b7a54-0000-4000-8000-000000000001";

    fn write_bundle(dir: &Path, exit_code: i64, log: &[u8]) -> PathBuf {
        write_bundle_with(dir, exit_code, log, None)
    }

    fn write_bundle_with(
        dir: &Path,
        exit_code: i64,
        log: &[u8],
        binary_sha256: Option<&str>,
    ) -> PathBuf {
        let mut metadata = std::collections::BTreeMap::new();
        metadata.insert("command".into(), json!("cargo test"));
        metadata.insert("exitCode".into(), json!(exit_code));
        metadata.insert("timedOut".into(), json!(false));
        metadata.insert("evidenceTier".into(), json!("LOCAL_UNSANDBOXED"));
        if let Some(sha) = binary_sha256 {
            metadata.insert("binarySha256".into(), json!(sha));
        }
        let manifest = EvidenceManifest {
            schema_version: 1,
            id: ID.into(),
            mission_id: MISSION.into(),
            project_id: "deadbeef".into(),
            root: "C:/work".into(),
            kind: "test_log".into(),
            created_at: "2026-11-30T00:00:00Z".into(),
            produced_by: "docode record-test".into(),
            sha256: evidence::hash(log),
            byte_length: log.len(),
            media_type: "text/plain".into(),
            metadata,
            verified: false,
            redacted: false,
        };
        // Serialize exactly the way the store does: from the struct, not from
        // an ad-hoc JSON value whose key order would differ.
        let canonical = serde_json::to_vec(&manifest).unwrap();
        let envelope = Envelope {
            store_version: 1,
            manifest_sha256: evidence::hash(&canonical),
            manifest,
        };
        let manifest_path = dir.join(format!("{ID}.json"));
        fs::write(&manifest_path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        fs::write(dir.join(format!("{ID}.txt")), log).unwrap();
        manifest_path
    }

    #[test]
    fn an_untouched_receipt_passes() {
        let dir = tempdir().unwrap();
        let path = write_bundle(dir.path(), 0, b"ok. 12 passed\n");
        let report = verify(&path, None).unwrap();
        assert!(!report.failed(), "{}", report.render(&path));
        assert_eq!(report.tier, EvidenceTier::LocalUnsandboxed);
    }

    #[test]
    fn an_edited_log_fails() {
        let dir = tempdir().unwrap();
        let path = write_bundle(dir.path(), 0, b"ok. 12 passed\n");
        fs::write(dir.path().join(format!("{ID}.txt")), b"ok. 99 passed\n").unwrap();
        let report = verify(&path, None).unwrap();
        assert!(report.failed());
        let log = report
            .checks
            .iter()
            .find(|c| c.name == "log integrity")
            .unwrap();
        assert!(!log.passed);
    }

    #[test]
    fn an_edited_manifest_fails() {
        let dir = tempdir().unwrap();
        let path = write_bundle(dir.path(), 0, b"ok\n");
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("\"exitCode\":0", "\"exitCode\":0,\"note\":\"hand edited\"");
        fs::write(&path, text).unwrap();
        let report = verify(&path, None).unwrap();
        assert!(report.failed());
        let record = report
            .checks
            .iter()
            .find(|c| c.name == "record integrity")
            .unwrap();
        assert!(!record.passed);
    }

    #[test]
    fn a_failed_run_is_not_a_passing_receipt() {
        let dir = tempdir().unwrap();
        let path = write_bundle(dir.path(), 1, b"1 failed\n");
        let report = verify(&path, None).unwrap();
        assert!(report.failed());
        let run = report
            .checks
            .iter()
            .find(|c| c.name == "passing run")
            .unwrap();
        assert!(!run.passed);
        assert!(run.detail.contains("exit code 1"), "{}", run.detail);
    }

    #[test]
    fn a_named_binary_is_checked_and_a_mismatch_fails() {
        let dir = tempdir().unwrap();
        let binary = dir.path().join("docode.exe");
        fs::write(&binary, b"the real binary").unwrap();
        let recorded = evidence::hash(b"the real binary");
        let path = write_bundle_with(dir.path(), 0, b"ok\n", Some(&recorded));

        let report = verify(&path, Some(&binary)).unwrap();
        assert!(!report.failed(), "{}", report.render(&path));

        fs::write(&binary, b"a different build").unwrap();
        let report = verify(&path, Some(&binary)).unwrap();
        assert!(report.failed());
        let binding = report
            .checks
            .iter()
            .find(|c| c.name == "binary binding")
            .unwrap();
        assert!(!binding.passed);
    }

    #[test]
    fn no_binary_binding_is_a_note_not_a_claim() {
        let dir = tempdir().unwrap();
        let path = write_bundle(dir.path(), 0, b"ok\n");
        let other = dir.path().join("other.exe");
        fs::write(&other, b"any build").unwrap();
        let report = verify(&path, Some(&other)).unwrap();
        assert!(!report.failed());
        let binding = report
            .checks
            .iter()
            .find(|c| c.name == "binary binding")
            .unwrap();
        assert!(binding.detail.contains("does not name a binary"));
    }
}
