//! Discord endpoints, as found in the web client's `GLOBAL_ENV`.

/// Gateway protocol version used by the web client.
pub const API_VERSION: u8 = 9;

/// The set of endpoints the client talks to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordEnv {
    /// Origin of the web app (`Origin`/`Referer` headers, build number discovery).
    pub web_origin: String,
    /// REST base, without version (e.g. `https://discord.com/api`).
    pub api_base: String,
    pub api_version: u8,
    /// Gateway base URL (query string is added by [`DiscordEnv::gateway_url`]).
    pub gateway: String,
    pub cdn: String,
    pub media_proxy: String,
    /// Remote auth (QR code login) gateway base URL.
    pub remote_auth: String,
}

impl Default for DiscordEnv {
    fn default() -> Self {
        Self::stable()
    }
}

impl DiscordEnv {
    /// Production endpoints (stable branch).
    pub fn stable() -> Self {
        Self {
            web_origin: "https://discord.com".into(),
            api_base: "https://discord.com/api".into(),
            api_version: API_VERSION,
            gateway: "wss://gateway.discord.gg".into(),
            cdn: "https://cdn.discordapp.com".into(),
            media_proxy: "https://media.discordapp.net".into(),
            remote_auth: "wss://remote-auth-gateway.discord.gg".into(),
        }
    }

    /// Versioned REST base, e.g. `https://discord.com/api/v9`.
    pub fn api_url(&self) -> String {
        format!(
            "{}/v{}",
            self.api_base.trim_end_matches('/'),
            self.api_version
        )
    }

    /// Gateway URL with the query string used by the web client.
    ///
    /// `base` overrides the host, for resuming on `resume_gateway_url`.
    pub fn gateway_url(&self, base: Option<&str>) -> String {
        let base = base.unwrap_or(&self.gateway).trim_end_matches('/');
        format!(
            "{base}/?encoding=json&v={}&compress=zlib-stream",
            self.api_version
        )
    }

    /// Remote auth gateway URL, as the web client's login page connects to it.
    pub fn remote_auth_url(&self) -> String {
        format!("{}/?v=2", self.remote_auth.trim_end_matches('/'))
    }

    /// URL of the web app page (carries `GLOBAL_ENV.BUILD_NUMBER`).
    pub fn app_url(&self) -> String {
        format!("{}/app", self.web_origin.trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_urls() {
        let env = DiscordEnv::stable();
        assert_eq!(
            env.remote_auth_url(),
            "wss://remote-auth-gateway.discord.gg/?v=2"
        );
        assert_eq!(env.api_url(), "https://discord.com/api/v9");
        assert_eq!(
            env.gateway_url(None),
            "wss://gateway.discord.gg/?encoding=json&v=9&compress=zlib-stream"
        );
        assert_eq!(
            env.gateway_url(Some("wss://gateway-us-east1-b.discord.gg/")),
            "wss://gateway-us-east1-b.discord.gg/?encoding=json&v=9&compress=zlib-stream"
        );
    }
}
