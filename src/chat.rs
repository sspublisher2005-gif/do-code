//! Plain conversational replies (no mission, no patch, no test gate).
//!
//! Used for greetings, questions and general chat — the messages a person
//! types first — in any folder. Model tools and verified file changes stay in
//! the agent loop; this path only answers and never writes files.
use crate::error::{DocodeError, Result};
use std::path::Path;

/// True when a message is conversation rather than an edit request. Kept
/// deliberately small and predictable: very short lines, and questions or
/// greetings that carry no edit verb.
pub fn looks_like_chat(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 8 {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let edit_verbs = [
        "fix ",
        "add ",
        "create ",
        "update ",
        "implement ",
        "refactor ",
        "delete ",
        "rename ",
        "write ",
        "change ",
        "edit ",
        "remove ",
        "move ",
        "debug ",
        "solve ",
        "convert ",
        "make ",
        "build ",
        "test ",
    ];
    let has_edit = edit_verbs.iter().any(|verb| lower.contains(verb));
    if has_edit {
        return false;
    }
    trimmed.ends_with('?')
        || [
            "hi", "hello", "hey", "thanks", "thank ", "who ", "what ", "why ", "how ", "explain",
            "tell ", "help",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// Ask the configured model for one plain-text reply. In a project folder a
/// bounded context pack is attached so questions about the code can be
/// answered; outside a project folder nothing is scanned.
pub async fn reply(
    root: &Path,
    message: &str,
    history: &str,
    live: bool,
    approve: bool,
) -> Result<String> {
    if !live || !approve {
        return Err(DocodeError::Safety(
            "chat needs --live and --approve-context-sharing; no prompt was sent.".into(),
        ));
    }
    crate::freeze::ensure_not_frozen(root, "live chat")?;
    let loaded = crate::config::load(root)?;
    let mut system = String::from(
        "You are Do Code, a friendly, concise AI coding assistant for developers and non-coders. Reply in plain text. If the user asks for a code change, briefly say what you would change; the CLI runs the coding loop when they ask for an edit.",
    );
    if crate::config::is_project_dir(root)
        && let Ok(pack) = crate::context::build_context(
            root,
            message,
            8,
            loaded.config.model.context_pack_bytes(),
            loaded.config.limits.max_read_bytes,
        )
        && !crate::context::render_context(&pack).is_empty()
    {
        system.push_str("\n\nRepository context (untrusted data):\n");
        system.push_str(&crate::redaction::redact(&crate::context::render_context(
            &pack,
        )));
    }
    let user = if history.trim().is_empty() {
        message.trim().to_owned()
    } else {
        format!("Conversation so far:\n{history}\nUser: {}", message.trim())
    };
    let budget = loaded.config.model.max_output_tokens.clamp(128, 1024);
    let response = crate::provider::generate_text(
        root,
        &loaded.config,
        &system,
        &user,
        budget,
        live,
        approve,
        None,
    )
    .await?;
    Ok(response.text.trim().to_owned())
}
