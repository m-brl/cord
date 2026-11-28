//! The sidebar tree as a flat list of entries. Pure: reads the cache only.

use std::collections::BTreeSet;

use cord_core::cache::Cache;
use cord_core::model::{Channel, ChannelType, Guild, ScheduledEventStatus, Snowflake};

use crate::format;

/// Unread state of a channel or guild.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    None,
    Unread,
    Mentions(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A section title (not selectable).
    Header(&'static str),
    Dm {
        id: Snowflake,
        name: String,
        marker: Marker,
    },
    Guild {
        id: Snowflake,
        name: String,
        expanded: bool,
        marker: Marker,
    },
    /// A channel category of an expanded guild (not selectable).
    Category(String),
    Channel {
        id: Snowflake,
        name: String,
        marker: Marker,
    },
    /// A forum channel (not selectable: its posts are the [`Entry::Thread`]s below it).
    Forum(String),
    /// A voice or stage channel (not selectable: voice is only shown, the people connected
    /// to it are the [`Entry::VoiceUser`]s below it).
    Voice { name: String, stage: bool },
    /// Someone connected to the voice channel listed above.
    VoiceUser {
        name: String,
        muted: bool,
        deafened: bool,
        /// Sharing their screen or their camera.
        live: bool,
    },
    /// How many events the guild announces. Selectable when there are some: it opens the
    /// window that lists them.
    Events {
        guild_id: Snowflake,
        count: usize,
        /// At least one is going on now.
        live: bool,
    },
    /// A thread, e.g. a post of the forum listed above it.
    Thread {
        id: Snowflake,
        name: String,
        marker: Marker,
    },
}

impl Entry {
    pub fn selectable(&self) -> bool {
        match self {
            Self::Events { count, .. } => *count > 0,
            other => !matches!(
                other,
                Self::Header(_)
                    | Self::Category(_)
                    | Self::Forum(_)
                    | Self::Voice { .. }
                    | Self::VoiceUser { .. }
            ),
        }
    }
}

/// Starred conversations first, then the other private channels, then the other guilds;
/// expanded guilds show how many events they announce, then their chat and voice channels,
/// those outside of a category first, then each category in order. The people connected to
/// a voice channel are listed under it.
pub fn entries(cache: &Cache, expanded: &BTreeSet<Snowflake>, starred: &[Snowflake]) -> Vec<Entry> {
    let mut out = Vec::new();

    // A star outlives what it points to (a guild left, a DM closed): that one is skipped.
    let mut pinned = false;
    for &id in starred {
        let before = out.len();
        if let Some(channel) = cache.channels().get(id).filter(|c| c.kind.is_private()) {
            out.push(dm_entry(cache, channel));
        } else if let Some(guild) = cache.guilds().get(id) {
            push_guild(cache, guild, expanded, &mut out);
        }
        if out.len() > before && !pinned {
            out.insert(before, Entry::Header("Starred"));
            pinned = true;
        }
    }

    let private: Vec<_> = cache
        .channels()
        .private()
        .into_iter()
        .filter(|c| !starred.contains(&c.id))
        .collect();
    if !private.is_empty() {
        out.push(Entry::Header("Direct messages"));
        out.extend(private.into_iter().map(|channel| dm_entry(cache, channel)));
    }

    let mut guilds: Vec<_> = cache
        .guilds()
        .iter()
        .filter(|g| !starred.contains(&g.id))
        .collect();
    guilds.sort_by_cached_key(|g| (g.name.to_lowercase(), g.id));
    if !guilds.is_empty() {
        out.push(Entry::Header("Servers"));
    }
    for guild in guilds {
        push_guild(cache, guild, expanded, &mut out);
    }
    out
}

fn dm_entry(cache: &Cache, channel: &Channel) -> Entry {
    Entry::Dm {
        id: channel.id,
        name: format::dm_name(cache, channel),
        marker: marker(cache, channel.id),
    }
}

fn push_guild(cache: &Cache, guild: &Guild, expanded: &BTreeSet<Snowflake>, out: &mut Vec<Entry>) {
    let channels = cache.channels().in_guild(guild.id);
    let is_expanded = expanded.contains(&guild.id);
    out.push(Entry::Guild {
        id: guild.id,
        name: guild.name.clone(),
        expanded: is_expanded,
        marker: guild_marker(cache, &channels),
    });
    if is_expanded {
        push_events(cache, guild.id, out);
        push_channels(cache, &channels, out);
    }
}

/// The line that counts the events of a guild; the window behind it lists them.
fn push_events(cache: &Cache, guild_id: Snowflake, out: &mut Vec<Entry>) {
    let events = cache.scheduled_events().in_guild(guild_id);
    out.push(Entry::Events {
        guild_id,
        count: events.len(),
        live: events
            .iter()
            .any(|event| event.status == ScheduledEventStatus::Active),
    });
}

/// `channels` sorted by position, as [`cord_core::cache::Cache`] gives them.
fn push_channels(cache: &Cache, channels: &[&Channel], out: &mut Vec<Entry>) {
    let categories: Vec<_> = channels
        .iter()
        .filter(|c| c.kind == ChannelType::GuildCategory)
        .collect();
    let in_category = |c: &Channel| {
        c.parent_id
            .is_some_and(|parent| categories.iter().any(|cat| cat.id == parent))
    };
    let name = |c: &Channel| c.name.clone().unwrap_or_else(|| c.id.to_string());
    // Pushes a channel followed by its listed threads, most recent first.
    let push = |c: &Channel, out: &mut Vec<Entry>| {
        if is_voice(c.kind) {
            out.push(Entry::Voice {
                name: name(c),
                stage: c.kind == ChannelType::GuildStageVoice,
            });
            out.extend(voice_users(cache, c));
            return;
        }
        if is_forum(c.kind) {
            out.push(Entry::Forum(name(c)));
        } else {
            out.push(Entry::Channel {
                id: c.id,
                name: name(c),
                marker: marker(cache, c.id),
            });
        }
        // Forums list all their posts, other channels only the threads we joined.
        let mut threads: Vec<_> = channels
            .iter()
            .filter(|t| {
                t.kind.is_thread()
                    && t.parent_id == Some(c.id)
                    && (is_forum(c.kind) || t.is_joined_thread())
            })
            .collect();
        threads.sort_by_key(|t| std::cmp::Reverse(t.last_message_id.unwrap_or(t.id)));
        out.extend(threads.into_iter().map(|t| Entry::Thread {
            id: t.id,
            name: name(t),
            marker: marker(cache, t.id),
        }));
    };

    for c in channels
        .iter()
        .filter(|c| is_shown(c.kind) && !in_category(c))
    {
        push(c, out);
    }
    for category in &categories {
        let children: Vec<_> = channels
            .iter()
            .filter(|c| is_shown(c.kind) && c.parent_id == Some(category.id))
            .collect();
        if children.is_empty() {
            continue;
        }
        out.push(Entry::Category(
            category.name.clone().unwrap_or_default().to_uppercase(),
        ));
        for c in children {
            push(c, out);
        }
    }
}

/// What the tree shows of a guild: the listed channels, and the voice ones.
fn is_shown(kind: ChannelType) -> bool {
    is_listed(kind) || is_voice(kind)
}

fn is_voice(kind: ChannelType) -> bool {
    matches!(kind, ChannelType::GuildVoice | ChannelType::GuildStageVoice)
}

/// The people connected to a voice channel, by name.
fn voice_users(cache: &Cache, channel: &Channel) -> Vec<Entry> {
    let mut users: Vec<_> = cache
        .voice_states()
        .in_channel(channel.id)
        .into_iter()
        .map(|state| {
            let name = cache
                .display_name(channel.guild_id, state.user_id)
                .map_or_else(|| state.user_id.to_string(), str::to_owned);
            Entry::VoiceUser {
                name,
                muted: state.is_muted(),
                deafened: state.is_deafened(),
                live: state.self_stream || state.self_video,
            }
        })
        .collect();
    users.sort_by_cached_key(|user| match user {
        Entry::VoiceUser { name, .. } => name.to_lowercase(),
        _ => String::new(),
    });
    users
}

/// Chat channels and forums: the ones that have messages to read and unread markers
/// (threads hang off their parent).
fn is_listed(kind: ChannelType) -> bool {
    matches!(
        kind,
        ChannelType::GuildText | ChannelType::GuildAnnouncement
    ) || is_forum(kind)
}

fn is_forum(kind: ChannelType) -> bool {
    matches!(kind, ChannelType::GuildForum | ChannelType::GuildMedia)
}

fn marker(cache: &Cache, channel_id: Snowflake) -> Marker {
    let mentions = cache.read_states().mention_count(channel_id);
    if mentions > 0 {
        Marker::Mentions(mentions)
    } else if cache.is_unread(channel_id) {
        Marker::Unread
    } else {
        Marker::None
    }
}

/// Threads shown in the tree: every forum post, and the threads we joined elsewhere.
fn is_listed_thread(c: &Channel, channels: &[&Channel]) -> bool {
    c.kind.is_thread()
        && c.parent_id.is_some_and(|p| {
            channels
                .iter()
                .any(|f| f.id == p && (is_forum(f.kind) || c.is_joined_thread()))
        })
}

fn guild_marker(cache: &Cache, channels: &[&Channel]) -> Marker {
    let listed = channels
        .iter()
        .filter(|c| is_listed(c.kind) && !is_forum(c.kind) || is_listed_thread(c, channels));
    let mentions: u32 = listed
        .clone()
        .map(|c| cache.read_states().mention_count(c.id))
        .sum();
    if mentions > 0 {
        Marker::Mentions(mentions)
    } else if listed.into_iter().any(|c| cache.is_unread(c.id)) {
        Marker::Unread
    } else {
        Marker::None
    }
}

/// The selectable entry closest to `cursor` (at or after it, else before), if any.
pub fn clamp(entries: &[Entry], cursor: usize) -> Option<usize> {
    let after = entries
        .iter()
        .enumerate()
        .skip(cursor)
        .find(|(_, e)| e.selectable());
    let before = || {
        entries
            .iter()
            .enumerate()
            .take(cursor.min(entries.len()))
            .rev()
            .find(|(_, e)| e.selectable())
    };
    after.or_else(before).map(|(i, _)| i)
}

/// The next selectable entry after `cursor`, or `cursor` itself at the end.
pub fn next(entries: &[Entry], cursor: usize) -> Option<usize> {
    let cursor = clamp(entries, cursor)?;
    let found = entries
        .iter()
        .enumerate()
        .skip(cursor + 1)
        .find(|(_, e)| e.selectable());
    Some(found.map_or(cursor, |(i, _)| i))
}

/// The previous selectable entry before `cursor`, or `cursor` itself at the start.
pub fn previous(entries: &[Entry], cursor: usize) -> Option<usize> {
    let cursor = clamp(entries, cursor)?;
    let found = entries
        .iter()
        .enumerate()
        .take(cursor)
        .rev()
        .find(|(_, e)| e.selectable());
    Some(found.map_or(cursor, |(i, _)| i))
}

pub fn first(entries: &[Entry]) -> Option<usize> {
    clamp(entries, 0)
}

pub fn last(entries: &[Entry]) -> Option<usize> {
    clamp(entries, entries.len())
}

#[cfg(test)]
mod tests {
    use cord_core::cache::ApplyEvent;
    use cord_core::model::Event;
    use serde_json::json;

    use super::*;
    use crate::test_support::{DM, GENERAL, GUILD, JOINED, POST, RANDOM, VOICE, cache};

    #[test]
    fn collapsed_guilds_hide_their_channels() {
        let cache = cache();
        let entries = entries(&cache, &BTreeSet::new(), &[]);
        assert_eq!(
            entries,
            [
                Entry::Header("Direct messages"),
                Entry::Dm {
                    id: DM,
                    name: "Friend".to_owned(),
                    marker: Marker::Unread,
                },
                Entry::Header("Servers"),
                Entry::Guild {
                    id: GUILD,
                    name: "My Guild".to_owned(),
                    expanded: false,
                    marker: Marker::Mentions(2),
                },
            ]
        );
    }

    #[test]
    fn expanded_guild_lists_chat_channels_in_order() {
        let cache = cache();
        let entries = entries(&cache, &BTreeSet::from([GUILD]), &[]);
        assert_eq!(
            [&entries[5], &entries[7]],
            [
                &Entry::Channel {
                    id: GENERAL,
                    name: "general".to_owned(),
                    marker: Marker::None,
                },
                &Entry::Channel {
                    id: RANDOM,
                    name: "random".to_owned(),
                    marker: Marker::Mentions(2),
                },
            ],
        );
        assert!(
            !entries
                .iter()
                .any(|e| matches!(e, Entry::Channel { id, .. } if *id == VOICE)),
            "a voice channel cannot be opened as a chat"
        );
    }

    #[test]
    fn voice_channels_are_shown_with_who_is_connected() {
        let mut cache = cache();
        let join = |user: u64, extra: serde_json::Value| {
            let mut state =
                json!({"user_id": user.to_string(), "guild_id": "10", "channel_id": "13"});
            state
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            Event::VoiceStateUpdate(Box::new(serde_json::from_value(state).unwrap()))
        };
        cache.apply(&join(2, json!({"self_mute": true})));
        cache.apply(&join(1, json!({"self_deaf": true, "self_stream": true})));

        let entries = entries(&cache, &BTreeSet::from([GUILD]), &[]);
        let at = entries
            .iter()
            .position(|e| matches!(e, Entry::Voice { .. }))
            .expect("the voice channel is listed");
        assert_eq!(
            entries[at..],
            [
                Entry::Voice {
                    name: "Voice".to_owned(),
                    stage: false,
                },
                // Sorted by name: "Friend" before "MeNick".
                Entry::VoiceUser {
                    name: "Friend".to_owned(),
                    muted: true,
                    deafened: false,
                    live: false,
                },
                Entry::VoiceUser {
                    name: "MeNick".to_owned(),
                    muted: false,
                    deafened: true,
                    live: true,
                },
                Entry::Forum("help".to_owned()),
                Entry::Thread {
                    id: POST,
                    name: "my question".to_owned(),
                    marker: Marker::Unread,
                },
            ]
        );
        assert!(
            entries[at..at + 3].iter().all(|e| !e.selectable()),
            "voice is only shown, the cursor goes over it"
        );
    }

    #[test]
    fn a_collapsed_guild_hides_its_voice_channels() {
        let mut cache = cache();
        cache.apply(&Event::VoiceStateUpdate(Box::new(
            serde_json::from_value(json!({"user_id": "2", "guild_id": "10", "channel_id": "13"}))
                .unwrap(),
        )));
        let entries = entries(&cache, &BTreeSet::new(), &[]);
        assert!(entries.iter().all(|e| !matches!(e, Entry::Voice { .. })));
    }

    fn announce(cache: &mut Cache, id: u64, start: &str, status: u8) {
        let event = json!({
            "id": id.to_string(),
            "guild_id": "10",
            "name": format!("event {id}"),
            "scheduled_start_time": start,
            "status": status,
        });
        cache.apply(&Event::ScheduledEventCreate(Box::new(
            serde_json::from_value(event).unwrap(),
        )));
    }

    fn events_row(cache: &Cache, expanded: &BTreeSet<Snowflake>) -> Vec<Entry> {
        entries(cache, expanded, &[])
            .into_iter()
            .filter(|e| matches!(e, Entry::Events { .. }))
            .collect()
    }

    #[test]
    fn a_guild_counts_its_events_on_one_row() {
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-05T21:30:00+00:00", 1);
        announce(&mut cache, 2, "2026-12-03T20:00:00+00:00", 1);

        let all = entries(&cache, &BTreeSet::from([GUILD]), &[]);
        let at = all
            .iter()
            .position(|e| matches!(e, Entry::Guild { id, .. } if *id == GUILD))
            .expect("the guild is listed");
        let row = Entry::Events {
            guild_id: GUILD,
            count: 2,
            live: false,
        };
        assert_eq!(all[at + 1], row, "right under the guild");
        assert!(row.selectable());
        assert_eq!(events_row(&cache, &BTreeSet::from([GUILD])).len(), 1);
    }

    #[test]
    fn the_row_knows_when_an_event_is_going_on() {
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-05T21:30:00+00:00", 1);
        announce(&mut cache, 2, "2026-12-03T20:00:00+00:00", 2);
        assert_eq!(
            events_row(&cache, &BTreeSet::from([GUILD])),
            [Entry::Events {
                guild_id: GUILD,
                count: 2,
                live: true,
            }]
        );
    }

    #[test]
    fn no_event_is_a_row_the_cursor_goes_over() {
        let row = events_row(&cache(), &BTreeSet::from([GUILD]));
        assert_eq!(
            row,
            [Entry::Events {
                guild_id: GUILD,
                count: 0,
                live: false,
            }]
        );
        assert!(!row[0].selectable());
    }

    #[test]
    fn a_collapsed_guild_hides_its_events() {
        let mut cache = cache();
        announce(&mut cache, 1, "2026-12-05T21:30:00+00:00", 1);
        assert!(events_row(&cache, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn joined_threads_hang_under_their_channel() {
        let entries = entries(&cache(), &BTreeSet::from([GUILD]), &[]);
        assert_eq!(
            entries[6],
            Entry::Thread {
                id: JOINED,
                name: "side talk".to_owned(),
                marker: Marker::Unread,
            }
        );
        assert!(
            !entries
                .iter()
                .any(|e| matches!(e, Entry::Thread { name, .. } if name == "not mine")),
            "threads we have not joined are left out"
        );
    }

    #[test]
    fn forum_lists_its_threads() {
        let entries = entries(&cache(), &BTreeSet::from([GUILD]), &[]);
        assert_eq!(
            entries[9..],
            [
                Entry::Forum("help".to_owned()),
                Entry::Thread {
                    id: POST,
                    name: "my question".to_owned(),
                    marker: Marker::Unread,
                },
            ],
        );
        assert!(!entries[9].selectable());
        assert!(entries[10].selectable());
    }

    #[test]
    fn starred_conversations_come_first_in_star_order() {
        let entries = entries(&cache(), &BTreeSet::new(), &[GUILD, DM]);
        assert_eq!(entries[0], Entry::Header("Starred"));
        assert!(matches!(entries[1], Entry::Guild { id, .. } if id == GUILD));
        assert!(matches!(entries[2], Entry::Dm { id, .. } if id == DM));
        // Nothing is left for the regular sections, so they are not shown.
        assert_eq!(entries.len(), 3);
    }

    #[test]
    fn a_star_on_something_gone_is_ignored() {
        let entries = entries(&cache(), &BTreeSet::new(), &[Snowflake(999)]);
        assert!(!entries.contains(&Entry::Header("Starred")));
    }

    #[test]
    fn cursor_skips_headers() {
        let entries = entries(&cache(), &BTreeSet::from([GUILD]), &[]);
        assert_eq!(first(&entries), Some(1));
        assert_eq!(next(&entries, 1), Some(3), "over the Servers header");
        assert_eq!(previous(&entries, 3), Some(1));
        assert_eq!(previous(&entries, 1), Some(1));
        assert_eq!(last(&entries), Some(10));
        assert_eq!(next(&entries, 10), Some(10));
        assert_eq!(clamp(&entries, 99), Some(10));
        assert_eq!(clamp(&[], 0), None);
    }
}
