//! Who is in the open channel: what the members panel shows, and where `:gpg link <name>`
//! looks a name up. Pure.
//!
//! In a server the list is the one the gateway sends for the channel (so it is empty until
//! the channel has been opened for a moment). In a DM or group DM, it is the participants
//! the cache already knows. A thread has no member list of its own (the one the gateway
//! sends is the parent channel's): it shows who wrote in it, from the messages loaded.

use cord_core::cache::Cache;
use cord_core::model::{MemberListItem, Snowflake, Status};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// A role, "Online" or "Offline", with how many members it holds.
    Heading(String),
    Member {
        user_id: Option<Snowflake>,
        /// Nickname, else global name, else username.
        name: String,
        username: String,
        status: Status,
    },
}

/// The rows to show for `channel_id`; `None` while there is nothing to show yet (unknown
/// channel, or a server list that has not arrived). `own` is your own status.
pub fn rows(cache: &Cache, channel_id: Snowflake, own: Status) -> Option<Vec<Row>> {
    let channel = cache.channels().get(channel_id)?;
    match channel.guild_id {
        Some(guild_id) if channel.kind.is_thread() => {
            Some(thread_rows(cache, channel_id, guild_id, own))
        }
        Some(guild_id) => guild_rows(cache, guild_id, channel_id),
        None if channel.kind.is_private() => {
            Some(private_rows(cache, &channel.recipient_ids(), own))
        }
        None => None,
    }
}

fn guild_rows(cache: &Cache, guild_id: Snowflake, channel_id: Snowflake) -> Option<Vec<Row>> {
    let list = cache.member_lists().for_channel(guild_id, channel_id)?;
    let heading = |id: &str, count: u32| {
        let name = match id {
            "online" => "Online".to_owned(),
            "offline" => "Offline".to_owned(),
            role => role
                .parse::<Snowflake>()
                .ok()
                .and_then(|role_id| {
                    cache
                        .guilds()
                        .get(guild_id)?
                        .roles
                        .iter()
                        .find(|r| r.id == role_id)
                        .map(|r| r.name.clone())
                })
                .unwrap_or_else(|| role.to_owned()),
        };
        Row::Heading(format!("{name} — {count}"))
    };
    let rows = list
        .items()
        .map(|item| match item {
            MemberListItem::Group(group) => heading(&group.id, group.count),
            MemberListItem::Member(member) => Row::Member {
                user_id: member.user_id(),
                name: member.display_name().unwrap_or("?").to_owned(),
                username: member
                    .user
                    .as_ref()
                    .map(|u| u.username.clone())
                    .unwrap_or_default(),
                status: member
                    .presence
                    .as_ref()
                    .map_or(Status::Offline, |p| p.status),
            },
        })
        .collect();
    Some(rows)
}

/// The authors of the messages loaded for a thread, and you: online first, then by name.
fn thread_rows(cache: &Cache, thread_id: Snowflake, guild_id: Snowflake, own: Status) -> Vec<Row> {
    let me = cache.users().current_user_id();
    let mut ids: Vec<Snowflake> = Vec::new();
    for message in cache.messages().in_channel(thread_id) {
        if !ids.contains(&message.author.id) {
            ids.push(message.author.id);
        }
    }
    ids.extend(me.filter(|me| !ids.contains(me)));
    let mut members: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let status = if Some(id) == me {
                own
            } else {
                cache.presences().status(id)
            };
            let username = cache
                .users()
                .get(id)
                .map(|u| u.username.clone())
                .or_else(|| {
                    cache
                        .messages()
                        .in_channel(thread_id)
                        .find(|m| m.author.id == id)
                        .map(|m| m.author.username.clone())
                })
                .unwrap_or_default();
            let name = cache
                .display_name(Some(guild_id), id)
                .map_or_else(|| username.clone(), str::to_owned);
            (id, name, username, status)
        })
        .collect();
    members.sort_by_cached_key(|(_, name, _, status)| {
        (*status == Status::Offline, name.to_lowercase())
    });
    let mut rows = vec![Row::Heading(format!("Participants — {}", members.len()))];
    rows.extend(
        members
            .into_iter()
            .map(|(id, name, username, status)| Row::Member {
                user_id: Some(id),
                name,
                username,
                status,
            }),
    );
    rows
}

fn private_rows(cache: &Cache, others: &[Snowflake], own: Status) -> Vec<Row> {
    let me = cache.users().current_user_id();
    let member = |id: Snowflake| {
        let status = if Some(id) == me {
            own
        } else {
            cache.presences().status(id)
        };
        Row::Member {
            user_id: Some(id),
            name: cache
                .display_name(None, id)
                .map_or_else(|| id.to_string(), str::to_owned),
            username: cache
                .users()
                .get(id)
                .map(|u| u.username.clone())
                .unwrap_or_default(),
            status,
        }
    };
    let mut rows = vec![Row::Heading(format!(
        "Members — {}",
        others.len() + usize::from(me.is_some())
    ))];
    rows.extend(others.iter().copied().map(member));
    rows.extend(me.map(member));
    rows
}

/// The members of `rows` the cursor can stop on: those whose user is known.
pub fn selectable(rows: &[Row]) -> Vec<(Snowflake, &str)> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Member {
                user_id: Some(id),
                name,
                ..
            } => Some((*id, name.as_str())),
            _ => None,
        })
        .collect()
}

/// The member of the open channel called `name` (display name or username, in any case,
/// with or without a leading `@`), as (user id, display name).
pub fn find(
    cache: &Cache,
    channel_id: Option<Snowflake>,
    own: Status,
    name: &str,
) -> Result<(Snowflake, String), String> {
    let channel_id = channel_id.ok_or("open the channel of the user first")?;
    let rows = rows(cache, channel_id, own)
        .ok_or("no member list for this channel yet (servers send it after opening)")?;
    let wanted = name.trim_start_matches('@');
    let matches: Vec<_> = rows
        .iter()
        .filter_map(|row| match row {
            Row::Member {
                user_id: Some(id),
                name,
                username,
                ..
            } if name.eq_ignore_ascii_case(wanted) || username.eq_ignore_ascii_case(wanted) => {
                Some((*id, name.clone()))
            }
            _ => None,
        })
        .collect();
    match matches.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!(
            "nobody called {name} among the members shown (M lists them)"
        )),
        _ => Err(format!(
            "several members are called {name}: use their username"
        )),
    }
}

#[cfg(test)]
mod tests {
    use cord_core::cache::ApplyEvent;
    use cord_core::model::Event;
    use serde_json::json;

    use super::*;
    use crate::test_support::{DM, GENERAL, GUILD, JOINED, cache, message};

    fn with_list(cache: &mut Cache) {
        let update = serde_json::from_value(json!({
            "guild_id": "10", "id": "everyone", "member_count": 3, "online_count": 1,
            "groups": [],
            "ops": [{"op": "SYNC", "range": [0, 99], "items": [
                {"group": {"id": "online", "count": 1}},
                {"member": {"user": {"id": "2", "username": "friend", "global_name": "Friend"},
                            "nick": "Fri", "presence": {"status": "idle", "activities": []}}},
                {"group": {"id": "offline", "count": 1}},
                {"member": {"user": {"id": "3", "username": "zed"}}},
            ]}],
        }))
        .unwrap();
        cache.apply(&Event::GuildMemberListUpdate(Box::new(update)));
    }

    #[test]
    fn a_server_channel_shows_the_list_the_gateway_sent() {
        let mut cache = cache();
        assert_eq!(
            rows(&cache, GENERAL, Status::Online),
            None,
            "not synced yet"
        );
        with_list(&mut cache);
        let rows = rows(&cache, GENERAL, Status::Online).unwrap();
        assert_eq!(rows[0], Row::Heading("Online — 1".to_owned()));
        assert_eq!(
            rows[1],
            Row::Member {
                user_id: Some(Snowflake(2)),
                name: "Fri".to_owned(),
                username: "friend".to_owned(),
                status: Status::Idle,
            }
        );
        assert_eq!(rows[2], Row::Heading("Offline — 1".to_owned()));
        assert!(matches!(
            &rows[3],
            Row::Member {
                status: Status::Offline,
                ..
            }
        ));
    }

    #[test]
    fn a_thread_shows_who_wrote_in_it_not_the_parent_list() {
        let mut cache = cache();
        with_list(&mut cache);
        cache.messages_mut().insert_many([
            message(JOINED, Some(GUILD), 3, "one"),
            message(JOINED, Some(GUILD), 3, "two"),
        ]);
        let rows = rows(&cache, JOINED, Status::Online).unwrap();
        assert_eq!(
            rows[0],
            Row::Heading("Participants — 2".to_owned()),
            "{rows:?}"
        );
        assert!(
            matches!(
                &rows[1],
                Row::Member {
                    user_id: Some(Snowflake(1)),
                    ..
                }
            ),
            "you are online, they are not: {rows:?}"
        );
        assert!(
            matches!(&rows[2], Row::Member { user_id: Some(Snowflake(3)), username, .. } if username == "user3"),
            "{rows:?}"
        );
        assert_eq!(
            find(&cache, Some(JOINED), Status::Online, "user3")
                .unwrap()
                .0,
            Snowflake(3)
        );
    }

    #[test]
    fn a_dm_shows_its_participants() {
        let cache = cache();
        let rows = rows(&cache, DM, Status::Dnd).unwrap();
        assert_eq!(rows[0], Row::Heading("Members — 2".to_owned()));
        assert!(matches!(&rows[1], Row::Member { name, .. } if name == "Friend"));
        assert!(
            matches!(
                &rows[2],
                Row::Member {
                    status: Status::Dnd,
                    ..
                }
            ),
            "{rows:?}"
        );
        assert_eq!(super::rows(&cache, Snowflake(999), Status::Online), None);
    }

    #[test]
    fn find_matches_names_and_usernames_in_any_case() {
        let mut cache = cache();
        with_list(&mut cache);
        let find = |name| find(&cache, Some(GENERAL), Status::Online, name);
        assert_eq!(find("fri"), Ok((Snowflake(2), "Fri".to_owned())));
        assert_eq!(find("@FRIEND"), Ok((Snowflake(2), "Fri".to_owned())));
        assert!(find("nobody").unwrap_err().contains("nobody"));
        assert!(
            super::find(&cache, None, Status::Online, "fri")
                .unwrap_err()
                .contains("open the channel")
        );
    }
}
