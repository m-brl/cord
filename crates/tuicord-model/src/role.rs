use serde::{Deserialize, Serialize};

use crate::Snowflake;
use crate::serde_util::{null_as_default, permissions};

/// A guild role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub id: Snowflake,
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub color: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub position: i32,
    /// Permission bitfield (sent by Discord as a decimal string).
    #[serde(default, deserialize_with = "permissions")]
    pub permissions: u64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub hoist: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub mentionable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_permissions_string() {
        let role: Role =
            serde_json::from_str(r#"{"id":"5","name":"@everyone","permissions":"1071698660929"}"#)
                .unwrap();
        assert_eq!(role.permissions, 1_071_698_660_929);
    }
}
