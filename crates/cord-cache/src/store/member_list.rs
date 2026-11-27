use std::collections::HashMap;

use cord_model::{Event, GuildMemberListUpdate, MemberListItem, MemberListOp, Snowflake};

use crate::ApplyEvent;

/// A member list as far as the server has sent it: rows by index, `None` where it has not
/// (or no longer) told what the row is.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MemberList {
    rows: Vec<Option<MemberListItem>>,
    pub member_count: u32,
    pub online_count: u32,
}

impl MemberList {
    /// The rows known, in order: group headings and members.
    pub fn items(&self) -> impl Iterator<Item = &MemberListItem> {
        self.rows.iter().flatten()
    }

    fn set(&mut self, index: usize, item: MemberListItem) {
        if self.rows.len() <= index {
            self.rows.resize(index + 1, None);
        }
        self.rows[index] = Some(item);
    }

    fn forget(&mut self, range: [u32; 2]) {
        let [from, to] = range.map(|i| i as usize);
        for row in self.rows.iter_mut().take(to + 1).skip(from) {
            *row = None;
        }
    }

    fn apply(&mut self, op: &MemberListOp) {
        match op {
            MemberListOp::Sync { range, items } => {
                self.forget(*range);
                let first = range[0] as usize;
                for (offset, item) in items.iter().enumerate() {
                    self.set(first + offset, item.clone());
                }
            }
            MemberListOp::Update { index, item } => self.set(*index as usize, item.clone()),
            MemberListOp::Insert { index, item } => {
                let index = *index as usize;
                if self.rows.len() < index {
                    self.rows.resize(index, None);
                }
                self.rows.insert(index, Some(item.clone()));
            }
            MemberListOp::Delete { index } => {
                let index = *index as usize;
                if index < self.rows.len() {
                    self.rows.remove(index);
                }
            }
            MemberListOp::Invalidate { range } => self.forget(*range),
            MemberListOp::Unknown => {}
        }
    }
}

/// The member lists the server sent, by guild and list id.
///
/// The event does not say which channel a list belongs to (channels that the same people
/// can see share one). So a channel is tied to a list when we subscribed to it
/// ([`expect`](Self::expect)) and the next update of its guild brought content: asking for
/// a channel then gives its own list again after visiting another one.
#[derive(Debug, Default)]
pub struct MemberListStore {
    lists: HashMap<(Snowflake, String), MemberList>,
    latest: HashMap<Snowflake, String>,
    of_channel: HashMap<(Snowflake, Snowflake), String>,
    /// The channel subscribed to last in each guild, whose list has not arrived yet.
    expected: HashMap<Snowflake, Snowflake>,
}

impl MemberListStore {
    /// The list of `channel_id`: the one it was tied to, else (not known yet, or the server
    /// did not resend a list it had already sent) the list of the guild updated last.
    pub fn for_channel(&self, guild_id: Snowflake, channel_id: Snowflake) -> Option<&MemberList> {
        let id = self
            .of_channel
            .get(&(guild_id, channel_id))
            .or_else(|| self.latest.get(&guild_id))?;
        self.lists.get(&(guild_id, id.clone()))
    }

    /// The list of the guild that was updated last.
    pub fn latest(&self, guild_id: Snowflake) -> Option<&MemberList> {
        let id = self.latest.get(&guild_id)?;
        self.lists.get(&(guild_id, id.clone()))
    }

    /// Notes that the member list of `channel_id` was just asked for: the next list content
    /// of the guild is its.
    pub fn expect(&mut self, guild_id: Snowflake, channel_id: Snowflake) {
        self.expected.insert(guild_id, channel_id);
    }

    fn update(&mut self, update: &GuildMemberListUpdate) {
        let key = (update.guild_id, update.id.clone());
        let list = self.lists.entry(key).or_default();
        list.member_count = update.member_count;
        list.online_count = update.online_count;
        for op in &update.ops {
            list.apply(op);
        }
        // Stale lists are invalidated when leaving a channel: those are not "the latest".
        let has_content = update
            .ops
            .iter()
            .any(|op| matches!(op, MemberListOp::Sync { .. }));
        if has_content {
            if let Some(channel_id) = self.expected.remove(&update.guild_id) {
                self.of_channel
                    .insert((update.guild_id, channel_id), update.id.clone());
            }
            self.latest.insert(update.guild_id, update.id.clone());
        } else {
            self.latest
                .entry(update.guild_id)
                .or_insert_with(|| update.id.clone());
        }
    }
}

impl ApplyEvent for MemberListStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(_) => {
                self.lists.clear();
                self.latest.clear();
                self.of_channel.clear();
                self.expected.clear();
            }
            Event::GuildMemberListUpdate(update) => self.update(update),
            Event::GuildDelete(deleted) if !deleted.unavailable => {
                self.lists.retain(|(guild, _), _| *guild != deleted.id);
                self.latest.remove(&deleted.id);
                self.expected.remove(&deleted.id);
                self.of_channel.retain(|(guild, _), _| *guild != deleted.id);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn update(ops: serde_json::Value) -> Event {
        let update = serde_json::from_value(json!({
            "guild_id": "10", "id": "everyone", "member_count": 3, "online_count": 1,
            "groups": [], "ops": ops,
        }))
        .unwrap();
        Event::GuildMemberListUpdate(Box::new(update))
    }

    fn member(id: &str, name: &str) -> serde_json::Value {
        json!({"member": {"user": {"id": id, "username": name}}})
    }

    fn names(store: &MemberListStore) -> Vec<String> {
        store
            .latest(Snowflake(10))
            .unwrap()
            .items()
            .map(|item| match item {
                MemberListItem::Group(group) => format!("[{}]", group.id),
                MemberListItem::Member(member) => member.display_name().unwrap().to_owned(),
            })
            .collect()
    }

    #[test]
    fn ops_build_and_edit_the_list() {
        let mut store = MemberListStore::default();
        assert!(store.latest(Snowflake(10)).is_none());

        store.apply(&update(json!([{"op": "SYNC", "range": [0, 99], "items": [
            {"group": {"id": "online", "count": 2}},
            member("2", "ann"),
            member("3", "bob"),
        ]}])));
        assert_eq!(names(&store), ["[online]", "ann", "bob"]);
        assert_eq!(store.latest(Snowflake(10)).unwrap().member_count, 3);

        store.apply(&update(json!([
            {"op": "INSERT", "index": 2, "item": member("4", "cat")},
            {"op": "UPDATE", "index": 1, "item": member("2", "anna")},
            {"op": "DELETE", "index": 3},
        ])));
        assert_eq!(names(&store), ["[online]", "anna", "cat"]);

        store.apply(&update(json!([{"op": "INVALIDATE", "range": [1, 99]}])));
        assert_eq!(names(&store), ["[online]"]);
    }

    #[test]
    fn a_new_sync_replaces_its_range_and_ready_clears_everything() {
        let mut store = MemberListStore::default();
        let sync = |items| json!([{"op": "SYNC", "range": [0, 99], "items": items}]);
        store.apply(&update(sync(json!([
            member("2", "ann"),
            member("3", "bob")
        ]))));
        store.apply(&update(sync(json!([member("3", "bob")]))));
        assert_eq!(names(&store), ["bob"]);

        let ready = serde_json::from_value(json!({
            "v": 9, "user": {"id": "1", "username": "me"}, "session_id": "s"
        }))
        .unwrap();
        store.apply(&Event::Ready(Box::new(ready)));
        assert!(store.latest(Snowflake(10)).is_none());
    }

    #[test]
    fn coming_back_to_a_channel_gives_its_own_list_again() {
        let mut store = MemberListStore::default();
        let (a, b) = (Snowflake(11), Snowflake(12));
        let list = |id: &str, ops: serde_json::Value| {
            let update = serde_json::from_value(json!({
                "guild_id": "10", "id": id, "member_count": 1, "online_count": 1,
                "groups": [], "ops": ops,
            }))
            .unwrap();
            Event::GuildMemberListUpdate(Box::new(update))
        };
        let sync = |name| json!([{"op": "SYNC", "range": [0, 99], "items": [member("2", name)]}]);

        store.expect(Snowflake(10), a);
        store.apply(&list("everyone", sync("ann")));
        store.expect(Snowflake(10), b);
        // Leaving A invalidates its list; B's arrives.
        store.apply(&list(
            "everyone",
            json!([{"op": "INVALIDATE", "range": [0, 99]}]),
        ));
        store.apply(&list("hash", sync("bob")));

        fn first(store: &MemberListStore, channel: Snowflake) -> Option<MemberListItem> {
            store
                .for_channel(Snowflake(10), channel)
                .and_then(|list| list.items().next().cloned())
        }
        assert!(
            matches!(first(&store, b), Some(MemberListItem::Member(m)) if m.display_name() == Some("bob"))
        );

        // Back on A: the server sends it again.
        store.expect(Snowflake(10), a);
        store.apply(&list("everyone", sync("ann")));
        assert!(
            matches!(first(&store, a), Some(MemberListItem::Member(m)) if m.display_name() == Some("ann"))
        );
        assert!(
            matches!(first(&store, b), Some(MemberListItem::Member(m)) if m.display_name() == Some("bob"))
        );
    }
}
