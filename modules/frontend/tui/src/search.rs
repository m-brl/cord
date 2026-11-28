//! The `/` search: people (`@`), text channels (`#`) and servers (`*`), as in Discord,
//! and the cached messages (`"`). Pure.

use cord_core::cache::Cache;
use cord_core::model::{Channel, ChannelType, Message, Snowflake};
use cord_gpg::armor;

use crate::format;

/// Most results listed.
const MAX_HITS: usize = 50;

/// What a result opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A DM or a text channel.
    Channel(Snowflake),
    /// A server: shown in the sidebar, expanded.
    Guild(Snowflake),
    /// A message: its channel is opened and the message selected.
    Message {
        channel_id: Snowflake,
        message_id: Snowflake,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub target: Target,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    People,
    Channels,
    Guilds,
    Messages,
}

/// Splits a leading `@`, `#`, `*` or `"` from the query: it narrows the search to one kind.
fn parse(query: &str) -> (Option<Scope>, &str) {
    match query.chars().next() {
        Some('@') => (Some(Scope::People), &query[1..]),
        Some('#') => (Some(Scope::Channels), &query[1..]),
        Some('*') => (Some(Scope::Guilds), &query[1..]),
        Some('"') => (Some(Scope::Messages), &query[1..]),
        _ => (None, query),
    }
}

/// The matches for `query`, best first: names starting with it, then the others. With
/// `"`, the cached messages that contain the words, newest first. Nothing for an empty
/// query without a prefix.
pub fn results(cache: &Cache, query: &str) -> Vec<Hit> {
    let (scope, needle) = parse(query);
    let needle = needle.trim().to_lowercase();
    if scope.is_none() && needle.is_empty() {
        return Vec::new();
    }
    if scope == Some(Scope::Messages) {
        return message_hits(cache, &needle);
    }
    let wants = |s| scope.is_none() || scope == Some(s);

    let mut hits: Vec<(Rank, Hit)> = Vec::new();
    if wants(Scope::People) {
        for channel in cache.channels().private() {
            let name = format::dm_name(cache, channel);
            if let Some(rank) = rank(&name, &needle) {
                let hit = Hit {
                    target: Target::Channel(channel.id),
                    label: format!("@{name}"),
                };
                hits.push(((Scope::People, rank, name.to_lowercase()), hit));
            }
        }
    }
    if wants(Scope::Channels) {
        let mut guilds: Vec<_> = cache.guilds().iter().collect();
        guilds.sort_by_cached_key(|g| (g.name.to_lowercase(), g.id));
        for guild in guilds {
            for channel in cache.channels().in_guild(guild.id) {
                let Some(name) = text_channel_name(channel) else {
                    continue;
                };
                if let Some(rank) = rank(name, &needle) {
                    let hit = Hit {
                        target: Target::Channel(channel.id),
                        label: format!("#{name}  ({})", guild.name),
                    };
                    hits.push(((Scope::Channels, rank, name.to_lowercase()), hit));
                }
            }
        }
    }
    if wants(Scope::Guilds) {
        for guild in cache.guilds().iter() {
            if let Some(rank) = rank(&guild.name, &needle) {
                let hit = Hit {
                    target: Target::Guild(guild.id),
                    label: format!("*{}", guild.name),
                };
                hits.push(((Scope::Guilds, rank, guild.name.to_lowercase()), hit));
            }
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0));
    hits.into_iter()
        .take(MAX_HITS)
        .map(|(_, hit)| hit)
        .collect()
}

/// The cached messages that contain the words of `query`, newest first. Armored OpenPGP
/// messages are not text until revealed, so they are left out.
fn message_hits(cache: &Cache, query: &str) -> Vec<Hit> {
    cache
        .messages()
        .search(query, None)
        .into_iter()
        .filter(|message| armor(&message.content).is_none())
        .take(MAX_HITS)
        .map(|message| Hit {
            target: Target::Message {
                channel_id: message.channel_id,
                message_id: message.id,
            },
            label: message_label(cache, message),
        })
        .collect()
}

/// `My Guild #general  Author: text`, the text on one line.
fn message_label(cache: &Cache, message: &Message) -> String {
    let text = crate::mentions::incoming(cache, message, &message.content);
    format!(
        "{}  {}: {}",
        format::channel_label(cache, message.channel_id),
        format::author_name(cache, message),
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

/// Kind, then how well the name matches, then the name: the sort key of a hit.
type Rank = (Scope, u8, String);

impl PartialOrd for Scope {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Scope {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (*self as u8).cmp(&(*other as u8))
    }
}

/// The name of a channel that holds text messages, as listed by `#`.
fn text_channel_name(channel: &Channel) -> Option<&str> {
    matches!(
        channel.kind,
        ChannelType::GuildText | ChannelType::GuildAnnouncement
    )
    .then(|| channel.name.as_deref())
    .flatten()
}

/// 0 when `name` starts with `needle`, 1 when it only contains it.
fn rank(name: &str, needle: &str) -> Option<u8> {
    let name = name.to_lowercase();
    if name.starts_with(needle) {
        Some(0)
    } else {
        name.contains(needle).then_some(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{DM, GENERAL, GUILD, RANDOM, cache};

    fn labels(query: &str) -> Vec<String> {
        results(&cache(), query)
            .into_iter()
            .map(|h| h.label)
            .collect()
    }

    #[test]
    fn nothing_without_a_query() {
        assert!(labels("").is_empty());
        assert!(labels("  ").is_empty());
    }

    #[test]
    fn at_finds_people() {
        let hits = results(&cache(), "@fri");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].target, Target::Channel(DM));
        assert_eq!(hits[0].label, "@Friend");
    }

    #[test]
    fn hash_finds_text_channels_only() {
        assert_eq!(labels("#"), ["#general  (My Guild)", "#random  (My Guild)"]);
        let hits = results(&cache(), "#rand");
        assert_eq!(hits[0].target, Target::Channel(RANDOM));
        assert!(labels("#voice").is_empty());
        assert!(labels("#friend").is_empty());
    }

    #[test]
    fn star_finds_servers() {
        let hits = results(&cache(), "*guild");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].target, Target::Guild(GUILD));
    }

    fn cache_with_messages() -> Cache {
        let mut cache = cache();
        let say = |id: &str, channel: Snowflake, content: &str| -> Message {
            serde_json::from_value(serde_json::json!({
                "id": id, "channel_id": channel,
                "author": {"id": "2", "username": "friend", "global_name": "Friend"},
                "content": content, "timestamp": "2026-01-01T12:34:56+00:00"
            }))
            .unwrap()
        };
        cache.messages_mut().insert_many([
            say("501", GENERAL, "deploy the server"),
            say("503", DM, "server\n  lunch?"),
            say("502", RANDOM, "nothing here"),
            say("504", DM, &format!("{}\nserver", cord_gpg::ARMOR_HEADER)),
        ]);
        cache
    }

    #[test]
    fn quote_finds_messages_newest_first() {
        let cache = cache_with_messages();
        let hits = results(&cache, "\"serv");
        let labels: Vec<_> = hits.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "@Friend  Friend: server lunch?",
                "My Guild #general  Friend: deploy the server"
            ]
        );
        assert_eq!(
            hits[0].target,
            Target::Message {
                channel_id: DM,
                message_id: Snowflake(503)
            }
        );
    }

    #[test]
    fn quote_needs_words_and_skips_armored_messages() {
        let cache = cache_with_messages();
        assert!(results(&cache, "\"").is_empty());
        assert!(results(&cache, "\" ?!").is_empty());
        assert!(
            results(&cache, "\"pgp").is_empty(),
            "ciphertext is not text"
        );
        assert_eq!(results(&cache, "\"deploy server").len(), 1, "every word");
        assert!(results(&cache, "serv").is_empty(), "no prefix: names only");
    }

    #[test]
    fn no_prefix_searches_everything_prefix_matches_first() {
        assert_eq!(labels("g"), ["#general  (My Guild)", "*My Guild"]);
        assert_eq!(labels("e"), ["@Friend", "#general  (My Guild)"]);
    }
}
