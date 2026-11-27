//! Headers the web client attaches to every API request.

use std::fmt;

use cord_identity::{ClientProperties, super_properties};
use secrecy::{ExposeSecret, SecretString};

#[derive(Clone)]
pub struct DefaultHeaders {
    /// `None` before login: no `Authorization` header is sent.
    token: Option<SecretString>,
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
        Self::build(Some(token), properties, timezone.into(), origin.into())
    }

    /// Headers of a client that is not logged in yet (no `Authorization`).
    pub fn anonymous(
        properties: &ClientProperties,
        timezone: impl Into<String>,
        origin: impl Into<String>,
    ) -> Self {
        Self::build(None, properties, timezone.into(), origin.into())
    }

    fn build(
        token: Option<SecretString>,
        properties: &ClientProperties,
        timezone: String,
        origin: String,
    ) -> Self {
        Self {
            token,
            user_agent: properties.browser_user_agent.clone(),
            super_properties: super_properties::encode(properties),
            locale: properties.system_locale.clone(),
            timezone,
            origin,
        }
    }

    /// The browser's user agent.
    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub fn to_vec(&self) -> Vec<(String, String)> {
        let token = self
            .token
            .as_ref()
            .map(|token| ("Authorization", token.expose_secret()));
        token
            .into_iter()
            .chain([
                ("User-Agent", self.user_agent.as_str()),
                ("X-Super-Properties", &self.super_properties),
                ("X-Discord-Locale", &self.locale),
                ("X-Discord-Timezone", &self.timezone),
                ("Origin", &self.origin),
            ])
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }
}

impl fmt::Debug for DefaultHeaders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DefaultHeaders")
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("user_agent", &self.user_agent)
            .field("locale", &self.locale)
            .field("timezone", &self.timezone)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use cord_identity::UserAgent;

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
