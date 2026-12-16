//! Full-screen session surface (`docode tui`).
//!
//! Same one-task loop and the same guarantees as `session`: model text is
//! redacted before it is drawn, a proposed patch is applied only after a key
//! from the human, and the evidence tier is always on screen. The screen is
//! plain ANSI written by hand because the dependency set is frozen.
//!
//! Non-terminal stdin/stdout refuses to start: a full-screen UI over a pipe is
//! unreadable, and scripts keep `session`/`agent`.

use crate::{
    error::{DocodeError, Result},
    evidence::EvidenceTier,
    redaction,
    tui::display_path,
};
use std::io::{IsTerminal, Read, Write};

/// One decoded key press. Anything the loop does not act on is `Other`, so a
/// terminal that reports an exotic sequence cannot drive the UI by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
    Esc,
    CtrlC,
    CtrlL,
    CtrlU,
    Other,
}

/// The input line: character cursor, no wrapping. Tested without a terminal.
pub struct LineEditor {
    text: Vec<char>,
    cursor: usize,
}

impl LineEditor {
    pub fn new() -> Self {
        Self {
            text: Vec::new(),
            cursor: 0,
        }
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    pub fn replace(&mut self, text: &str) {
        self.text = text.chars().collect();
        self.cursor = self.text.len();
    }

    pub fn insert(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.text.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.text.len() {
            self.text.remove(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        if self.cursor < self.text.len() {
            self.cursor += 1;
        }
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.len();
    }
}

/// Character wrapping. `shortcut:` one CJK glyph counts as one column, so a
/// line of wide characters can overflow a narrow terminal; upgrade to a
/// width-aware wrapper if non-Latin output becomes common.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for c in text.chars() {
        if c == '\n' {
            out.push(line);
            line = String::new();
            used = 0;
            continue;
        }
        if used == width {
            out.push(line);
            line = String::new();
            used = 0;
        }
        line.push(c);
        used += 1;
    }
    out.push(line);
    out
}

fn fit(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Transcript plus scroll position. Every pushed line is redacted here, once,
/// so no caller can put an unredacted secret on screen.
pub struct Screen {
    transcript: Vec<String>,
    scroll: usize,
}

impl Screen {
    pub fn new() -> Self {
        Self {
            transcript: Vec::new(),
            scroll: 0,
        }
    }

    pub fn push(&mut self, text: &str) {
        let safe = redaction::safe_terminal(&redaction::redact(text));
        for line in safe.lines() {
            self.transcript.push(line.to_owned());
        }
        // New output is what the user is waiting for; do not leave the view
        // parked in scrollback.
        self.scroll = 0;
    }

    pub fn scroll_up(&mut self, lines: usize) {
        self.scroll = (self.scroll + lines).min(self.transcript.len());
    }

    pub fn scroll_down(&mut self, lines: usize) {
        self.scroll = self.scroll.saturating_sub(lines);
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// Exactly `height` rows: header, body, status, input.
    pub fn render(
        &self,
        width: usize,
        height: usize,
        header: &str,
        status: &str,
        input: &str,
    ) -> Vec<String> {
        let width = width.max(20);
        let height = height.max(6);
        let mut wrapped: Vec<String> = Vec::new();
        for line in &self.transcript {
            wrapped.extend(wrap(line, width));
        }
        let body_height = height - 3;
        let end = wrapped.len().saturating_sub(self.scroll);
        let start = end.saturating_sub(body_height);
        let mut rows = Vec::with_capacity(height);
        rows.push(fit(header, width));
        for offset in 0..body_height {
            rows.push(wrapped.get(start + offset).cloned().unwrap_or_default());
        }
        rows.push(fit(status, width));
        rows.push(fit(input, width));
        rows
    }
}

/// Byte-level key parser. One state machine for Windows (virtual terminal
/// input) and Unix (termios raw), so the two platforms cannot decode keys
/// differently.
#[derive(Default)]
pub struct KeyParser {
    pending: Vec<u8>,
}

impl KeyParser {
    pub fn feed(&mut self, byte: u8) -> Option<Key> {
        self.pending.push(byte);
        let (key, consumed) = decode(&self.pending)?;
        self.pending.drain(..consumed);
        Some(key)
    }
}

/// Decode the first key in `bytes`. `None` means "more bytes needed".
fn decode(bytes: &[u8]) -> Option<(Key, usize)> {
    let first = *bytes.first()?;
    if first == 0x1b {
        if bytes.len() == 1 {
            return None;
        }
        return match bytes[1] {
            b'[' => {
                let end = bytes[2..].iter().position(|b| (0x40..=0x7e).contains(b))? + 2;
                let key = match &bytes[2..=end] {
                    b"A" => Key::Up,
                    b"B" => Key::Down,
                    b"C" => Key::Right,
                    b"D" => Key::Left,
                    b"H" => Key::Home,
                    b"F" => Key::End,
                    b"1~" | b"7~" => Key::Home,
                    b"4~" | b"8~" => Key::End,
                    b"3~" => Key::Delete,
                    b"5~" => Key::PageUp,
                    b"6~" => Key::PageDown,
                    _ => Key::Other,
                };
                Some((key, end + 1))
            }
            b'O' => {
                if bytes.len() < 3 {
                    return None;
                }
                let key = match bytes[2] {
                    b'A' => Key::Up,
                    b'B' => Key::Down,
                    b'C' => Key::Right,
                    b'D' => Key::Left,
                    b'H' => Key::Home,
                    b'F' => Key::End,
                    _ => Key::Other,
                };
                Some((key, 3))
            }
            // A bare Escape: the terminal sent one byte of an abandoned sequence.
            _ => Some((Key::Esc, 1)),
        };
    }
    match first {
        0x03 => Some((Key::CtrlC, 1)),
        0x0c => Some((Key::CtrlL, 1)),
        0x15 => Some((Key::CtrlU, 1)),
        b'\r' | b'\n' => Some((Key::Enter, 1)),
        0x7f | 0x08 => Some((Key::Backspace, 1)),
        b'\t' => Some((Key::Tab, 1)),
        0x00..=0x1f => Some((Key::Other, 1)),
        0x20..=0x7e => Some((Key::Char(first as char), 1)),
        _ => {
            let length = match first {
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => return Some((Key::Other, 1)),
            };
            if bytes.len() < length {
                return None;
            }
            let text = std::str::from_utf8(&bytes[..length]).ok()?;
            Some((
                text.chars().next().map(Key::Char).unwrap_or(Key::Other),
                length,
            ))
        }
    }
}

/// Saved console/terminal state. Restoring is `Drop`, so a normal exit, an
/// error return and an early `?` all leave the terminal usable.
struct Terminal {
    #[cfg(windows)]
    input_mode: u32,
    #[cfg(windows)]
    output_mode: u32,
    #[cfg(unix)]
    unix_saved: libc::termios,
    parser: KeyParser,
}

impl Terminal {
    fn open() -> Result<Self> {
        let mut terminal = Self {
            #[cfg(windows)]
            input_mode: 0,
            #[cfg(windows)]
            output_mode: 0,
            #[cfg(unix)]
            unix_saved: unsafe { std::mem::zeroed() },
            parser: KeyParser::default(),
        };
        terminal.enter_raw()?;
        // Alternate screen, hidden cursor, cleared view.
        print!("\x1b[?1049h\x1b[?25l\x1b[2J");
        std::io::stdout()
            .flush()
            .map_err(|e| crate::error::io_error(std::path::Path::new("<stdout>"), e))?;
        Ok(terminal)
    }

    #[cfg(windows)]
    fn enter_raw(&mut self) -> Result<()> {
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
            ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
            GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
        };
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE);
            let output = GetStdHandle(STD_OUTPUT_HANDLE);
            if GetConsoleMode(input, &mut self.input_mode) == 0
                || GetConsoleMode(output, &mut self.output_mode) == 0
            {
                return Err(DocodeError::Safety(
                    "`docode tui` needs a Windows console; use `docode session` instead.".into(),
                ));
            }
            let raw = (self.input_mode
                & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT))
                | ENABLE_VIRTUAL_TERMINAL_INPUT;
            SetConsoleMode(input, raw);
            SetConsoleMode(
                output,
                self.output_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    fn enter_raw(&mut self) -> Result<()> {
        unsafe {
            if libc::tcgetattr(libc::STDIN_FILENO, &mut self.unix_saved) != 0 {
                return Err(DocodeError::Safety(
                    "`docode tui` needs a terminal; use `docode session` instead.".into(),
                ));
            }
            let mut raw = self.unix_saved;
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw);
        }
        Ok(())
    }

    #[cfg(not(any(windows, unix)))]
    fn enter_raw(&mut self) -> Result<()> {
        Err(DocodeError::Safety(
            "`docode tui` is not implemented on this platform; use `docode session`.".into(),
        ))
    }

    fn restore(&mut self) {
        print!("\x1b[?25h\x1b[?1049l");
        let _ = std::io::stdout().flush();
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Console::{
                GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
            };
            SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), self.input_mode);
            SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), self.output_mode);
        }
        #[cfg(unix)]
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.unix_saved);
        }
    }

    fn size(&self) -> (usize, usize) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Console::{
                CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle,
                STD_OUTPUT_HANDLE,
            };
            let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
            if GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) != 0 {
                let width = (info.srWindow.Right - info.srWindow.Left + 1) as usize;
                let height = (info.srWindow.Bottom - info.srWindow.Top + 1) as usize;
                if width > 0 && height > 0 {
                    return (width, height);
                }
            }
        }
        #[cfg(unix)]
        unsafe {
            let mut size: libc::winsize = std::mem::zeroed();
            if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) == 0
                && size.ws_col > 0
                && size.ws_row > 0
            {
                return (size.ws_col as usize, size.ws_row as usize);
            }
        }
        (80, 24)
    }

    /// Repaint row by row, clearing each row first: no full clear, no flicker.
    fn draw(&mut self, rows: &[String], cursor: usize) -> Result<()> {
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for (index, row) in rows.iter().enumerate() {
            let text = if index == 0 {
                format!("\x1b[7m{row}\x1b[0m")
            } else {
                row.clone()
            };
            write!(out, "\x1b[{};1H\x1b[2K{text}", index + 1)
                .map_err(|e| crate::error::io_error(std::path::Path::new("<stdout>"), e))?;
        }
        // Leave the cursor in the input line, at the editor position.
        let row = rows.len().max(1);
        write!(out, "\x1b[{};{}H\x1b[?25h", row, cursor + 1)
            .map_err(|e| crate::error::io_error(std::path::Path::new("<stdout>"), e))?;
        out.flush()
            .map_err(|e| crate::error::io_error(std::path::Path::new("<stdout>"), e))
    }

    fn read_key(&mut self) -> Result<Key> {
        loop {
            let mut byte = [0u8; 1];
            let read = std::io::stdin()
                .read(&mut byte)
                .map_err(|e| crate::error::io_error(std::path::Path::new("<stdin>"), e))?;
            if read == 0 {
                return Ok(Key::CtrlC);
            }
            if let Some(key) = self.parser.feed(byte[0]) {
                return Ok(key);
            }
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.restore();
    }
}

/// One line of session help for the full-screen surface.
pub const HELP: &str = "/help  /status  /test <command>  /clear  /quit
Anything else is a task and must be at least 8 bytes - a bare \"hi\" is refused
before the model is called. Every task runs the agent loop and proposes a patch
you apply with `a`, or dismiss with `d`. PgUp/PgDn scroll, Up/Down recall
history, Ctrl-C quits. /theme is line mode only.";

struct App {
    screen: Screen,
    editor: LineEditor,
    history: Vec<String>,
    history_at: Option<usize>,
    status: String,
    last_mission: Option<String>,
    /// A patch waiting for a key. Nothing is written until the human presses
    /// `a`, which is the whole reason the diff is on screen.
    pending: Option<Pending>,
}

struct Pending {
    mission_id: String,
}

impl App {
    fn new(tier: EvidenceTier) -> Self {
        Self {
            screen: Screen::new(),
            editor: LineEditor::new(),
            history: Vec::new(),
            history_at: None,
            status: format!("ready - evidence tier: {}", tier.as_str()),
            last_mission: None,
            pending: None,
        }
    }
}

enum Flow {
    NotACommand,
    Handled,
    Quit,
}

/// Run the full-screen session until the user quits.
pub async fn run(
    root: &std::path::Path,
    live: bool,
    approve_context_sharing: bool,
    allow_unverified_proposal: bool,
    parallel: usize,
    allow_writes: bool,
    unlock_tests: Option<&str>,
) -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(DocodeError::Safety(
            "`docode tui` needs a real terminal on stdin and stdout; use `docode session` or `docode agent` for pipes.".into(),
        ));
    }
    let tier = EvidenceTier::current();
    let mut terminal = Terminal::open()?;
    let mut app = App::new(tier);
    app.screen.push(&format!(
        "Do Code - full-screen session. Repo: {} (its files are sent to the model).",
        display_path(root)
    ));
    app.screen.push(&format!(
        "Evidence: {} ({}). /help for commands, Ctrl-C to quit.",
        tier.as_str(),
        tier.meaning()
    ));
    loop {
        let (width, height) = terminal.size();
        let header = format!(
            " Do Code  {}  {}  writes:{} ",
            display_path(root),
            tier.as_str(),
            if allow_writes { "on" } else { "off" }
        );
        let input = format!("> {}", app.editor.text());
        let status = if app.screen.scroll() > 0 {
            format!(
                "{}  [scrolled up {} - PgDn returns to the newest line]",
                app.status,
                app.screen.scroll()
            )
        } else {
            app.status.clone()
        };
        let rows = app.screen.render(width, height, &header, &status, &input);
        terminal.draw(&rows, app.editor.cursor() + 2)?;
        let key = terminal.read_key()?;
        // A pending patch owns the keyboard: only `a` and `d` mean anything,
        // so a stray key cannot apply a diff the user has not read.
        if let Some(pending) = &app.pending {
            match key {
                Key::Char('a') => {
                    match crate::patches::apply(root, &pending.mission_id, true, unlock_tests) {
                        Ok((Some(checkpoint), paths)) => app.screen.push(&format!(
                            "Applied {} file(s). Checkpoint: {checkpoint}. Undo: docode undo {} {checkpoint} --approve",
                            paths.len(),
                            pending.mission_id
                        )),
                        Ok((None, _)) => app.screen.push("Nothing was applied."),
                        Err(error) => app.screen.push(&format!("apply failed: {error}")),
                    }
                    app.pending = None;
                    app.status = "ready".to_owned();
                }
                Key::Char('d') | Key::Esc => {
                    app.screen.push(&format!(
                        "Not applied. Preview again: docode apply {}",
                        pending.mission_id
                    ));
                    app.pending = None;
                    app.status = "ready".to_owned();
                }
                Key::PageUp => app.screen.scroll_up(height.saturating_sub(3)),
                Key::PageDown => app.screen.scroll_down(height.saturating_sub(3)),
                Key::CtrlC => break,
                _ => {}
            }
            continue;
        }
        match key {
            Key::CtrlC => break,
            Key::CtrlL => continue,
            Key::PageUp => app.screen.scroll_up(height.saturating_sub(3)),
            Key::PageDown => app.screen.scroll_down(height.saturating_sub(3)),
            Key::Backspace => app.editor.backspace(),
            Key::Delete => app.editor.delete(),
            Key::Left => app.editor.left(),
            Key::Right => app.editor.right(),
            Key::Home => app.editor.home(),
            Key::End => app.editor.end(),
            Key::CtrlU => app.editor.clear(),
            Key::Up => {
                if !app.history.is_empty() {
                    let at = match app.history_at {
                        Some(0) => 0,
                        Some(index) => index - 1,
                        None => app.history.len() - 1,
                    };
                    app.history_at = Some(at);
                    let recalled = app.history[at].clone();
                    app.editor.replace(&recalled);
                }
            }
            Key::Down => {
                if let Some(at) = app.history_at {
                    if at + 1 < app.history.len() {
                        app.history_at = Some(at + 1);
                        let recalled = app.history[at + 1].clone();
                        app.editor.replace(&recalled);
                    } else {
                        app.history_at = None;
                        app.editor.clear();
                    }
                }
            }
            Key::Char(c) => app.editor.insert(c),
            Key::Tab => {}
            Key::Esc => app.editor.clear(),
            Key::Enter => {
                let task = app.editor.text().trim().to_owned();
                app.editor.clear();
                app.history_at = None;
                if task.is_empty() {
                    continue;
                }
                match handle_command(&mut app, root, &task) {
                    Flow::Quit => break,
                    Flow::Handled => continue,
                    Flow::NotACommand => {
                        app.history.push(task.clone());
                        run_task(
                            &mut app,
                            root,
                            &task,
                            live,
                            approve_context_sharing,
                            allow_unverified_proposal,
                            parallel,
                            allow_writes,
                            unlock_tests,
                        )
                        .await;
                    }
                }
            }
            Key::Other => {}
        }
    }
    Ok(())
}

fn handle_command(app: &mut App, root: &std::path::Path, task: &str) -> Flow {
    match task {
        "/quit" | "/exit" => return Flow::Quit,
        "/help" => app.screen.push(HELP),
        "/clear" => {
            app.screen = Screen::new();
        }
        "/status" => match &app.last_mission {
            Some(id) => match crate::workflow::verify(root, id) {
                Ok(report) => app.screen.push(&report),
                Err(error) => app.screen.push(&format!("status unavailable: {error}")),
            },
            None => app.screen.push("No task has run in this session yet."),
        },
        _ if task == "/test" || task.starts_with("/test ") => {
            let argv: Vec<String> = task["/test".len()..]
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let Some(mission_id) = app.last_mission.clone() else {
                app.screen
                    .push("No task has run in this session yet, so nothing to attach a run to.");
                return Flow::Handled;
            };
            if argv.is_empty() {
                app.screen
                    .push("Usage: /test <command>   e.g. /test cargo test --quiet");
                return Flow::Handled;
            }
            app.status = format!("running {} (no shell, no sandbox)", argv.join(" "));
            match crate::localtest::record(root, &mission_id, &argv, 900) {
                Ok(report) => {
                    app.screen.push(&report);
                    app.screen
                        .push(&format!("Next: docode complete {mission_id}"));
                }
                Err(error) => app.screen.push(&format!("test not recorded: {error}")),
            }
            app.status = "ready".to_owned();
        }
        _ if task.starts_with('/') => {
            app.screen.push(&format!(
                "Unknown command {task}. /help lists the commands."
            ));
        }
        _ => return Flow::NotACommand,
    }
    Flow::Handled
}

#[allow(clippy::too_many_arguments)]
async fn run_task(
    app: &mut App,
    root: &std::path::Path,
    task: &str,
    live: bool,
    approve_context_sharing: bool,
    allow_unverified_proposal: bool,
    parallel: usize,
    allow_writes: bool,
    unlock_tests: Option<&str>,
) {
    app.screen.push(&format!("> {task}"));
    app.status = "working... one task can take several minutes".to_owned();
    let progress = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = progress.clone();
    crate::agent_loop::set_progress_sink(Some(Box::new(move |line: &str| {
        if let Ok(mut lines) = sink.lock() {
            lines.push(line.to_owned());
        }
    })));
    let outcome = crate::agent_loop::agent_with(
        root,
        task,
        live,
        approve_context_sharing,
        allow_unverified_proposal,
        parallel,
        allow_writes,
        unlock_tests,
    )
    .await;
    crate::agent_loop::set_progress_sink(None);
    if let Ok(mut lines) = progress.lock() {
        for line in lines.drain(..) {
            app.screen.push(&line);
        }
    }
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(error) => {
            app.screen.push(&format!("error: {error}"));
            app.status = "ready".to_owned();
            return;
        }
    };
    app.last_mission = Some(outcome.mission_id.clone());
    app.status = format!(
        "mission {} - {:?} - {} model requests",
        outcome.mission_id, outcome.status, outcome.model_requests
    );
    if outcome.tests_run {
        app.screen.push(if outcome.tests_recorded {
            "The run was the declared [tests].command and was recorded as LOCAL_UNSANDBOXED evidence."
        } else {
            "A command ran but it was not the declared [tests].command: feedback only, no evidence."
        });
    }
    let Some(preview) = &outcome.patch_preview else {
        app.screen.push("No patch proposed.");
        return;
    };
    if outcome.unverified {
        app.screen
            .push("PATCH PROPOSAL (UNVERIFIED - no test was executed)");
    } else {
        app.screen.push("PATCH PROPOSAL (stored; not applied)");
    }
    app.screen.push(preview);
    app.screen.push(&format!(
        "Preview again: docode apply {}",
        outcome.mission_id
    ));
    app.status = "apply this patch? [a]pply / [d]ismiss".to_owned();
    app.pending = Some(Pending {
        mission_id: outcome.mission_id,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_never_exceeds_the_width_and_splits_on_newlines() {
        assert_eq!(wrap("abcdef", 4), vec!["abcd", "ef"]);
        assert_eq!(wrap("ab\ncd", 4), vec!["ab", "cd"]);
        assert_eq!(wrap("", 10), vec![""]);
        // A zero width would loop forever without the clamp.
        assert_eq!(wrap("ab", 0), vec!["a", "b"]);
        for line in wrap(&"x".repeat(200), 7) {
            assert!(line.chars().count() <= 7);
        }
    }

    #[test]
    fn render_is_exactly_height_rows_with_header_status_and_input() {
        let mut screen = Screen::new();
        screen.push("one\ntwo");
        let rows = screen.render(40, 8, "HEADER", "STATUS", "> input");
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0], "HEADER");
        assert_eq!(rows[6], "STATUS");
        assert_eq!(rows[7], "> input");
        assert_eq!(rows[1], "one");
        assert_eq!(rows[2], "two");
        // A tiny terminal still yields the four regions.
        let small = screen.render(10, 1, "H", "S", "I");
        assert_eq!(small.len(), 6);
    }

    #[test]
    fn scroll_is_clamped_and_new_output_returns_to_the_bottom() {
        let mut screen = Screen::new();
        for index in 0..100 {
            screen.push(&format!("line {index}"));
        }
        screen.scroll_up(10_000);
        assert_eq!(screen.scroll(), 100);
        let rows = screen.render(40, 6, "H", "S", "I");
        // The oldest line is what a fully scrolled-up view shows.
        assert_eq!(rows[1], "line 0");
        screen.scroll_down(5);
        assert_eq!(screen.scroll(), 95);
        screen.push("newest");
        assert_eq!(screen.scroll(), 0);
        let rows = screen.render(40, 6, "H", "S", "I");
        // height 6 = header, three body rows, status, input.
        assert_eq!(rows[3], "newest");
    }

    #[test]
    fn the_editor_keeps_a_character_cursor() {
        let mut editor = LineEditor::new();
        for c in "abc".chars() {
            editor.insert(c);
        }
        assert_eq!(editor.text(), "abc");
        editor.left();
        editor.left();
        editor.insert('X');
        assert_eq!(editor.text(), "aXbc");
        edit_assert(&mut editor);
    }

    fn edit_assert(editor: &mut LineEditor) {
        editor.home();
        editor.delete();
        assert_eq!(editor.text(), "Xbc");
        editor.backspace();
        assert_eq!(editor.text(), "Xbc");
        editor.end();
        editor.delete();
        assert_eq!(editor.text(), "Xbc");
        editor.replace("reset");
        assert_eq!(editor.text(), "reset");
        assert_eq!(editor.cursor(), 5);
        editor.clear();
        assert!(editor.text().is_empty());
        assert_eq!(editor.cursor(), 0);
    }

    #[test]
    fn keys_decode_from_the_same_bytes_on_every_platform() {
        let mut parser = KeyParser::default();
        let keys: Vec<Key> = b"\x1b[A\x1b[B\x1b[5~\x1b[6~\x1b[3~\r\x7f\x03a"
            .iter()
            .filter_map(|byte| parser.feed(*byte))
            .collect();
        assert_eq!(
            keys,
            vec![
                Key::Up,
                Key::Down,
                Key::PageUp,
                Key::PageDown,
                Key::Delete,
                Key::Enter,
                Key::Backspace,
                Key::CtrlC,
                Key::Char('a'),
            ]
        );
    }

    #[test]
    fn a_multibyte_character_arrives_as_one_key() {
        let mut parser = KeyParser::default();
        let mut keys = Vec::new();
        for byte in "é".as_bytes() {
            if let Some(key) = parser.feed(*byte) {
                keys.push(key);
            }
        }
        assert_eq!(keys, vec![Key::Char('é')]);
    }
}
