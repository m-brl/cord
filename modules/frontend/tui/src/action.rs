//! What a key does to the state, and which network work it asks for. Pure.

use std::path::PathBuf;

use cord_core::cache::Cache;
use cord_core::model::{Snowflake, Status as Availability};

use crate::search::{self, Target};
use crate::sidebar::{self, Entry};
use crate::state::{Focus, History, Mode, UiState};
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
        Action::Command => {
            state.mode = Mode::Command;
            state.command.take();
        }
        Action::Search => {
            state.mode = Mode::Search;
            state.search.take();
            state.search_selected = 0;
        }
        Action::Cancel => state.mode = Mode::Normal,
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
        Mode::Insert => {
            let channel_id = state.current?;
            if state.input.text().trim().is_empty() && state.attachments.is_empty() {
                return None;
            }
            state.scroll = 0;
            Some(Effect::Send {
                channel_id,
                text: state.input.take(),
                attachments: std::mem::take(&mut state.attachments),
            })
        }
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
            })
        );
        assert!(state.input.is_empty());
        assert_eq!(state.mode, Mode::Insert, "stays in insert mode");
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

    #[test]
    fn any_other_action_cancels_a_pending_g() {
        let cache = cache();
        let mut state = UiState::default();
        apply(Action::PendingG, &mut state, &cache);
        assert!(state.pending_g);
        apply(Action::Down, &mut state, &cache);
        assert!(!state.pending_g);
    }
}
