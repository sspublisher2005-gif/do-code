//! Immutable test lock.
//!
//! The model may not change a test unless the human unlocked tests for this
//! run with `--unlock-tests <reason>`. A test the agent can rewrite proves
//! nothing about the code, so the lock is enforced in the tool and patch
//! layers, never in the prompt.

use crate::error::{DocodeError, Result};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Directory names that hold tests.
const TEST_DIRS: [&str; 2] = ["tests", "test"];
/// File-name fragments that mark a test file in any language we see.
const TEST_FILE_MARKERS: [&str; 3] = ["_test.", ".test.", ".spec."];
/// Upper bound on an unlock reason, in bytes, before it is written to the audit log.
pub const MAX_REASON_BYTES: usize = 500;

/// The human-declared verification config is the trust anchor for agent-run
/// test evidence; the agent must never edit it during a run.
pub fn is_verification_config(relative: &str) -> bool {
    relative
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .is_some_and(|name| name.to_lowercase() == "docode.config.toml")
}

/// True when a workspace-relative path names a test or lives under a test dir.
/// Matching is on the lowercased, '/'-separated form, so Windows case and
/// separators do not bypass it.
pub fn is_test_path(relative: &str) -> bool {
    let lower = relative.replace('\\', "/").to_lowercase();
    let segments: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    let Some((name, dirs)) = segments.split_last() else {
        return false;
    };
    dirs.iter().any(|dir| TEST_DIRS.contains(dir))
        || name.starts_with("test_")
        || *name == "conftest.py"
        || TEST_FILE_MARKERS.iter().any(|marker| name.contains(marker))
}

/// Pure policy for the smart lock: a path that does not exist yet may be
/// created in the default workspace mode; existing test files and strict mode
/// always stay locked.
pub fn new_test_file_permitted(exists_on_disk: bool, workspace_mode: bool) -> bool {
    workspace_mode && !exists_on_disk
}

/// Validate the `--unlock-tests` value once, at the CLI edge.
pub fn checked_reason(flag: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = flag else {
        return Ok(None);
    };
    let reason = raw.trim();
    if reason.is_empty() {
        return Err(DocodeError::Safety(
            "--unlock-tests needs a non-empty reason; nothing was run.".into(),
        ));
    }
    if reason.len() > MAX_REASON_BYTES {
        return Err(DocodeError::Safety(format!(
            "--unlock-tests reason must be at most {MAX_REASON_BYTES} bytes."
        )));
    }
    Ok(Some(reason.to_owned()))
}

/// Refuse a mutation of `target` when it is a test path and this run was not
/// unlocked. With a reason, the mutation is allowed only after the reason is
/// in the audit log: if the record cannot be written, the mutation is refused.
pub fn require_mutable(root: &Path, target: &Path, reason: Option<&str>) -> Result<()> {
    let root = canonical_or_self(root);
    let relative = workspace_relative(&root, target);
    if is_verification_config(&relative) {
        return Err(DocodeError::Safety(format!(
            "'{relative}' is the human-declared verification config (docode.config.toml). The agent cannot edit verification rules during a run; change it yourself, then re-run."
        )));
    }
    if !is_test_path(&relative) {
        return Ok(());
    }
    // Writing a brand-new test for new code is allowed in the default
    // workspace mode; changing, renaming or deleting an existing test (and any
    // test write in strict mode) still needs --unlock-tests <reason>.
    if reason.is_none()
        && new_test_file_permitted(target.exists(), crate::sandbox::workspace_exec_enabled())
    {
        return Ok(());
    }
    let Some(reason) = reason else {
        return Err(DocodeError::Safety(format!(
            "'{relative}' is a test file. Tests are locked for this run: fix the source instead, or ask the human to re-run with --unlock-tests <reason>. No file was changed."
        )));
    };
    let mut details = BTreeMap::new();
    details.insert("path".to_owned(), Value::String(relative));
    details.insert("reason".to_owned(), Value::String(reason.to_owned()));
    crate::audit::append(&root, "tests.mutated", "allowed", details)?;
    Ok(())
}

fn canonical_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn workspace_relative(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root).ok().and_then(|p| p.to_str()) {
        Some(relative) => relative.replace('\\', "/"),
        // Unreachable when callers pass a canonical root; the absolute fallback
        // still exposes a `tests` segment, so it fails closed rather than open.
        None => path.to_string_lossy().replace('\\', "/"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_paths_are_recognised_under_every_spelling() {
        for path in [
            "tests/x.rs",
            "pkg/tests/deep/x.rs",
            r"src\..\tests\x.rs",
            "./TESTS/X.RS",
            "test_utils.py",
            "foo_test.rs",
            "a.test.ts",
            "a.spec.ts",
            "conftest.py",
        ] {
            assert!(is_test_path(path), "{path} must be locked");
        }
        for path in [
            "src/lib.rs",
            "src/testkit.rs",
            "contest.rs",
            "latest.rs",
            "tests_helpers/x.rs",
            "Cargo.toml",
        ] {
            assert!(!is_test_path(path), "{path} must not be locked");
        }
    }

    #[test]
    fn mutation_of_a_test_needs_a_reason_and_is_audited() {
        let root = tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();
        let target = root.join("tests").join("x.rs");
        fs::write(&target, "fn old() {}\n").unwrap();

        let refused = require_mutable(&root, &target, None).unwrap_err();
        assert!(
            refused.to_string().contains("Tests are locked"),
            "{refused}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "fn old() {}\n");

        require_mutable(&root, &target, Some("the fixture names the wrong symbol")).unwrap();
        let events = crate::audit::tail(&root, 10).unwrap();
        assert!(
            events.iter().any(|event| {
                event.event == "tests.mutated"
                    && event.details.get("reason").and_then(Value::as_str)
                        == Some("the fixture names the wrong symbol")
            }),
            "the unlock reason must be in the audit log"
        );
    }

    #[test]
    fn source_mutation_needs_no_reason() {
        let root = tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        require_mutable(&root, &root.join("src").join("lib.rs"), None).unwrap();
    }

    #[test]
    fn unlock_reason_must_be_present_and_bounded() {
        assert_eq!(checked_reason(None).unwrap(), None);
        assert_eq!(
            checked_reason(Some("  keep the accepted API  ")).unwrap(),
            Some("keep the accepted API".to_owned())
        );
        assert!(checked_reason(Some("   ")).is_err());
        assert!(checked_reason(Some(&"x".repeat(MAX_REASON_BYTES + 1))).is_err());
    }

    #[test]
    fn verification_config_cannot_be_edited_by_the_agent() {
        let root = tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        let config = root.join("docode.config.toml");
        let original = "[tests]\ncommand = [\"cargo\", \"test\"]\n";
        fs::write(&config, original).unwrap();
        for reason in [None, Some("the test command is wrong")] {
            let refused = require_mutable(&root, &config, reason).unwrap_err();
            assert!(
                refused.to_string().contains("verification config"),
                "{refused}"
            );
        }
        assert!(is_verification_config("DOCode.Config.TOML"));
        assert!(is_verification_config(".\\docode.config.toml"));
        assert!(!is_verification_config("src/docode.config.toml.bak"));
        assert_eq!(fs::read_to_string(&config).unwrap(), original);
    }

    #[test]
    fn creating_a_new_test_file_is_distinct_from_mutating_an_existing_one() {
        let root = tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();
        let existing = root.join("tests").join("existing.rs");
        fs::write(&existing, "fn old() {}\n").unwrap();
        let brand_new = root.join("tests").join("new_feature_test.rs");
        // Without the workspace-allowlisted mode (library default / strict),
        // even a new test file is locked.
        assert!(require_mutable(&root, &brand_new, None).is_err());
        // Pure policy: new file allowed only in workspace mode; an existing
        // test file is never allowed without a reason.
        assert!(new_test_file_permitted(false, true));
        assert!(!new_test_file_permitted(true, true));
        assert!(!new_test_file_permitted(false, false));
        assert!(!new_test_file_permitted(true, false));
        // The brand-new path does not exist on disk; an existing test does.
        assert!(!brand_new.exists());
        assert!(existing.exists());
    }
}
