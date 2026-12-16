//! TTY session surface: ANSI colour, one stable status line, and the same
//! one-task loop as `session`.
//!
//! No TUI crate: the dependencies are frozen and a full-screen UI would hide
//! the diff a user has to read before approving a patch. What changes on a real
//! terminal is colour and a prompt that says which evidence tier you are in.
//! Piped stdin or stdout always takes the line-mode path, so scripts and
//! `tests/cli_smoke.rs` see byte-identical output.
use crate::{error::Result, evidence::EvidenceTier};
use std::io::{IsTerminal, Write};

/// The path a user recognises. `canonicalize` returns a verbatim path on
/// Windows (`\\?\C:\proj`, `\\?\UNC\srv\share`), which nobody types and which
/// reads as a broken network path.
pub fn display_path(root: &std::path::Path) -> String {
    let text = root.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// Low glare: dim labels, one accent colour.
    Dark,
    /// High contrast for bright rooms and low-vision users.
    Contrast,
}

impl Theme {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" | "default" => Some(Self::Dark),
            "contrast" | "high" | "high-contrast" => Some(Self::Contrast),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Contrast => "contrast",
        }
    }

    fn dim(self) -> &'static str {
        match self {
            Self::Dark => "\x1b[2m",
            // Dim is unreadable on a bright screen; use a plain label instead.
            Self::Contrast => "\x1b[97m",
        }
    }

    fn accent(self) -> &'static str {
        match self {
            Self::Dark => "\x1b[36m",
            Self::Contrast => "\x1b[96m",
        }
    }
}

const RESET: &str = "\x1b[0m";
const RED: &str = "\x1b[31m";
const YELLOW: &str = "\x1b[33m";
const GREEN: &str = "\x1b[32m";

/// Every byte the session prints goes through here, so colour can be turned off
/// in one place and plain output stays exactly what it was before the TUI.
pub struct Ui {
    color: bool,
    theme: Theme,
}

impl Ui {
    /// No colour, no cursor tricks: what a pipe or a test sees.
    pub fn plain() -> Self {
        Self {
            color: false,
            theme: Theme::Dark,
        }
    }

    /// Colour for a real terminal, unless the user asked for none.
    pub fn colored() -> Self {
        Self {
            color: Self::color_allowed(),
            theme: Theme::Dark,
        }
    }

    fn color_allowed() -> bool {
        std::env::var_os("NO_COLOR").is_none()
            && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true)
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("{code}{text}{RESET}")
        } else {
            text.to_string()
        }
    }

    fn dim(&self, text: &str) -> String {
        self.paint(self.theme.dim(), text)
    }

    fn accent(&self, text: &str) -> String {
        self.paint(self.theme.accent(), text)
    }

    pub fn red(&self, text: &str) -> String {
        self.paint(RED, text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.paint(YELLOW, text)
    }

    pub fn green(&self, text: &str) -> String {
        self.paint(GREEN, text)
    }

    /// Intro banner plus the evidence tier. The tier is repeated on every task
    /// summary as well, because it is the one thing a user must not forget.
    pub fn banner(&self, tier: EvidenceTier, root: &str) {
        println!(
            "{}",
            self.accent("Do Code session - one task per line. /help for commands, /quit to exit.")
        );
        println!("Repo: {root} (its files are sent to the model)");
        println!(
            "Evidence: {} ({}).\n/test <command> records a run as LOCAL_UNSANDBOXED, outside any sandbox. With --allow-untested-sandbox the agent may run the [tests].command declared in docode.config.toml inside the containment driver.\n",
            self.dim(tier.as_str()),
            tier.meaning()
        );
    }

    pub fn prompt(&self, writes: bool) -> Result<()> {
        // The mode is on the prompt because it cannot be seen anywhere else
        // once the banner has scrolled away.
        let label = if writes {
            "docode [writes]> "
        } else {
            "docode> "
        };
        print!("{}", self.accent(label));
        self.flush()
    }

    /// A question the user answers, e.g. the apply confirmation. Printed raw so
    /// it stays readable on any terminal and identical on a pipe.
    pub fn question(&self, text: &str) -> Result<()> {
        print!("{text}");
        self.flush()
    }

    pub fn status(
        &self,
        tier: EvidenceTier,
        mission_id: &str,
        status: &str,
        requests: usize,
        elapsed: std::time::Duration,
        tools: &str,
    ) {
        println!(
            "{} mission {} - {} - {} model request(s) in {:.1} s - tools: {}",
            self.accent("::"),
            mission_id,
            status,
            requests,
            elapsed.as_secs_f64(),
            tools
        );
        println!(
            "{}",
            self.dim(&format!(
                "   evidence: {} ({})",
                tier.as_str(),
                tier.meaning()
            ))
        );
    }

    /// Colour a unified diff for a terminal: additions green, removals red,
    /// file and hunk headers in the accent colour. Piped output gets the exact
    /// plain text.
    pub fn diff(&self, text: &str) -> String {
        if !self.color {
            return text.to_owned();
        }
        let accent = self.theme.accent();
        text.split('\n')
            .map(|line| {
                if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
                    self.paint(accent, line)
                } else if line.starts_with('+') {
                    self.paint(GREEN, line)
                } else if line.starts_with('-') {
                    self.paint(RED, line)
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn unverified(&self, text: &str) {
        println!("\n{}", self.yellow(text));
    }

    pub fn applied(&self, text: &str) {
        println!("{}", self.green(text));
    }

    pub fn error(&self, text: &str) {
        println!("{}", self.red(text));
    }

    pub fn line(&self, text: &str) {
        println!("{text}");
    }

    pub fn flush(&self) -> Result<()> {
        std::io::stdout().flush().map_err(|e| {
            crate::error::DocodeError::Message(format!("could not write to stdout: {e}"))
        })
    }
}

/// The interactive entry point. A pipe, a redirected file, or a dumb terminal
/// gets the line-mode loop unchanged; only a real TTY gets colour.
pub async fn run(
    root: &std::path::Path,
    live: bool,
    approve_context_sharing: bool,
    allow_unverified_proposal: bool,
    parallel: usize,
    allow_writes: bool,
    unlock_tests: Option<&str>,
) -> Result<()> {
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !interactive {
        return crate::session::run(
            root,
            live,
            approve_context_sharing,
            allow_unverified_proposal,
            parallel,
            allow_writes,
            unlock_tests,
        )
        .await;
    }
    let mut ui = Ui::colored();
    crate::session::run_with(
        root,
        live,
        approve_context_sharing,
        allow_unverified_proposal,
        parallel,
        allow_writes,
        unlock_tests,
        &mut ui,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_ui_prints_no_escape_sequences() {
        let ui = Ui::plain();
        let painted = ui.paint(RED, "failed");
        assert_eq!(painted, "failed");
        assert!(!painted.contains('\x1b'));
    }

    #[test]
    fn a_coloured_ui_resets_the_style_it_sets() {
        let ui = Ui {
            color: true,
            theme: Theme::Dark,
        };
        let painted = ui.paint(RED, "failed");
        assert!(painted.starts_with("\x1b[31m"));
        assert!(painted.ends_with(RESET));
    }

    #[test]
    fn contrast_theme_does_not_use_dim() {
        let ui = Ui {
            color: true,
            theme: Theme::Contrast,
        };
        assert!(!ui.paint(ui.theme.dim(), "label").contains("\x1b[2m"));
    }

    #[test]
    fn verbatim_paths_are_shown_the_way_a_user_types_them() {
        assert_eq!(
            display_path(std::path::Path::new(r"\\?\C:\proj")),
            r"C:\proj"
        );
        assert_eq!(
            display_path(std::path::Path::new(r"\\?\UNC\srv\share")),
            r"\\srv\share"
        );
        assert_eq!(display_path(std::path::Path::new("/home/u/p")), "/home/u/p");
    }

    #[test]
    fn theme_names_round_trip() {
        assert_eq!(Theme::parse("high-contrast"), Some(Theme::Contrast));
        assert_eq!(Theme::parse(" Dark "), Some(Theme::Dark));
        assert_eq!(Theme::parse("neon"), None);
        assert_eq!(Theme::Dark.name(), "dark");
    }

    #[test]
    fn diff_colors_additions_green_and_removals_red_only_when_colored() {
        let diff = "--- a/x\n+++ b/x\n@@ -1,1 +1,1 @@\n-old line\n+new line\n same line\n";
        let colored = Ui {
            color: true,
            theme: Theme::Dark,
        }
        .diff(diff);
        assert!(colored.contains("\x1b[32m+new line"), "{colored:?}");
        assert!(colored.contains("\x1b[31m-old line"), "{colored:?}");
        assert!(colored.contains("\x1b[36m@@ -1,1 +1,1 @@"), "{colored:?}");
        assert!(colored.contains("\n same line"), "{colored:?}");
        // A pipe or NO_COLOR sees the exact plain diff, no escapes at all.
        let plain = Ui::plain().diff(diff);
        assert_eq!(plain, diff);
        assert!(!plain.contains('\x1b'));
    }
}
