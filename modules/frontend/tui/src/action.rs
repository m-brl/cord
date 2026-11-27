//! What a key does to the state, and which network work it asks for. Pure.

use std::path::PathBuf;

use cord_core::cache::Cache;
use cord_core::model::{Snowflake, Status as Availability};
use cord_gpg::{Fingerprint, Protection};

use crate::search::{self, Target};
use crate::sidebar::{self, Entry};
use crate::state::{Focus, History, Mode, Reveal, UiState};
use crate::{commands, complete, help};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Down,
    Up,
    Top,
    Bottom,
    HalfPageDown,
    HalfPageUp,
    /// First `g` of `gg`.
    PendingG,
    FocusSidebar,
    ToggleFocus,
    /// Opens the channel or toggles the guild under the sidebar cursor.
    Activate,
    Insert,
    /// `s`: selects a message, to act on it.
    Select,
    /// In select mode, `r`: answers the selected message.
    Reply,
    /// In select mode, Enter: opens the selected PGP message, or hides it again.
    Reveal,
    Command,
    /// `/`: search people, channels and servers.
    Search,
    /// Back to normal mode.
    Cancel,
    Type(char),
    Backspace,
    /// Ctrl+Delete: deletes the next word.
    DeleteWord,
    CursorLeft,
    CursorRight,
    CursorHome,
    CursorEnd,
    /// Line break in the message being written.
    Newline,
    /// Sends the message, or runs the command.
    Submit,
    Quit,
    /// Tab on the command line.
    Complete,
    ShowHelp,
    CloseHelp,
    /// `M`: shows or hides the members of the open channel.
    ToggleMembers,
    /// Ctrl+V: attaches the files or the image of the clipboard.
    PasteClipboard,
}

/// Work for the network, run outside of the UI loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Open(Snowflake),
    FetchOlder {
        channel_id: Snowflake,
        before: Option<Snowflake>,
    },
    Send {
        channel_id: Snowflake,
        text: String,
        attachments: Vec<PathBuf>,
        /// The message this one answers.
        reply_to: Option<Snowflake>,
        /// Signed and/or encrypted, if asked for.
        protection: Protection,
    },
    /// Reads the clipboard for files or an image, to attach them.
    PasteClipboard,
    /// Opens an armored message (decrypts it, checks its signature) written by `author`.
    Reveal {
        message_id: Snowflake,
        content: String,
        author: Snowflake,
    },
    /// `text` is shown behind the status: `None` leaves it as it is, an empty one clears it.
    SetStatus {
        status: Availability,
        text: Option<String>,
    },
    /// Remembers that a guild or DM is starred, or no longer.
    SetStar {
        id: Snowflake,
        starred: bool,
    },
    /// Links a user to a key of the local keyring; `name` is what the user is called.
    GpgLink {
        user_id: Snowflake,
        name: String,
        fingerprint: Fingerprint,
    },
    Quit,
}

pub fn apply(action: Action, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    if action != Action::PendingG {
        state.pending_g = false;
    }
    if action != Action::Complete {
        state.completion = None;
    }
    if state.help_open {
        return help_action(action, state);
    }
    match action {
        Action::Quit => return Some(Effect::Quit),
        Action::PendingG => state.pending_g = true,
        Action::FocusSidebar => state.focus = Focus::Sidebar,
        Action::ToggleFocus => {
            state.focus = match state.focus {
                Focus::Sidebar => Focus::Messages,
                Focus::Messages => Focus::Sidebar,
            }
        }
        Action::Insert if state.current.is_some() => state.mode = Mode::Insert,
        Action::Insert => state.error("open a channel first"),
        Action::Select => start_select(state, cache),
        Action::Reply if state.mode == Mode::Select => {
            state.reply_to = state.selected.take();
            state.mode = Mode::Insert;
            state.info("replying: Enter sends, Esc then Esc again drops the reply");
        }
        Action::Reply => {}
        Action::Reveal if state.mode == Mode::Select => return reveal(state, cache),
        Action::Reveal => {}
        Action::Command => {
            state.mode = Mode::Command;
            state.command.take();
        }
        Action::Search => {
            state.mode = Mode::Search;
            state.search.take();
            state.search_selected = 0;
        }
        // Escape in normal mode first closes the members panel.
        Action::Cancel if state.mode == Mode::Normal && state.members_open => {
            state.members_open = false;
        }
        Action::Cancel => {
            // Then it drops the reply that was being prepared.
            if state.mode == Mode::Normal {
                state.reply_to = None;
            }
            state.selected = None;
            state.mode = Mode::Normal;
        }
        Action::ToggleMembers if state.current.is_some() => {
            state.members_open = !state.members_open;
        }
        Action::ToggleMembers => state.error("open a channel first"),
        Action::PasteClipboard => return paste_clipboard(state),
        Action::ShowHelp => state.open_help(),
        Action::CloseHelp => {}
        Action::Complete if state.mode == Mode::Command => {
            complete::complete(&mut state.command, &mut state.completion);
        }
        Action::Complete => {}
        Action::Down | Action::Up if state.mode == Mode::Search => {
            let last = search::results(cache, state.search.text())
                .len()
                .saturating_sub(1);
            state.search_selected = if action == Action::Down {
                (state.search_selected + 1).min(last)
            } else {
                state.search_selected.saturating_sub(1)
            };
        }
        Action::Down | Action::Up | Action::Top | Action::Bottom if state.mode == Mode::Select => {
            return move_selection(action, state, cache);
        }
        Action::Type(c) => {
            editor(state).insert(c);
            state.search_selected = 0;
        }
        Action::Newline if state.mode == Mode::Insert => state.input.insert('\n'),
        Action::Newline => {}
        Action::Backspace => {
            editor(state).backspace();
            state.search_selected = 0;
        }
        Action::DeleteWord => {
            editor(state).delete_word_forward();
            state.search_selected = 0;
        }
        Action::CursorLeft => editor(state).left(),
        Action::CursorRight => editor(state).right(),
        Action::CursorHome => editor(state).home(),
        Action::CursorEnd => editor(state).end(),
        Action::Submit => return submit(state, cache),
        Action::Activate if state.focus == Focus::Sidebar => return activate(state, cache),
        Action::Activate => {}
        _ => match state.focus {
            Focus::Sidebar => navigate_sidebar(action, state, cache),
            Focus::Messages => return scroll_messages(action, state, cache),
        },
    }
    None
}

/// Keys while the help panel is open: scroll, close, or quit.
fn help_action(action: Action, state: &mut UiState) -> Option<Effect> {
    match action {
        Action::Quit => return Some(Effect::Quit),
        Action::CloseHelp | Action::Cancel => state.help_open = false,
        Action::Down => {
            state.help_scroll = state.help_scroll.saturating_add(1).min(help::max_scroll())
        }
        Action::Up => state.help_scroll = state.help_scroll.saturating_sub(1),
        _ => {}
    }
    None
}

/// What a terminal paste does. Text goes into the field being edited. An empty paste is
/// what terminals send when the clipboard holds no text, so it means files or an image;
/// a paste that is only `file://` links (a dropped file) attaches those files.
pub fn paste(text: &str, state: &mut UiState) -> Option<Effect> {
    if text.trim().is_empty() {
        return paste_clipboard(state);
    }
    let files = crate::clipboard::parse_file_uris(text);
    if !files.is_empty() && matches!(state.mode, Mode::Normal | Mode::Insert) && !state.help_open {
        if state.current.is_none() {
            state.error("open a channel first");
        } else {
            commands::attach_files(state, files);
        }
        return None;
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    match state.mode {
        Mode::Insert => text.chars().for_each(|c| state.input.insert(c)),
        // These are one-line fields.
        Mode::Command | Mode::Search => {
            let editor = editor(state);
            text.chars()
                .map(|c| if c == '\n' { ' ' } else { c })
                .for_each(|c| editor.insert(c));
            state.search_selected = 0;
        }
        Mode::Normal | Mode::Select => {}
    }
    None
}

/// Asks for the files or the image of the clipboard, to go with the next message.
fn paste_clipboard(state: &mut UiState) -> Option<Effect> {
    if !matches!(state.mode, Mode::Normal | Mode::Insert) || state.help_open {
        return None;
    }
    if state.current.is_none() {
        state.error("open a channel first");
        return None;
    }
    state.info("reading the clipboard…");
    Some(Effect::PasteClipboard)
}

/// The field typed into in the current mode.
fn editor(state: &mut UiState) -> &mut crate::state::LineInput {
    match state.mode {
        Mode::Command => &mut state.command,
        Mode::Search => &mut state.search,
        _ => &mut state.input,
    }
}

fn submit(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    match state.mode {
        Mode::Normal => None,
        Mode::Command => {
            state.mode = Mode::Normal;
            let line = state.command.take();
            commands::run(&line, state, cache)
        }
        Mode::Search => {
            state.mode = Mode::Normal;
            let query = state.search.take();
            let hit = search::results(cache, &query)
                .into_iter()
                .nth(state.search_selected);
            let Some(hit) = hit else {
                state.error("no match");
                return None;
            };
            match hit.target {
                Target::Channel(id) => {
                    state.open(id);
                    Some(Effect::Open(id))
                }
                Target::Guild(id) => {
                    state.expanded.insert(id);
                    state.focus = Focus::Sidebar;
                    let entries = sidebar::entries(cache, &state.expanded, &state.starred);
                    let at = entries
                        .iter()
                        .position(|e| matches!(e, Entry::Guild { id: g, .. } if *g == id));
                    if let Some(at) = at {
                        state.cursor = at;
                    }
                    None
                }
            }
        }
        Mode::Select => None,
        Mode::Insert => {
            let channel_id = state.current?;
            if state.input.text().trim().is_empty() && state.attachments.is_empty() {
                return None;
            }
            if state.protection.encrypt && !state.attachments.is_empty() {
                state.error("files are not encrypted: :detach them, or :encrypt again to undo");
                return None;
            }
            state.scroll = 0;
            Some(Effect::Send {
                channel_id,
                text: state.input.take(),
                attachments: std::mem::take(&mut state.attachments),
                reply_to: state.reply_to.take(),
                protection: std::mem::take(&mut state.protection),
            })
        }
    }
}

/// Enter on the selected message: opens it if it is a PGP message, hides it if it is open.
fn reveal(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let channel_id = state.current?;
    let id = state.selected?;
    let message = cache.messages().get(channel_id, id)?;
    if cord_gpg::armor(&message.content).is_none() {
        state.info("not a PGP message");
        return None;
    }
    // Also cancels an opening that is still running: its result is dropped.
    if state.reveals.remove(&id).is_some() {
        state.info("hidden");
        return None;
    }
    state.reveals.insert(id, Reveal::Pending);
    state.info("opening… (gpg may ask for your passphrase)");
    Some(Effect::Reveal {
        message_id: id,
        content: message.content.clone(),
        author: message.author.id,
    })
}

/// `s`: starts on the newest message of the channel.
fn start_select(state: &mut UiState, cache: &Cache) {
    let Some(channel_id) = state.current else {
        state.error("open a channel first");
        return;
    };
    let Some(newest) = cache.messages().in_channel(channel_id).last() else {
        state.error("no message to select");
        return;
    };
    state.selected = Some(newest.id);
    state.focus = Focus::Messages;
    state.mode = Mode::Select;
    state.info("select: j k move, Enter opens a PGP message, r reply, Esc cancels");
}

/// Moves the cursor over the messages; at the oldest one, asks for older ones.
fn move_selection(action: Action, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let channel_id = state.current?;
    let ids: Vec<_> = cache
        .messages()
        .in_channel(channel_id)
        .map(|m| m.id)
        .collect();
    let last = ids.len().checked_sub(1)?;
    let at = ids
        .iter()
        .position(|id| Some(*id) == state.selected)
        .unwrap_or(last);
    let to = match action {
        Action::Down => (at + 1).min(last),
        Action::Up => at.saturating_sub(1),
        Action::Top => 0,
        _ => last,
    };
    state.selected = Some(ids[to]);
    if to == 0 && action != Action::Down && action != Action::Bottom {
        fetch_older(state, cache)
    } else {
        None
    }
}

fn activate(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let entries = sidebar::entries(cache, &state.expanded, &state.starred);
    let index = sidebar::clamp(&entries, state.cursor)?;
    state.cursor = index;
    match &entries[index] {
        Entry::Guild { id, .. } => {
            state.toggle_guild(*id);
            None
        }
        Entry::Dm { id, .. } | Entry::Channel { id, .. } | Entry::Thread { id, .. } => {
            state.open(*id);
            Some(Effect::Open(*id))
        }
        Entry::Header(_) | Entry::Category(_) | Entry::Forum(_) => None,
    }
}

fn navigate_sidebar(action: Action, state: &mut UiState, cache: &Cache) {
    let entries = sidebar::entries(cache, &state.expanded, &state.starred);
    let cursor = state.cursor;
    let half = usize::from(state.half_page());
    let moved = match action {
        Action::Down => sidebar::next(&entries, cursor),
        Action::Up => sidebar::previous(&entries, cursor),
        Action::Top => sidebar::first(&entries),
        Action::Bottom => sidebar::last(&entries),
        Action::HalfPageDown => sidebar::clamp(&entries, cursor.saturating_add(half)),
        Action::HalfPageUp => sidebar::clamp(&entries, cursor.saturating_sub(half)),
        _ => None,
    };
    if let Some(index) = moved {
        state.cursor = index;
    }
}

fn scroll_messages(action: Action, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let half = state.half_page();
    let reached_top = match action {
        Action::Down => {
            state.scroll_down(1);
            false
        }
        Action::HalfPageDown => {
            state.scroll_down(half);
            false
        }
        Action::Bottom => {
            state.scroll = 0;
            false
        }
        Action::Up => state.scroll_up(1),
        Action::HalfPageUp => state.scroll_up(half),
        Action::Top => state.scroll_up(u16::MAX),
        _ => false,
    };
    if reached_top {
        fetch_older(state, cache)
    } else {
        None
    }
}

/// At the top of the view: asks for the page before the oldest cached message.
fn fetch_older(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let channel_id = state.current?;
    if state.history != History::Idle {
        return None;
    }
    state.history = History::Loading;
    let before = cache.messages().in_channel(channel_id).next().map(|m| m.id);
    Some(Effect::FetchOlder { channel_id, before })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Viewport;
    use crate::test_support::{DM, GENERAL, GUILD, cache, message};

    #[test]
    fn members_panel_toggles_and_escape_closes_it_before_the_reply() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::ToggleMembers, &mut state, &cache);
        assert!(!state.members_open, "no channel open");
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));

        state.open(GENERAL);
        state.reply_to = Some(Snowflake(7));
        apply(Action::ToggleMembers, &mut state, &cache);
        assert!(state.members_open);
        apply(Action::Cancel, &mut state, &cache);
        assert!(!state.members_open);
        assert_eq!(
            state.reply_to,
            Some(Snowflake(7)),
            "first Esc only closed it"
        );
        apply(Action::Cancel, &mut state, &cache);
        assert_eq!(state.reply_to, None);

        apply(Action::ToggleMembers, &mut state, &cache);
        apply(Action::ToggleMembers, &mut state, &cache);
        assert!(!state.members_open);
    }

    #[test]
    fn search_opens_a_channel_or_a_guild() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::Search, &mut state, &cache);
        assert_eq!(state.mode, Mode::Search);
        for c in "#gen".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        let effect = apply(Action::Submit, &mut state, &cache);
        assert_eq!(effect, Some(Effect::Open(GENERAL)));
        assert_eq!(state.current, Some(GENERAL));
        assert_eq!(state.mode, Mode::Normal);

        apply(Action::Search, &mut state, &cache);
        for c in "*my".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        assert_eq!(apply(Action::Submit, &mut state, &cache), None);
        assert!(state.expanded.contains(&GUILD));
        assert_eq!(state.focus, Focus::Sidebar);

        apply(Action::Search, &mut state, &cache);
        apply(Action::Type('#'), &mut state, &cache);
        apply(Action::Type('z'), &mut state, &cache);
        assert_eq!(apply(Action::Submit, &mut state, &cache), None);
        assert!(state.status.is_some());
    }

    #[test]
    fn sidebar_expands_guilds_and_opens_channels() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::Down, &mut state, &cache);
        assert_eq!(state.cursor, 3, "from the DM to the guild");
        assert_eq!(apply(Action::Activate, &mut state, &cache), None);
        assert!(state.expanded.contains(&GUILD));

        apply(Action::Down, &mut state, &cache);
        assert_eq!(
            apply(Action::Activate, &mut state, &cache),
            Some(Effect::Open(GENERAL))
        );
        assert_eq!(state.current, Some(GENERAL));
        assert_eq!(state.focus, Focus::Messages);

        apply(Action::FocusSidebar, &mut state, &cache);
        apply(Action::Top, &mut state, &cache);
        assert_eq!(
            apply(Action::Activate, &mut state, &cache),
            Some(Effect::Open(DM))
        );
    }

    #[test]
    fn insert_needs_a_channel_and_sends_non_blank_text() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::Insert, &mut state, &cache);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.status.is_some());

        state.open(DM);
        apply(Action::Insert, &mut state, &cache);
        assert_eq!(state.mode, Mode::Insert);
        apply(Action::Type(' '), &mut state, &cache);
        assert_eq!(apply(Action::Submit, &mut state, &cache), None);
        apply(Action::Type('y'), &mut state, &cache);
        assert_eq!(
            apply(Action::Submit, &mut state, &cache),
            Some(Effect::Send {
                channel_id: DM,
                text: " y".to_owned(),
                attachments: Vec::new(),
                reply_to: None,
                protection: Protection::default(),
            })
        );
        assert!(state.input.is_empty());
        assert_eq!(state.mode, Mode::Insert, "stays in insert mode");
    }

    #[test]
    fn empty_paste_asks_for_the_clipboard_image() {
        let mut state = UiState::default();
        assert_eq!(paste("", &mut state), None, "no channel open");
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));

        state.open(DM);
        state.mode = Mode::Insert;
        assert_eq!(paste("", &mut state), Some(Effect::PasteClipboard));
        assert_eq!(paste(" \n", &mut state), Some(Effect::PasteClipboard));
        assert_eq!(
            apply(Action::PasteClipboard, &mut state, &cache()),
            Some(Effect::PasteClipboard)
        );
        state.mode = Mode::Command;
        assert_eq!(paste("", &mut state), None, "only while writing a message");
    }

    #[test]
    fn pasted_file_links_are_attached() {
        let dir = std::env::temp_dir().join(format!("cord-paste-links-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("my photo.png");
        std::fs::write(&file, "x").unwrap();
        let link = format!("file://{}", file.to_string_lossy().replace(' ', "%20"));

        let mut state = UiState::default();
        state.open(DM);
        state.mode = Mode::Insert;
        assert_eq!(paste(&format!("{link}\n"), &mut state), None);
        assert_eq!(state.attachments, [file]);
        assert!(state.input.is_empty(), "the link is not typed");

        // Typing the link in a command is plain text.
        state.mode = Mode::Command;
        paste(&link, &mut state);
        assert_eq!(state.attachments.len(), 1);
        assert_eq!(state.command.text(), link);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pasted_text_is_inserted_where_the_cursor_is() {
        let mut state = UiState::default();
        state.open(DM);
        state.mode = Mode::Insert;
        assert_eq!(paste("a\r\nb", &mut state), None);
        assert_eq!(state.input.text(), "a\nb", "a paste does not send");

        state.mode = Mode::Command;
        paste("help\nme", &mut state);
        assert_eq!(state.command.text(), "help me");

        state.mode = Mode::Normal;
        paste("x", &mut state);
        assert_eq!(state.input.text(), "a\nb");
    }

    #[test]
    fn attached_files_are_sent_with_the_message_even_without_text() {
        let dir = std::env::temp_dir().join(format!("cord-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("first file.txt");
        let second = dir.join("second.txt");
        std::fs::write(&first, "1").unwrap();
        std::fs::write(&second, "2").unwrap();

        let cache = cache();
        let mut state = UiState::default();
        state.open(DM);
        let command = |state: &mut UiState, text: &str| {
            apply(Action::Command, state, &cache);
            for c in text.chars() {
                apply(Action::Type(c), state, &cache);
            }
            apply(Action::Submit, state, &cache);
        };
        command(&mut state, &format!("attach {}", first.display()));
        command(&mut state, &format!("attach {}", second.display()));
        command(&mut state, &format!("attach {}", dir.display()));
        assert!(
            matches!(state.status, Some(crate::state::Status::Error(_))),
            "a directory"
        );
        command(&mut state, "attach /no/such/file");
        assert_eq!(state.attachments, [first.clone(), second.clone()]);

        command(&mut state, "detach 1");
        assert_eq!(state.attachments, std::slice::from_ref(&second));
        command(&mut state, "detach 7");
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
        command(&mut state, &format!("attach {}", first.display()));
        command(&mut state, "detach");
        assert_eq!(state.attachments, std::slice::from_ref(&second));

        apply(Action::Insert, &mut state, &cache);
        assert_eq!(
            apply(Action::Submit, &mut state, &cache),
            Some(Effect::Send {
                channel_id: DM,
                text: String::new(),
                attachments: vec![second],
                reply_to: None,
                protection: Protection::default(),
            }),
            "files alone are enough"
        );
        assert!(state.attachments.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tab_completes_the_command_and_any_other_key_ends_the_completion() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::Command, &mut state, &cache);
        for c in "at".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        apply(Action::Complete, &mut state, &cache);
        assert_eq!(state.command.text(), "attach ");

        let mut state = UiState::default();
        apply(Action::Command, &mut state, &cache);
        apply(Action::Complete, &mut state, &cache);
        assert!(state.completion.is_some(), "several commands match");
        apply(Action::Complete, &mut state, &cache);
        assert_eq!(state.command.text(), "attach ");
        apply(Action::Type('x'), &mut state, &cache);
        assert!(state.completion.is_none());
    }

    #[test]
    fn help_takes_the_keys_until_closed() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::ShowHelp, &mut state, &cache);
        assert!(state.help_open);
        apply(Action::Down, &mut state, &cache);
        assert_eq!(
            (state.help_scroll, state.cursor),
            (1, 0),
            "scrolls the help"
        );
        apply(Action::Up, &mut state, &cache);
        apply(Action::Up, &mut state, &cache);
        assert_eq!(state.help_scroll, 0);
        assert_eq!(apply(Action::Quit, &mut state, &cache), Some(Effect::Quit));
        apply(Action::CloseHelp, &mut state, &cache);
        assert!(!state.help_open);
    }

    #[test]
    fn commands_quit_or_complain() {
        let cache = cache();
        let mut state = UiState::default();
        let mut run = |text: &str| {
            apply(Action::Command, &mut state, &cache);
            for c in text.chars() {
                apply(Action::Type(c), &mut state, &cache);
            }
            apply(Action::Submit, &mut state, &cache)
        };
        assert_eq!(run("q"), Some(Effect::Quit));
        assert_eq!(run("nope"), None);
        assert_eq!(state.mode, Mode::Normal);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }

    #[test]
    fn scrolling_to_the_top_fetches_older_messages_once() {
        let mut cache = cache();
        let mut oldest = message(DM, None, 2, "old");
        oldest.id = Snowflake(7);
        cache.messages_mut().insert_many([oldest]);
        let mut state = UiState {
            viewport: Viewport {
                height: 10,
                max_scroll: 5,
                ..Viewport::default()
            },
            ..UiState::default()
        };
        state.open(DM);
        assert_eq!(apply(Action::Up, &mut state, &cache), None);
        assert_eq!(
            apply(Action::Top, &mut state, &cache),
            Some(Effect::FetchOlder {
                channel_id: DM,
                before: Some(Snowflake(7))
            })
        );
        assert_eq!(state.history, History::Loading);
        assert_eq!(
            apply(Action::Up, &mut state, &cache),
            None,
            "already loading"
        );
        apply(Action::Bottom, &mut state, &cache);
        assert_eq!(state.scroll, 0);
    }

    fn with_messages(ids: &[u64]) -> Cache {
        let mut cache = cache();
        cache.messages_mut().insert_many(ids.iter().map(|id| {
            let mut m = message(DM, None, 2, "hello");
            m.id = Snowflake(*id);
            m
        }));
        cache
    }

    #[test]
    fn s_selects_a_message_and_r_makes_the_next_one_answer_it() {
        let cache = with_messages(&[7, 8, 9]);
        let mut state = UiState::default();
        apply(Action::Select, &mut state, &cache);
        assert_eq!(state.mode, Mode::Normal, "needs a channel");
        assert!(state.status.is_some());

        state.open(DM);
        apply(Action::Select, &mut state, &cache);
        assert_eq!(state.mode, Mode::Select);
        assert_eq!(state.selected, Some(Snowflake(9)), "starts on the newest");

        apply(Action::Up, &mut state, &cache);
        assert_eq!(state.selected, Some(Snowflake(8)));
        apply(Action::Down, &mut state, &cache);
        apply(Action::Down, &mut state, &cache);
        assert_eq!(state.selected, Some(Snowflake(9)), "stops at the newest");
        apply(Action::Top, &mut state, &cache);
        assert_eq!(state.selected, Some(Snowflake(7)));

        assert_eq!(apply(Action::Reply, &mut state, &cache), None);
        assert_eq!(state.mode, Mode::Insert);
        assert_eq!(state.reply_to, Some(Snowflake(7)));
        assert_eq!(state.selected, None);

        apply(Action::Type('y'), &mut state, &cache);
        assert_eq!(
            apply(Action::Submit, &mut state, &cache),
            Some(Effect::Send {
                channel_id: DM,
                text: "y".to_owned(),
                attachments: Vec::new(),
                reply_to: Some(Snowflake(7)),
                protection: Protection::default(),
            })
        );
        assert_eq!(state.reply_to, None, "only the next message answers");
    }

    #[test]
    fn selecting_without_messages_complains_and_escape_cancels() {
        let mut state = UiState::default();
        state.open(DM);
        apply(Action::Select, &mut state, &cache());
        assert_eq!(state.mode, Mode::Normal);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));

        let cache = with_messages(&[7]);
        apply(Action::Select, &mut state, &cache);
        apply(Action::Cancel, &mut state, &cache);
        assert_eq!(
            (state.mode, state.selected, state.reply_to),
            (Mode::Normal, None, None)
        );

        state.reply_to = Some(Snowflake(7));
        apply(Action::Cancel, &mut state, &cache);
        assert_eq!(state.reply_to, None, "Esc in normal mode drops the reply");
        state.reply_to = Some(Snowflake(7));
        state.mode = Mode::Insert;
        apply(Action::Cancel, &mut state, &cache);
        assert_eq!(
            state.reply_to,
            Some(Snowflake(7)),
            "leaving insert keeps it"
        );

        state.open(GENERAL);
        assert_eq!(state.reply_to, None, "another channel forgets it");
    }

    #[test]
    fn reaching_the_oldest_selected_message_fetches_older_ones() {
        let cache = with_messages(&[7, 8]);
        let mut state = UiState::default();
        state.open(DM);
        apply(Action::Select, &mut state, &cache);
        assert_eq!(
            apply(Action::Up, &mut state, &cache),
            Some(Effect::FetchOlder {
                channel_id: DM,
                before: Some(Snowflake(7))
            }),
            "reaching the oldest message asks for older ones"
        );
        assert_eq!(state.selected, Some(Snowflake(7)));
        assert_eq!(
            apply(Action::Up, &mut state, &cache),
            None,
            "already loading"
        );
    }

    #[test]
    fn any_other_action_cancels_a_pending_g() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::PendingG, &mut state, &cache);
        assert!(state.pending_g);
        apply(Action::Down, &mut state, &cache);
        assert!(!state.pending_g);
    }

    fn with_pgp_message() -> Cache {
        let mut cache = cache();
        cache.messages_mut().insert_many([
            {
                let mut m = message(DM, None, 2, "-----BEGIN PGP MESSAGE-----\n\nhQEMA...");
                m.id = Snowflake(7);
                m
            },
            {
                let mut m = message(DM, None, 2, "clear");
                m.id = Snowflake(8);
                m
            },
        ]);
        cache
    }

    #[test]
    fn enter_opens_a_pgp_message_then_hides_it_again() {
        let cache = with_pgp_message();
        let mut state = UiState::default();
        state.open(DM);
        apply(Action::Select, &mut state, &cache);
        apply(Action::Up, &mut state, &cache);
        assert_eq!(state.selected, Some(Snowflake(7)));

        let effect = apply(Action::Reveal, &mut state, &cache);
        assert!(
            matches!(&effect, Some(Effect::Reveal { message_id, author, content })
                if *message_id == Snowflake(7) && *author == Snowflake(2) && content.starts_with("-----BEGIN PGP")),
            "{effect:?}"
        );
        assert_eq!(state.reveals.get(&Snowflake(7)), Some(&Reveal::Pending));

        // Enter again, before the answer: cancels it.
        assert_eq!(apply(Action::Reveal, &mut state, &cache), None);
        assert!(state.reveals.is_empty());
    }

    #[test]
    fn enter_on_a_clear_message_does_nothing() {
        let cache = with_pgp_message();
        let mut state = UiState::default();
        state.open(DM);
        apply(Action::Select, &mut state, &cache);
        assert_eq!(state.selected, Some(Snowflake(8)));
        assert_eq!(apply(Action::Reveal, &mut state, &cache), None);
        assert!(state.reveals.is_empty());
    }

    #[test]
    fn leaving_the_channel_forgets_the_clear_text_and_the_protection() {
        let mut state = UiState::default();
        state.open(DM);
        state.reveals.insert(Snowflake(7), Reveal::Pending);
        state.protection.encrypt = true;
        state.open(GENERAL);
        assert!(state.reveals.is_empty());
        assert!(state.protection.is_none());
    }

    #[test]
    fn the_protection_goes_with_the_message_once() {
        let cache = cache();
        let mut state = UiState::default();
        state.open(DM);
        state.mode = Mode::Insert;
        state.input.set("hi".to_owned());
        state.protection = Protection {
            encrypt: true,
            sign: true,
        };
        let effect = apply(Action::Submit, &mut state, &cache);
        assert!(
            matches!(effect, Some(Effect::Send { protection, .. }) if protection.encrypt && protection.sign)
        );
        assert!(state.protection.is_none());
    }

    #[test]
    fn files_cannot_be_encrypted() {
        let cache = cache();
        let mut state = UiState::default();
        state.open(DM);
        state.mode = Mode::Insert;
        state.input.set("hi".to_owned());
        state.attachments.push(PathBuf::from("/tmp/a.txt"));
        state.protection.encrypt = true;
        assert_eq!(apply(Action::Submit, &mut state, &cache), None);
        assert_eq!(state.input.text(), "hi", "nothing is lost");
        assert!(state.protection.encrypt);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }
}
