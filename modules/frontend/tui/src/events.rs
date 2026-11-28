//! Reaction to client events. The message view reads the cache, so only the status
//! line and the end of the session need handling here.

use std::process::ExitCode;

use cord_core::ClientEvent;
use cord_core::cache::Cache;
use cord_core::gateway::CloseAction;
use cord_core::model::{Event, Message, Status};
use tokio::sync::broadcast::error::RecvError;

use crate::format;
use crate::state::UiState;

/// Why the app stops, and what to print once the terminal is restored.
#[derive(Debug, PartialEq)]
pub struct Exit {
    pub code: ExitCode,
    pub message: Option<String>,
}

impl Exit {
    pub fn success() -> Self {
        Self {
            code: ExitCode::SUCCESS,
            message: None,
        }
    }

    /// A normal exit with something to tell once the terminal is restored.
    pub fn notice(message: impl Into<String>) -> Self {
        Self {
            code: ExitCode::SUCCESS,
            message: Some(message.into()),
        }
    }

    pub fn failure(message: impl Into<String>) -> Self {
        Self {
            code: ExitCode::FAILURE,
            message: Some(message.into()),
        }
    }
}

pub fn handle(
    event: Result<ClientEvent, RecvError>,
    state: &mut UiState,
    cache: &Cache,
) -> Option<Exit> {
    match event {
        Ok(ClientEvent::Dispatch(event)) => dispatch(&event, state, cache),
        Ok(ClientEvent::Connected) => state.info("connected, waiting for READY…"),
        Ok(ClientEvent::Disconnected {
            action: CloseAction::Fatal,
            code,
        }) => {
            return Some(Exit::failure(format!(
                "session refused by Discord (close code {code:?}); check the token"
            )));
        }
        Ok(ClientEvent::Disconnected { .. }) => state.error("disconnected"),
        // The messages are in the cache: the next frame shows them and the search finds them.
        Ok(ClientEvent::MessagesRestored) => {}
        Ok(ClientEvent::Reconnecting { attempt, delay }) => {
            state.info(format!("reconnecting (attempt {attempt}) in {delay:?}"));
        }
        Err(RecvError::Lagged(missed)) => {
            state.error(format!("display lagging, skipped {missed} events"));
        }
        Err(RecvError::Closed) => return Some(Exit::success()),
    }
    None
}

fn dispatch(event: &Event, state: &mut UiState, cache: &Cache) {
    match event {
        Event::Ready(_) => {
            state.ready = true;
            state.presence = Some(
                match cache
                    .users()
                    .current_user_id()
                    .map(|me| cache.presences().status(me))
                {
                    Some(Status::Idle) => Status::Idle,
                    Some(Status::Dnd) => Status::Dnd,
                    Some(Status::Invisible) => Status::Invisible,
                    _ => Status::Online,
                },
            );
            state.custom_status = cache
                .users()
                .current_user_id()
                .and_then(|me| cache.presences().get(me))
                .and_then(|presence| custom_text(&presence.activities));
            let me = cache
                .users()
                .current_user()
                .map_or("?", |u| u.username.as_str());
            state.info(format!(
                "logged in as {me} — j/k move, l open, i write, :q quit"
            ));
        }
        // Another client of the account may change the status too.
        Event::PresenceUpdate(presence)
            if presence.user_id().is_some()
                && presence.user_id() == cache.users().current_user_id() =>
        {
            if !matches!(presence.status, Status::Offline | Status::Unknown) {
                state.presence = Some(presence.status);
                state.custom_status = custom_text(&presence.activities);
            }
        }
        Event::MessageCreate(message)
            if state.current != Some(message.channel_id) && concerns_me(cache, message) =>
        {
            state.info(format!(
                "[{}] {}",
                format::channel_label(cache, message.channel_id),
                format::message_preview(cache, message)
            ));
        }
        _ => {}
    }
}

/// Messages from other channels worth interrupting for: DMs and mentions.
fn concerns_me(cache: &Cache, message: &Message) -> bool {
    let Some(me) = cache.users().current_user_id() else {
        return false;
    };
    if message.author.id == me {
        return false;
    }
    message.guild_id.is_none()
        || message.mention_everyone
        || message.mentions.iter().any(|user| user.id == me)
}

/// The text of the custom status among `activities` (the one of type 4).
fn custom_text(activities: &[cord_core::model::Activity]) -> Option<String> {
    activities
        .iter()
        .find(|activity| activity.kind == 4)
        .and_then(|activity| activity.state.clone())
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::state::Status;
    use crate::test_support::{DM, GENERAL, GUILD, ME, cache, message};

    fn create(message: Message) -> Result<ClientEvent, RecvError> {
        Ok(ClientEvent::Dispatch(Arc::new(Event::MessageCreate(
            Box::new(message),
        ))))
    }

    #[test]
    fn notifies_dms_and_mentions_from_other_channels() {
        let cache = cache();
        let mut state = UiState::default();
        handle(create(message(DM, None, 2, "hey")), &mut state, &cache);
        assert_eq!(
            state.status,
            Some(Status::Info("[@Friend] Friend: hey".to_owned()))
        );

        state.status = None;
        handle(
            create(message(GENERAL, Some(GUILD), 2, "chat")),
            &mut state,
            &cache,
        );
        handle(create(message(DM, None, ME.0, "mine")), &mut state, &cache);
        state.open(DM);
        handle(create(message(DM, None, 2, "here")), &mut state, &cache);
        assert_eq!(state.status, None);
    }

    #[test]
    fn stops_on_fatal_close_or_closed_stream() {
        let cache = cache();
        let mut state = UiState::default();
        let fatal = Ok(ClientEvent::Disconnected {
            action: CloseAction::Fatal,
            code: Some(4004),
        });
        assert_eq!(
            handle(fatal, &mut state, &cache).map(|e| e.code),
            Some(ExitCode::FAILURE)
        );
        assert_eq!(
            handle(Err(RecvError::Closed), &mut state, &cache),
            Some(Exit::success())
        );
    }
}
