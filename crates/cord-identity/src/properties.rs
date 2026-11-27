//! Client properties (`IDENTIFY.d.properties` and `X-Super-Properties`).

use serde::{Deserialize, Serialize};

use crate::UserAgent;

/// The properties the web client reports about itself.
///
/// Field order follows the web client's object construction, so the serialized JSON
/// (and its base64 form) matches a browser session byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientProperties {
    pub os: String,
    pub browser: String,
    pub device: String,
    pub device_model_name: String,
    pub system_locale: String,
    pub has_client_mods: bool,
    pub browser_user_agent: String,
    pub browser_version: String,
    pub os_version: String,
    pub referrer: String,
    pub referring_domain: String,
    pub referrer_current: String,
    pub referring_domain_current: String,
    pub release_channel: String,
    pub client_build_number: u32,
    pub client_event_source: Option<String>,
    /// Random UUID generated once per client launch.
    pub client_launch_id: String,
}

impl ClientProperties {
    /// Properties of the stable web client running in Chrome on Linux.
    pub fn web_linux(build_number: u32, locale: impl Into<String>, user_agent: &UserAgent) -> Self {
        Self {
            os: "Linux".into(),
            browser: "Chrome".into(),
            device: String::new(),
            device_model_name: String::new(),
            system_locale: locale.into(),
            has_client_mods: false,
            browser_user_agent: user_agent.to_string(),
            browser_version: user_agent.browser_version(),
            os_version: String::new(),
            referrer: String::new(),
            referring_domain: String::new(),
            referrer_current: String::new(),
            referring_domain_current: String::new(),
            release_channel: "stable".into(),
            client_build_number: build_number,
            client_event_source: None,
            client_launch_id: uuid::Uuid::new_v4().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_linux_has_expected_identity() {
        let props = ClientProperties::web_linux(681625, "en-US", &UserAgent::chrome_linux(140));
        let json = serde_json::to_value(&props).unwrap();
        assert_eq!(json["os"], "Linux");
        assert_eq!(json["browser"], "Chrome");
        assert_eq!(json["client_build_number"], 681625);
        assert_eq!(json["browser_version"], "140.0.0.0");
        assert!(json["client_event_source"].is_null());
        assert_eq!(props.client_launch_id.len(), 36);
    }

    #[test]
    fn serializes_fields_in_web_client_order() {
        let props = ClientProperties::web_linux(1, "fr", &UserAgent::default());
        let json = serde_json::to_string(&props).unwrap();
        let pos = |k: &str| json.find(&format!("\"{k}\"")).unwrap();
        assert!(pos("os") < pos("browser"));
        assert!(pos("has_client_mods") < pos("browser_user_agent"));
        assert!(pos("referring_domain_current") < pos("release_channel"));
        assert!(pos("client_build_number") < pos("client_launch_id"));
    }
}
