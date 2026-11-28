//! `search`: prints the cached messages that contain the words given, newest first.
//!
//! The cache holds what is kept on disk plus what arrived during the session. Armored
//! OpenPGP messages are left out: their text is not readable without decrypting them.

use cord_core::Client;
use cord_core::cache::Cache;
use cord_core::model::{Channel, Message};
use cord_gpg::armor;

use crate::error::CliError;

/// Messages printed when `-n` is not given.
pub const DEFAULT_LIMIT: usize = 50;

pub fn run(client: &Client, query: &str, limit: usize) -> Result<(), CliError> {
    let cache = client.cache().read();
    let found: Vec<_> = cache
        .messages()
        .search(query, None)
        .into_iter()
        .filter(|message| armor(&message.content).is_none())
        .collect();
    for message in found.iter().take(limit) {
        println!("{}", line(&cache, message));
    }
    if found.len() > limit {
        eprintln!("{} more, use -n to show them", found.len() - limit);
    }
    Ok(())
}

/// `2026-01-01 12:30  #general (Guild)  Author: text`, on a single line.
fn line(cache: &Cache, message: &Message) -> String {
    let author = cache
        .display_name(message.guild_id, message.author.id)
        .unwrap_or_else(|| message.author.display_name());
    let text = message.content.split_whitespace().collect::<Vec<_>>();
    format!(
        "{}  {}  {author}: {}",
        minute(&message.timestamp),
        channel_label(cache, message),
        text.join(" ")
    )
}

/// `YYYY-MM-DD HH:MM` of an ISO-8601 timestamp (as sent by Discord, UTC); whatever it
/// is when it does not have that shape.
fn minute(timestamp: &str) -> String {
    match timestamp.get(..16) {
        Some(minute) if minute.as_bytes().get(10) == Some(&b'T') => minute.replacen('T', " ", 1),
        _ => timestamp.to_owned(),
    }
}

/// `@Friend` for a DM, `#general (Guild)` for a server channel.
fn channel_label(cache: &Cache, message: &Message) -> String {
    let Some(channel) = cache.channels().get(message.channel_id) else {
        return message.channel_id.to_string();
    };
    if channel.kind.is_private() {
        return format!("@{}", dm_name(cache, channel));
    }
    let name = channel.name.as_deref().unwrap_or_default();
    match channel.guild_id.and_then(|id| cache.guilds().get(id)) {
        Some(guild) => format!("#{name} ({})", guild.name),
        None => format!("#{name}"),
    }
}

/// Names of the DM recipients, or the group name.
fn dm_name(cache: &Cache, channel: &Channel) -> String {
    if let Some(name) = channel.name.as_deref().filter(|n| !n.is_empty()) {
        return name.to_owned();
    }
    let names: Vec<_> = channel
        .recipient_ids()
        .into_iter()
        .map(|id| {
            cache
                .users()
                .get(id)
                .map_or_else(|| id.to_string(), |u| u.display_name().to_owned())
        })
        .collect();
    if names.is_empty() {
        channel.id.to_string()
    } else {
        names.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use cord_core::cache::ApplyEvent;
    use cord_core::model::Event;
    use serde_json::json;

    use super::*;

    fn cache_with(messages: &[(&str, &str, &str, &str)]) -> Cache {
        let ready = serde_json::from_value(json!({
            "v": 9,
            "user": {"id": "1", "username": "me"},
            "session_id": "s",
            "guilds": [{
                "id": "10",
                "properties": {"name": "My Guild"},
                "channels": [{"id": "11", "type": 0, "name": "general"}]
            }],
            "private_channels": [{"id": "20", "type": 1, "recipient_ids": ["2"]}],
            "users": [{"id": "2", "username": "friend", "global_name": "Friend"}]
        }))
        .unwrap();
        let mut cache = Cache::new();
        cache.apply(&Event::Ready(Box::new(ready)));
        for (id, channel, timestamp, content) in messages {
            let message = serde_json::from_value(json!({
                "id": id, "channel_id": channel, "author": {"id": "2", "username": "friend", "global_name": "Friend"},
                "content": content, "timestamp": timestamp
            }))
            .unwrap();
            cache.apply(&Event::MessageCreate(Box::new(message)));
        }
        cache
    }

    fn lines(cache: &Cache, query: &str) -> Vec<String> {
        cache
            .messages()
            .search(query, None)
            .into_iter()
            .map(|m| line(cache, m))
            .collect()
    }

    #[test]
    fn a_line_names_the_channel_the_author_and_the_time() {
        let cache = cache_with(&[
            (
                "1",
                "11",
                "2026-01-01T12:30:45.000000+00:00",
                "deploy tonight",
            ),
            ("2", "20", "2026-01-02T08:05:00+00:00", "deploy\n  tomorrow"),
        ]);
        assert_eq!(
            lines(&cache, "deploy"),
            [
                "2026-01-02 08:05  @Friend  Friend: deploy tomorrow",
                "2026-01-01 12:30  #general (My Guild)  Friend: deploy tonight",
            ]
        );
    }

    #[test]
    fn armored_messages_are_not_text() {
        let armored = format!("{}\nhello", cord_gpg::ARMOR_HEADER);
        let cache = cache_with(&[("1", "20", "2026-01-01T00:00:00+00:00", &armored)]);
        assert_eq!(cache.messages().search("hello", None).len(), 1);
        assert!(armor(&cache.messages().search("hello", None)[0].content).is_some());
    }

    #[test]
    fn unknown_channels_and_odd_timestamps_are_shown_as_they_are() {
        let cache = cache_with(&[("1", "99", "soon", "hello")]);
        assert_eq!(lines(&cache, "hello"), ["soon  99  Friend: hello"]);
    }
}
