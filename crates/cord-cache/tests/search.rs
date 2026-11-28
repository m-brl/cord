use cord_cache::{ApplyEvent, MessageStore};
use cord_model::{Event, Message, Snowflake};
use serde_json::json;

macro_rules! de {
    ($($json:tt)+) => {
        serde_json::from_value(json!($($json)+)).expect("valid fixture")
    };
}

const GENERAL: Snowflake = Snowflake(11);
const RANDOM: Snowflake = Snowflake(12);

fn message(id: u64, channel: Snowflake, content: &str) -> Message {
    de!({
        "id": id.to_string(),
        "channel_id": channel,
        "author": {"id": "2", "username": "bob"},
        "content": content,
        "timestamp": "2026-01-01T00:00:00+00:00"
    })
}

fn create(store: &mut MessageStore, id: u64, channel: Snowflake, content: &str) {
    store.apply(&Event::MessageCreate(Box::new(message(
        id, channel, content,
    ))));
}

fn found(store: &MessageStore, query: &str) -> Vec<u64> {
    store.search(query, None).iter().map(|m| m.id.0).collect()
}

#[test]
fn finds_messages_across_channels_newest_first() {
    let mut store = MessageStore::default();
    create(&mut store, 1, GENERAL, "Deploy the server");
    create(&mut store, 3, RANDOM, "server lunch?");
    create(&mut store, 2, GENERAL, "unrelated");

    assert_eq!(found(&store, "server"), [3, 1]);
    assert_eq!(found(&store, "SERV"), [3, 1], "case-insensitive prefix");
    assert_eq!(found(&store, "deploy server"), [1], "every word must match");
    assert!(found(&store, "").is_empty());

    let in_general: Vec<_> = store.search("server", Some(GENERAL));
    assert_eq!(in_general.len(), 1);
    assert_eq!(in_general[0].id, Snowflake(1));
}

#[test]
fn history_inserted_over_rest_is_searchable() {
    let mut store = MessageStore::default();
    store.insert_many([message(5, GENERAL, "old news"), message(6, GENERAL, "news")]);
    assert_eq!(found(&store, "news"), [6, 5]);
}

#[test]
fn edits_move_a_message_to_its_new_words() {
    let mut store = MessageStore::default();
    create(&mut store, 1, GENERAL, "hello world");
    store.apply(&Event::MessageUpdate(Box::new(de!({
        "id": "1", "channel_id": "11", "content": "goodbye moon"
    }))));

    assert!(found(&store, "hello").is_empty());
    assert_eq!(found(&store, "moon"), [1]);
    assert_eq!(store.search("moon", None)[0].content, "goodbye moon");

    // An update without content (embeds only) keeps the text searchable.
    store.apply(&Event::MessageUpdate(Box::new(de!({
        "id": "1", "channel_id": "11", "embeds": []
    }))));
    assert_eq!(found(&store, "goodbye"), [1]);
}

#[test]
fn replacing_a_message_by_id_drops_its_old_words() {
    let mut store = MessageStore::default();
    create(&mut store, 1, GENERAL, "first draft");
    store.insert_many([message(1, GENERAL, "final")]);
    assert!(found(&store, "draft").is_empty());
    assert_eq!(found(&store, "final"), [1]);
}

#[test]
fn deleted_messages_are_no_longer_found() {
    let mut store = MessageStore::default();
    for id in 1..=3 {
        create(&mut store, id, GENERAL, "same words");
    }
    store.apply(&Event::MessageDelete(de!({"id": "2", "channel_id": "11"})));
    assert_eq!(found(&store, "same"), [3, 1]);
    store.apply(&Event::MessageDeleteBulk(
        de!({"ids": ["1", "3"], "channel_id": "11"}),
    ));
    assert!(found(&store, "same").is_empty());
}

#[test]
fn evicted_messages_are_no_longer_found() {
    let mut store = MessageStore::with_capacity(2);
    for id in 1..=3 {
        create(&mut store, id, GENERAL, "word");
    }
    assert_eq!(found(&store, "word"), [3, 2]);
}

#[test]
fn replace_latest_forgets_messages_deleted_meanwhile() {
    let mut store = MessageStore::default();
    create(&mut store, 1, GENERAL, "kept");
    create(&mut store, 6, GENERAL, "stale");
    create(&mut store, 7, GENERAL, "gone");
    store.replace_latest(GENERAL, vec![message(6, GENERAL, "fresh")]);

    assert_eq!(found(&store, "kept"), [1]);
    assert!(found(&store, "gone").is_empty());
    assert!(found(&store, "stale").is_empty());
    assert_eq!(found(&store, "fresh"), [6]);

    store.replace_latest(GENERAL, vec![]);
    assert!(found(&store, "fresh").is_empty());
}

#[test]
fn clearing_a_channel_or_a_new_session_empties_the_index() {
    let mut store = MessageStore::default();
    create(&mut store, 1, GENERAL, "alpha");
    create(&mut store, 2, RANDOM, "alpha");
    store.clear_channel(GENERAL);
    assert_eq!(found(&store, "alpha"), [2]);

    store.apply(&Event::ChannelDelete(de!({"id": "12", "type": 0})));
    assert!(found(&store, "alpha").is_empty());

    create(&mut store, 3, GENERAL, "beta");
    store.apply(&Event::Ready(Box::new(de!({
        "v": 9, "user": {"id": "1", "username": "me"}, "session_id": "s"
    }))));
    assert!(found(&store, "beta").is_empty());
}
