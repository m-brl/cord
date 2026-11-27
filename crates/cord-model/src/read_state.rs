use serde::{Deserialize, Deserializer, Serialize};

use crate::Snowflake;
use crate::serde_util::null_as_default;

/// Read position of the current user in one channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadStateEntry {
    /// Channel id (for `read_state_type` 0, the default).
    pub id: Snowflake,
    #[serde(default)]
    pub last_message_id: Option<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub mention_count: u32,
    #[serde(default)]
    pub last_pin_timestamp: Option<String>,
    /// 0 = channel; other values are non-channel read states (guild events, …).
    #[serde(default, deserialize_with = "null_as_default")]
    pub read_state_type: u8,
}

/// Deserializes the READY `read_state` field.
///
/// With the `VERSIONED_READ_STATES` capability it is `{version, partial, entries}`;
/// older payloads send a bare array. Both yield the entry list.
pub fn deserialize_read_states<'de, D>(deserializer: D) -> Result<Vec<ReadStateEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Versioned {
            #[serde(default)]
            entries: Vec<ReadStateEntry>,
        },
        Bare(Vec<ReadStateEntry>),
    }

    Ok(match Option::<Raw>::deserialize(deserializer)? {
        None => Vec::new(),
        Some(Raw::Versioned { entries } | Raw::Bare(entries)) => entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Wrapper {
        #[serde(deserialize_with = "deserialize_read_states")]
        read_state: Vec<ReadStateEntry>,
    }

    #[test]
    fn accepts_versioned_and_bare_forms() {
        let versioned: Wrapper = serde_json::from_str(
            r#"{"read_state":{"version":3,"partial":false,"entries":[{"id":"1","last_message_id":"9","mention_count":2}]}}"#,
        )
        .unwrap();
        let bare: Wrapper =
            serde_json::from_str(r#"{"read_state":[{"id":"1","last_message_id":0}]}"#).unwrap();
        assert_eq!(versioned.read_state[0].mention_count, 2);
        assert_eq!(bare.read_state[0].last_message_id, Some(Snowflake(0)));
    }
}
