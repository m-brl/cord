//! Keys to actions, vim style. Pure.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::action::Action;
use crate::state::{Focus, Mode, UiState};

pub fn map(state: &UiState, key: KeyEvent) -> Option<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && key.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }
    if state.help_open {
        return help_open(key.code);
    }
    if state.events.is_some() {
        return events_open(key.code);
    }
    if state.info_open {
        return info_open(key.code);
    }
    match state.mode {
        Mode::Normal => normal(state, key.code, ctrl),
        Mode::Select => selecting(state, key.code),
        Mode::Insert | Mode::Command | Mode::Search => editing(state.mode, key),
    }
}

fn help_open(code: KeyCode) -> Option<Action> {
    match code {
        KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?') => Some(Action::CloseHelp),
        KeyCode::Char('j') | KeyCode::Down => Some(Action::Down),
        KeyCode::Char('k') | KeyCode::Up => Some(Action::Up),
        _ => None,
    }
}

fn events_open(code: KeyCode) -> Option<Action> {
    match code {
        KeyCode::Esc | KeyCode::Char('q' | 'h') | KeyCode::Left => Some(Action::CloseEvents),
        KeyCode::Char('l') => Some(Action::Interested),
        KeyCode::Char('j') | KeyCode::Down => Some(Action::Down),
        KeyCode::Char('k') | KeyCode::Up => Some(Action::Up),
        KeyCode::Char('g') | KeyCode::Home => Some(Action::Top),
        KeyCode::Char('G') | KeyCode::End => Some(Action::Bottom),
        _ => None,
    }
}

fn info_open(code: KeyCode) -> Option<Action> {
    match code {
        KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | 'i') => Some(Action::CloseInfo),
        KeyCode::Char('d') => Some(Action::Download),
        KeyCode::Char('j') | KeyCode::Down => Some(Action::Down),
        KeyCode::Char('k') | KeyCode::Up => Some(Action::Up),
        _ => None,
    }
}

/// Keys while a message is selected: move, act on it, or leave.
fn selecting(state: &UiState, code: KeyCode) -> Option<Action> {
    let action = match code {
        KeyCode::Char('j') | KeyCode::Down => Action::Down,
        KeyCode::Char('k') | KeyCode::Up => Action::Up,
        KeyCode::Char('g') if state.pending_g => Action::Top,
        KeyCode::Char('g') => Action::PendingG,
        KeyCode::Char('G') | KeyCode::End => Action::Bottom,
        KeyCode::Home => Action::Top,
        KeyCode::Char('r') => Action::Reply,
        KeyCode::Char('m') => Action::Edit,
        KeyCode::Char('x') => Action::Delete,
        KeyCode::Char('i') => Action::ShowInfo,
        KeyCode::Char('d') => Action::Download,
        KeyCode::Enter => Action::Reveal,
        KeyCode::Esc | KeyCode::Char('q') => Action::Cancel,
        _ => return None,
    };
    Some(action)
}

fn normal(state: &UiState, code: KeyCode, ctrl: bool) -> Option<Action> {
    let action = match code {
        KeyCode::Char('d') if ctrl => Action::HalfPageDown,
        KeyCode::Char('u') if ctrl => Action::HalfPageUp,
        _ if ctrl => return None,
        KeyCode::Char('j') | KeyCode::Down => Action::Down,
        KeyCode::Char('k') | KeyCode::Up => Action::Up,
        KeyCode::Char('g') if state.pending_g => Action::Top,
        KeyCode::Char('g') => Action::PendingG,
        KeyCode::Char('G') => Action::Bottom,
        KeyCode::Home => Action::Top,
        KeyCode::End => Action::Bottom,
        KeyCode::PageDown => Action::HalfPageDown,
        KeyCode::PageUp => Action::HalfPageUp,
        KeyCode::Char('h') | KeyCode::Left => Action::FocusSidebar,
        KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => Action::Activate,
        KeyCode::Tab | KeyCode::BackTab => Action::ToggleFocus,
        // On the sidebar or the members, `i` is about what the cursor is on; on the
        // messages, it writes.
        KeyCode::Char('i') if state.focus != Focus::Messages => Action::ShowDetails,
        KeyCode::Char('i' | 'a') => Action::Insert,
        KeyCode::Char('s') => Action::Select,
        KeyCode::Char('M') => Action::ToggleMembers,
        KeyCode::Esc => Action::Cancel,
        KeyCode::Char(':') => Action::Command,
        KeyCode::Char('/') => Action::Search,
        KeyCode::Char('?') => Action::ShowHelp,
        _ => return None,
    };
    Some(action)
}

fn editing(mode: Mode, key: KeyEvent) -> Option<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let line_break = key
        .modifiers
        .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT);
    let action = match key.code {
        KeyCode::Esc => Action::Cancel,
        // Alt+Enter and Ctrl+J for terminals that cannot tell Shift+Enter apart.
        KeyCode::Enter if line_break && mode == Mode::Insert => Action::Newline,
        KeyCode::Char('j') if ctrl && mode == Mode::Insert => Action::Newline,
        KeyCode::Enter => Action::Submit,
        KeyCode::Delete if ctrl => Action::DeleteWord,
        KeyCode::Char('v') if ctrl && mode == Mode::Insert => Action::PasteClipboard,
        KeyCode::Tab if matches!(mode, Mode::Command | Mode::Insert) => Action::Complete,
        KeyCode::Tab | KeyCode::Down if mode == Mode::Search => Action::Down,
        KeyCode::BackTab | KeyCode::Up if mode == Mode::Search => Action::Up,
        KeyCode::Backspace => Action::Backspace,
        KeyCode::Left => Action::CursorLeft,
        KeyCode::Right => Action::CursorRight,
        KeyCode::Home => Action::CursorHome,
        KeyCode::End => Action::CursorEnd,
        KeyCode::Char(c) if !ctrl => Action::Type(c),
        _ => return None,
    };
    Some(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn normal_mode_navigates() {
        let state = UiState::default();
        let map = |k| map(&state, k);
        assert_eq!(map(key(KeyCode::Char('j'))), Some(Action::Down));
        assert_eq!(map(key(KeyCode::Char('k'))), Some(Action::Up));
        assert_eq!(map(key(KeyCode::Char('G'))), Some(Action::Bottom));
        assert_eq!(map(key(KeyCode::Char('l'))), Some(Action::Activate));
        assert_eq!(map(key(KeyCode::Char('h'))), Some(Action::FocusSidebar));
        assert_eq!(map(key(KeyCode::Tab)), Some(Action::ToggleFocus));
        assert_eq!(map(key(KeyCode::Char('a'))), Some(Action::Insert));
        assert_eq!(
            map(key(KeyCode::Char('i'))),
            Some(Action::ShowDetails),
            "the sidebar has the focus"
        );
        assert_eq!(map(key(KeyCode::Char('s'))), Some(Action::Select));
        assert_eq!(map(key(KeyCode::Char('M'))), Some(Action::ToggleMembers));
        assert_eq!(map(key(KeyCode::Char(':'))), Some(Action::Command));
        assert_eq!(map(key(KeyCode::Char('/'))), Some(Action::Search));
        assert_eq!(map(ctrl('d')), Some(Action::HalfPageDown));
        assert_eq!(map(ctrl('u')), Some(Action::HalfPageUp));
        assert_eq!(map(ctrl('x')), None);
        assert_eq!(map(key(KeyCode::Char('z'))), None);
    }

    #[test]
    fn selecting_a_message_moves_acts_and_cancels() {
        let mut state = UiState {
            mode: Mode::Select,
            ..UiState::default()
        };
        let map = |state: &UiState, k| map(state, k);
        assert_eq!(map(&state, key(KeyCode::Char('j'))), Some(Action::Down));
        assert_eq!(map(&state, key(KeyCode::Up)), Some(Action::Up));
        assert_eq!(map(&state, key(KeyCode::Char('G'))), Some(Action::Bottom));
        assert_eq!(map(&state, key(KeyCode::Char('r'))), Some(Action::Reply));
        assert_eq!(map(&state, key(KeyCode::Char('m'))), Some(Action::Edit));
        assert_eq!(map(&state, key(KeyCode::Char('x'))), Some(Action::Delete));
        assert_eq!(map(&state, key(KeyCode::Esc)), Some(Action::Cancel));
        assert_eq!(map(&state, key(KeyCode::Char('z'))), None, "no typing");
        assert_eq!(map(&state, key(KeyCode::Char('g'))), Some(Action::PendingG));
        state.pending_g = true;
        assert_eq!(map(&state, key(KeyCode::Char('g'))), Some(Action::Top));
    }

    #[test]
    fn gg_goes_to_the_top_in_two_keys() {
        let mut state = UiState::default();
        assert_eq!(map(&state, key(KeyCode::Char('g'))), Some(Action::PendingG));
        state.pending_g = true;
        assert_eq!(map(&state, key(KeyCode::Char('g'))), Some(Action::Top));
    }

    #[test]
    fn editing_modes_type_text() {
        for mode in [Mode::Insert, Mode::Command, Mode::Search] {
            let state = UiState {
                mode,
                ..UiState::default()
            };
            assert_eq!(
                map(&state, key(KeyCode::Char('j'))),
                Some(Action::Type('j'))
            );
            assert_eq!(map(&state, key(KeyCode::Enter)), Some(Action::Submit));
            assert_eq!(map(&state, key(KeyCode::Esc)), Some(Action::Cancel));
            assert_eq!(
                map(&state, key(KeyCode::Backspace)),
                Some(Action::Backspace)
            );
            assert_eq!(map(&state, key(KeyCode::Home)), Some(Action::CursorHome));
            assert_eq!(map(&state, key(KeyCode::End)), Some(Action::CursorEnd));
            assert_eq!(map(&state, ctrl('w')), None);
            let ctrl_delete = KeyEvent::new(KeyCode::Delete, KeyModifiers::CONTROL);
            assert_eq!(map(&state, ctrl_delete), Some(Action::DeleteWord));
        }
    }

    #[test]
    fn ctrl_v_pastes_an_image_in_insert_mode_only() {
        let insert = UiState {
            mode: Mode::Insert,
            ..UiState::default()
        };
        assert_eq!(map(&insert, ctrl('v')), Some(Action::PasteClipboard));
        let command = UiState {
            mode: Mode::Command,
            ..UiState::default()
        };
        assert_eq!(map(&command, ctrl('v')), None);
    }

    #[test]
    fn shift_enter_breaks_the_line_in_insert_mode_only() {
        let shift_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
        let alt_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
        let insert = UiState {
            mode: Mode::Insert,
            ..UiState::default()
        };
        assert_eq!(map(&insert, shift_enter), Some(Action::Newline));
        assert_eq!(map(&insert, alt_enter), Some(Action::Newline));
        assert_eq!(map(&insert, ctrl('j')), Some(Action::Newline));
        assert_eq!(map(&insert, key(KeyCode::Enter)), Some(Action::Submit));

        let command = UiState {
            mode: Mode::Command,
            ..UiState::default()
        };
        assert_eq!(map(&command, shift_enter), Some(Action::Submit));
    }

    #[test]
    fn tab_completes_commands_and_mentions() {
        let tab = key(KeyCode::Tab);
        let command = UiState {
            mode: Mode::Command,
            ..UiState::default()
        };
        assert_eq!(map(&command, tab), Some(Action::Complete));
        let insert = UiState {
            mode: Mode::Insert,
            ..UiState::default()
        };
        assert_eq!(map(&insert, tab), Some(Action::Complete));
    }

    #[test]
    fn help_opens_with_a_question_mark_and_takes_over_the_keys() {
        let mut state = UiState::default();
        assert_eq!(map(&state, key(KeyCode::Char('?'))), Some(Action::ShowHelp));
        state.help_open = true;
        assert_eq!(map(&state, key(KeyCode::Esc)), Some(Action::CloseHelp));
        assert_eq!(
            map(&state, key(KeyCode::Char('q'))),
            Some(Action::CloseHelp)
        );
        assert_eq!(map(&state, key(KeyCode::Char('j'))), Some(Action::Down));
        assert_eq!(map(&state, key(KeyCode::Char('i'))), None);
        assert_eq!(map(&state, ctrl('c')), Some(Action::Quit));
    }

    #[test]
    fn i_shows_details_on_the_sidebar_and_the_members_and_writes_on_the_messages() {
        let mut state = UiState::default();
        for focus in [Focus::Sidebar, Focus::Members] {
            state.focus = focus;
            assert_eq!(
                map(&state, key(KeyCode::Char('i'))),
                Some(Action::ShowDetails)
            );
        }
        state.focus = Focus::Messages;
        assert_eq!(map(&state, key(KeyCode::Char('i'))), Some(Action::Insert));
        assert_eq!(map(&state, key(KeyCode::Char('a'))), Some(Action::Insert));
    }

    #[test]
    fn i_shows_the_details_of_the_selected_message_and_takes_the_keys() {
        let mut state = UiState {
            mode: Mode::Select,
            ..UiState::default()
        };
        assert_eq!(map(&state, key(KeyCode::Char('i'))), Some(Action::ShowInfo));
        assert_eq!(map(&state, key(KeyCode::Char('d'))), Some(Action::Download));
        state.info_open = true;
        for code in [KeyCode::Esc, KeyCode::Char('i'), KeyCode::Char('q')] {
            assert_eq!(map(&state, key(code)), Some(Action::CloseInfo));
        }
        assert_eq!(map(&state, key(KeyCode::Char('j'))), Some(Action::Down));
        assert_eq!(map(&state, key(KeyCode::Char('d'))), Some(Action::Download));
        assert_eq!(map(&state, key(KeyCode::Char('r'))), None);
        assert_eq!(map(&state, ctrl('c')), Some(Action::Quit));
    }

    #[test]
    fn the_events_window_takes_the_keys() {
        let state = UiState {
            events: Some(crate::state::EventsWindow {
                guild_id: cord_core::model::Snowflake(10),
                cursor: 0,
            }),
            ..UiState::default()
        };
        let map = |c| map(&state, key(KeyCode::Char(c)));
        assert_eq!(map('l'), Some(Action::Interested));
        assert_eq!(map('j'), Some(Action::Down));
        assert_eq!(map('k'), Some(Action::Up));
        assert_eq!(map('q'), Some(Action::CloseEvents));
        assert_eq!(map('i'), None, "nothing else gets through");
        assert_eq!(
            super::map(&state, key(KeyCode::Esc)),
            Some(Action::CloseEvents)
        );
    }

    #[test]
    fn ctrl_c_quits_everywhere() {
        for mode in [
            Mode::Normal,
            Mode::Insert,
            Mode::Command,
            Mode::Search,
            Mode::Select,
        ] {
            let state = UiState {
                mode,
                ..UiState::default()
            };
            assert_eq!(map(&state, ctrl('c')), Some(Action::Quit));
        }
    }
}
