//! What the user is looking at and typing. Pure data with its transitions; no IO.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cord_core::model::{Snowflake, Status as Availability};
use cord_gpg::{Protection, Revealed};

use cord_snippets::SnippetSet;

use crate::complete::Completion;

/// Vim-style modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Typing a message.
    Insert,
    /// Typing a `:` command.
    Command,
    /// Typing a `/` search.
    Search,
    /// Selecting a message to act on (reply, …).
    Select,
}

/// The panel that navigation keys act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    #[default]
    Sidebar,
    Messages,
    /// The members window (`M`): pick someone to open their DM.
    Members,
}

/// What the details window can be about, besides a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// The profile of a user.
    User(Snowflake),
    Guild(Snowflake),
    /// A channel, thread or group DM.
    Channel(Snowflake),
}

/// Whether older messages of the current channel can still be fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum History {
    #[default]
    Idle,
    Loading,
    /// The beginning of the channel, or the cache capacity, was reached.
    Exhausted,
}

/// How long a message stays in the status line before it is cleared.
pub const STATUS_TTL: Duration = Duration::from_secs(3);

/// The one-line message under the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Info(String),
    Error(String),
}

/// What the last frame measured of the message view, for scrolling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Viewport {
    pub height: u16,
    /// Lines that can be scrolled up from the bottom.
    pub max_scroll: u16,
    /// The scroll the frame used, which moves to keep the selected message in view.
    pub scroll: u16,
}

/// A text field, possibly on several lines. The cursor is a char index.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LineInput {
    text: String,
    cursor: usize,
}

impl LineInput {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn insert(&mut self, c: char) {
        let at = self.byte_index(self.cursor);
        self.text.insert(at, c);
        self.cursor += 1;
    }

    /// Deletes the char before the cursor.
    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor -= 1;
        let at = self.byte_index(self.cursor);
        self.text.remove(at);
    }

    /// Deletes from the cursor to the end of the next word: the spaces
    /// ahead, then the word itself. Never goes past a line break, unless
    /// the cursor sits right before it, in which case only it is removed.
    pub fn delete_word_forward(&mut self) {
        let start = self.byte_index(self.cursor);
        let rest = &self.text[start..];
        let len = if rest.starts_with('\n') {
            1
        } else {
            let spaces = rest.len()
                - rest
                    .trim_start_matches(|c: char| c != '\n' && c.is_whitespace())
                    .len();
            let word = rest[spaces..]
                .find(char::is_whitespace)
                .unwrap_or(rest.len() - spaces);
            spaces + word
        };
        self.text.replace_range(start..start + len, "");
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }

    /// Start of the current line.
    pub fn home(&mut self) {
        self.cursor -= self.line_col().1;
    }

    /// End of the current line.
    pub fn end(&mut self) {
        let rest = self.text.chars().skip(self.cursor);
        self.cursor += rest.take_while(|&c| c != '\n').count();
    }

    /// Number of lines, at least one.
    pub fn line_count(&self) -> usize {
        self.text.split('\n').count()
    }

    /// The cursor as (line, column), both counted in chars from 0.
    pub fn line_col(&self) -> (usize, usize) {
        let before = self.text.chars().take(self.cursor);
        before.fold((0, 0), |(line, col), c| {
            if c == '\n' {
                (line + 1, 0)
            } else {
                (line, col + 1)
            }
        })
    }

    /// The text before the cursor.
    pub fn before_cursor(&self) -> &str {
        &self.text[..self.byte_index(self.cursor)]
    }

    /// Replaces the text from char `start` to the cursor, which ends up after it.
    pub fn replace_range(&mut self, start: usize, text: &str) {
        let from = self.byte_index(start.min(self.cursor));
        let to = self.byte_index(self.cursor);
        self.text.replace_range(from..to, text);
        self.cursor = start.min(self.cursor) + text.chars().count();
    }

    /// Empties the field and returns what it held.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    /// Replaces the content, cursor at the end.
    pub fn set(&mut self, text: String) {
        self.cursor = text.chars().count();
        self.text = text;
    }

    fn byte_index(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }
}

/// What opening an armored message gave. Lives in memory only: the clear text must never
/// reach the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reveal {
    /// `gpg` is working on it (it may be waiting for a passphrase).
    Pending,
    Shown(Revealed),
    /// The message opened, but its signature is not good: the text is not shown.
    BadSignature(String),
    /// The message could not be opened.
    Failed(String),
}

/// The window that lists the events of a guild.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventsWindow {
    pub guild_id: Snowflake,
    /// The event under the cursor, counted from the soonest.
    pub cursor: usize,
}

#[derive(Debug, Default)]
pub struct UiState {
    /// READY received: the cache is filled.
    pub ready: bool,
    pub mode: Mode,
    pub focus: Focus,
    /// Guilds whose channels are shown in the sidebar.
    pub expanded: BTreeSet<Snowflake>,
    /// Starred guilds and DMs (a DM by its channel), pinned at the top of the sidebar, in
    /// the order they were starred.
    pub starred: Vec<Snowflake>,
    /// Index in the sidebar entries.
    pub cursor: usize,
    /// First sidebar row shown; kept between frames so the list only scrolls
    /// when the cursor leaves the view.
    pub sidebar_offset: std::cell::Cell<usize>,
    /// The channel shown in the message view.
    pub current: Option<Snowflake>,
    /// Lines scrolled up from the bottom of the message view.
    pub scroll: u16,
    pub viewport: Viewport,
    pub history: History,
    pub input: LineInput,
    pub command: LineInput,
    pub search: LineInput,
    /// The result of the search that Enter opens.
    pub search_selected: usize,
    /// Tab completion of the command line, while it goes on.
    pub completion: Option<Completion>,
    /// The user's snippets, for completing `;name` while writing.
    pub snippets: SnippetSet,
    /// Which messages from other channels are announced (status line and desktop).
    pub notify_policy: cord_notify::Policy,
    /// Where desktop notifications go; none, none are sent.
    pub notifier: Option<std::sync::Arc<dyn cord_notify::Notifier>>,
    /// The members of the open channel are shown in the top right corner (`M`).
    pub members_open: bool,
    /// The member under the cursor of the members window, counted among the members only
    /// (headings are skipped).
    pub members_cursor: usize,
    /// The events of a guild are listed over everything.
    pub events: Option<EventsWindow>,
    /// The help panel is shown over everything.
    pub help_open: bool,
    /// Lines the help panel is scrolled by.
    pub help_scroll: u16,
    /// The details of the selected message are shown over everything.
    pub info_open: bool,
    /// With `info_open`: what the details are about, if not the selected message.
    pub subject: Option<Subject>,
    /// Lines the details window is scrolled by.
    pub info_scroll: u16,
    /// How far the details window can scroll, as measured by the last frame.
    pub info_max_scroll: std::cell::Cell<u16>,
    /// The message under the cursor in select mode.
    pub selected: Option<Snowflake>,
    /// The message the next one answers.
    pub reply_to: Option<Snowflake>,
    /// One of our messages whose text is being rewritten in the input (`m` in select mode).
    pub editing: Option<Snowflake>,
    /// Files sent with the next message.
    pub attachments: Vec<PathBuf>,
    /// How the next message is signed and encrypted (`:sign`, `:encrypt`).
    pub protection: Protection,
    /// The armored messages opened with Enter, by message.
    pub reveals: HashMap<Snowflake, Reveal>,
    pub status: Option<Status>,
    /// When `status` was last shown, to clear it after `STATUS_TTL`.
    pub(crate) status_since: Option<Instant>,
    /// How long `status` stays, when not `STATUS_TTL`.
    pub(crate) status_ttl: Option<Duration>,
    /// Your own status; unknown until READY.
    pub presence: Option<Availability>,
    /// The text behind your status, if there is one (and it is known).
    pub custom_status: Option<String>,
    /// `g` was typed: a second one goes to the top.
    pub pending_g: bool,
    /// `x` was typed on this message: a second one deletes it.
    pub pending_delete: Option<Snowflake>,
}

impl UiState {
    pub fn info(&mut self, text: impl Into<String>) {
        self.set_status(Status::Info(text.into()), None);
    }

    /// Like [`UiState::info`], for something that stays true for `ttl` unless replaced
    /// (a captcha waiting to be solved).
    pub fn info_for(&mut self, text: impl Into<String>, ttl: Duration) {
        self.set_status(Status::Info(text.into()), Some(ttl));
    }

    fn set_status(&mut self, status: Status, ttl: Option<Duration>) {
        self.status = Some(status);
        self.status_since = Some(Instant::now());
        self.status_ttl = ttl;
    }

    /// When the status line has to be cleared, if there is something in it.
    pub fn status_deadline(&self) -> Option<Instant> {
        self.status.as_ref()?;
        // A status set without `info`/`error` has no start: it expires from the first check.
        Some(self.status_since.unwrap_or_else(Instant::now) + self.status_ttl.unwrap_or(STATUS_TTL))
    }

    /// Clears the status line once `STATUS_TTL` has passed since it was shown.
    pub fn expire_status(&mut self, now: Instant) {
        if self
            .status_deadline()
            .is_some_and(|deadline| now >= deadline)
        {
            self.status = None;
            self.status_since = None;
            self.status_ttl = None;
        }
    }

    pub fn open_help(&mut self) {
        self.help_open = true;
        self.help_scroll = 0;
    }

    /// Shows the details of a user, a server or a channel in the details window.
    pub fn open_subject(&mut self, subject: Subject) {
        self.subject = Some(subject);
        self.open_info();
    }

    pub fn open_info(&mut self) {
        self.info_open = true;
        self.info_scroll = 0;
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.set_status(Status::Error(text.into()), None);
    }

    /// Shows a channel from its latest messages.
    pub fn open(&mut self, channel_id: Snowflake) {
        if self.current != Some(channel_id) {
            self.current = Some(channel_id);
            self.history = History::Idle;
            self.reply_to = None;
            self.editing = None;
            self.selected = None;
            self.protection = Protection::default();
            self.reveals.clear();
        }
        self.scroll = 0;
        self.focus = Focus::Messages;
    }

    pub fn toggle_guild(&mut self, guild_id: Snowflake) {
        if !self.expanded.remove(&guild_id) {
            self.expanded.insert(guild_id);
        }
    }

    /// Scrolls towards older messages; true if the top was reached.
    pub fn scroll_up(&mut self, lines: u16) -> bool {
        self.scroll = self
            .scroll
            .saturating_add(lines)
            .min(self.viewport.max_scroll);
        self.scroll == self.viewport.max_scroll
    }

    pub fn scroll_down(&mut self, lines: u16) {
        self.scroll = self.scroll.saturating_sub(lines);
    }

    pub fn half_page(&self) -> u16 {
        (self.viewport.height / 2).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_line_clears_after_its_delay() {
        let mut state = UiState::default();
        assert_eq!(state.status_deadline(), None);

        state.error("boom");
        let shown = state.status_since.unwrap();
        state.expire_status(shown + STATUS_TTL - Duration::from_millis(1));
        assert!(state.status.is_some());
        state.expire_status(shown + STATUS_TTL);
        assert_eq!(state.status, None);
        assert_eq!(state.status_deadline(), None);
    }

    #[test]
    fn a_status_can_stay_longer_until_replaced() {
        let mut state = UiState::default();
        let ttl = STATUS_TTL * 10;
        state.info_for("captcha", ttl);
        let shown = state.status_since.unwrap();
        state.expire_status(shown + STATUS_TTL);
        assert!(state.status.is_some());

        // What replaces it has the usual delay again.
        state.info("joined");
        let shown = state.status_since.unwrap();
        state.expire_status(shown + STATUS_TTL);
        assert_eq!(state.status, None);
    }

    #[test]
    fn a_new_message_restarts_the_delay() {
        let mut state = UiState::default();
        state.info("first");
        let first = state.status_deadline().unwrap();
        state.info("second");
        assert!(state.status_deadline().unwrap() >= first);
        assert_eq!(state.status, Some(Status::Info("second".to_owned())));
    }

    #[test]
    fn line_input_edits_at_cursor_with_multibyte_chars() {
        let mut input = LineInput::default();
        for c in "héo".chars() {
            input.insert(c);
        }
        input.left();
        input.insert('l');
        assert_eq!(input.text(), "hélo");
        input.backspace();
        input.backspace();
        assert_eq!(input.text(), "ho");
        assert_eq!(input.cursor(), 1);
        input.right();
        input.right();
        assert_eq!(input.cursor(), 2);
        assert_eq!(input.take(), "ho");
        assert!(input.is_empty());
        assert_eq!(input.cursor(), 0);
    }

    #[test]
    fn delete_word_forward_removes_spaces_then_the_word() {
        let mut input = LineInput::default();
        input.set("héllo  wörld foo\nbar".to_owned());
        for _ in 0..20 {
            input.left();
        }
        input.delete_word_forward();
        assert_eq!(input.text(), "  wörld foo\nbar");
        input.delete_word_forward();
        assert_eq!(input.text(), " foo\nbar");
        input.delete_word_forward();
        assert_eq!(input.text(), "\nbar", "stops at the line break");
        input.delete_word_forward();
        assert_eq!(input.text(), "bar");
        input.end();
        input.delete_word_forward();
        assert_eq!(input.text(), "bar", "nothing after the cursor");
        assert_eq!(input.cursor(), 3);
    }

    #[test]
    fn replace_range_swaps_the_word_before_the_cursor() {
        let mut input = LineInput::default();
        input.set("attach ~/dé tail".to_owned());
        for _ in 0..5 {
            input.left();
        }
        assert_eq!(input.before_cursor(), "attach ~/dé");
        input.replace_range(7, "~/déjà/");
        assert_eq!(input.text(), "attach ~/déjà/ tail");
        assert_eq!(input.cursor(), 14);
    }

    #[test]
    fn home_and_end_stay_on_the_current_line() {
        let mut input = LineInput::default();
        input.set("ab\ncde\nf".to_owned());
        assert_eq!(input.line_count(), 3);
        input.left();
        input.left();
        assert_eq!(input.line_col(), (1, 3));
        input.home();
        assert_eq!(input.line_col(), (1, 0));
        input.end();
        assert_eq!(input.line_col(), (1, 3));
        input.end();
        assert_eq!(input.line_col(), (1, 3));
        input.right();
        input.end();
        assert_eq!(input.line_col(), (2, 1));
        input.home();
        input.home();
        assert_eq!(input.line_col(), (2, 0));
    }

    #[test]
    fn opening_another_channel_resets_scroll_and_history() {
        let mut state = UiState {
            viewport: Viewport {
                height: 10,
                max_scroll: 30,
                ..Viewport::default()
            },
            ..UiState::default()
        };
        state.open(Snowflake(1));
        state.history = History::Exhausted;
        assert!(!state.scroll_up(12));
        assert!(state.scroll_up(100), "clamped to the top");
        assert_eq!(state.scroll, 30);

        state.open(Snowflake(1));
        assert_eq!(state.scroll, 0);
        assert_eq!(state.history, History::Exhausted, "same channel keeps it");
        state.open(Snowflake(2));
        assert_eq!(state.history, History::Idle);
        assert_eq!(state.focus, Focus::Messages);
    }

    #[test]
    fn toggles_guilds() {
        let mut state = UiState::default();
        state.toggle_guild(Snowflake(10));
        assert!(state.expanded.contains(&Snowflake(10)));
        state.toggle_guild(Snowflake(10));
        assert!(state.expanded.is_empty());
    }
}
