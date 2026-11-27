//! Mentions, both ways. Pure.
//!
//! Discord pings from the *content*: `<@id>` for a user, `<@&id>` for a role, `<#id>`
//! for a channel. A plain `@name` pings nobody, so [`outgoing`] turns the names typed
//! by the user into ids, and [`incoming`] turns the ids of received messages back into
//! names.

use cord_core::cache::Cache;
use cord_core::model::{Message, Snowflake, Status};

use crate::complete::Candidate;
use crate::members;

/// Replaces each `@name` of `text` by `<@id>` when `name` is the display name or
/// username (in any case) of exactly one person we can see in the channel: the members
/// listed, the authors and mentioned people of the messages loaded. Everything else is
/// left as typed: `@everyone`, `@here`, unknown or ambiguous names, code spans and
/// words that merely contain an `@` (an email address).
pub fn outgoing(cache: &Cache, channel_id: Snowflake, text: &str) -> String {
    if !text.contains('@') {
        return text.to_owned();
    }
    let people = people(cache, channel_id);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            in_code = !in_code;
        }
        let starts_word = i == 0 || !is_name_char(chars[i - 1]);
        if c == '@' && !in_code && starts_word {
            if let Some((id, used)) = lookup(&people, &chars[i + 1..]) {
                out.push_str(&format!("<@{id}>"));
                i += 1 + used;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Most people offered at once.
const MAX_CANDIDATES: usize = 50;

/// Completion of the `@word` that ends `line` (the text before the cursor): the char index
/// where it starts, and the people whose username or display name starts with it. The
/// username is what gets inserted, since it is the one name that is never shared.
/// Nothing when the cursor is not at the end of an `@word`.
pub fn candidates(cache: &Cache, channel_id: Snowflake, line: &str) -> (usize, Vec<Candidate>) {
    let chars: Vec<char> = line.chars().collect();
    let word = chars.iter().rev().take_while(|c| is_name_char(**c)).count();
    let at = chars.len() - word;
    let is_mention = at > 0
        && chars[at - 1] == '@'
        && (at == 1 || !is_name_char(chars[at - 2]))
        && chars[..at].iter().filter(|c| **c == '`').count() % 2 == 0;
    if !is_mention {
        return (0, Vec::new());
    }
    let typed: String = chars[at..].iter().collect::<String>().to_lowercase();
    let all = people(cache, channel_id);
    let mut matching: Vec<&Person> = all
        .iter()
        .filter(|p| {
            !p.username.is_empty()
                && (p.username.to_lowercase().starts_with(&typed)
                    || p.display.to_lowercase().starts_with(&typed))
        })
        .collect();
    matching.sort_by_key(|p| p.username.to_lowercase());
    matching.truncate(MAX_CANDIDATES);
    let found = matching
        .into_iter()
        .map(|p| Candidate {
            label: if p.display == p.username {
                format!("@{}", p.username)
            } else {
                format!("{} (@{})", p.display, p.username)
            },
            text: format!("@{} ", p.username),
        })
        .collect();
    (at - 1, found)
}

/// A person that can be mentioned, with every name they answer to.
struct Person {
    id: Snowflake,
    username: String,
    display: String,
}

fn people(cache: &Cache, channel_id: Snowflake) -> Vec<Person> {
    let guild_id = cache.channels().get(channel_id).and_then(|c| c.guild_id);
    let mut found: Vec<Person> = Vec::new();
    let mut add = |id: Snowflake, username: String, display: String| {
        if !found.iter().any(|p| p.id == id) {
            found.push(Person {
                id,
                username,
                display,
            });
        }
    };
    if let Some(rows) = members::rows(cache, channel_id, Status::Online) {
        for row in rows {
            if let members::Row::Member {
                user_id: Some(id),
                name,
                username,
                ..
            } = row
            {
                add(id, username, name);
            }
        }
    }
    for message in cache.messages().in_channel(channel_id) {
        for user in std::iter::once(&message.author).chain(&message.mentions) {
            let display = cache
                .display_name(guild_id, user.id)
                .unwrap_or_else(|| user.display_name())
                .to_owned();
            add(user.id, user.username.clone(), display);
        }
    }
    found
}

/// The person `after` (the text following an `@`) starts with, and how many chars of it
/// are the name. The longest name wins, so that "Ann Lee" beats "Ann"; a name has to end
/// the word, so that "@bobby" is not a mention of "bob".
fn lookup(people: &[Person], after: &[char]) -> Option<(Snowflake, usize)> {
    // A display name may hold spaces: try every end that stops on a word boundary.
    let reach = after
        .iter()
        .take(MAX_NAME)
        .take_while(|c| is_name_char(**c) || **c == ' ')
        .count();
    let mut ends: Vec<usize> = (1..=reach)
        .filter(|&end| after[end - 1] != ' ' && after.get(end).is_none_or(|c| !is_name_char(*c)))
        .collect();
    ends.sort_unstable_by(|a, b| b.cmp(a));
    for end in ends {
        let name: String = after[..end].iter().collect();
        if matches!(name.as_str(), "everyone" | "here") {
            continue;
        }
        if let Some(id) = unique(people, &name) {
            return Some((id, end));
        }
    }
    None
}

/// The only person called `name`; usernames come before display names.
fn unique(people: &[Person], name: &str) -> Option<Snowflake> {
    let by = |pick: fn(&Person) -> &str| {
        let mut hits = people.iter().filter(|p| pick(p).eq_ignore_ascii_case(name));
        let first = hits.next()?;
        hits.next().is_none().then_some(first.id)
    };
    by(|p| &p.username).or_else(|| by(|p| &p.display))
}

/// Longest name looked up (display names are at most 32 chars).
const MAX_NAME: usize = 32;

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '-')
}

/// Replaces the mentions of `text` by names: `<@id>` and `<@!id>` become `@name`,
/// `<@&id>` the `@role` and `<#id>` the `#channel`. What is not known stays as it is.
pub fn incoming(cache: &Cache, message: &Message, text: &str) -> String {
    if !text.contains('<') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        match parse(rest) {
            Some((kind, id, len)) => match name_of(cache, message, kind, id) {
                Some(name) => {
                    out.push_str(&name);
                    rest = &rest[len..];
                }
                None => {
                    out.push('<');
                    rest = &rest[1..];
                }
            },
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Copy)]
enum Kind {
    User,
    Role,
    Channel,
}

/// `<@id>`, `<@!id>`, `<@&id>` or `<#id>` at the start of `s`: what it is, the id, and the
/// length of the whole mention.
fn parse(s: &str) -> Option<(Kind, Snowflake, usize)> {
    let body = s.strip_prefix('<')?;
    let (kind, body) = if let Some(b) = body.strip_prefix("@&") {
        (Kind::Role, b)
    } else if let Some(b) = body.strip_prefix("@!") {
        (Kind::User, b)
    } else if let Some(b) = body.strip_prefix('@') {
        (Kind::User, b)
    } else {
        (Kind::Channel, body.strip_prefix('#')?)
    };
    let digits = body.find('>')?;
    let id = body[..digits].parse::<u64>().ok()?;
    Some((kind, Snowflake(id), s.len() - body.len() + digits + 1))
}

/// The server of a message: history fetched over REST does not say it, but its channel does.
pub fn guild_of(cache: &Cache, message: &Message) -> Option<Snowflake> {
    message
        .guild_id
        .or_else(|| cache.channels().get(message.channel_id)?.guild_id)
}

fn name_of(cache: &Cache, message: &Message, kind: Kind, id: Snowflake) -> Option<String> {
    match kind {
        Kind::User => {
            // The nickname of the server, as the message itself carries it; else the one
            // the cache learnt, else the name the person goes by everywhere.
            let guild_id = guild_of(cache, message);
            let listed = message.mentions.iter().find(|u| u.id == id);
            let nick = listed
                .and_then(|u| u.member.as_deref())
                .and_then(|m| m.nick.as_deref())
                .filter(|nick| !nick.is_empty());
            let name = nick.map(str::to_owned).or_else(|| {
                cache
                    .display_name(guild_id, id)
                    .map(str::to_owned)
                    .or_else(|| listed.map(|u| u.display_name().to_owned()))
            })?;
            Some(format!("@{name}"))
        }
        Kind::Role => {
            let guild = cache.guilds().get(guild_of(cache, message)?)?;
            let role = guild.roles.iter().find(|r| r.id == id)?;
            Some(format!("@{}", role.name))
        }
        Kind::Channel => {
            let name = cache.channels().get(id)?.name.as_deref()?;
            Some(format!("#{name}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use cord_core::cache::ApplyEvent;
    use cord_core::model::Event;

    use super::*;
    use crate::test_support::{DM, GENERAL, cache, message};

    #[test]
    fn names_become_ids_in_a_dm() {
        let cache = cache();
        assert_eq!(
            outgoing(&cache, DM, "hi @Friend, and @friend!"),
            "hi <@2>, and <@2>!"
        );
        assert_eq!(outgoing(&cache, DM, "hi @me"), "hi <@1>");
    }

    #[test]
    fn what_is_not_a_mention_is_left_alone() {
        let cache = cache();
        for text in [
            "nothing here",
            "@nobody",
            "@everyone @here",
            "mail friend@Friend.com",
            "`@friend`",
            "@frien",
            "@friendly",
            "<@2> already",
        ] {
            assert_eq!(outgoing(&cache, DM, text), text, "{text}");
        }
    }

    #[test]
    fn authors_of_the_loaded_messages_can_be_mentioned_in_a_server() {
        let mut cache = cache();
        let mut msg = message(GENERAL, Some(crate::test_support::GUILD), 1, "yo");
        msg.author.id = Snowflake(7);
        msg.author.username = "zed".to_owned();
        cache.apply(&Event::MessageCreate(Box::new(msg)));
        assert_eq!(outgoing(&cache, GENERAL, "@zed?"), "<@7>?");
        assert_eq!(outgoing(&cache, GENERAL, "@Zed"), "<@7>");
    }

    #[test]
    fn at_completes_usernames_from_either_name() {
        let cache = cache();
        let texts = |line: &str| -> (usize, Vec<String>) {
            let (start, found) = candidates(&cache, DM, line);
            (start, found.into_iter().map(|c| c.text).collect())
        };
        assert_eq!(texts("hi @fr"), (3, vec!["@friend ".to_owned()]));
        assert_eq!(texts("@F"), (0, vec!["@friend ".to_owned()]));
        assert_eq!(texts("@fri"), (0, vec!["@friend ".to_owned()]));
        let (_, all) = candidates(&cache, DM, "hi @");
        assert_eq!(all.len(), 2, "everybody in the DM");
        assert_eq!(all[0].label, "Friend (@friend)");
        assert_eq!(all[1].label, "@me");
        for line in ["hi", "hi @fr ", "a@fr", "`@fr", "@x@"] {
            assert!(candidates(&cache, DM, line).1.is_empty(), "{line}");
        }
    }

    #[test]
    fn a_mention_shows_the_nickname_of_the_server() {
        let mut cache = cache();
        let mut msg = message(GENERAL, Some(crate::test_support::GUILD), 1, "yo <@2>");
        assert_eq!(incoming(&cache, &msg, &msg.content), "yo @Friend");
        // The nickname the cache learnt from the member list.
        let update = serde_json::from_value(serde_json::json!({
            "guild_id": "10", "id": "everyone", "member_count": 1, "online_count": 1,
            "groups": [],
            "ops": [{"op": "SYNC", "range": [0, 0], "items": [
                {"member": {"user": {"id": "2", "username": "friend"}, "nick": "Fri"}}
            ]}],
        }))
        .unwrap();
        cache.apply(&Event::GuildMemberListUpdate(Box::new(update)));
        assert_eq!(incoming(&cache, &msg, &msg.content), "yo @Fri");
        // History fetched over REST has no guild_id: the channel tells the server.
        let mut history = message(GENERAL, None, 1, "yo <@2>");
        history.guild_id = None;
        assert_eq!(incoming(&cache, &history, &history.content), "yo @Fri");
        // The one the message carries wins, and works for people the cache never saw.
        msg.content = "<@2> <@9>".to_owned();
        msg.mentions = serde_json::from_value(serde_json::json!([
            {"id": "2", "username": "friend", "member": {"nick": "Frido"}},
            {"id": "9", "username": "nine", "member": {"nick": "Neuf"}},
        ]))
        .unwrap();
        assert_eq!(incoming(&cache, &msg, &msg.content), "@Frido @Neuf");
    }

    #[test]
    fn mentions_show_as_names() {
        let cache = cache();
        let msg = message(DM, None, 1, "");
        assert_eq!(
            incoming(&cache, &msg, "hey <@2> and <@!2>, see <#11>"),
            "hey @Friend and @Friend, see #general"
        );
        assert_eq!(
            incoming(&cache, &msg, "<@99> <b> <@x> <"),
            "<@99> <b> <@x> <"
        );
    }
}
