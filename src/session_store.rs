//! Persistent, bounded, redacted session transcripts per workspace.
//!
//! Sessions are local JSON files under `.docode/sessions/<uuid>.json`. A
//! session is bound to the canonical workspace path by a SHA-256 fingerprint;
//! foreign or unreadable files are reported, never silently reused.
use crate::{
    error::{DocodeError, Result, io_error},
    redaction, storage,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
use uuid::Uuid;

const SCHEMA_VERSION: u8 = 1;
const MAX_SESSION_BYTES: u64 = 1_000_000;
const MAX_SESSION_MESSAGES: usize = 400;
const MAX_MESSAGE_BYTES: usize = 8_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub schema_version: u8,
    pub id: String,
    pub workspace_sha256: String,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<SessionMessage>,
}

#[derive(Debug)]
pub enum ListedSession {
    Readable(SessionRecord),
    Unreadable { name: String, reason: String },
    Foreign { name: String, id: String },
}

pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

fn canonical_root(root: &Path) -> Result<std::path::PathBuf> {
    fs::canonicalize(root).map_err(|error| io_error(root, error))
}

pub fn workspace_fingerprint(root: &Path) -> Result<String> {
    let root = canonical_root(root)?;
    Ok(storage::sha256(root.to_string_lossy().as_bytes()))
}

fn validate_id(id: &str) -> Result<()> {
    let parsed = Uuid::parse_str(id)
        .map_err(|_| DocodeError::Safety("session id is not a valid UUID.".into()))?;
    if parsed.to_string() != id {
        return Err(DocodeError::Safety(
            "session id is not canonical UUID form.".into(),
        ));
    }
    Ok(())
}

fn sessions_dir(root: &Path) -> Result<std::path::PathBuf> {
    let root = canonical_root(root)?;
    let home = storage::ensure_project_home(&root)?;
    let dir = home.join("sessions");
    storage::ensure_private_dir(&dir)?;
    Ok(dir)
}

fn session_path(root: &Path, id: &str) -> Result<std::path::PathBuf> {
    validate_id(id)?;
    Ok(sessions_dir(root)?.join(format!("{id}.json")))
}

fn bounded_text(text: &str) -> String {
    let clean = redaction::safe_terminal(&redaction::redact(text));
    if clean.len() <= MAX_MESSAGE_BYTES {
        return clean;
    }
    let mut end = MAX_MESSAGE_BYTES;
    while end > 0 && !clean.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &clean[..end])
}

pub fn append_turn(root: &Path, id: &str, user: &str, assistant: &str) -> Result<SessionRecord> {
    validate_id(id)?;
    let root = canonical_root(root)?;
    let fingerprint = workspace_fingerprint(&root)?;
    let path = session_path(&root, id)?;
    let now = storage::timestamp();
    let mut record = if path.exists() {
        load(&root, id)?
    } else {
        SessionRecord {
            schema_version: SCHEMA_VERSION,
            id: id.to_owned(),
            workspace_sha256: fingerprint.clone(),
            created_at: now.clone(),
            updated_at: now.clone(),
            messages: Vec::new(),
        }
    };
    record.messages.push(SessionMessage {
        role: "user".into(),
        content: bounded_text(user),
    });
    record.messages.push(SessionMessage {
        role: "assistant".into(),
        content: bounded_text(assistant),
    });
    if record.messages.len() > MAX_SESSION_MESSAGES {
        let excess = record.messages.len() - MAX_SESSION_MESSAGES;
        record.messages.drain(0..excess);
    }
    record.updated_at = now;
    let mut bytes =
        serde_json::to_vec(&record).map_err(|error| DocodeError::Message(error.to_string()))?;
    while bytes.len() as u64 > MAX_SESSION_BYTES && record.messages.len() > 2 {
        record.messages.drain(0..2);
        bytes =
            serde_json::to_vec(&record).map_err(|error| DocodeError::Message(error.to_string()))?;
    }
    if bytes.len() as u64 > MAX_SESSION_BYTES {
        return Err(DocodeError::Safety(
            "session transcript reached the 1 MiB limit; start a new session.".into(),
        ));
    }
    storage::write_atomic(&path, &bytes, true)?;
    Ok(record)
}

pub fn load(root: &Path, id: &str) -> Result<SessionRecord> {
    validate_id(id)?;
    let root = canonical_root(root)?;
    let path = session_path(&root, id)?;
    let bytes = match storage::read_bounded_regular(&path, MAX_SESSION_BYTES) {
        Ok(bytes) => bytes,
        Err(DocodeError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Err(DocodeError::Message(format!(
                "session '{id}' was not found in this workspace."
            )));
        }
        Err(error) => return Err(error),
    };
    let record: SessionRecord = serde_json::from_slice(&bytes).map_err(|_| {
        DocodeError::Message(format!(
            "session '{id}' is unreadable: invalid JSON; refusing to load it."
        ))
    })?;
    if record.schema_version != SCHEMA_VERSION {
        return Err(DocodeError::Message(format!(
            "session '{id}' uses unsupported schema version {}.",
            record.schema_version
        )));
    }
    if record.id != id {
        return Err(DocodeError::Message(format!(
            "session '{id}' is unreadable: file id does not match."
        )));
    }
    if record.workspace_sha256 != workspace_fingerprint(&root)? {
        return Err(DocodeError::Message(format!(
            "session '{id}' belongs to a different workspace; refusing to load it."
        )));
    }
    Ok(record)
}

pub fn list(root: &Path) -> Result<Vec<ListedSession>> {
    let root = canonical_root(root)?;
    let fingerprint = workspace_fingerprint(&root)?;
    let dir = sessions_dir(&root)?;
    let mut paths = Vec::new();
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(&dir, error)),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            paths.push(path);
        }
    }
    paths.sort();
    let mut listed = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("session.json")
            .to_owned();
        let bytes = match storage::read_bounded_regular(&path, MAX_SESSION_BYTES) {
            Ok(bytes) => bytes,
            Err(error) => {
                listed.push(ListedSession::Unreadable {
                    name,
                    reason: error.to_string(),
                });
                continue;
            }
        };
        let record: SessionRecord = match serde_json::from_slice(&bytes) {
            Ok(record) => record,
            Err(_) => {
                listed.push(ListedSession::Unreadable {
                    name,
                    reason: "invalid JSON".into(),
                });
                continue;
            }
        };
        if record.schema_version != SCHEMA_VERSION {
            listed.push(ListedSession::Unreadable {
                name,
                reason: format!("unsupported schema version {}", record.schema_version),
            });
            continue;
        }
        if record.id
            != Uuid::parse_str(&record.id)
                .map(|id| id.to_string())
                .unwrap_or_default()
            || path.file_stem().and_then(|stem| stem.to_str()) != Some(record.id.as_str())
        {
            listed.push(ListedSession::Unreadable {
                name,
                reason: "file id does not match".into(),
            });
            continue;
        }
        if record.workspace_sha256 != fingerprint {
            listed.push(ListedSession::Foreign {
                name,
                id: record.id,
            });
            continue;
        }
        listed.push(ListedSession::Readable(record));
    }
    Ok(listed)
}

pub fn latest(root: &Path) -> Result<Option<SessionRecord>> {
    let mut readable = list(root)?
        .into_iter()
        .filter_map(|item| match item {
            ListedSession::Readable(record) => Some(record),
            ListedSession::Unreadable { .. } | ListedSession::Foreign { .. } => None,
        })
        .collect::<Vec<_>>();
    readable.sort_by(|left, right| left.updated_at.cmp(&right.updated_at));
    Ok(readable.pop())
}

pub fn render_list(root: &Path) -> Result<String> {
    let listed = list(root)?;
    if listed.is_empty() {
        return Ok("No saved sessions for this workspace.\n".to_owned());
    }
    let mut out = String::new();
    for item in listed {
        match item {
            ListedSession::Readable(record) => {
                out.push_str(&format!(
                    "{}  updated {}  messages {}\n",
                    record.id,
                    record.updated_at,
                    record.messages.len()
                ));
            }
            ListedSession::Unreadable { name, reason } => {
                out.push_str(&format!("{name}: unreadable ({reason})\n"));
            }
            ListedSession::Foreign { name, id } => {
                out.push_str(&format!(
                    "{name}: unreadable (session {id} belongs to a different workspace)\n"
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_round_trip_are_redacted_and_report_unreadable_and_foreign() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let id = new_id();
        let record =
            append_turn(root.path(), &id, "hello api_key=abcdefgh12345678", "world").unwrap();
        assert_eq!(record.messages.len(), 2);
        assert!(!record.messages[0].content.contains("abcdefgh12345678"));
        let loaded = load(root.path(), &id).unwrap();
        assert_eq!(loaded.messages[1].content, "world");

        let foreign_id = new_id();
        append_turn(other.path(), &foreign_id, "hi", "there").unwrap();
        let foreign_source = sessions_dir(other.path())
            .unwrap()
            .join(format!("{foreign_id}.json"));
        let foreign_target = sessions_dir(root.path())
            .unwrap()
            .join(format!("{foreign_id}.json"));
        fs::copy(foreign_source, foreign_target).unwrap();
        fs::write(
            sessions_dir(root.path()).unwrap().join("broken.json"),
            b"not json",
        )
        .unwrap();

        let listed = list(root.path()).unwrap();
        assert!(listed.iter().any(|item| matches!(
            item,
            ListedSession::Readable(record) if record.id == id
        )));
        assert!(listed.iter().any(|item| matches!(
            item,
            ListedSession::Foreign { id, .. } if id == &foreign_id
        )));
        assert!(listed.iter().any(
            |item| matches!(item, ListedSession::Unreadable { name, .. } if name == "broken.json")
        ));
        let text = render_list(root.path()).unwrap();
        assert!(text.contains("belongs to a different workspace"));
        assert!(text.contains("broken.json: unreadable"));
        assert!(load(root.path(), &foreign_id).is_err());
    }
}
