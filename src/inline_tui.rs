//! Inline TUI line reader (TTY only, no alternate screen): editing, history,
//! a filterable `/` command menu and an `@` fuzzy workspace-file picker.
//! Piped stdin never reaches this module — scripts keep `read_line` semantics.
use crate::error::{DocodeError, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use std::io::Write;
use std::path::Path;

pub const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/help", "show this help"),
    ("/status", "mission status and next step"),
    ("/diff", "git diff or last proposal diff"),
    ("/rewind", "list or restore checkpoints"),
    ("/test", "run a command and record evidence"),
    ("/theme", "dark | contrast"),
    ("/quit", "leave the session"),
];

/// Commands whose name starts with the typed token (newest filter first).
pub fn filter_commands(input: &str) -> Vec<(&'static str, &'static str)> {
    let trimmed = input.trim_start();
    if !trimmed.starts_with('/') {
        return Vec::new();
    }
    let token = trimmed.split_whitespace().next().unwrap_or(trimmed);
    let mut out: Vec<(&'static str, &'static str)> = SLASH_COMMANDS
        .iter()
        .copied()
        .filter(|(cmd, _)| cmd.starts_with(token))
        .collect();
    out.sort_by_key(|(cmd, _)| *cmd);
    out
}

/// Case-insensitive subsequence match over paths; contiguous hits rank first,
/// shorter paths break ties, then alphabetical (deterministic).
pub fn fuzzy_files(files: &[String], query: &str) -> Vec<String> {
    let query = query.to_ascii_lowercase();
    let mut scored: Vec<(u8, usize, &String)> = files
        .iter()
        .filter_map(|file| {
            let lower = file.to_ascii_lowercase();
            if query.is_empty() {
                return Some((0, file.len(), file));
            }
            let mut position = 0usize;
            let mut contiguous = 0u8;
            for ch in query.chars() {
                let index = lower[position..].find(ch)?;
                if index == 0 {
                    contiguous = contiguous.saturating_add(1);
                }
                position += index + ch.len_utf8();
            }
            Some((contiguous, file.len(), file))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(b.2))
    });
    scored
        .into_iter()
        .map(|(_, _, file)| file.clone())
        .collect()
}

/// Workspace files for the `@` picker (noise files and dot-dirs skipped).
pub fn workspace_files(root: &Path) -> Vec<String> {
    crate::files::list(root, ".", true, 500)
        .map(|entries| {
            entries
                .into_iter()
                .filter(|entry| entry.kind == "file" && !crate::outline::is_noise_path(&entry.path))
                .map(|entry| entry.path)
                .collect()
        })
        .unwrap_or_default()
}

fn popup_for(input: &str, files: &[String]) -> (Vec<String>, Option<usize>, String, bool) {
    // Returns (display lines, cursor column, completed text, is_file_picker).
    if input.starts_with('/') {
        let matches = filter_commands(input);
        if matches.is_empty() || matches.len() == 1 && matches[0].0 == input.trim() {
            return (Vec::new(), None, String::new(), false);
        }
        let lines = matches
            .iter()
            .take(6)
            .map(|(cmd, desc)| format!("{cmd}  {desc}"))
            .collect();
        let completed = matches
            .first()
            .map(|(cmd, _)| (*cmd).to_owned())
            .unwrap_or_default();
        (lines, Some(0), completed, false)
    } else if let Some(at) = input.rfind('@') {
        let query = &input[at + 1..];
        if query.contains(char::is_whitespace) {
            return (Vec::new(), None, String::new(), true);
        }
        let matches: Vec<String> = fuzzy_files(files, query).into_iter().take(6).collect();
        if matches.is_empty() {
            return (Vec::new(), None, String::new(), true);
        }
        let completed = format!("{}@{} ", &input[..at], matches[0]);
        (matches, Some(0), completed, true)
    } else {
        (Vec::new(), None, String::new(), false)
    }
}

/// Read one line with editing/history/menu. Returns None on Ctrl+C / Ctrl+D.
pub fn read_line(root: &Path, prompt: &str, history: &mut Vec<String>) -> Result<Option<String>> {
    let mut stdout = std::io::stdout();
    terminal::enable_raw_mode().map_err(|e| DocodeError::Message(format!("raw mode: {e}")))?;
    let outcome = read_loop(root, prompt, history, &mut stdout);
    let _ = terminal::disable_raw_mode();
    let _ = write!(stdout, "\r\x1b[2K\x1b[?25h");
    let _ = stdout.flush();
    outcome
}

fn read_loop(
    root: &Path,
    prompt: &str,
    history: &mut Vec<String>,
    stdout: &mut std::io::Stdout,
) -> Result<Option<String>> {
    let mut chars: Vec<char> = Vec::new();
    let mut cursor = 0usize;
    let mut files: Option<Vec<String>> = None;
    let mut menu_index = 0usize;
    let mut history_index: Option<usize> = None;
    loop {
        let input: String = chars.iter().collect();
        let (menu, completed, is_file_picker) = if input.starts_with('/') || input.contains('@') {
            let (menu, _, completed, picker) =
                popup_for(&input, files.get_or_insert_with(|| workspace_files(root)));
            (menu, completed, picker)
        } else {
            (Vec::new(), String::new(), false)
        };
        let selected = if menu.is_empty() {
            None
        } else {
            Some(menu_index.min(menu.len() - 1))
        };
        let mut out = String::new();
        out.push_str("\r\x1b[2K");
        out.push_str(prompt);
        out.push_str(&input);
        let below = menu.len();
        for (index, line) in menu.iter().enumerate() {
            out.push_str(&format!(
                "\r\n\x1b[2K{} {}",
                if Some(index) == selected {
                    "\x1b[36m>"
                } else {
                    " "
                },
                line
            ));
        }
        if selected.is_some() {
            // cyan selection markers are reset before the plain text ends
            out.push_str("\x1b[0m");
        }
        if below > 0 {
            out.push_str(&format!("\x1b[{below}A"));
        }
        let col = prompt.chars().count() + cursor + 1;
        out.push_str(&format!("\x1b[{col}G"));
        let _ = write!(stdout, "{out}");
        let _ = stdout.flush();

        let event =
            event::read().map_err(|e| DocodeError::Message(format!("terminal input: {e}")))?;
        let Event::Key(key) = event else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') | KeyCode::Char('d') if ctrl => {
                return Ok(None);
            }
            KeyCode::Char(ch) if !ctrl => {
                chars.insert(cursor, ch);
                cursor += 1;
                menu_index = 0;
                history_index = None;
            }
            KeyCode::Backspace => {
                if cursor > 0 {
                    cursor -= 1;
                    chars.remove(cursor);
                }
                menu_index = 0;
            }
            KeyCode::Delete => {
                if cursor < chars.len() {
                    chars.remove(cursor);
                }
            }
            KeyCode::Left => cursor = cursor.saturating_sub(1),
            KeyCode::Right => cursor = (cursor + 1).min(chars.len()),
            KeyCode::Home => cursor = 0,
            KeyCode::End => cursor = chars.len(),
            KeyCode::Up => {
                if !menu.is_empty() {
                    menu_index = if menu_index == 0 {
                        menu.len() - 1
                    } else {
                        menu_index - 1
                    };
                } else if !history.is_empty() {
                    let next = match history_index {
                        None => history.len() - 1,
                        Some(i) if i > 0 => i - 1,
                        Some(i) => i,
                    };
                    history_index = Some(next);
                    chars = history[next].chars().collect();
                    cursor = chars.len();
                }
            }
            KeyCode::Down => {
                if !menu.is_empty() {
                    menu_index = (menu_index + 1) % menu.len();
                } else if let Some(i) = history_index {
                    if i + 1 < history.len() {
                        history_index = Some(i + 1);
                        chars = history[i + 1].chars().collect();
                    } else {
                        history_index = None;
                        chars.clear();
                    }
                    cursor = chars.len();
                }
            }
            KeyCode::Esc => {
                chars.clear();
                cursor = 0;
                history_index = None;
                menu_index = 0;
            }
            KeyCode::Tab => {
                if !menu.is_empty() && !completed.is_empty() {
                    let _ = is_file_picker;
                    chars = completed.chars().collect();
                    cursor = chars.len();
                    menu_index = 0;
                }
            }
            KeyCode::Enter => {
                if input.trim().is_empty() {
                    continue;
                }
                // A highlighted menu item that is not already the exact input
                // completes first; pressing Enter again runs it.
                let exact_command = input.starts_with('/')
                    && SLASH_COMMANDS.iter().any(|(cmd, _)| input.trim() == *cmd)
                    || input.trim().contains(' ');
                if !menu.is_empty() && !completed.is_empty() && !exact_command {
                    chars = completed.chars().collect();
                    cursor = chars.len();
                    menu_index = 0;
                    continue;
                }
                let _ = write!(stdout, "\r\x1b[2K{prompt}{input}\x1b[J\r\n");
                let _ = stdout.flush();
                let line = input.trim().to_owned();
                if !line.is_empty() && history.last().map(String::as_str) != Some(line.as_str()) {
                    history.push(line.clone());
                    if history.len() > 100 {
                        history.remove(0);
                    }
                }
                return Ok(Some(line));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_menu_filters_by_prefix() {
        assert_eq!(
            filter_commands("/d")
                .iter()
                .map(|c| c.0)
                .collect::<Vec<_>>(),
            vec!["/diff"]
        );
        assert_eq!(
            filter_commands("/re")
                .iter()
                .map(|c| c.0)
                .collect::<Vec<_>>(),
            vec!["/rewind"]
        );
        assert!(filter_commands("/xyz").is_empty());
        assert_eq!(filter_commands("/").len(), SLASH_COMMANDS.len());
        assert!(filter_commands("hello").is_empty());
    }

    #[test]
    fn at_picker_fuzzy_match_is_deterministic() {
        let files: Vec<String> = [
            "src/main.rs",
            "src/session.rs",
            "README.md",
            "docs/usage.md",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(fuzzy_files(&files, "smain"), vec!["src/main.rs"]);
        assert_eq!(
            fuzzy_files(&files, "ses").first().map(String::as_str),
            Some("src/session.rs")
        );
        let all = fuzzy_files(&files, "md");
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(all.contains(&"README.md".to_owned()) && all.contains(&"docs/usage.md".to_owned()));
    }
}
