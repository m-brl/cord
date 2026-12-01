//! Network work asked for by the UI, run as tasks so that the screen stays responsive.

use std::path::PathBuf;
use std::sync::Arc;

use cord_core::cache::Cache;
use cord_core::http::{GetMessages, HttpError, Upload};
use cord_core::model::{Snowflake, Status as Availability};
use cord_core::{Client, CoreError};
use cord_gpg::{DEFAULT_MAX_LEN, Fingerprint, GpgError, Protection, Revealed};

use crate::action::Effect;
use crate::gpg::Gpg;
use crate::state::{History, Reveal, UiState};

/// Messages fetched when opening a channel, and per page of history.
const PAGE: u8 = 50;

/// What a finished task reports back. Messages themselves are in the cache.
#[derive(Debug)]
pub enum Outcome {
    Opened,
    /// The DM with a user exists and its messages were fetched.
    DmOpened(Snowflake),
    Older {
        channel_id: Snowflake,
        before: Option<Snowflake>,
        result: Result<usize, CoreError>,
    },
    Sent,
    /// One of our messages was modified.
    Edited,
    /// One of our messages was deleted.
    Deleted,
    /// Files to attach that the clipboard held (an image is saved as a file); empty if it
    /// held nothing to attach.
    Pasted(Vec<PathBuf>),
    /// The star was saved (or it was not: the error says so).
    StarSaved,
    /// We are, or are no longer, interested in the event called `name`.
    InterestSet {
        name: String,
        interested: bool,
    },
    /// We are in the server called `name`; `new_member` when we were not before.
    GuildJoined {
        name: String,
        new_member: bool,
    },
    /// The invite was refused, or could not be read.
    JoinFailed(CoreError),
    /// The server called `name` was created; the gateway brings it to the sidebar.
    GuildCreated(String),
    /// What we are interested in was read into the cache.
    InterestLoaded,
    GpgLinked {
        name: String,
        fingerprint: Fingerprint,
    },
    /// An armored message was opened (or could not be).
    Revealed {
        message_id: Snowflake,
        result: Result<Revealed, GpgError>,
    },
    /// Attachments were saved, or some could not be.
    Downloaded {
        saved: Vec<PathBuf>,
        failed: Vec<String>,
    },
    StatusSet {
        status: Availability,
        text: Option<String>,
    },
    SendFailed {
        text: String,
        attachments: Vec<PathBuf>,
        reply_to: Option<Snowflake>,
        protection: Protection,
        error: CoreError,
    },
    /// The modification was refused: the text goes back to the input.
    EditFailed {
        message_id: Snowflake,
        text: String,
        protection: Protection,
        error: CoreError,
    },
    Failed(CoreError),
}

/// Runs one effect. [`Effect::Quit`] and [`Effect::Disconnect`] are handled by the app and does nothing here.
pub async fn run(client: Arc<Client>, gpg: Gpg, effect: Effect) -> Outcome {
    match effect {
        Effect::Open(channel_id) => match open(&client, channel_id).await {
            Ok(()) => Outcome::Opened,
            Err(error) => Outcome::Failed(error),
        },
        Effect::OpenDm { user_id, name } => match open_dm(&client, user_id).await {
            Ok(channel_id) => Outcome::DmOpened(channel_id),
            Err(error) => Outcome::Failed(CoreError::Task(format!(
                "cannot open the DM with {name}: {error}"
            ))),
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
            reply_to,
            protection,
        } => match send(
            &client,
            &gpg,
            channel_id,
            &text,
            &attachments,
            reply_to,
            protection,
        )
        .await
        {
            Ok(()) => Outcome::Sent,
            Err(error) => Outcome::SendFailed {
                text,
                attachments,
                reply_to,
                protection,
                error,
            },
        },
        Effect::Edit {
            channel_id,
            message_id,
            text,
            protection,
        } => match edit(&client, &gpg, channel_id, message_id, &text, protection).await {
            Ok(()) => Outcome::Edited,
            Err(error) => Outcome::EditFailed {
                message_id,
                text,
                protection,
                error,
            },
        },
        Effect::Delete {
            channel_id,
            message_id,
        } => match client.delete_message(channel_id, message_id).await {
            Ok(()) => Outcome::Deleted,
            Err(error) => Outcome::Failed(CoreError::Task(format!(
                "cannot delete the message: {error}"
            ))),
        },
        Effect::Reveal {
            message_id,
            content,
            author,
        } => Outcome::Revealed {
            message_id,
            result: cord_gpg::reveal(&gpg.store, &*gpg.cipher, &content, Some(author)).await,
        },
        Effect::SetStatus { status, text } => {
            match client.set_status(status, text.as_deref()).await {
                Ok(()) => Outcome::StatusSet { status, text },
                Err(error) => Outcome::Failed(error),
            }
        }
        Effect::SetInterest {
            guild_id,
            event_id,
            name,
            interested,
        } => match client
            .set_event_interest(guild_id, event_id, interested)
            .await
        {
            Ok(()) => Outcome::InterestSet { name, interested },
            Err(error) => Outcome::Failed(error),
        },
        Effect::LoadInterest(guild_id) => match client.load_event_interest(guild_id).await {
            Ok(()) => Outcome::InterestLoaded,
            Err(error) => Outcome::Failed(error),
        },
        Effect::JoinGuild(invite) => match client.join_guild(&invite).await {
            Ok(joined) => Outcome::GuildJoined {
                name: joined.target_name().to_owned(),
                new_member: joined.new_member != Some(false),
            },
            Err(error) => Outcome::JoinFailed(error),
        },
        Effect::CreateGuild(name) => match client.create_guild(&name).await {
            Ok(guild) => Outcome::GuildCreated(guild.name),
            Err(error) => Outcome::Failed(error),
        },
        Effect::SetStar { id, starred } => match client.state().set_starred(id, starred) {
            Ok(()) => Outcome::StarSaved,
            Err(error) => Outcome::Failed(error.into()),
        },
        Effect::GpgLink {
            user_id,
            name,
            fingerprint,
        } => match gpg.store.link(user_id, &fingerprint) {
            Ok(()) => Outcome::GpgLinked { name, fingerprint },
            Err(error) => Outcome::Failed(CoreError::Task(format!("cannot link: {error}"))),
        },
        Effect::PasteClipboard => match paste_clipboard().await {
            Ok(files) => Outcome::Pasted(files),
            Err(error) => Outcome::Failed(CoreError::Task(error)),
        },
        Effect::Download(files) => download(&client, &files).await,
        Effect::Quit | Effect::Disconnect => Outcome::Opened,
    }
}

/// Fetches each file and saves it in the downloads folder; one failing does not stop the rest.
async fn download(client: &Client, files: &[(String, String)]) -> Outcome {
    let dir = crate::download::dir();
    let mut saved = Vec::new();
    let mut failed = Vec::new();
    for (filename, url) in files {
        let result = match client.http().download(url).await {
            Ok(data) => {
                let (dir, filename) = (dir.clone(), filename.clone());
                tokio::task::spawn_blocking(move || crate::download::save(&dir, &filename, &data))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()))
            }
            Err(error) => Err(error.to_string()),
        };
        match result {
            Ok(path) => saved.push(path),
            Err(error) => failed.push(format!("{filename}: {error}")),
        }
    }
    Outcome::Downloaded { saved, failed }
}

/// The files the clipboard holds, or its image saved as a file.
async fn paste_clipboard() -> Result<Vec<PathBuf>, String> {
    match crate::clipboard::read().await? {
        crate::clipboard::Content::Files(files) => Ok(files),
        crate::clipboard::Content::Image(image) => {
            crate::clipboard::save(&image).await.map(|path| vec![path])
        }
        crate::clipboard::Content::Nothing => Ok(Vec::new()),
    }
}

/// Resolves the mentions of the text, then signs and/or encrypts it if asked to (never
/// falling back to clear text).
async fn prepare(
    client: &Client,
    gpg: &Gpg,
    channel_id: Snowflake,
    text: &str,
    protection: Protection,
) -> Result<String, CoreError> {
    let mentioned = crate::mentions::outgoing(&client.cache().read(), channel_id, text);
    if protection.is_none() {
        return Ok(mentioned);
    }
    let (to, me) = {
        let cache = client.cache().read();
        let to = cache
            .channels()
            .get(channel_id)
            .filter(|channel| channel.kind.is_private())
            .map(|channel| channel.recipient_ids())
            .unwrap_or_default();
        (to, cache.users().current_user_id())
    };
    cord_gpg::protect(
        &gpg.store,
        &*gpg.cipher,
        protection,
        &to,
        me,
        &mentioned,
        DEFAULT_MAX_LEN,
    )
    .await
    .map_err(|error| CoreError::Task(describe(client, error)))
}

/// Replaces the text of one of our messages, prepared as a new message would be.
async fn edit(
    client: &Client,
    gpg: &Gpg,
    channel_id: Snowflake,
    message_id: Snowflake,
    text: &str,
    protection: Protection,
) -> Result<(), CoreError> {
    let text = prepare(client, gpg, channel_id, text, protection).await?;
    client
        .edit_message(channel_id, message_id, text)
        .await
        .map(drop)
}

/// Prepares the text, reads the files, then sends the message with them.
async fn send(
    client: &Client,
    gpg: &Gpg,
    channel_id: Snowflake,
    text: &str,
    attachments: &[PathBuf],
    reply_to: Option<Snowflake>,
    protection: Protection,
) -> Result<(), CoreError> {
    let text = prepare(client, gpg, channel_id, text, protection).await?;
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
    match reply_to {
        Some(message_id) => client.send_reply(channel_id, message_id, text, files).await,
        None => {
            client
                .send_message_with_files(channel_id, text, files)
                .await
        }
    }
    .map(drop)
}

/// The error as shown to the user: users with no key are named rather than numbered.
fn describe(client: &Client, error: GpgError) -> String {
    let GpgError::MissingKeys(users) = error else {
        return error.to_string();
    };
    let cache = client.cache().read();
    let names: Vec<_> = users
        .iter()
        .map(|id| {
            cache
                .users()
                .get(*id)
                .map_or_else(|| id.to_string(), |user| user.display_name().to_owned())
        })
        .collect();
    format!(
        "not sent: some keys are missing, no key is linked to {}",
        names.join(", ")
    )
}

/// Asks Discord for the DM with `user_id` (it returns the existing one), then loads it like
/// any opened channel.
async fn open_dm(client: &Client, user_id: Snowflake) -> Result<Snowflake, CoreError> {
    let channel_id = client.open_dm(user_id).await?.id;
    open(client, channel_id).await?;
    Ok(channel_id)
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
        Outcome::Opened
        | Outcome::Sent
        | Outcome::Edited
        | Outcome::Deleted
        | Outcome::StarSaved
        | Outcome::InterestLoaded => {}
        Outcome::DmOpened(channel_id) => state.open(channel_id),
        Outcome::InterestSet { name, interested } if interested => {
            state.info(format!("interested in {name}"));
        }
        Outcome::InterestSet { name, .. } => state.info(format!("no longer interested in {name}")),
        Outcome::GuildJoined { name, new_member } if new_member => {
            state.info(format!("joined {name}"));
        }
        Outcome::GuildJoined { name, .. } => state.info(format!("already in {name}")),
        Outcome::JoinFailed(CoreError::Http(HttpError::CaptchaRequired(_))) => state.error(
            "Discord wants a captcha solved to join, which cord cannot show: join from the official app",
        ),
        Outcome::JoinFailed(error) => state.error(format!("not joined: {error}")),
        Outcome::GuildCreated(name) => state.info(format!("created {name}")),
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
        Outcome::Pasted(files) if files.is_empty() => {
            state.error("nothing to attach in the clipboard (no file or image)");
        }
        Outcome::Pasted(files) => crate::commands::attach_files(state, files),
        Outcome::GpgLinked { name, fingerprint } => {
            state.info(format!("linked {name} to key {fingerprint}"));
        }
        Outcome::Downloaded { saved, failed } if failed.is_empty() => {
            let names: Vec<_> = saved
                .iter()
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy())
                .collect();
            let dir = saved
                .first()
                .and_then(|p| p.parent())
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            state.info(format!("saved {} in {dir}", names.join(", ")));
        }
        Outcome::Downloaded { saved, failed } => {
            state.error(format!(
                "not downloaded: {} ({} saved)",
                failed.join("; "),
                saved.len()
            ));
        }
        Outcome::Revealed { message_id, result } => {
            // Hiding the message meanwhile (or leaving the channel) cancels the opening.
            if state.reveals.get(&message_id) != Some(&Reveal::Pending) {
                return;
            }
            let reveal = match result {
                Ok(revealed) => Reveal::Shown(revealed),
                Err(GpgError::BadSignature(why)) => Reveal::BadSignature(why),
                Err(error) => Reveal::Failed(error.to_string()),
            };
            state.reveals.insert(message_id, reveal);
            if matches!(state.status, Some(crate::state::Status::Info(_))) {
                state.status = None;
            }
        }
        Outcome::Failed(error) => state.error(error.to_string()),
        Outcome::EditFailed {
            message_id,
            text,
            protection,
            error,
        } => {
            // Back to the rewriting, unless something else is being written meanwhile.
            if state.input.is_empty() && state.editing.is_none() {
                state.input.set(text);
                state.editing = Some(message_id);
                state.protection = protection;
                state.mode = crate::state::Mode::Insert;
            }
            state.error(format!("not modified: {error}"));
        }
        Outcome::SendFailed {
            text,
            attachments,
            reply_to,
            protection,
            error,
        } => {
            state.protection.sign |= protection.sign;
            state.protection.encrypt |= protection.encrypt;
            if state.input.is_empty() {
                state.input.set(text);
            }
            if state.reply_to.is_none() {
                state.reply_to = reply_to;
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
                reply_to: Some(Snowflake(7)),
                protection: Protection::default(),
                error,
            },
            &mut state,
            &cache,
        );
        assert_eq!(state.input.text(), "hello");
        assert_eq!(state.attachments, [PathBuf::from("/tmp/a.txt")]);
        assert_eq!(state.reply_to, Some(Snowflake(7)));
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }

    #[test]
    fn pasted_files_are_attached() {
        let dir = std::env::temp_dir().join(format!("cord-pasted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("photo.png");
        std::fs::write(&file, "x").unwrap();

        let cache = cache();
        let mut state = UiState::default();
        apply(Outcome::Pasted(Vec::new()), &mut state, &cache);
        assert!(state.attachments.is_empty());
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));

        apply(Outcome::Pasted(vec![file.clone()]), &mut state, &cache);
        assert_eq!(state.attachments, std::slice::from_ref(&file));
        assert!(matches!(state.status, Some(crate::state::Status::Info(_))));

        // A missing file is reported, the others are still attached.
        let missing = dir.join("gone.png");
        apply(
            Outcome::Pasted(vec![missing, file.clone()]),
            &mut state,
            &cache,
        );
        assert_eq!(state.attachments, [file.clone(), file]);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn revealed(authorship: cord_gpg::Authorship) -> Result<Revealed, GpgError> {
        Ok(Revealed {
            text: "secret".to_owned(),
            authorship,
        })
    }

    #[test]
    fn an_opened_message_is_kept_for_display() {
        let cache = cache();
        let mut state = UiState::default();
        state.reveals.insert(Snowflake(7), Reveal::Pending);
        state.info("opening…");
        apply(
            Outcome::Revealed {
                message_id: Snowflake(7),
                result: revealed(cord_gpg::Authorship::Unsigned),
            },
            &mut state,
            &cache,
        );
        assert!(matches!(
            state.reveals.get(&Snowflake(7)),
            Some(Reveal::Shown(r)) if r.text == "secret"
        ));
        assert_eq!(state.status, None);
    }

    #[test]
    fn a_bad_signature_is_kept_apart_from_other_failures() {
        let cache = cache();
        let mut state = UiState::default();
        for (id, error) in [
            (7, GpgError::BadSignature("altered".to_owned())),
            (8, GpgError::NotUtf8),
        ] {
            state.reveals.insert(Snowflake(id), Reveal::Pending);
            apply(
                Outcome::Revealed {
                    message_id: Snowflake(id),
                    result: Err(error),
                },
                &mut state,
                &cache,
            );
        }
        assert!(matches!(
            state.reveals[&Snowflake(7)],
            Reveal::BadSignature(_)
        ));
        assert!(matches!(state.reveals[&Snowflake(8)], Reveal::Failed(_)));
    }

    #[test]
    fn an_opening_that_was_cancelled_is_dropped() {
        let cache = cache();
        let mut state = UiState::default();
        apply(
            Outcome::Revealed {
                message_id: Snowflake(7),
                result: revealed(cord_gpg::Authorship::Unsigned),
            },
            &mut state,
            &cache,
        );
        assert!(state.reveals.is_empty(), "the clear text is not kept");
    }

    #[test]
    fn a_failed_protected_send_keeps_the_protection() {
        let cache = cache();
        let mut state = UiState::default();
        apply(
            Outcome::SendFailed {
                text: "hello".to_owned(),
                attachments: Vec::new(),
                reply_to: None,
                protection: Protection {
                    encrypt: true,
                    sign: false,
                },
                error: CoreError::Task("boom".to_owned()),
            },
            &mut state,
            &cache,
        );
        assert!(state.protection.encrypt && !state.protection.sign);
    }
}
