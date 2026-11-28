use cord_cache::Cache;
use cord_model::{Message, Snowflake, Status};

/// Which messages notify. Every rule is on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Messages of direct and group conversations.
    pub direct_messages: bool,
    /// Messages that mention the current user by name.
    pub mentions: bool,
    /// Messages that mention `@everyone` / `@here`.
    pub everyone: bool,
    /// Stay silent while the current user's status is "do not disturb".
    pub respect_dnd: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            direct_messages: true,
            mentions: true,
            everyone: true,
            respect_dnd: true,
        }
    }
}

impl Policy {
    /// Whether `message` should notify, given the channel the user is looking at.
    ///
    /// Never for the user's own messages, nor for the channel already on screen. Before
    /// READY (current user unknown) nothing notifies.
    pub fn wants(&self, cache: &Cache, message: &Message, focused: Option<Snowflake>) -> bool {
        let Some(me) = cache.users().current_user_id() else {
            return false;
        };
        if message.author.id == me || focused == Some(message.channel_id) {
            return false;
        }
        if self.respect_dnd && cache.presences().status(me) == Status::Dnd {
            return false;
        }
        (self.direct_messages && message.guild_id.is_none())
            || (self.everyone && message.mention_everyone)
            || (self.mentions && message.mentions.iter().any(|user| user.id == me))
    }
}

#[cfg(test)]
mod tests {
    use cord_cache::ApplyEvent;
    use cord_model::Event;

    use super::*;

    const ME: u64 = 1;

    fn cache(status: &str) -> Cache {
        let mut cache = Cache::new();
        let ready = serde_json::from_str(&format!(
            r#"{{"v":9,"user":{{"id":"{ME}","username":"me"}},"session_id":"s"}}"#
        ))
        .unwrap();
        cache.apply(&Event::Ready(Box::new(ready)));
        let presence = serde_json::from_str(&format!(
            r#"{{"user":{{"id":"{ME}"}},"status":"{status}"}}"#
        ))
        .unwrap();
        cache.apply(&Event::PresenceUpdate(Box::new(presence)));
        cache
    }

    fn message(json_extra: &str) -> Message {
        serde_json::from_str(&format!(
            r#"{{"id":"5","channel_id":"9","author":{{"id":"2","username":"bob"}},
                "content":"hi","timestamp":"2026-01-01T00:00:00+00:00"{json_extra}}}"#
        ))
        .unwrap()
    }

    const GUILD: &str = r#","guild_id":"3""#;

    #[test]
    fn direct_messages_notify() {
        assert!(Policy::default().wants(&cache("online"), &message(""), None));
    }

    #[test]
    fn guild_messages_notify_only_when_they_concern_me() {
        let cache = cache("online");
        let policy = Policy::default();
        assert!(!policy.wants(&cache, &message(GUILD), None));
        let mention = format!(r#"{GUILD},"mentions":[{{"id":"{ME}","username":"me"}}]"#);
        assert!(policy.wants(&cache, &message(&mention), None));
        let everyone = format!(r#"{GUILD},"mention_everyone":true"#);
        assert!(policy.wants(&cache, &message(&everyone), None));
    }

    #[test]
    fn each_rule_can_be_turned_off() {
        let cache = cache("online");
        let off = Policy {
            direct_messages: false,
            mentions: false,
            everyone: false,
            ..Policy::default()
        };
        let all = format!(
            r#"{GUILD},"mention_everyone":true,"mentions":[{{"id":"{ME}","username":"me"}}]"#
        );
        assert!(!off.wants(&cache, &message(""), None));
        assert!(!off.wants(&cache, &message(&all), None));
    }

    #[test]
    fn silent_for_my_own_messages_and_the_focused_channel() {
        let cache = cache("online");
        let policy = Policy::default();
        let own: Message = serde_json::from_str(
            r#"{"id":"5","channel_id":"9","author":{"id":"1","username":"me"},
                "timestamp":"2026-01-01T00:00:00+00:00"}"#,
        )
        .unwrap();
        assert!(!policy.wants(&cache, &own, None));
        assert!(!policy.wants(&cache, &message(""), Some(Snowflake(9))));
        assert!(policy.wants(&cache, &message(""), Some(Snowflake(10))));
    }

    #[test]
    fn do_not_disturb_silences_unless_told_otherwise() {
        let cache = cache("dnd");
        assert!(!Policy::default().wants(&cache, &message(""), None));
        let policy = Policy {
            respect_dnd: false,
            ..Policy::default()
        };
        assert!(policy.wants(&cache, &message(""), None));
    }

    #[test]
    fn silent_before_ready() {
        assert!(!Policy::default().wants(&Cache::new(), &message(""), None));
    }
}
