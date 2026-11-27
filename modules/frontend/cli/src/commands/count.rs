//! `count`: loads the new messages of every unread channel and prints how many are unread.

use cord_core::Client;
use cord_core::http::GetMessages;
use cord_core::model::{Message, Snowflake};

use crate::error::CliError;

/// The API maximum per page.
const PAGE: u8 = 100;

pub async fn run(client: &Client) -> Result<(), CliError> {
    let (me, channels) = {
        let cache = client.cache().read();
        let guild_channels = cache
            .guilds()
            .iter()
            .flat_map(|guild| cache.channels().in_guild(guild.id));
        let channels: Vec<(Snowflake, Option<Snowflake>)> = guild_channels
            .chain(cache.channels().private())
            .filter(|channel| cache.is_unread(channel.id))
            .map(|channel| (channel.id, cache.read_states().last_read(channel.id)))
            .collect();
        (cache.users().current_user_id(), channels)
    };

    let mut total = 0;
    for (channel_id, last_read) in channels {
        match unread_in(client, channel_id, last_read, me).await {
            Ok(count) => total += count,
            // One failing channel (no access, rate limit) must not hide the others.
            Err(error) => tracing::warn!(%error, %channel_id, "cannot load the channel"),
        }
    }
    println!("{total}");
    Ok(())
}

/// Fetches the messages after the read position (every page of them; the latest page
/// when nothing was ever read) into the cache, and counts those not written by `me`.
async fn unread_in(
    client: &Client,
    channel_id: Snowflake,
    last_read: Option<Snowflake>,
    me: Option<Snowflake>,
) -> Result<usize, CliError> {
    let Some(mut after) = last_read else {
        let page = GetMessages {
            limit: Some(PAGE),
            ..GetMessages::default()
        };
        let messages = client.fetch_messages(channel_id, &page).await?;
        return Ok(count_from_others(&messages, me));
    };

    let mut count = 0;
    loop {
        let page = GetMessages {
            limit: Some(PAGE),
            after: Some(after),
            ..GetMessages::default()
        };
        let messages = client.fetch_messages(channel_id, &page).await?;
        count += count_from_others(&messages, me);
        // The API answers newest first; continue from the newest one.
        match messages.iter().map(|m| m.id).max() {
            Some(newest) if messages.len() == usize::from(PAGE) => after = newest,
            _ => return Ok(count),
        }
    }
}

fn count_from_others(messages: &[Message], me: Option<Snowflake>) -> usize {
    messages
        .iter()
        .filter(|message| Some(message.author.id) != me)
        .count()
}
