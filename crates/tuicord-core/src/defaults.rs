//! Default implementations used when the builder is not given one.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tuicord_auth::{ChainTokenSource, EnvTokenSource, FileTokenSource, TokenSource};
use tuicord_identity::build_number::KNOWN_BUILD_NUMBER;
use tuicord_identity::{
    BuildNumberSource, CachedBuildNumber, DiscordEnv, FallbackBuildNumber, StaticBuildNumber,
    UserAgent, WebAppBuildNumber,
};

pub const TOKEN_ENV_VAR: &str = "DISCORD_TOKEN";

/// How long a discovered build number is trusted.
const BUILD_NUMBER_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// `$DISCORD_TOKEN`, then `$XDG_CONFIG_HOME/tuicord/token` (or `~/.config/tuicord/token`).
pub fn token_source() -> Arc<dyn TokenSource> {
    let mut chain = ChainTokenSource::new().with(EnvTokenSource::new(TOKEN_ENV_VAR));
    if let Some(path) = token_file() {
        chain = chain.with(FileTokenSource::new(path));
    }
    Arc::new(chain)
}

fn token_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(config.join("tuicord").join("token"))
}

/// Live lookup on the web app, cached, falling back to the last known build number.
pub fn build_number_source(env: &DiscordEnv, user_agent: &UserAgent) -> Arc<dyn BuildNumberSource> {
    let live = WebAppBuildNumber::new(
        reqwest::Client::new(),
        env.app_url(),
        user_agent.to_string(),
    );
    let with_fallback = FallbackBuildNumber::new(live, StaticBuildNumber(KNOWN_BUILD_NUMBER));
    Arc::new(CachedBuildNumber::new(with_fallback, BUILD_NUMBER_TTL))
}
