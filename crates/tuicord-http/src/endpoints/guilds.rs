use tuicord_model::{Channel, Guild, Snowflake};

use crate::{HttpClient, HttpError, Route};

impl HttpClient {
    pub async fn get_guild(&self, guild_id: Snowflake) -> Result<Guild, HttpError> {
        self.request(&Route::get(format!("/guilds/{guild_id}")), None)
            .await
    }

    pub async fn get_guild_channels(&self, guild_id: Snowflake) -> Result<Vec<Channel>, HttpError> {
        self.request(&Route::get(format!("/guilds/{guild_id}/channels")), None)
            .await
    }
}
