//! Default implementations used when the builder is not given one.

use std::sync::Arc;
use std::time::Duration;

use cord_auth::{AuthError, ChainTokenSource, EnvTokenSource, TokenSource};
use cord_cache::MessageDb;
use cord_identity::build_number::KNOWN_BUILD_NUMBER;
use cord_identity::{
    BuildNumberSource, CachedBuildNumber, DiscordEnv, FallbackBuildNumber, StaticBuildNumber,
    UserAgent, WebAppBuildNumber,
};
use cord_state::{StateDb, StateTokenSource};

use crate::CoreError;

pub const TOKEN_ENV_VAR: &str = "DISCORD_TOKEN";

/// How long a discovered build number is trusted.
const BUILD_NUMBER_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// `$DISCORD_TOKEN`, then the token saved in the state database.
pub fn token_source(state: Arc<StateDb>) -> Arc<dyn TokenSource> {
    Arc::new(
        ChainTokenSource::new()
            .with(EnvTokenSource::new(TOKEN_ENV_VAR))
            .with(StateTokenSource(state)),
    )
}

/// Opens the state database at its default location (`$XDG_STATE_HOME/cord/state.db`).
pub fn open_state_db() -> Result<Arc<StateDb>, CoreError> {
    let path = StateDb::default_path()
        .ok_or_else(|| AuthError::NotFound("neither XDG_STATE_HOME nor HOME is set".to_owned()))?;
    Ok(Arc::new(StateDb::open(&path)?))
}

/// The on-disk message cache at its default location. If it cannot be opened, recent
/// messages are kept in memory only (for this session): a cache is never worth refusing
/// to start for.
pub fn message_db() -> Arc<MessageDb> {
    let opened = match MessageDb::default_path() {
        Some(path) => MessageDb::open(&path).map_err(|e| format!("{}: {e}", path.display())),
        None => Err("neither XDG_CACHE_HOME nor HOME is set".to_owned()),
    };
    let db = opened.or_else(|error| {
        tracing::warn!(%error, "message cache unavailable, keeping it in memory");
        MessageDb::open_in_memory()
    });
    // An in-memory SQLite database only fails to open when out of memory.
    Arc::new(db.expect("in-memory message cache"))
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
