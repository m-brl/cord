//! What a key does to the state, and which network work it asks for. Pure.

use std::path::PathBuf;

use cord_core::cache::Cache;
use cord_core::model::{ChannelType, Snowflake, Status as Availability};
use cord_gpg::{Fingerprint, Protection};

use crate::search::{self, Target};
use crate::sidebar::{self, Entry};
use crate::state::{EventsWindow, Focus, History, Mode, Reveal, Subject, UiState};
use crate::{commands, complete, help, members, mentions, snippets};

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
    /// In select mode, `m`: rewrites the selected message, if it is ours.
    Edit,
    /// In select mode, `x`: deletes the selected message, if it is ours (asks to press again).
    Delete,
    /// In select mode, Enter: opens the selected PGP message, or hides it again.
    Reveal,
    /// In select mode, `i`: shows everything about the selected message.
    ShowInfo,
    CloseInfo,
    /// `i` on the sidebar or the members: shows the profile, server or channel under the
    /// cursor.
    ShowDetails,
    /// In select mode or in the details, `d`: saves the attachments of the selected message.
    Download,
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
    /// `l` in the events window: interested in the event under the cursor (again, no more).
    Interested,
    /// Closes the events window.
    CloseEvents,
}

/// Work for the network, run outside of the UI loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Open(Snowflake),
    /// Replaces the text of one of our messages.
    Edit {
        channel_id: Snowflake,
        message_id: Snowflake,
        text: String,
        /// Signed and/or encrypted, if asked for.
        protection: Protection,
    },
    /// Deletes one of our messages.
    Delete {
        channel_id: Snowflake,
        message_id: Snowflake,
    },
    /// Opens (creating it if need be) the DM with a user, then shows it.
    OpenDm {
        user_id: Snowflake,
        name: String,
    },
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
    /// Saves attachments, as (file name, url), into the downloads folder.
    Download(Vec<(String, String)>),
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
    /// Says whether we are interested in an event; `name` is what the event is called.
    SetInterest {
        guild_id: Snowflake,
        event_id: Snowflake,
        name: String,
        interested: bool,
    },
    /// Asks which events of a guild we are already interested in.
    LoadInterest(Snowflake),
    /// Joins the server an invite (a code or a link) leads to.
    JoinGuild(String),
    /// Creates a server of our own with this name.
    CreateGuild(String),
    /// Links a user to a key of the local keyring; `name` is what the user is called.
    GpgLink {
        user_id: Snowflake,
        name: String,
        fingerprint: Fingerprint,
    },
    Quit,
    /// Forgets the saved token, then leaves.
    Disconnect,
}

pub fn apply(action: Action, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    if action != Action::PendingG {
        state.pending_g = false;
    }
    if action != Action::Delete {
        state.pending_delete = None;
    }
    if action != Action::Complete {
        state.completion = None;
    }
    if state.help_open {
        return help_action(action, state);
    }
    if state.events.is_some() {
        return events_action(action, state, cache);
    }
    if state.info_open {
        return info_action(action, state, cache);
    }
    match action {
        Action::Quit => return Some(Effect::Quit),
        Action::PendingG => state.pending_g = true,
        Action::FocusSidebar => state.focus = Focus::Sidebar,
        Action::ToggleFocus => {
            state.focus = match state.focus {
                Focus::Sidebar => Focus::Messages,
                Focus::Messages | Focus::Members => Focus::Sidebar,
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
        Action::Edit if state.mode == Mode::Select => start_edit(state, cache),
        Action::Edit => {}
        Action::Delete if state.mode == Mode::Select => return delete(state, cache),
        Action::Delete => {}
        Action::Reveal if state.mode == Mode::Select => return reveal(state, cache),
        Action::Reveal => {}
        Action::ShowInfo if state.mode == Mode::Select && state.selected.is_some() => {
            state.open_info();
        }
        Action::ShowDetails => match details_subject(state, cache) {
            Some(subject) => state.open_subject(subject),
            None => state.error("nothing to show here"),
        },
        Action::ShowInfo | Action::CloseInfo => {}
        Action::Download if state.mode == Mode::Select => return download(state, cache),
        Action::Download => {}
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
            if state.focus == Focus::Members {
                state.focus = Focus::Messages;
            }
        }
        // Escape while rewriting a message drops the change.
        Action::Cancel if state.editing.is_some() => {
            state.editing = None;
            state.input.take();
            state.protection = Protection::default();
            state.mode = Mode::Normal;
            state.info("edit dropped");
        }
        Action::Cancel => {
            // Then it drops the reply that was being prepared.
            if state.mode == Mode::Normal {
                state.reply_to = None;
            }
            state.selected = None;
            state.mode = Mode::Normal;
        }
        // `M` opens the members and moves the cursor there; on the members already, it
        // closes them. If they are open but not focused, it only moves the cursor there.
        Action::ToggleMembers if state.current.is_some() => {
            if state.members_open && state.focus == Focus::Members {
                state.members_open = false;
                state.focus = Focus::Messages;
            } else {
                if !state.members_open {
                    state.members_cursor = 0;
                }
                state.members_open = true;
                state.focus = Focus::Members;
            }
        }
        Action::ToggleMembers => state.error("open a channel first"),
        Action::PasteClipboard => return paste_clipboard(state),
        Action::ShowHelp => state.open_help(),
        Action::CloseHelp | Action::CloseEvents | Action::Interested => {}
        Action::Complete if state.mode == Mode::Command => {
            complete::complete(&mut state.command, &mut state.completion);
        }
        Action::Complete if state.mode == Mode::Insert => {
            let channel_id = state.current;
            let snippets = &state.snippets;
            // `@word` and `;word` never overlap: at most one of them has candidates.
            complete::complete_with(&mut state.input, &mut state.completion, |line| {
                let mentioned = channel_id
                    .map(|channel_id| mentions::candidates(cache, channel_id, line))
                    .unwrap_or_default();
                if mentioned.1.is_empty() {
                    snippets::candidates(snippets, line)
                } else {
                    mentioned
                }
            });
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
        Action::Activate if state.focus == Focus::Members => {
            return open_member_dm(state, cache);
        }
        Action::Activate => {}
        _ => match state.focus {
            Focus::Sidebar => navigate_sidebar(action, state, cache),
            Focus::Messages => return scroll_messages(action, state, cache),
            Focus::Members => navigate_members(action, state, cache),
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

/// Keys while the message details are open: scroll, close, or quit.
fn info_action(action: Action, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    match action {
        Action::Quit => return Some(Effect::Quit),
        // Only messages have files.
        Action::Download if state.subject.is_some() => {}
        Action::Download => return download(state, cache),
        Action::CloseInfo | Action::Cancel => {
            state.info_open = false;
            state.subject = None;
        }
        Action::Down => {
            state.info_scroll = state
                .info_scroll
                .saturating_add(1)
                .min(state.info_max_scroll.get());
        }
        Action::Up => state.info_scroll = state.info_scroll.saturating_sub(1),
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
    if !files.is_empty()
        && matches!(state.mode, Mode::Normal | Mode::Insert)
        && !state.help_open
        && !state.info_open
    {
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
    if !matches!(state.mode, Mode::Normal | Mode::Insert) || state.help_open || state.info_open {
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
                Target::Message {
                    channel_id,
                    message_id,
                } => {
                    state.open(channel_id);
                    state.selected = Some(message_id);
                    state.mode = Mode::Select;
                    state.info(SELECT_HINT);
                    Some(Effect::Open(channel_id))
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
            if let Some(message_id) = state.editing {
                return submit_edit(state, cache, channel_id, message_id);
            }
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

/// `m` on the selected message: puts its text in the input to be rewritten, if it is ours.
fn start_edit(state: &mut UiState, cache: &Cache) {
    let (Some(channel_id), Some(id)) = (state.current, state.selected) else {
        return;
    };
    let Some(message) = cache.messages().get(channel_id, id) else {
        return;
    };
    if cache.users().current_user_id() != Some(message.author.id) {
        state.error("only your own messages can be modified");
        return;
    }
    if cord_gpg::armor(&message.content).is_some() {
        state.error("a PGP message cannot be modified");
        return;
    }
    if !state.input.is_empty() {
        state.error("a message is being written: send it or clear it first");
        return;
    }
    state.input.set(message.content.clone());
    state.editing = Some(id);
    state.reply_to = None;
    state.selected = None;
    state.mode = Mode::Insert;
    state.info("modifying: Enter saves, Esc drops the change");
}

/// `x` on the selected message, if it is ours: the first press asks for confirmation, the
/// second one (on the same message) deletes it.
fn delete(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let (channel_id, message_id) = (state.current?, state.selected?);
    let message = cache.messages().get(channel_id, message_id)?;
    if cache.users().current_user_id() != Some(message.author.id) {
        state.error("only your own messages can be deleted");
        return None;
    }
    if state.pending_delete != Some(message_id) {
        state.pending_delete = Some(message_id);
        state.info("press x again to delete this message");
        return None;
    }
    state.pending_delete = None;
    state.selected = None;
    state.mode = Mode::Normal;
    Some(Effect::Delete {
        channel_id,
        message_id,
    })
}

/// Enter while rewriting a message: saves it, unless nothing changed.
fn submit_edit(
    state: &mut UiState,
    cache: &Cache,
    channel_id: Snowflake,
    message_id: Snowflake,
) -> Option<Effect> {
    if state.input.text().trim().is_empty() {
        state.error("a message cannot be emptied: Esc drops the change");
        return None;
    }
    if !state.attachments.is_empty() {
        state.error("files cannot be added to a message afterwards: :detach them");
        return None;
    }
    let unchanged = cache
        .messages()
        .get(channel_id, message_id)
        .is_some_and(|m| m.content == state.input.text())
        && state.protection.is_none();
    state.editing = None;
    state.mode = Mode::Normal;
    if unchanged {
        state.input.take();
        state.info("nothing changed");
        return None;
    }
    Some(Effect::Edit {
        channel_id,
        message_id,
        text: state.input.take(),
        protection: std::mem::take(&mut state.protection),
    })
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

/// `d` on the selected message: asks for its attachments to be saved.
fn download(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let channel_id = state.current?;
    let message = cache.messages().get(channel_id, state.selected?)?;
    if message.attachments.is_empty() {
        state.error("no attachment to download");
        return None;
    }
    let files: Vec<_> = message
        .attachments
        .iter()
        .map(|a| (a.filename.clone(), a.url.clone()))
        .collect();
    state.info(format!("downloading {} file(s)…", files.len()));
    Some(Effect::Download(files))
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
    state.info(SELECT_HINT);
}

const SELECT_HINT: &str = "select: j k move, Enter opens a PGP message, r reply, m modify yours, i details, d download, Esc cancels";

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
        Entry::Events { guild_id, .. } => {
            state.events = Some(EventsWindow {
                guild_id: *guild_id,
                cursor: 0,
            });
            Some(Effect::LoadInterest(*guild_id))
        }
        Entry::Header(_)
        | Entry::Category(_)
        | Entry::Forum(_)
        | Entry::Voice { .. }
        | Entry::VoiceUser { .. } => None,
    }
}

/// Keys while the events window is open: move over the events, say we are interested in
/// one, close, or quit.
fn events_action(action: Action, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let window = state.events.as_mut()?;
    let events = cache.scheduled_events().in_guild(window.guild_id);
    let last = events.len().saturating_sub(1);
    window.cursor = window.cursor.min(last);
    match action {
        Action::Quit => return Some(Effect::Quit),
        Action::CloseEvents | Action::Cancel => state.events = None,
        Action::Down => window.cursor = (window.cursor + 1).min(last),
        Action::Up => window.cursor = window.cursor.saturating_sub(1),
        Action::Top => window.cursor = 0,
        Action::Bottom => window.cursor = last,
        Action::Interested => {
            let event = events.get(window.cursor)?;
            let guild_id = window.guild_id;
            return Some(Effect::SetInterest {
                guild_id,
                event_id: event.id,
                name: event.name.clone(),
                interested: !cache.scheduled_events().is_interested(event.id),
            });
        }
        _ => {}
    }
    None
}

/// The members the cursor of the members window can stop on, in the open channel.
fn member_targets(state: &UiState, cache: &Cache) -> Vec<(Snowflake, String)> {
    let Some(channel_id) = state.current else {
        return Vec::new();
    };
    let own = state.presence.unwrap_or(Availability::Online);
    members::rows(cache, channel_id, own)
        .map(|rows| {
            members::selectable(&rows)
                .into_iter()
                .map(|(id, name)| (id, name.to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

/// A channel's details: those of the user for a 1:1 DM, else of the channel.
fn channel_subject(cache: &Cache, channel_id: Snowflake) -> Subject {
    match cache.channels().get(channel_id) {
        Some(channel) if channel.kind == ChannelType::Dm => {
            match channel.recipient_ids().as_slice() {
                [user_id] => Subject::User(*user_id),
                _ => Subject::Channel(channel_id),
            }
        }
        _ => Subject::Channel(channel_id),
    }
}

/// What `i` is about: the entry under the cursor of the panel that has the focus.
fn details_subject(state: &UiState, cache: &Cache) -> Option<Subject> {
    match state.focus {
        Focus::Members => {
            let targets = member_targets(state, cache);
            let at = state.members_cursor.min(targets.len().saturating_sub(1));
            targets.get(at).map(|(id, _)| Subject::User(*id))
        }
        // `i` writes there.
        Focus::Messages => None,
        Focus::Sidebar => {
            let entries = sidebar::entries(cache, &state.expanded, &state.starred);
            let index = sidebar::clamp(&entries, state.cursor)?;
            match &entries[index] {
                Entry::Guild { id, .. } => Some(Subject::Guild(*id)),
                Entry::Dm { id, .. } | Entry::Channel { id, .. } | Entry::Thread { id, .. } => {
                    Some(channel_subject(cache, *id))
                }
                Entry::Header(_)
                | Entry::Category(_)
                | Entry::Forum(_)
                | Entry::Voice { .. }
                | Entry::VoiceUser { .. }
                | Entry::Events { .. } => None,
            }
        }
    }
}

fn navigate_members(action: Action, state: &mut UiState, cache: &Cache) {
    let Some(last) = member_targets(state, cache).len().checked_sub(1) else {
        return;
    };
    let half = usize::from(state.half_page());
    let at = state.members_cursor.min(last);
    state.members_cursor = match action {
        Action::Down => (at + 1).min(last),
        Action::Up => at.saturating_sub(1),
        Action::Top => 0,
        Action::Bottom => last,
        Action::HalfPageDown => (at + half).min(last),
        Action::HalfPageUp => at.saturating_sub(half),
        _ => at,
    };
}

/// Enter on a member: shows the DM with them, asking for it to be created if it does not
/// exist yet.
fn open_member_dm(state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let targets = member_targets(state, cache);
    let Some((user_id, name)) = targets
        .get(state.members_cursor.min(targets.len().saturating_sub(1)))
        .cloned()
    else {
        state.error("no member to open");
        return None;
    };
    if cache.users().current_user_id() == Some(user_id) {
        state.error("that is you");
        return None;
    }
    let existing = cache
        .channels()
        .private()
        .into_iter()
        .find(|c| c.recipient_ids() == [user_id]);
    if let Some(channel) = existing {
        let id = channel.id;
        state.open(id);
        return Some(Effect::Open(id));
    }
    state.info(format!("opening the DM with {name}…"));
    Some(Effect::OpenDm { user_id, name })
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

    fn announce(cache: &mut Cache, id: u64, start: &str) {
        use cord_core::cache::ApplyEvent;
        let event = serde_json::json!({
            "id": id.to_string(), "guild_id": GUILD.to_string(), "name": format!("event {id}"),
            "scheduled_start_time": start, "status": 1,
        });
        cache.apply(&cord_core::model::Event::ScheduledEventCreate(Box::new(
            serde_json::from_value(event).unwrap(),
        )));
    }

    /// A state whose cursor is on the events row of the guild.
    fn on_events_row(state: &mut UiState, cache: &Cache) {
        state.expanded.insert(GUILD);
        let entries = sidebar::entries(cache, &state.expanded, &state.starred);
        state.cursor = entries
            .iter()
            .position(|e| matches!(e, Entry::Events { .. }))
            .expect("the events row is listed");
        state.focus = Focus::Sidebar;
    }

    #[test]
    fn enter_on_the_events_row_opens_the_window() {
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-03T20:00:00+00:00");
        let mut state = UiState::default();
        on_events_row(&mut state, &cache);
        // Opening the window asks which events we are already interested in.
        assert_eq!(
            apply(Action::Activate, &mut state, &cache),
            Some(Effect::LoadInterest(GUILD))
        );
        assert_eq!(
            state.events,
            Some(EventsWindow {
                guild_id: GUILD,
                cursor: 0
            })
        );
    }

    #[test]
    fn the_cursor_skips_an_events_row_without_events() {
        let cache = cache();
        let mut state = UiState::default();
        state.expanded.insert(GUILD);
        let entries = sidebar::entries(&cache, &state.expanded, &state.starred);
        let guild = entries
            .iter()
            .position(|e| matches!(e, Entry::Guild { .. }))
            .unwrap();
        state.cursor = guild;
        state.focus = Focus::Sidebar;
        apply(Action::Down, &mut state, &cache);
        assert!(
            !matches!(entries[state.cursor], Entry::Events { .. }),
            "greyed out: the cursor goes over it"
        );
        assert!(state.events.is_none());
    }

    #[test]
    fn the_events_window_moves_over_the_events_and_closes() {
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-05T20:00:00+00:00");
        announce(&mut cache, 2, "2026-12-03T20:00:00+00:00");
        let mut state = UiState::default();
        on_events_row(&mut state, &cache);
        apply(Action::Activate, &mut state, &cache);

        apply(Action::Down, &mut state, &cache);
        assert_eq!(state.events.map(|w| w.cursor), Some(1));
        apply(Action::Down, &mut state, &cache);
        assert_eq!(state.events.map(|w| w.cursor), Some(1), "stops at the last");
        apply(Action::Up, &mut state, &cache);
        assert_eq!(state.events.map(|w| w.cursor), Some(0));
        assert_eq!(state.cursor, state.cursor, "the sidebar did not move");

        apply(Action::Cancel, &mut state, &cache);
        assert!(state.events.is_none());
    }

    #[test]
    fn l_in_the_events_window_asks_to_be_interested_in_the_event_under_the_cursor() {
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-05T20:00:00+00:00");
        announce(&mut cache, 2, "2026-12-03T20:00:00+00:00");
        let mut state = UiState::default();
        on_events_row(&mut state, &cache);
        apply(Action::Activate, &mut state, &cache);
        apply(Action::Down, &mut state, &cache);

        assert_eq!(
            apply(Action::Interested, &mut state, &cache),
            Some(Effect::SetInterest {
                guild_id: GUILD,
                event_id: Snowflake(1),
                name: "event 1".to_owned(),
                interested: true,
            })
        );
        assert!(state.events.is_some(), "the window stays open");
    }

    #[test]
    fn l_again_takes_the_interest_back() {
        use cord_core::cache::ApplyEvent;
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-05T20:00:00+00:00");
        // We are user 1 (READY): the gateway says we became interested.
        cache.apply(&cord_core::model::Event::ScheduledEventUserAdd(
            serde_json::from_value(serde_json::json!({
                "guild_scheduled_event_id": "1", "user_id": "1", "guild_id": "10",
            }))
            .unwrap(),
        ));
        let mut state = UiState::default();
        on_events_row(&mut state, &cache);
        apply(Action::Activate, &mut state, &cache);
        assert!(matches!(
            apply(Action::Interested, &mut state, &cache),
            Some(Effect::SetInterest {
                interested: false,
                ..
            })
        ));
    }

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
    fn m_moves_to_the_members_and_enter_opens_the_dm_of_the_one_under_the_cursor() {
        let cache = cache();
        let mut state = UiState::default();
        state.open(DM);
        apply(Action::ToggleMembers, &mut state, &cache);
        assert!(state.members_open);
        assert_eq!(state.focus, Focus::Members);

        // The DM has Friend, then you: you cannot open a DM with yourself.
        apply(Action::Down, &mut state, &cache);
        assert_eq!(state.members_cursor, 1);
        apply(Action::Down, &mut state, &cache);
        assert_eq!(state.members_cursor, 1, "stops on the last one");
        assert_eq!(apply(Action::Activate, &mut state, &cache), None);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));

        apply(Action::Up, &mut state, &cache);
        state.current = Some(GENERAL);
        state.current = Some(DM);
        assert_eq!(
            apply(Action::Activate, &mut state, &cache),
            Some(Effect::Open(DM)),
            "the DM with Friend exists already"
        );
        assert_eq!(state.focus, Focus::Messages);

        // On the members already, `M` closes them.
        apply(Action::ToggleMembers, &mut state, &cache);
        apply(Action::ToggleMembers, &mut state, &cache);
        assert!(!state.members_open);
        assert_eq!(state.focus, Focus::Messages);
    }

    #[test]
    fn a_member_without_a_dm_asks_for_it_to_be_created() {
        let mut cache = cache();
        cache
            .messages_mut()
            .insert_many([message(GENERAL, Some(GUILD), 1, "hi")]);
        let mut state = UiState::default();
        state.open(DM);
        // Someone of a server list, who has no DM with you.
        let update = serde_json::from_value(serde_json::json!({
            "guild_id": "10", "id": "everyone", "member_count": 1, "online_count": 1,
            "groups": [],
            "ops": [{"op": "SYNC", "range": [0, 99], "items": [
                {"member": {"user": {"id": "77", "username": "stranger"}}},
            ]}],
        }))
        .unwrap();
        cord_core::cache::ApplyEvent::apply(
            &mut cache,
            &cord_core::model::Event::GuildMemberListUpdate(Box::new(update)),
        );
        state.open(GENERAL);
        apply(Action::ToggleMembers, &mut state, &cache);
        assert_eq!(
            apply(Action::Activate, &mut state, &cache),
            Some(Effect::OpenDm {
                user_id: Snowflake(77),
                name: "stranger".to_owned()
            })
        );
    }

    #[test]
    fn i_shows_the_profile_of_the_member_and_escape_closes_it() {
        let cache = cache();
        let mut state = UiState::default();
        state.open(DM);
        apply(Action::ToggleMembers, &mut state, &cache);
        apply(Action::ShowDetails, &mut state, &cache);
        assert!(state.info_open);
        assert_eq!(state.subject, Some(Subject::User(Snowflake(2))));
        assert_eq!(apply(Action::Download, &mut state, &cache), None);
        assert!(state.info_open, "d does nothing on a profile");
        apply(Action::Cancel, &mut state, &cache);
        assert!(!state.info_open);
        assert_eq!(state.subject, None);
        assert_eq!(state.focus, Focus::Members, "back to the members");
    }

    #[test]
    fn i_on_the_sidebar_shows_the_server_channel_or_profile_under_the_cursor() {
        let cache = cache();
        let mut state = UiState::default();
        // The first entry is the DM with Friend.
        apply(Action::ShowDetails, &mut state, &cache);
        assert_eq!(state.subject, Some(Subject::User(Snowflake(2))));
        apply(Action::CloseInfo, &mut state, &cache);
        assert!(!state.info_open);

        apply(Action::Down, &mut state, &cache);
        apply(Action::ShowDetails, &mut state, &cache);
        assert_eq!(state.subject, Some(Subject::Guild(GUILD)));
        apply(Action::CloseInfo, &mut state, &cache);

        apply(Action::Activate, &mut state, &cache);
        apply(Action::FocusSidebar, &mut state, &cache);
        apply(Action::Down, &mut state, &cache);
        apply(Action::ShowDetails, &mut state, &cache);
        assert_eq!(state.subject, Some(Subject::Channel(GENERAL)));
        apply(Action::CloseInfo, &mut state, &cache);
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
    fn search_opens_a_message_selected() {
        let mut cache = cache();
        cache
            .messages_mut()
            .insert_many([crate::test_support::message(
                GENERAL,
                Some(GUILD),
                2,
                "deploy tonight",
            )]);
        let mut state = UiState::default();
        apply(Action::Search, &mut state, &cache);
        for c in "\"deploy".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        let effect = apply(Action::Submit, &mut state, &cache);
        assert_eq!(effect, Some(Effect::Open(GENERAL)));
        assert_eq!(state.current, Some(GENERAL));
        assert_eq!(state.selected, Some(Snowflake(500)));
        assert_eq!(state.mode, Mode::Select);
        assert_eq!(state.focus, Focus::Messages);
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
    fn tab_completes_a_mention_while_writing() {
        use crate::test_support::DM;
        let cache = cache();
        let mut state = UiState {
            mode: Mode::Insert,
            current: Some(DM),
            ..UiState::default()
        };
        for c in "hi @fr".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        apply(Action::Complete, &mut state, &cache);
        assert_eq!(state.input.text(), "hi @friend ");
        // Without an `@word` before the cursor, Tab does nothing.
        apply(Action::Complete, &mut state, &cache);
        assert_eq!(state.input.text(), "hi @friend ");
    }

    #[test]
    fn tab_completes_a_snippet_while_writing() {
        let cache = cache();
        let mut state = UiState {
            mode: Mode::Insert,
            snippets: cord_snippets::SnippetSet::parse("shrug = x\nhello = Hi {1}").unwrap(),
            ..UiState::default()
        };
        for c in "well ;sh".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        apply(Action::Complete, &mut state, &cache);
        assert_eq!(state.input.text(), "well ;shrug ");
        // A snippet with arguments stops at its parenthesis.
        for c in ";he".chars() {
            apply(Action::Type(c), &mut state, &cache);
        }
        apply(Action::Complete, &mut state, &cache);
        assert_eq!(state.input.text(), "well ;shrug ;hello(");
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
    fn info_opens_on_the_selected_message_and_takes_the_keys_until_closed() {
        let mut cache = cache();
        cache
            .messages_mut()
            .insert_many([message(GENERAL, Some(GUILD), 1, "hi")]);
        let mut state = UiState::default();
        state.open(GENERAL);
        apply(Action::ShowInfo, &mut state, &cache);
        assert!(!state.info_open, "only in select mode");

        apply(Action::Select, &mut state, &cache);
        apply(Action::ShowInfo, &mut state, &cache);
        assert!(state.info_open);
        state.info_max_scroll.set(2);
        for _ in 0..5 {
            apply(Action::Down, &mut state, &cache);
        }
        assert_eq!(state.info_scroll, 2, "scrolls the details, up to their end");
        assert_eq!(state.selected, Some(Snowflake(500)), "selection untouched");
        assert_eq!(apply(Action::Quit, &mut state, &cache), Some(Effect::Quit));
        apply(Action::CloseInfo, &mut state, &cache);
        assert!(!state.info_open);
        assert_eq!(state.mode, Mode::Select, "back to selecting");
    }

    #[test]
    fn d_downloads_the_attachments_of_the_selected_message() {
        let mut cache = cache();
        let mut with_files = message(GENERAL, Some(GUILD), 1, "look");
        with_files.attachments = serde_json::from_value(serde_json::json!([
            {"id": "7", "filename": "a.png", "size": 1, "url": "https://cdn/a.png"},
            {"id": "8", "filename": "b.txt", "size": 1, "url": "https://cdn/b.txt"}
        ]))
        .unwrap();
        cache.messages_mut().insert_many([with_files]);
        let mut state = UiState::default();
        state.open(GENERAL);

        assert_eq!(
            apply(Action::Download, &mut state, &cache),
            None,
            "not selecting"
        );
        apply(Action::Select, &mut state, &cache);
        let expected = Effect::Download(vec![
            ("a.png".to_owned(), "https://cdn/a.png".to_owned()),
            ("b.txt".to_owned(), "https://cdn/b.txt".to_owned()),
        ]);
        assert_eq!(
            apply(Action::Download, &mut state, &cache),
            Some(expected.clone())
        );
        apply(Action::ShowInfo, &mut state, &cache);
        assert_eq!(
            apply(Action::Download, &mut state, &cache),
            Some(expected),
            "also from the details"
        );

        cache.messages_mut().insert_many([{
            let mut plain = message(GENERAL, Some(GUILD), 1, "no file");
            plain.id = Snowflake(600);
            plain
        }]);
        state.info_open = false;
        state.selected = Some(Snowflake(600));
        assert_eq!(apply(Action::Download, &mut state, &cache), None);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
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
        assert_eq!(run("disconnect"), Some(Effect::Disconnect));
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

    /// A cache with a message of ours (id 7) and one of a friend (id 8) in the DM.
    fn with_mine_and_theirs() -> Cache {
        let mut cache = cache();
        cache
            .messages_mut()
            .insert_many([(7, 1), (8, 2)].map(|(id, author)| {
                let mut m = message(DM, None, author, "hello");
                m.id = Snowflake(id);
                m
            }));
        cache
    }

    fn select(state: &mut UiState, cache: &Cache, id: u64) {
        state.open(DM);
        apply(Action::Select, state, cache);
        state.selected = Some(Snowflake(id));
    }

    #[test]
    fn x_twice_deletes_our_message() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 7);

        assert_eq!(apply(Action::Delete, &mut state, &cache), None);
        assert_eq!(state.pending_delete, Some(Snowflake(7)));
        assert!(matches!(state.status, Some(crate::state::Status::Info(_))));
        assert_eq!(
            apply(Action::Delete, &mut state, &cache),
            Some(Effect::Delete {
                channel_id: DM,
                message_id: Snowflake(7),
            })
        );
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.selected, None);
        assert_eq!(state.pending_delete, None);
    }

    #[test]
    fn another_action_or_message_cancels_the_deletion() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 7);
        apply(Action::Delete, &mut state, &cache);
        apply(Action::Up, &mut state, &cache);
        assert_eq!(state.pending_delete, None);
        assert_eq!(apply(Action::Delete, &mut state, &cache), None);
    }

    #[test]
    fn someone_elses_message_cannot_be_deleted() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 8);
        assert_eq!(apply(Action::Delete, &mut state, &cache), None);
        assert_eq!(state.pending_delete, None);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }

    #[test]
    fn m_rewrites_our_message_and_enter_saves_it() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 7);

        assert_eq!(apply(Action::Edit, &mut state, &cache), None);
        assert_eq!(state.mode, Mode::Insert);
        assert_eq!(state.editing, Some(Snowflake(7)));
        assert_eq!(state.input.text(), "hello");
        assert_eq!(state.selected, None);

        apply(Action::Type('!'), &mut state, &cache);
        assert_eq!(
            apply(Action::Submit, &mut state, &cache),
            Some(Effect::Edit {
                channel_id: DM,
                message_id: Snowflake(7),
                text: "hello!".to_owned(),
                protection: Protection::default(),
            })
        );
        assert_eq!(state.editing, None);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.input.is_empty());
    }

    #[test]
    fn only_our_own_messages_can_be_modified() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 8);

        assert_eq!(apply(Action::Edit, &mut state, &cache), None);
        assert_eq!(state.mode, Mode::Select, "still selecting");
        assert_eq!(state.editing, None);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }

    #[test]
    fn a_draft_is_not_overwritten_by_a_modification() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 7);
        state.input.set("draft".to_owned());

        apply(Action::Edit, &mut state, &cache);
        assert_eq!(state.editing, None);
        assert_eq!(state.input.text(), "draft");
    }

    #[test]
    fn escape_drops_a_modification_and_an_unchanged_one_sends_nothing() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 7);
        apply(Action::Edit, &mut state, &cache);
        apply(Action::Type('?'), &mut state, &cache);
        apply(Action::Cancel, &mut state, &cache);
        assert_eq!(state.editing, None);
        assert_eq!(state.mode, Mode::Normal);
        assert!(
            state.input.is_empty(),
            "the change must not become a new message"
        );

        select(&mut state, &cache, 7);
        apply(Action::Edit, &mut state, &cache);
        assert_eq!(apply(Action::Submit, &mut state, &cache), None);
        assert_eq!(state.editing, None);
        assert!(state.input.is_empty());
    }

    #[test]
    fn a_message_cannot_be_emptied_by_modifying_it() {
        let cache = with_mine_and_theirs();
        let mut state = UiState::default();
        select(&mut state, &cache, 7);
        apply(Action::Edit, &mut state, &cache);
        for _ in 0..5 {
            apply(Action::Backspace, &mut state, &cache);
        }
        assert_eq!(apply(Action::Submit, &mut state, &cache), None);
        assert_eq!(state.editing, Some(Snowflake(7)), "still rewriting");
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
