use cord_cache::{ApplyEvent, Cache, MessageStore};
use cord_model::{Event, Snowflake, Status};
use serde_json::json;

/// Deserializes a model type from a `json!` literal.
macro_rules! de {
    ($($json:tt)+) => {
        serde_json::from_value(json!($($json)+)).expect("valid fixture")
    };
}

const ME: Snowflake = Snowflake(1);
const FRIEND: Snowflake = Snowflake(2);
const GUILD: Snowflake = Snowflake(10);
const GENERAL: Snowflake = Snowflake(11);
const RANDOM: Snowflake = Snowflake(12);
const DM: Snowflake = Snowflake(20);

fn ready() -> Event {
    Event::Ready(Box::new(de!({
        "v": 9,
        "user": {"id": "1", "username": "me"},
        "session_id": "s",
        "guilds": [{
            "id": "10",
            "properties": {"name": "Guild", "owner_id": "2"},
            "channels": [
                {"id": "12", "type": 0, "name": "random", "position": 1, "last_message_id": "100"},
                {"id": "11", "type": 0, "name": "general", "position": 0, "last_message_id": "50"}
            ],
            "threads": [],
            "roles": []
        }],
        "private_channels": [
            {"id": "20", "type": 1, "recipient_ids": ["2"], "last_message_id": "30"}
        ],
        "users": [{"id": "2", "username": "friend", "global_name": "Friend"}],
        "merged_members": [[{"user_id": "1", "nick": "MeNick", "roles": []}]],
        "read_state": {"version": 1, "entries": [
            {"id": "11", "last_message_id": "50", "mention_count": 0},
            {"id": "12", "last_message_id": "90", "mention_count": 2},
            {"id": "999", "last_message_id": "1", "read_state_type": 1}
        ]}
    })))
}

fn message(id: u64, channel: u64, author: u64, extra: serde_json::Value) -> Event {
    let mut value = json!({
        "id": id.to_string(),
        "channel_id": channel.to_string(),
        "author": {"id": author.to_string(), "username": format!("user{author}")},
        "content": format!("message {id}"),
        "timestamp": "2026-01-01T00:00:00+00:00"
    });
    value
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    Event::MessageCreate(Box::new(serde_json::from_value(value).unwrap()))
}

fn ready_cache() -> Cache {
    let mut cache = Cache::new();
    cache.apply(&ready());
    cache
}

#[test]
fn ready_populates_every_store() {
    let cache = ready_cache();

    assert_eq!(cache.guilds().len(), 1);
    let guild = cache.guilds().get(GUILD).unwrap();
    assert_eq!(guild.name, "Guild");
    assert!(
        guild.channels.is_empty(),
        "channels live in the ChannelStore"
    );

    let names: Vec<_> = cache
        .channels()
        .in_guild(GUILD)
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(names, [GENERAL, RANDOM], "sorted by position");
    assert_eq!(cache.channels().private().len(), 1);

    assert_eq!(cache.users().current_user_id(), Some(ME));
    assert_eq!(cache.users().session_id(), Some("s"));
    assert_eq!(cache.users().get(FRIEND).unwrap().display_name(), "Friend");

    assert_eq!(cache.display_name(Some(GUILD), ME), Some("MeNick"));
    assert_eq!(cache.display_name(None, ME), Some("me"));

    assert!(
        cache.read_states().get(Snowflake(999)).is_none(),
        "non-channel read states skipped"
    );
    assert_eq!(cache.read_states().mention_count(RANDOM), 2);
}

#[test]
fn unread_tracks_new_messages_and_acks() {
    let mut cache = ready_cache();
    assert!(!cache.is_unread(GENERAL));
    assert!(cache.is_unread(RANDOM));
    assert!(cache.is_unread(DM), "no read state at all means unread");

    cache.apply(&message(60, 11, 2, json!({})));
    assert!(cache.is_unread(GENERAL));
    assert_eq!(
        cache.channels().get(GENERAL).unwrap().last_message_id,
        Some(Snowflake(60))
    );

    cache.apply(&Event::MessageAck(
        de!({"channel_id": "11", "message_id": "60"}),
    ));
    assert!(!cache.is_unread(GENERAL));
}

#[test]
fn own_messages_mark_read_and_mentions_count() {
    let mut cache = ready_cache();

    cache.apply(&message(
        101,
        12,
        2,
        json!({"mentions": [{"id": "1", "username": "me"}]}),
    ));
    assert_eq!(cache.read_states().mention_count(RANDOM), 3);
    cache.apply(&message(102, 12, 2, json!({"mention_everyone": true})));
    assert_eq!(cache.read_states().mention_count(RANDOM), 4);

    cache.apply(&message(103, 12, 1, json!({})));
    assert_eq!(cache.read_states().mention_count(RANDOM), 0);
    assert!(!cache.is_unread(RANDOM));
}

#[test]
fn messages_are_sorted_deduplicated_and_updated() {
    let mut cache = ready_cache();
    cache.apply(&message(70, 11, 2, json!({})));
    cache.apply(&message(60, 11, 2, json!({})));
    cache.apply(&message(70, 11, 2, json!({})));

    let ids: Vec<_> = cache
        .messages()
        .in_channel(GENERAL)
        .map(|m| m.id.0)
        .collect();
    assert_eq!(ids, [60, 70]);

    cache.apply(&Event::MessageUpdate(Box::new(de!({
        "id": "70", "channel_id": "11", "content": "edited",
        "edited_timestamp": "2026-01-01T00:01:00+00:00"
    }))));
    assert_eq!(
        cache
            .messages()
            .get(GENERAL, Snowflake(70))
            .unwrap()
            .content,
        "edited"
    );

    cache.apply(&Event::MessageDelete(de!({"id": "60", "channel_id": "11"})));
    let ids: Vec<_> = cache
        .messages()
        .in_channel(GENERAL)
        .map(|m| m.id.0)
        .collect();
    assert_eq!(ids, [70]);

    cache.apply(&Event::MessageDeleteBulk(
        de!({"ids": ["70"], "channel_id": "11"}),
    ));
    assert_eq!(cache.messages().in_channel(GENERAL).count(), 0);
}

#[test]
fn message_store_is_bounded_per_channel() {
    let mut store = MessageStore::with_capacity(3);
    for id in 1..=5 {
        store.apply(&message(id, 11, 2, json!({})));
    }
    store.apply(&message(30, 12, 2, json!({})));

    let ids: Vec<_> = store.in_channel(GENERAL).map(|m| m.id.0).collect();
    assert_eq!(ids, [3, 4, 5], "oldest evicted first");
    assert_eq!(store.in_channel(RANDOM).count(), 1);
}

#[test]
fn message_members_feed_member_store() {
    let mut cache = ready_cache();
    cache.apply(&message(
        80,
        11,
        2,
        json!({"guild_id": "10", "member": {"nick": "FriendNick", "roles": []}}),
    ));
    assert_eq!(cache.display_name(Some(GUILD), FRIEND), Some("FriendNick"));
    assert!(cache.members().get(GUILD, FRIEND).unwrap().user.is_none());
}

#[test]
fn guild_delete_distinguishes_outage_from_leave() {
    let mut cache = ready_cache();

    cache.apply(&Event::GuildDelete(de!({"id": "10", "unavailable": true})));
    assert!(cache.guilds().get(GUILD).unwrap().unavailable);
    assert_eq!(
        cache.channels().in_guild(GUILD).len(),
        2,
        "outage keeps channels"
    );

    cache.apply(&Event::GuildDelete(de!({"id": "10"})));
    assert!(cache.guilds().get(GUILD).is_none());
    assert!(cache.channels().in_guild(GUILD).is_empty());
    assert!(cache.members().get(GUILD, ME).is_none());
    assert_eq!(cache.channels().private().len(), 1, "DMs untouched");
}

#[test]
fn channel_lifecycle() {
    let mut cache = ready_cache();
    cache.apply(&message(60, 12, 2, json!({})));

    cache.apply(&Event::ChannelCreate(Box::new(de!({
        "id": "13", "type": 0, "guild_id": "10", "name": "new", "position": 2
    }))));
    cache.apply(&Event::ChannelUpdate(Box::new(de!({
        "id": "12", "type": 0, "guild_id": "10", "name": "renamed", "position": 5
    }))));
    let ids: Vec<_> = cache
        .channels()
        .in_guild(GUILD)
        .iter()
        .map(|c| c.id.0)
        .collect();
    assert_eq!(ids, [11, 13, 12]);

    cache.apply(&Event::ChannelDelete(Box::new(
        de!({"id": "12", "type": 0, "guild_id": "10"}),
    )));
    assert!(cache.channels().get(RANDOM).is_none());
    assert_eq!(cache.messages().in_channel(RANDOM).count(), 0);
}

#[test]
fn presences_from_supplemental_and_updates() {
    let mut cache = ready_cache();
    assert_eq!(cache.presences().status(FRIEND), Status::Offline);

    cache.apply(&Event::ReadySupplemental(Box::new(de!({
        "merged_presences": {
            "guilds": [[{"user_id": "2", "status": "idle", "activities": []}]],
            "friends": []
        },
        "merged_members": [[{"user_id": "2", "nick": "Supp", "roles": []}]]
    }))));
    assert_eq!(cache.presences().status(FRIEND), Status::Idle);
    assert_eq!(cache.display_name(Some(GUILD), FRIEND), Some("Supp"));

    cache.apply(&Event::PresenceUpdate(Box::new(de!({
        "user": {"id": "2"}, "status": "dnd", "activities": []
    }))));
    assert_eq!(cache.presences().status(FRIEND), Status::Dnd);
}

#[test]
fn new_ready_resets_state() {
    let mut cache = ready_cache();
    cache.apply(&message(60, 11, 2, json!({})));
    cache.apply(&ready());
    assert_eq!(cache.messages().in_channel(GENERAL).count(), 0);
    assert_eq!(cache.guilds().len(), 1);
}

#[test]
fn thread_membership_follows_events() {
    let mut cache = ready_cache();
    let joined = |cache: &Cache, id: u64| {
        cache
            .channels()
            .get(Snowflake(id))
            .is_some_and(|c| c.is_joined_thread())
    };
    cache.apply(&Event::ThreadCreate(Box::new(de!({
        "id": "30", "type": 11, "guild_id": "10", "parent_id": "11", "name": "t"
    }))));
    assert!(!joined(&cache, 30));

    // We join: our own member update, then someone else's join is ignored.
    cache.apply(&Event::ThreadMemberUpdate(Box::new(de!({
        "id": "30", "guild_id": "10", "user_id": "1", "flags": 0
    }))));
    assert!(joined(&cache, 30));
    // A later THREAD_UPDATE (no `member`) keeps our membership.
    cache.apply(&Event::ThreadUpdate(Box::new(de!({
        "id": "30", "type": 11, "guild_id": "10", "parent_id": "11", "name": "renamed"
    }))));
    assert!(joined(&cache, 30));

    cache.apply(&Event::ThreadMembersUpdate(de!({
        "id": "30", "guild_id": "10", "removed_member_ids": ["2"]
    })));
    assert!(joined(&cache, 30), "another user leaving changes nothing");
    cache.apply(&Event::ThreadMembersUpdate(de!({
        "id": "30", "guild_id": "10", "removed_member_ids": ["1"]
    })));
    assert!(!joined(&cache, 30));
    cache.apply(&Event::ThreadMembersUpdate(de!({
        "id": "30", "guild_id": "10",
        "added_members": [{"user_id": "1", "id": "30"}]
    })));
    assert!(joined(&cache, 30));

    // A sync replaces the threads of the covered channels and sets membership.
    cache.apply(&Event::ThreadListSync(Box::new(de!({
        "guild_id": "10",
        "channel_ids": ["11"],
        "threads": [
            {"id": "31", "type": 11, "parent_id": "11", "name": "a"},
            {"id": "32", "type": 11, "parent_id": "11", "name": "b"}
        ],
        "members": [{"id": "32", "user_id": "1"}]
    }))));
    assert!(cache.channels().get(Snowflake(30)).is_none());
    assert!(!joined(&cache, 31));
    assert!(joined(&cache, 32));
}
