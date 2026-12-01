//! The login screen: the QR code (printed by `cord_core`) and, next to it, an entry where
//! a token can be pasted instead. Whichever is used first logs in.

use std::io::{IsTerminal, Write};

use cord_core::remote_auth::Step;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures_util::StreamExt;

/// Shown under the QR code, right where the pasted token is echoed.
const PROMPT: &str = "Or paste your token here and press Enter: ";

/// What a keystroke or a paste does to the entry.
#[derive(Debug, PartialEq, Eq)]
enum Edit {
    /// Nothing worth reacting to.
    Ignore,
    /// The text changed; carries the new length so the echo can follow.
    Changed,
    /// Enter: the entry is complete.
    Submit,
    /// Esc or Ctrl-C: give up on logging in.
    Abort,
}

/// The token being typed or pasted. Never shown: only its length is echoed.
#[derive(Default)]
struct Entry(String);

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Entry([REDACTED])")
    }
}

impl Entry {
    fn key(&mut self, key: KeyEvent) -> Edit {
        if key.kind == KeyEventKind::Release {
            return Edit::Ignore;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c' | 'd') if ctrl => Edit::Abort,
            KeyCode::Esc => Edit::Abort,
            KeyCode::Enter if self.0.trim().is_empty() => Edit::Ignore,
            KeyCode::Enter => Edit::Submit,
            KeyCode::Backspace => {
                self.0.pop();
                Edit::Changed
            }
            KeyCode::Char(c) if !ctrl => {
                self.0.push(c);
                Edit::Changed
            }
            _ => Edit::Ignore,
        }
    }

    fn paste(&mut self, text: &str) -> Edit {
        // A pasted token often carries the line break that was copied with it.
        self.0.extend(text.chars().filter(|c| !c.is_control()));
        Edit::Changed
    }
}

/// Puts the terminal back as it was, however the entry ends (a scanned QR code drops it).
struct RawGuard;

impl RawGuard {
    fn enable() -> std::io::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        let _ = crossterm::execute!(std::io::stderr(), crossterm::event::EnableBracketedPaste);
        Ok(Self)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = crossterm::execute!(std::io::stderr(), crossterm::event::DisableBracketedPaste);
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// What to print for a login step. Raw mode does not return the carriage on `\n`, so the
/// lines are ended explicitly.
pub fn render(step: &Step) -> String {
    let mut text = step.describe().replace('\n', "\r\n");
    text.push_str("\r\n\r\n");
    if matches!(step, Step::Qr { .. }) {
        text.push_str(PROMPT);
    }
    text
}

/// Prints a step and leaves the cursor where the entry continues.
pub fn show(step: &Step) {
    let mut err = std::io::stderr();
    let _ = write!(err, "{}", render(step));
    let _ = err.flush();
}

/// Tells where the captcha asked for after the scan can be solved.
pub fn show_captcha(url: &str) {
    let mut err = std::io::stderr();
    let _ = write!(
        err,
        "\r\nDiscord asks for a captcha: solve it in the browser page that opens ({url})\r\n"
    );
    let _ = err.flush();
}

/// Waits for a token typed or pasted on the login screen. `None` when there is no terminal
/// to type on: the QR code is then the only way in.
///
/// Esc and Ctrl-C leave the program (the terminal is restored first).
pub async fn paste_token() -> Option<String> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let _guard = RawGuard::enable().ok()?;
    let mut events = EventStream::new();
    let mut entry = Entry::default();
    let mut err = std::io::stderr();
    while let Some(Ok(event)) = events.next().await {
        let edit = match event {
            Event::Key(key) => {
                let before = entry.0.chars().count();
                let edit = entry.key(key);
                // Backspace removes a dot, a character adds one.
                match (&edit, entry.0.chars().count().cmp(&before)) {
                    (Edit::Changed, std::cmp::Ordering::Less) => {
                        let _ = write!(err, "\u{8} \u{8}");
                    }
                    (Edit::Changed, std::cmp::Ordering::Greater) => {
                        let _ = write!(err, "•");
                    }
                    _ => {}
                }
                edit
            }
            Event::Paste(text) => {
                let before = entry.0.chars().count();
                let edit = entry.paste(&text);
                let _ = write!(err, "{}", "•".repeat(entry.0.chars().count() - before));
                edit
            }
            _ => Edit::Ignore,
        };
        let _ = err.flush();
        match edit {
            Edit::Submit => {
                let _ = writeln!(err, "\r");
                return Some(entry.0);
            }
            Edit::Abort => {
                drop(_guard);
                eprintln!();
                std::process::exit(130);
            }
            Edit::Changed | Edit::Ignore => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn typed_characters_accumulate_and_enter_submits() {
        let mut entry = Entry::default();
        assert_eq!(entry.key(press(KeyCode::Char('a'))), Edit::Changed);
        assert_eq!(entry.key(press(KeyCode::Char('b'))), Edit::Changed);
        assert_eq!(entry.key(press(KeyCode::Backspace)), Edit::Changed);
        assert_eq!(entry.key(press(KeyCode::Enter)), Edit::Submit);
        assert_eq!(entry.0, "a");
    }

    #[test]
    fn enter_on_an_empty_entry_does_nothing() {
        let mut entry = Entry::default();
        assert_eq!(entry.key(press(KeyCode::Enter)), Edit::Ignore);
    }

    #[test]
    fn a_paste_drops_line_breaks() {
        let mut entry = Entry::default();
        assert_eq!(entry.paste("abc.def\r\n"), Edit::Changed);
        assert_eq!(entry.0, "abc.def");
    }

    #[test]
    fn escape_and_ctrl_c_abort() {
        let mut entry = Entry::default();
        assert_eq!(entry.key(press(KeyCode::Esc)), Edit::Abort);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(entry.key(ctrl_c), Edit::Abort);
    }

    #[test]
    fn only_the_qr_step_carries_the_prompt() {
        let qr = Step::Qr { url: "u".into() };
        assert!(render(&qr).ends_with(PROMPT));
        assert!(!render(&qr).replace("\r\n", "").contains('\n'));
        let scanned = Step::Scanned { user: "x".into() };
        assert!(!render(&scanned).contains(PROMPT));
    }
}
