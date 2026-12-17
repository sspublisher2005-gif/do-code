//! Progressive skill discovery (`.docode/skills/*/SKILL.md`,
//! `.claude/skills/*/SKILL.md`, `.agents/skills/*/SKILL.md`).
//!
//! Only `name` and one-line `description` from the frontmatter are indexed in
//! the system prompt; the full body is loaded on demand by the `load_skill`
//! tool, so a large skills folder costs a few lines of prompt, not tokens.
use crate::error::{DocodeError, Result};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const SKILL_DIRS: &[&str] = &[".docode/skills", ".claude/skills", ".agents/skills"];
const MAX_SKILL_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

fn frontmatter(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return map;
    }
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        if let Some((key, value)) = trimmed.split_once(':') {
            let key = key.trim().to_ascii_lowercase();
            if key == "name" || key == "description" {
                let value = value.trim().trim_matches('"').trim_matches('\'').trim();
                if !value.is_empty() {
                    map.insert(key, value.to_owned());
                }
            }
        }
    }
    map
}

fn read_bounded(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SKILL_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Index every discoverable skill (first definition of a name wins).
pub fn discover(root: &Path) -> Vec<SkillMeta> {
    let mut found: BTreeMap<String, SkillMeta> = BTreeMap::new();
    for dir in SKILL_DIRS {
        let Ok(entries) = fs::read_dir(root.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path().join("SKILL.md");
            let Some(text) = read_bounded(&path) else {
                continue;
            };
            let meta = frontmatter(&text);
            let name = meta
                .get("name")
                .cloned()
                .or_else(|| entry.file_name().to_str().map(str::to_owned))
                .unwrap_or_default();
            let name = name.trim().to_owned();
            if name.is_empty() || name.len() > 64 || name.chars().any(char::is_whitespace) {
                continue;
            }
            let description = meta
                .get("description")
                .cloned()
                .unwrap_or_default()
                .chars()
                .take(160)
                .collect::<String>();
            found.entry(name.clone()).or_insert(SkillMeta {
                name,
                description,
                path,
            });
        }
    }
    found.into_values().collect()
}

/// One line per skill for the system prompt (index only, never the body).
pub fn index_lines(root: &Path) -> Vec<String> {
    discover(root)
        .into_iter()
        .map(|skill| {
            let description = if skill.description.is_empty() {
                "(no description)".to_owned()
            } else {
                skill.description
            };
            format!("- {}: {}", skill.name, description)
        })
        .collect()
}

/// Full instructions for one skill, bounded and redacted for the transcript.
pub fn load(root: &Path, name: &str) -> Result<String> {
    let wanted = name.trim();
    let skill = discover(root)
        .into_iter()
        .find(|skill| skill.name == wanted)
        .ok_or_else(|| {
            DocodeError::Message(format!(
                "unknown skill '{wanted}'; the system prompt lists the available skills."
            ))
        })?;
    let text = read_bounded(&skill.path)
        .ok_or_else(|| DocodeError::Message(format!("skill '{wanted}' could not be read.")))?;
    let text = crate::redaction::safe_terminal(&crate::redaction::redact(&text));
    Ok(text.chars().take(MAX_SKILL_BYTES as usize).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn skills_are_indexed_by_frontmatter_and_loaded_on_demand() {
        let dir = tempdir().unwrap();
        let skill_dir = dir.path().join(".claude/skills/release-notes");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: release-notes\ndescription: Write the changelog for a release\n---\n# Body\nFull instruction text.\n",
        )
        .unwrap();
        let index = index_lines(dir.path());
        assert_eq!(
            index,
            vec!["- release-notes: Write the changelog for a release"]
        );
        let full = load(dir.path(), "release-notes").unwrap();
        assert!(full.contains("Full instruction text."), "{full}");
        assert!(load(dir.path(), "missing").is_err());
    }
}
