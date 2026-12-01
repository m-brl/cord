use cord_model::{Channel, Guild, Snowflake};
use serde::Serialize;

use crate::{Body, HttpClient, HttpError, Route};

/// A new guild, as the web client creates one: no icon, and the channels Discord gives
/// every new guild.
#[derive(Serialize)]
struct CreateGuild<'a> {
    name: &'a str,
    icon: Option<&'a str>,
    channels: &'a [Channel],
    system_channel_id: Option<Snowflake>,
}

impl HttpClient {
    pub async fn get_guild(&self, guild_id: Snowflake) -> Result<Guild, HttpError> {
        self.request(&Route::get(format!("/guilds/{guild_id}")), None)
            .await
    }

    pub async fn get_guild_channels(&self, guild_id: Snowflake) -> Result<Vec<Channel>, HttpError> {
        self.request(&Route::get(format!("/guilds/{guild_id}/channels")), None)
            .await
    }

    /// Creates a guild owned by the account. The gateway then sends GUILD_CREATE.
    pub async fn create_guild(&self, name: &str) -> Result<Guild, HttpError> {
        let body = Body::json(&CreateGuild {
            name,
            icon: None,
            channels: &[],
            system_channel_id: None,
        });
        self.request(&Route::post("/guilds"), Some(body)).await
    }
}
