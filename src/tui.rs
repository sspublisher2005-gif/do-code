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
    pub fn banner(&self, tier: EvidenceTier) {
        println!(
            "{}",
            self.accent("Do Code session. One task per line. /help for commands, /quit to exit.")
        );
        println!(
            "Evidence tier: {} ({}).\nTests run only when you ask: `docode record-test <mission> -- <command>` records a real run as LOCAL_UNSANDBOXED (not sandboxed). Until then every patch is UNVERIFIED.\n",
            self.dim(tier.as_str()),
            tier.meaning()
        );
    }

    pub fn prompt(&self) -> Result<()> {
        print!("{}", self.accent("docode> "));
        self.flush()
    }

    pub fn status(
        &self,
        tier: EvidenceTier,
        mission_id: &str,
        status: &str,
        requests: usize,
        tools: &str,
    ) {
        println!(
            "{} {} [{}] mission {} - status {} - {} model request(s) - tools: {}",
            self.accent("::"),
            self.dim("session"),
            self.dim(tier.as_str()),
            mission_id,
            status,
            requests,
            tools
        );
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
    fn theme_names_round_trip() {
        assert_eq!(Theme::parse("high-contrast"), Some(Theme::Contrast));
        assert_eq!(Theme::parse(" Dark "), Some(Theme::Dark));
        assert_eq!(Theme::parse("neon"), None);
        assert_eq!(Theme::Dark.name(), "dark");
    }
}
