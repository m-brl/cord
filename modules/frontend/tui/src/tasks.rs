//! Network work asked for by the UI, run as tasks so that the screen stays responsive.

use std::path::PathBuf;
use std::sync::Arc;

use cord_core::cache::Cache;
use cord_core::http::{GetMessages, Upload};
use cord_core::model::{Snowflake, Status as Availability};
use cord_core::{Client, CoreError};

use crate::action::Effect;
use crate::state::{History, UiState};

/// Messages fetched when opening a channel, and per page of history.
const PAGE: u8 = 50;

/// What a finished task reports back. Messages themselves are in the cache.
#[derive(Debug)]
pub enum Outcome {
    Opened,
    Older {
        channel_id: Snowflake,
        before: Option<Snowflake>,
        result: Result<usize, CoreError>,
    },
    Sent,
    /// The star was saved (or it was not: the error says so).
    StarSaved,
    StatusSet {
        status: Availability,
        text: Option<String>,
    },
    SendFailed {
        text: String,
        attachments: Vec<PathBuf>,
        error: CoreError,
    },
    Failed(CoreError),
}

/// Runs one effect. [`Effect::Quit`] is handled by the app and does nothing here.
pub async fn run(client: Arc<Client>, effect: Effect) -> Outcome {
    match effect {
        Effect::Open(channel_id) => match open(&client, channel_id).await {
            Ok(()) => Outcome::Opened,
            Err(error) => Outcome::Failed(error),
        },
        Effect::FetchOlder { channel_id, before } => {
            let page = GetMessages {
                limit: Some(PAGE),
                before,
                ..GetMessages::default()
            };
            let result = client
                .fetch_messages(channel_id, &page)
                .await
                .map(|messages| messages.len());
            Outcome::Older {
                channel_id,
                before,
                result,
            }
        }
        Effect::Send {
            channel_id,
            text,
            attachments,
        } => match send(&client, channel_id, &text, &attachments).await {
            Ok(()) => Outcome::Sent,
            Err(error) => Outcome::SendFailed {
                text,
                attachments,
                error,
            },
        },
        Effect::SetStatus { status, text } => {
            match client.set_status(status, text.as_deref()).await {
                Ok(()) => Outcome::StatusSet { status, text },
                Err(error) => Outcome::Failed(error),
            }
        }
        Effect::SetStar { id, starred } => match client.state().set_starred(id, starred) {
            Ok(()) => Outcome::StarSaved,
            Err(error) => Outcome::Failed(error.into()),
        },
        Effect::Quit => Outcome::Opened,
    }
}

/// Reads the files, then sends the message with them.
async fn send(
    client: &Client,
    channel_id: Snowflake,
    text: &str,
    attachments: &[PathBuf],
) -> Result<(), CoreError> {
    let mut files = Vec::with_capacity(attachments.len());
    for path in attachments {
        let data = tokio::fs::read(path)
            .await
            .map_err(|e| CoreError::Task(format!("cannot read {}: {e}", path.display())))?;
        let filename = path
            .file_name()
            .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
        files.push(Upload { filename, data });
    }
    client
        .send_message_with_files(channel_id, text, files)
        .await
        .map(drop)
}

/// Messages kept on disk first (shown at once), then the guild subscription, the
/// latest page, and the read marker.
async fn open(client: &Client, channel_id: Snowflake) -> Result<(), CoreError> {
    client.open_channel(channel_id).await;
    let guild_id = client
        .cache()
        .read()
        .channels()
        .get(channel_id)
        .and_then(|c| c.guild_id);
    if let Some(guild_id) = guild_id {
        // Typing, presence and member list updates, as the web client does on open.
        client.subscribe_guild(guild_id, &[channel_id]).await?;
    }
    let page = GetMessages {
        limit: Some(PAGE),
        ..GetMessages::default()
    };
    let messages = client.fetch_messages(channel_id, &page).await?;
    if let Some(newest) = messages.first()
        && let Err(error) = client.ack(channel_id, newest.id).await
    {
        // Only the unread marker suffers.
        tracing::warn!(%error, %channel_id, "cannot mark the channel as read");
    }
    Ok(())
}

/// Updates the state from a finished task.
pub fn apply(outcome: Outcome, state: &mut UiState, cache: &Cache) {
    match outcome {
        Outcome::Opened | Outcome::Sent | Outcome::StarSaved => {}
        Outcome::StatusSet { status, text } => {
            state.presence = Some(status);
            if let Some(text) = text {
                state.custom_status = Some(text).filter(|text| !text.is_empty());
            }
            state.info(crate::format::status_line(
                status,
                state.custom_status.as_deref(),
            ));
        }
        Outcome::Failed(error) => state.error(error.to_string()),
        Outcome::SendFailed {
            text,
            attachments,
            error,
        } => {
            if state.input.is_empty() {
                state.input.set(text);
            }
            // Files attached since come after the ones that failed.
            state.attachments.splice(0..0, attachments);
            state.error(format!("not sent: {error}"));
        }
        Outcome::Older { channel_id, .. } if state.current != Some(channel_id) => {}
        Outcome::Older {
            result: Err(error), ..
        } => {
            state.history = History::Idle;
            state.error(error.to_string());
        }
        Outcome::Older {
            channel_id,
            before,
            result: Ok(count),
        } => {
            let oldest = cache.messages().in_channel(channel_id).next().map(|m| m.id);
            if count == 0 {
                state.history = History::Exhausted;
                state.info("beginning of the channel");
            } else if before.is_some() && oldest >= before {
                // The cache keeps a bounded number of messages per channel: older
                // ones are dropped as soon as they are added.
                state.history = History::Exhausted;
                state.info("history limit reached");
            } else {
                state.history = History::Idle;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{DM, GENERAL, cache, message};

    fn older(before: u64, result: Result<usize, CoreError>) -> Outcome {
        Outcome::Older {
            channel_id: DM,
            before: Some(Snowflake(before)),
            result,
        }
    }

    #[test]
    fn history_ends_on_an_empty_page_or_at_the_cache_limit() {
        let mut cache = cache();
        let mut kept = message(DM, None, 2, "kept");
        kept.id = Snowflake(7);
        cache.messages_mut().insert_many([kept]);
        let mut state = UiState::default();
        state.open(DM);

        state.history = History::Loading;
        apply(older(9, Ok(3)), &mut state, &cache);
        assert_eq!(state.history, History::Idle, "older messages arrived");

        state.history = History::Loading;
        apply(older(7, Ok(3)), &mut state, &cache);
        assert_eq!(state.history, History::Exhausted, "they were evicted");

        state.history = History::Loading;
        apply(older(5, Ok(0)), &mut state, &cache);
        assert_eq!(state.history, History::Exhausted);
    }

    #[test]
    fn results_for_another_channel_are_ignored() {
        let cache = cache();
        let mut state = UiState::default();
        state.open(GENERAL);
        state.history = History::Loading;
        apply(older(9, Ok(0)), &mut state, &cache);
        assert_eq!(state.history, History::Loading);
    }

    #[test]
    fn failed_send_gives_the_text_and_files_back() {
        let cache = cache();
        let mut state = UiState::default();
        let error = CoreError::Task("boom".to_owned());
        apply(
            Outcome::SendFailed {
                text: "hello".to_owned(),
                attachments: vec![PathBuf::from("/tmp/a.txt")],
                error,
            },
            &mut state,
            &cache,
        );
        assert_eq!(state.input.text(), "hello");
        assert_eq!(state.attachments, [PathBuf::from("/tmp/a.txt")]);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }
}
