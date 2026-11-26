//! Headers the web client attaches to every API request.

use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use tuicord_identity::{ClientProperties, super_properties};

#[derive(Clone)]
pub struct DefaultHeaders {
    token: SecretString,
    user_agent: String,
    super_properties: String,
    locale: String,
    timezone: String,
    origin: String,
}

impl DefaultHeaders {
    /// `timezone` is an IANA name (e.g. `Europe/Paris`); `origin` the web origin.
    pub fn new(
        token: SecretString,
        properties: &ClientProperties,
        timezone: impl Into<String>,
        origin: impl Into<String>,
    ) -> Self {
        Self {
            token,
            user_agent: properties.browser_user_agent.clone(),
            super_properties: super_properties::encode(properties),
            locale: properties.system_locale.clone(),
            timezone: timezone.into(),
            origin: origin.into(),
        }
    }

    pub fn to_vec(&self) -> Vec<(String, String)> {
        [
            ("Authorization", self.token.expose_secret()),
            ("User-Agent", &self.user_agent),
            ("X-Super-Properties", &self.super_properties),
            ("X-Discord-Locale", &self.locale),
            ("X-Discord-Timezone", &self.timezone),
            ("Origin", &self.origin),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }
}

impl fmt::Debug for DefaultHeaders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DefaultHeaders")
            .field("token", &"[REDACTED]")
            .field("user_agent", &self.user_agent)
            .field("locale", &self.locale)
            .field("timezone", &self.timezone)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use tuicord_identity::UserAgent;

    use super::*;

    #[test]
    fn carries_identity_and_hides_token() {
        let ua = UserAgent::chrome_linux(142);
        let props = ClientProperties::web_linux(1, "fr", &ua);
        let h = DefaultHeaders::new(
            "secret".to_owned().into(),
            &props,
            "Europe/Paris",
            "https://discord.com",
        );
        let v = h.to_vec();
        let get = |k: &str| v.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Authorization"), Some("secret"));
        assert_eq!(get("User-Agent"), Some(ua.to_string().as_str()));
        assert_eq!(get("X-Discord-Locale"), Some("fr"));
        assert_eq!(
            get("X-Super-Properties"),
            Some(super_properties::encode(&props).as_str())
        );
        assert!(!format!("{h:?}").contains("secret"));
    }
}
