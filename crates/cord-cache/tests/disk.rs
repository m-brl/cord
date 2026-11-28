use cord_cache::disk::{OPENED_CAPACITY, OTHER_LIMIT, RECENT_LIMIT};
use cord_cache::{MessageDb, MessageStore};
use cord_model::{Event, Message, Snowflake};
use serde_json::json;

const GUILD: Snowflake = Snowflake(10);
const GENERAL: Snowflake = Snowflake(11);
const DM: Snowflake = Snowflake(20);

fn message(id: u64, channel: Snowflake, guild: Option<Snowflake>, content: &str) -> Message {
    serde_json::from_value(json!({
        "id": id.to_string(),
        "channel_id": channel,
        "guild_id": guild,
        "author": {"id": "2", "username": "bob"},
        "content": content,
        "timestamp": "2026-01-01T00:00:00+00:00"
    }))
    .unwrap()
}

fn create(db: &MessageDb, message: Message) {
    db.apply(&Event::MessageCreate(Box::new(message))).unwrap();
}

fn ids(messages: &[Message]) -> Vec<u64> {
    messages.iter().map(|m| m.id.0).collect()
}

macro_rules! de {
    ($($json:tt)+) => {
        serde_json::from_value(json!($($json)+)).unwrap()
    };
}

#[test]
fn incoming_messages_are_kept_and_trimmed_per_save_limit() {
    let db = MessageDb::open_in_memory().unwrap();
    for id in 1..=30 {
        create(&db, message(id, DM, None, "dm"));
        create(&db, message(id, GENERAL, Some(GUILD), "guild"));
    }

    let dm = db.latest(DM, 100).unwrap();
    assert_eq!(dm.len(), RECENT_LIMIT, "a DM keeps its recent messages");
    assert_eq!(dm[0].id, Snowflake(30), "newest first");

    let general = db.latest(GENERAL, 100).unwrap();
    assert_eq!(
        ids(&general),
        vec![30],
        "an unopened channel keeps its latest only"
    );
    assert_eq!(OTHER_LIMIT, 1);
}

#[test]
fn opened_channels_keep_recent_messages() {
    let db = MessageDb::open_in_memory().unwrap();
    db.record_opened(GENERAL, Some(GUILD)).unwrap();
    for id in 1..=30 {
        create(&db, message(id, GENERAL, Some(GUILD), "guild"));
    }
    assert_eq!(db.latest(GENERAL, 100).unwrap().len(), RECENT_LIMIT);
    assert_eq!(db.latest(GENERAL, 3).unwrap().len(), 3);
}

#[test]
fn opened_channels_are_a_bounded_lru() {
    let db = MessageDb::open_in_memory().unwrap();
    db.record_opened(GENERAL, Some(GUILD)).unwrap();
    for channel in 1000..1000 + OPENED_CAPACITY as u64 {
        db.record_opened(Snowflake(channel), Some(GUILD)).unwrap();
    }
    // GENERAL fell out of the most recent channels: back to a single message.
    create(&db, message(1, GENERAL, Some(GUILD), "a"));
    create(&db, message(2, GENERAL, Some(GUILD), "b"));
    assert_eq!(ids(&db.latest(GENERAL, 100).unwrap()), vec![2]);
}

#[test]
fn latest_page_replaces_and_older_page_adds() {
    let db = MessageDb::open_in_memory().unwrap();
    db.record_opened(GENERAL, Some(GUILD)).unwrap();
    create(&db, message(5, GENERAL, Some(GUILD), "deleted while away"));

    // REST messages carry no guild_id: the caller gives it.
    let latest = [
        message(9, GENERAL, None, "c"),
        message(8, GENERAL, None, "b"),
    ];
    db.store_page(Some(GUILD), GENERAL, &latest, true).unwrap();
    assert_eq!(ids(&db.latest(GENERAL, 100).unwrap()), vec![9, 8]);

    let older = [message(7, GENERAL, None, "a")];
    db.store_page(Some(GUILD), GENERAL, &older, false).unwrap();
    assert_eq!(ids(&db.latest(GENERAL, 100).unwrap()), vec![9, 8, 7]);

    // The guild was recorded: leaving it removes the messages.
    db.apply(&Event::GuildDelete(de!({"id": "10"}))).unwrap();
    assert!(db.latest(GENERAL, 100).unwrap().is_empty());
}

#[test]
fn edits_and_deletions_follow_stored_messages() {
    let db = MessageDb::open_in_memory().unwrap();
    create(&db, message(1, DM, None, "first"));
    create(&db, message(2, DM, None, "second"));
    create(&db, message(3, DM, None, "third"));

    db.apply(&Event::MessageUpdate(Box::new(de!(
        {"id": "1", "channel_id": "20", "content": "edited"}
    ))))
    .unwrap();
    db.apply(&Event::MessageUpdate(Box::new(de!(
        {"id": "99", "channel_id": "20", "content": "unknown"}
    ))))
    .unwrap();
    db.apply(&Event::MessageDelete(de!({"id": "2", "channel_id": "20"})))
        .unwrap();

    let stored = db.latest(DM, 100).unwrap();
    assert_eq!(ids(&stored), vec![3, 1], "an edit does not add a message");
    assert_eq!(stored[1].content, "edited");
    assert_eq!(stored[1].author.username, "bob", "other fields are kept");

    db.apply(&Event::MessageDeleteBulk(de!(
        {"ids": ["1", "3"], "channel_id": "20"}
    )))
    .unwrap();
    assert!(db.latest(DM, 100).unwrap().is_empty());
}

#[test]
fn guild_outage_keeps_messages() {
    let db = MessageDb::open_in_memory().unwrap();
    create(&db, message(1, GENERAL, Some(GUILD), "hi"));
    db.apply(&Event::GuildDelete(de!({"id": "10", "unavailable": true})))
        .unwrap();
    assert_eq!(db.latest(GENERAL, 10).unwrap().len(), 1);
}

#[test]
fn reopening_keeps_messages_and_private_mode() {
    let dir = std::env::temp_dir().join(format!("cord-disk-cache-{}", std::process::id()));
    let path = dir.join("nested").join("cache.db");
    let _ = std::fs::remove_dir_all(&dir);

    create(
        &MessageDb::open(&path).unwrap(),
        message(1, DM, None, "kept"),
    );
    let stored = MessageDb::open(&path).unwrap().latest(DM, 10).unwrap();
    assert_eq!(stored[0].content, "kept");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn memory_store_latest_page_drops_deleted_messages() {
    let mut store = MessageStore::default();
    store.insert_many([1, 8, 9].map(|id| message(id, GENERAL, None, "x")));

    // 9 was deleted while away; 1 is older than the page, so nothing is known about it.
    let page = vec![
        message(10, GENERAL, None, "y"),
        message(8, GENERAL, None, "x"),
    ];
    store.replace_latest(GENERAL, page);
    let kept: Vec<_> = store.in_channel(GENERAL).map(|m| m.id.0).collect();
    assert_eq!(kept, vec![1, 8, 10]);

    store.replace_latest(GENERAL, Vec::new());
    assert_eq!(store.in_channel(GENERAL).count(), 0);
}

#[test]
fn all_lists_every_stored_message_by_channel() {
    let db = MessageDb::open_in_memory().unwrap();
    create(&db, message(2, DM, None, "second"));
    create(&db, message(1, DM, None, "first"));
    create(&db, message(7, GENERAL, Some(GUILD), "guild"));

    let all = db.all().unwrap();
    assert_eq!(ids(&all), vec![7, 1, 2], "by channel id, then message id");
}
