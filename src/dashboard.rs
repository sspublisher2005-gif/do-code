//! Pure state + renderer for the Honest Dashboard (inline TUI HUD + transient modals).
//!
//! Zero I/O and zero crossterm types: the terminal layer feeds `KeyInput` and
//! `AgentEvent`, and prints the returned lines. The live HUD uses horizontal
//! hairlines only (no right-edge walls), so terminal resize/wrapping can never
//! scramble cursor row math; rounded boxes appear only inside transient modals.
//!
//! This is step 1 of the dashboard rollout (state + rendering + tests). The
//! session TUI consumes it in step 2.
#![allow(dead_code)]

pub const MIN_WIDTH: u16 = 50;
pub const MAX_COMPOSER_LINES: usize = 4;
pub const MAX_DIFF_LINES: usize = 10;

const RESET: &str = "\x1b[0m";
const ACCENT: &str = "\x1b[36m";
const DIM: &str = "\x1b[2m";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Safety {
    Strict,
    WorkspaceAllowlisted,
    ChatOnly,
}

impl Safety {
    /// Truthful label — never claims confinement that is not there.
    pub fn label(self) -> &'static str {
        match self {
            Self::Strict => "strict (AppContainer/bwrap)",
            Self::WorkspaceAllowlisted => "workspace-allowlisted",
            Self::ChatOnly => "chat-only (no tools)",
        }
    }

    pub fn for_runtime(qualified: bool, workspace_driver: bool, in_project: bool) -> Self {
        if qualified {
            Self::Strict
        } else if workspace_driver && in_project {
            Self::WorkspaceAllowlisted
        } else {
            Self::ChatOnly
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchFile {
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentEvent {
    StepChanged {
        current: usize,
        total: usize,
        label: String,
    },
    ToolFinished {
        name: String,
        summary: String,
        ok: bool,
        duration_ms: u64,
    },
    PatchProposed {
        files: Vec<PatchFile>,
        summary: String,
        diff: Vec<String>,
    },
    TurnFinished {
        ok: bool,
        elapsed_ms: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyInput {
    Enter,
    Char(char),
    Esc,
    Up,
    Down,
    Tab,
    Backspace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DashboardAction {
    None,
    Save,
    ShowDiff,
    Undo,
    Cancel,
    ToggleDetails,
    ScrollUp,
    ScrollDown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchDraft {
    pub files: Vec<PatchFile>,
    pub summary: String,
    pub diff: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    None,
    Confirm(PatchDraft),
    Diff(PatchDraft, usize),
    UndoConfirm { target: String },
}

pub struct DashboardState {
    pub folder: String,
    pub model: String,
    pub safety: Safety,
    pub context_percent: Option<u8>,
    pub cost_usd: Option<f64>,
    pub use_color: bool,
    pub verbose: bool,
    pub step_current: usize,
    pub step_total: usize,
    pub step_label: String,
    pub input: String,
    pub modal: Modal,
    pub last_patch: Option<PatchDraft>,
    pub last_finished_ms: Option<u64>,
}

impl DashboardState {
    pub fn new(
        folder: impl Into<String>,
        model: impl Into<String>,
        safety: Safety,
        use_color: bool,
    ) -> Self {
        Self {
            folder: folder.into(),
            model: model.into(),
            safety,
            context_percent: None,
            cost_usd: None,
            use_color,
            verbose: false,
            step_current: 0,
            step_total: 0,
            step_label: String::new(),
            input: String::new(),
            modal: Modal::None,
            last_patch: None,
            last_finished_ms: None,
        }
    }

    pub fn set_input(&mut self, input: &str) {
        self.input = input.to_owned();
    }

    pub fn cost_label(&self) -> String {
        match self.cost_usd {
            None => "cost: n/a".to_owned(),
            Some(value) => format!("cost: ${value:.4}"),
        }
    }

    pub fn apply_event(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::StepChanged {
                current,
                total,
                label,
            } => {
                self.step_current = (*current).min(*total);
                self.step_total = *total;
                self.step_label = label.clone();
            }
            AgentEvent::PatchProposed {
                files,
                summary,
                diff,
            } => {
                let draft = PatchDraft {
                    files: files.clone(),
                    summary: summary.clone(),
                    diff: diff.clone(),
                };
                self.last_patch = Some(draft.clone());
                self.modal = Modal::Confirm(draft);
            }
            AgentEvent::TurnFinished { elapsed_ms, .. } => {
                self.last_finished_ms = Some(*elapsed_ms);
            }
            AgentEvent::ToolFinished { .. } => {}
        }
    }

    pub fn handle_key(&mut self, key: KeyInput) -> DashboardAction {
        if key == KeyInput::Char('v') {
            self.verbose = !self.verbose;
            return DashboardAction::ToggleDetails;
        }
        match self.modal.clone() {
            Modal::None => DashboardAction::None,
            Modal::Confirm(draft) => match key {
                KeyInput::Enter | KeyInput::Char('y') | KeyInput::Char('Y') => {
                    self.modal = Modal::None;
                    DashboardAction::Save
                }
                KeyInput::Char('d') | KeyInput::Char('D') => {
                    self.modal = Modal::Diff(draft, 0);
                    DashboardAction::ShowDiff
                }
                KeyInput::Char('u') | KeyInput::Char('U') => {
                    let target = patch_target(&draft);
                    self.modal = Modal::UndoConfirm { target };
                    DashboardAction::None
                }
                KeyInput::Char('n') | KeyInput::Char('N') | KeyInput::Esc => {
                    self.modal = Modal::None;
                    DashboardAction::Cancel
                }
                _ => DashboardAction::None,
            },
            Modal::Diff(draft, scroll) => match key {
                KeyInput::Up => {
                    self.modal = Modal::Diff(draft, scroll.saturating_sub(1));
                    DashboardAction::ScrollUp
                }
                KeyInput::Down => {
                    self.modal = Modal::Diff(draft, scroll.saturating_add(1));
                    DashboardAction::ScrollDown
                }
                KeyInput::Char('n') | KeyInput::Char('N') | KeyInput::Esc => {
                    self.modal = Modal::Confirm(draft);
                    DashboardAction::None
                }
                KeyInput::Enter | KeyInput::Char('y') | KeyInput::Char('Y') => {
                    self.modal = Modal::None;
                    DashboardAction::Save
                }
                _ => DashboardAction::None,
            },
            Modal::UndoConfirm { target } => match key {
                KeyInput::Char('y') | KeyInput::Char('Y') | KeyInput::Enter => {
                    self.modal = Modal::None;
                    DashboardAction::Undo
                }
                KeyInput::Char('n') | KeyInput::Char('N') | KeyInput::Esc => {
                    self.modal = match self.last_patch.clone() {
                        Some(draft) => Modal::Confirm(draft),
                        None => Modal::None,
                    };
                    let _ = target;
                    DashboardAction::None
                }
                _ => DashboardAction::None,
            },
        }
    }

    /// Height of the pinned HUD plus the modal (for clearing/redraw geometry).
    pub fn hud_height(&self, width: u16) -> usize {
        let modal = self
            .render_modal(width)
            .map(|lines| lines.len() + 1)
            .unwrap_or(0);
        self.render_hud(width).len() + modal
    }

    /// Row 1: header · Row 2: step · Row 3: hairline · Row 4-7: composer
    /// (up to 4 lines) · last: footer shortcut bar. No right-edge `│` walls.
    pub fn render_hud(&self, width: u16) -> Vec<String> {
        let w = width.max(1) as usize;
        let mut lines = Vec::new();

        // Header: keep do-code + folder + safety always; shorten the folder
        // first if needed, then add Ctx / model / cost only when they fit.
        let mut parts: Vec<String> = vec![
            "do-code".into(),
            self.folder.clone(),
            self.safety.label().into(),
        ];
        if join_len(&parts, 3) > w {
            let fixed = "do-code".chars().count() + self.safety.label().chars().count() + 6;
            let avail = w.saturating_sub(fixed).max(1);
            parts[1] = fit_chars(&self.folder, avail);
        }
        let mut extra: Vec<String> = Vec::new();
        let ctx = match self.context_percent {
            Some(percent) => format!("Ctx {percent}%"),
            None => "Ctx n/a".into(),
        };
        extra.push(ctx);
        if !self.model.trim().is_empty() {
            extra.push(self.model.clone());
        }
        extra.push(self.cost_label());
        for value in extra {
            let mut trial = parts.clone();
            trial.push(value);
            if join_len(&trial, 3) <= w {
                parts = trial;
            }
        }
        let header = fit_chars(&parts.join(" │ "), w);
        lines.push(self.paint(ACCENT, &header));

        // Step line with compact [1✓ 2● 3○ 4○] checklist.
        let step_plain = if self.step_total == 0 {
            "Ready — type a request, / for menu, @ for files".to_owned()
        } else {
            let total = self.step_total.min(9);
            let current = self.step_current.clamp(1, self.step_total.max(1));
            let symbol = if current < self.step_total {
                "●"
            } else {
                "✓"
            };
            let base = format!(
                "Step {}/{} {symbol} {}",
                current, self.step_total, self.step_label
            );
            let checklist: String = (1..=total)
                .map(|i| {
                    let mark = if i < current {
                        "✓"
                    } else if i == current && current < self.step_total {
                        "●"
                    } else if i == self.step_total && current == self.step_total {
                        "✓"
                    } else if i == current {
                        "●"
                    } else {
                        "○"
                    };
                    format!("{i}{mark}")
                })
                .collect::<Vec<_>>()
                .join(" ");
            let full = format!("{base}  [{checklist}]");
            if full.chars().count() <= w {
                full
            } else {
                fit_chars(&base, w)
            }
        };
        lines.push(self.paint(ACCENT, &fit_chars(&step_plain, w)));

        // Hairline divider (no side walls in the live stream).
        lines.push(self.paint(DIM, &"─".repeat(w)));

        // Composer: up to 4 wrapped lines, cursor block on the last line.
        let composer = wrap_input(&self.input, w, MAX_COMPOSER_LINES);
        for (index, line) in composer.iter().enumerate() {
            let prefixed = if index == 0 {
                format!("❯ {line}")
            } else {
                format!("  {line}")
            };
            let text = if index + 1 == composer.len() {
                format!("{prefixed}█")
            } else {
                prefixed
            };
            let styled = if index == 0 {
                self.paint_head(ACCENT, &text)
            } else {
                text
            };
            lines.push(styled);
        }

        // Footer shortcut bar; drop trailing hints before truncating.
        let mut hints: Vec<&str> = vec![
            "[@] File",
            "[/] Menu",
            "[v] Details",
            "[u] Undo",
            "↑↓ History",
            "Ctrl+C Quit",
        ];
        while hints.len() > 1 && join_len_str(&hints, 2) > w {
            hints.pop();
        }
        lines.push(self.paint(DIM, &fit_chars(&hints.join("  "), w)));
        lines
    }

    pub fn render_modal(&self, width: u16) -> Option<Vec<String>> {
        let w = width.max(1) as usize;
        let lines = match &self.modal {
            Modal::None => return None,
            Modal::Confirm(draft) => {
                let target = patch_target(draft);
                let title = if draft.files.len() <= 1 {
                    format!("Do you want me to save this change to {target}?")
                } else {
                    format!("Do you want me to save these {} files?", draft.files.len())
                };
                let inner = w.saturating_sub(4);
                let mut body = Vec::new();
                let summary = draft.summary.trim().replace('\n', " ");
                if !summary.is_empty() {
                    for line in wrap_plain(&summary, inner.max(1), 2) {
                        body.push(line);
                    }
                }
                body.push("This will update the file. Existing tests stay locked.".into());
                body.push(String::new());
                body.push("[Enter] Yes, Save  [d] Show Changes  [u] Undo Last  [n] Cancel".into());
                boxed(&title, &body, w)
            }
            Modal::Diff(draft, scroll) => {
                let target = patch_target(draft);
                let title = format!("Changes to {target}  (↑/↓ scroll, n back)");
                let inner = w.saturating_sub(4);
                let mut body = Vec::new();
                if draft.diff.is_empty() {
                    body.push("(no diff preview available)".into());
                } else {
                    let start = (*scroll).min(draft.diff.len().saturating_sub(1));
                    for line in draft.diff.iter().skip(start).take(MAX_DIFF_LINES) {
                        body.push(fit_chars(line, inner.max(1)));
                    }
                    let remaining = draft.diff.len().saturating_sub(start + MAX_DIFF_LINES);
                    if remaining > 0 {
                        body.push(format!("… {remaining} more line(s) — ↓ to scroll"));
                    }
                }
                body.push(String::new());
                body.push("[Enter] Save   [↑/↓] Scroll   [n] Back".into());
                boxed(&title, &body, w)
            }
            Modal::UndoConfirm { target } => {
                let title = format!("Undo last checkpoint ({target})? [y/N]");
                let body = vec![
                    "This restores files from the last saved checkpoint.".into(),
                    "Existing tests stay locked. No model call is made.".into(),
                    String::new(),
                    "[y] Yes, undo     [n] Cancel".into(),
                ];
                boxed(&title, &body, w)
            }
        };
        Some(if self.use_color {
            lines
                .into_iter()
                .map(|line| format!("{ACCENT}{line}{RESET}"))
                .collect()
        } else {
            lines
        })
    }

    /// One committed scrollback line for a finished event (never redrawn).
    pub fn format_activity_line(&self, event: &AgentEvent, verbose: bool, width: u16) -> String {
        let w = width.max(1) as usize;
        let text = match event {
            AgentEvent::StepChanged {
                current,
                total,
                label,
            } => format!("Step {current}/{total} {label}"),
            AgentEvent::ToolFinished {
                name,
                summary,
                ok,
                duration_ms,
            } => {
                let symbol = if *ok { "✓" } else { "✗" };
                let action = tool_action(name);
                let summary = summary.trim().replace('\n', " ");
                let mut line = if summary.is_empty() {
                    format!("{symbol} {action}")
                } else {
                    format!("{symbol} {action} {summary}")
                };
                if verbose {
                    line.push_str(&format!(" ({:.1}s)", *duration_ms as f64 / 1000.0));
                }
                line
            }
            AgentEvent::PatchProposed { files, summary, .. } => {
                if files.is_empty() {
                    format!("▸ Proposed change: {}", summary.trim())
                } else if files.len() == 1 {
                    let file = &files[0];
                    let mut line = format!(
                        "▸ Proposed change to {} (+{} −{})",
                        file.path, file.added, file.removed
                    );
                    if verbose && !summary.trim().is_empty() {
                        line.push_str(&format!(" — {}", summary.trim()));
                    }
                    line
                } else {
                    let first = &files[0];
                    format!(
                        "▸ Proposed changes to {} (+{} −{}) and {} more file(s)",
                        first.path,
                        first.added,
                        first.removed,
                        files.len() - 1
                    )
                }
            }
            AgentEvent::TurnFinished { ok, elapsed_ms } => {
                let seconds = *elapsed_ms as f64 / 1000.0;
                if *ok {
                    format!("✓ Turn finished in {seconds:.1}s")
                } else {
                    format!("✗ Turn failed after {seconds:.1}s")
                }
            }
        };
        fit_chars(&text, w)
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.use_color {
            format!("{code}{text}{RESET}")
        } else {
            text.to_owned()
        }
    }

    /// Paint only the `❯ ` prefix, keeping the input plain.
    fn paint_head(&self, code: &str, text: &str) -> String {
        if !self.use_color {
            return text.to_owned();
        }
        match text.split_once(' ') {
            Some((head, rest)) => format!("{code}{head}{RESET} {rest}"),
            None => format!("{code}{text}{RESET}"),
        }
    }
}

fn tool_action(name: &str) -> &'static str {
    match name {
        "workspace.read" => "Read",
        "workspace.search" => "Searched",
        "workspace.list" => "Listed",
        "workspace.write" => "Wrote",
        "workspace.delete" => "Deleted",
        "workspace.rename" => "Renamed",
        "process.run" => "Ran",
        "workspace.check" => "Checked",
        "load_skill" => "Loaded skill",
        _ => "Tool",
    }
}

fn patch_target(draft: &PatchDraft) -> String {
    if draft.files.len() == 1 {
        draft.files[0].path.clone()
    } else if draft.files.is_empty() {
        "the file".to_owned()
    } else {
        format!("{} files", draft.files.len())
    }
}

fn join_len(parts: &[String], gap: usize) -> usize {
    let content: usize = parts.iter().map(|p| p.chars().count()).sum();
    content + gap * parts.len().saturating_sub(1)
}

fn join_len_str(parts: &[&str], gap: usize) -> usize {
    let content: usize = parts.iter().map(|p| p.chars().count()).sum();
    content + gap * parts.len().saturating_sub(1)
}

fn fit_chars(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= width {
        return text.to_owned();
    }
    if width == 1 {
        return "…".to_owned();
    }
    let mut out: String = text.chars().take(width - 1).collect();
    out.push('…');
    out
}

fn pad_chars(text: &str, width: usize) -> String {
    let mut out = fit_chars(text, width);
    let count = out.chars().count();
    out.extend(std::iter::repeat_n(' ', width - count));
    out
}

fn wrap_plain(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    if width == 0 || max_lines == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for logical in text.split('\n') {
        if logical.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for ch in logical.chars() {
            if current.chars().count() >= width {
                lines.push(std::mem::take(&mut current));
            }
            current.push(ch);
        }
        lines.push(current);
    }
    lines.truncate(max_lines);
    lines
}

/// Wrap composer input into up to `max_lines` rows of `width` columns; when
/// there is more text than fits, keep the newest (tail) rows because that is
/// where the cursor is.
fn wrap_input(input: &str, width: usize, max_lines: usize) -> Vec<String> {
    let usable = width.saturating_sub(2).max(1);
    let mut lines = Vec::new();
    for logical in input.split('\n') {
        if logical.is_empty() {
            lines.push(String::new());
            continue;
        }
        let chars: Vec<char> = logical.chars().collect();
        for chunk in chars.chunks(usable) {
            lines.push(chunk.iter().collect());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() > max_lines {
        let skipped = lines.len() - max_lines;
        lines = lines.split_off(skipped);
        if let Some(first) = lines.first_mut() {
            let mut marked = String::from("…");
            marked.push_str(first);
            *first = fit_chars(&marked, usable);
        }
    }
    lines
}

/// A full rounded box of exactly `width` characters per line. Body lines are
/// padded to the inner width so the right border stays straight.
fn boxed(title: &str, body: &[String], width: usize) -> Vec<String> {
    if width < 12 {
        let mut out = vec![fit_chars(title, width.max(1))];
        for line in body {
            out.push(fit_chars(line, width.max(1)));
        }
        return out;
    }
    let inner = width - 4;
    let mut out = Vec::new();
    let top_inner = width - 2;
    let title_part = fit_chars(&format!(" {title} "), top_inner.saturating_sub(1));
    let used = 1 + title_part.chars().count();
    out.push(format!(
        "╭─{}{}╮",
        title_part,
        "─".repeat(top_inner.saturating_sub(used))
    ));
    for line in body {
        out.push(format!("│ {} │", pad_chars(line, inner)));
    }
    out.push(format!("╰{}╯", "─".repeat(inner + 2)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> PatchDraft {
        PatchDraft {
            files: vec![PatchFile {
                path: "src/auth.rs".into(),
                added: 4,
                removed: 1,
            }],
            summary: "Update the login expiry logic.".into(),
            diff: (1..=20)
                .map(|i| format!("{:+} line {i}", if i % 2 == 0 { '+' } else { '-' }))
                .collect(),
        }
    }

    #[test]
    fn hud_is_compact_and_never_exceeds_width_at_any_size() {
        let mut state = DashboardState::new(
            "my-app",
            "deepseek-v4.1-flash-1214",
            Safety::WorkspaceAllowlisted,
            false,
        );
        state.context_percent = Some(14);
        state.input = "fix the login timeout error".into();
        for width in [120u16, 90, 70, 60, 50] {
            let hud = state.render_hud(width);
            assert!(hud.len() >= 5 && hud.len() <= 8, "width {width}: {hud:?}");
            for line in &hud {
                assert!(
                    line.chars().count() <= width as usize,
                    "width {width} overflow: {line:?}"
                );
                assert!(
                    !line.starts_with('│') && !line.ends_with('│'),
                    "live HUD must have no box side walls: {line:?}"
                );
                assert!(!line.contains('\x1b'), "NO_COLOR must strip ANSI: {line:?}");
            }
        }
        // Normal single-line composer => 5 rows (header, step, hairline, composer, footer).
        assert_eq!(state.render_hud(120).len(), 5);
    }

    #[test]
    fn narrow_width_wraps_composer_and_truncates_header() {
        let mut state = DashboardState::new(
            "a-very-long-project-folder-name-that-does-not-fit",
            "some/extremely-long-model-name-for-testing",
            Safety::Strict,
            false,
        );
        state.set_input(
            "this is a long request that should wrap across several lines on a narrow terminal",
        );
        let width = 50u16;
        let hud = state.render_hud(width);
        for line in &hud {
            assert!(line.chars().count() <= width as usize, "{line:?}");
        }
        assert!(hud[0].contains("do-code") && hud[0].contains("strict"));
        assert!(hud.iter().any(|l| l.starts_with("❯ ")));
        assert!(hud.iter().any(|l| l.contains("…")), "{hud:?}");
        // 4-line composer max => at most 8 rows total.
        state.set_input(&"word ".repeat(200));
        let hud = state.render_hud(50);
        assert!(hud.len() <= 8, "{hud:?}");
        for line in &hud {
            assert!(line.chars().count() <= 50, "{line:?}");
        }
    }

    #[test]
    fn no_color_has_no_escape_codes_while_color_is_opt_in() {
        let plain = DashboardState::new("my-app", "m", Safety::ChatOnly, false);
        for line in plain.render_hud(100) {
            assert!(!line.contains('\x1b'), "{line:?}");
        }
        let colored = DashboardState::new("my-app", "m", Safety::ChatOnly, true);
        assert!(colored.render_hud(100).iter().any(|l| l.contains('\x1b')));
    }

    #[test]
    fn cost_and_safety_labels_are_truthful() {
        let mut state = DashboardState::new("my-app", "m", Safety::WorkspaceAllowlisted, false);
        state.context_percent = Some(14);
        assert_eq!(state.cost_label(), "cost: n/a");
        assert!(state.render_hud(120)[0].contains("cost: n/a"));
        state.cost_usd = Some(0.0123);
        assert_eq!(state.cost_label(), "cost: $0.0123");
        assert!(state.render_hud(120)[0].contains("cost: $0.0123"));
        assert_eq!(
            Safety::WorkspaceAllowlisted.label(),
            "workspace-allowlisted"
        );
        assert_eq!(Safety::Strict.label(), "strict (AppContainer/bwrap)");
        assert_eq!(Safety::ChatOnly.label(), "chat-only (no tools)");
        assert_eq!(Safety::for_runtime(true, true, true), Safety::Strict);
        assert_eq!(
            Safety::for_runtime(false, true, true),
            Safety::WorkspaceAllowlisted
        );
        assert_eq!(Safety::for_runtime(false, true, false), Safety::ChatOnly);
        assert_eq!(Safety::for_runtime(false, false, true), Safety::ChatOnly);
    }

    #[test]
    fn step_line_formats_checklist_and_activity_line_formats_events() {
        let mut state = DashboardState::new("my-app", "m", Safety::Strict, false);
        state.apply_event(&AgentEvent::StepChanged {
            current: 2,
            total: 4,
            label: "Reading files & running cargo check".into(),
        });
        let hud = state.render_hud(120);
        assert!(hud[1].contains("Step 2/4"), "{:?}", hud[1]);
        assert!(hud[1].contains("[1✓ 2● 3○ 4○]"), "{:?}", hud[1]);
        let tool = AgentEvent::ToolFinished {
            name: "workspace.read".into(),
            summary: "src/auth.rs 1..90".into(),
            ok: true,
            duration_ms: 800,
        };
        assert_eq!(
            state.format_activity_line(&tool, false, 100),
            "✓ Read src/auth.rs 1..90"
        );
        assert_eq!(
            state.format_activity_line(&tool, true, 100),
            "✓ Read src/auth.rs 1..90 (0.8s)"
        );
        let failed = AgentEvent::ToolFinished {
            name: "process.run".into(),
            summary: "cargo test".into(),
            ok: false,
            duration_ms: 1200,
        };
        assert!(
            state
                .format_activity_line(&failed, false, 100)
                .starts_with("✗ Ran cargo test")
        );
        let patch = AgentEvent::PatchProposed {
            files: draft().files,
            summary: "Update the login expiry logic.".into(),
            diff: draft().diff,
        };
        let line = state.format_activity_line(&patch, false, 100);
        assert!(
            line.contains("Proposed change to src/auth.rs (+4 −1)"),
            "{line}"
        );
        assert!(
            state
                .format_activity_line(&patch, false, 20)
                .chars()
                .count()
                <= 20
        );
    }

    #[test]
    fn key_dispatch_enter_d_u_n_y_v() {
        let mut state = DashboardState::new("my-app", "m", Safety::Strict, false);
        state.apply_event(&AgentEvent::PatchProposed {
            files: draft().files,
            summary: draft().summary,
            diff: draft().diff,
        });
        // v toggles details without touching the modal.
        assert_eq!(
            state.handle_key(KeyInput::Char('v')),
            DashboardAction::ToggleDetails
        );
        assert!(state.verbose);
        assert!(matches!(state.modal, Modal::Confirm(_)));
        // d switches to the diff modal.
        assert_eq!(
            state.handle_key(KeyInput::Char('d')),
            DashboardAction::ShowDiff
        );
        assert!(matches!(state.modal, Modal::Diff(_, 0)));
        assert_eq!(
            state.handle_key(KeyInput::Down),
            DashboardAction::ScrollDown
        );
        assert!(matches!(state.modal, Modal::Diff(_, 1)));
        assert_eq!(state.handle_key(KeyInput::Up), DashboardAction::ScrollUp);
        // n returns to confirm, n again cancels.
        assert_eq!(state.handle_key(KeyInput::Char('n')), DashboardAction::None);
        assert!(matches!(state.modal, Modal::Confirm(_)));
        // u asks before undoing (no model call, no action yet).
        assert_eq!(state.handle_key(KeyInput::Char('u')), DashboardAction::None);
        assert!(matches!(state.modal, Modal::UndoConfirm { .. }));
        // n backs out to confirm, then y confirms undo, then confirm Enter saves,
        // y on confirm also saves.
        assert_eq!(state.handle_key(KeyInput::Char('n')), DashboardAction::None);
        assert_eq!(state.handle_key(KeyInput::Char('u')), DashboardAction::None);
        assert_eq!(state.handle_key(KeyInput::Char('y')), DashboardAction::Undo);
        assert!(matches!(state.modal, Modal::None));
        state.apply_event(&AgentEvent::PatchProposed {
            files: draft().files,
            summary: draft().summary,
            diff: draft().diff,
        });
        assert_eq!(state.handle_key(KeyInput::Enter), DashboardAction::Save);
        assert!(matches!(state.modal, Modal::None));
        state.apply_event(&AgentEvent::PatchProposed {
            files: draft().files,
            summary: draft().summary,
            diff: draft().diff,
        });
        assert_eq!(state.handle_key(KeyInput::Char('y')), DashboardAction::Save);
        state.apply_event(&AgentEvent::PatchProposed {
            files: draft().files,
            summary: draft().summary,
            diff: draft().diff,
        });
        assert_eq!(
            state.handle_key(KeyInput::Char('n')),
            DashboardAction::Cancel
        );
        assert!(matches!(state.modal, Modal::None));
    }

    #[test]
    fn modal_is_a_rounded_box_of_exact_width() {
        let mut state = DashboardState::new("my-app", "m", Safety::Strict, false);
        state.apply_event(&AgentEvent::PatchProposed {
            files: draft().files,
            summary: draft().summary,
            diff: draft().diff,
        });
        for width in [80u16, 100] {
            let modal = state.render_modal(width).expect("confirm modal");
            assert!(modal.first().unwrap().starts_with('╭'));
            assert!(modal.first().unwrap().ends_with('╮'));
            assert!(modal.last().unwrap().starts_with('╰'));
            assert!(modal.last().unwrap().ends_with('╯'));
            for line in &modal {
                assert_eq!(line.chars().count(), width as usize, "{line:?}");
                if line.starts_with('╭') || line.starts_with('╰') {
                    continue;
                }
                assert!(line.starts_with('│') && line.ends_with('│'), "{line:?}");
            }
            let text = modal.join("\n");
            assert!(text.contains("src/auth.rs"), "{text}");
            assert!(text.contains("[Enter] Yes, Save"), "{text}");
            assert!(text.contains("[d] Show Changes"), "{text}");
            assert!(text.contains("[u] Undo Last"), "{text}");
            assert!(text.contains("[n] Cancel"), "{text}");
        }
        // Diff modal pages and shows the scroll hint.
        state.handle_key(KeyInput::Char('d'));
        let diff = state.render_modal(80).unwrap();
        let text = diff.join("\n");
        assert!(text.contains("Changes to src/auth.rs"), "{text}");
        assert!(text.contains("more line(s)"), "{text}");
        for line in &diff {
            assert_eq!(line.chars().count(), 80, "{line:?}");
        }
        // Undo confirm wording.
        state.modal = Modal::Confirm(draft());
        state.handle_key(KeyInput::Char('u'));
        let undo = state.render_modal(80).unwrap();
        let text = undo.join("\n");
        assert!(
            text.contains("Undo last checkpoint (src/auth.rs)? [y/N]"),
            "{text}"
        );
        assert!(text.contains("[y] Yes, undo"), "{text}");
        // hud_height includes the modal + one separator row.
        assert_eq!(
            state.hud_height(80),
            state.render_hud(80).len() + undo.len() + 1
        );
    }
}
