use cord_model::Snowflake;

use crate::{HttpClient, HttpError, Route};

impl HttpClient {
    /// Says whether the account is interested in a scheduled event of a guild.
    pub async fn set_event_interest(
        &self,
        guild_id: Snowflake,
        event_id: Snowflake,
        interested: bool,
    ) -> Result<(), HttpError> {
        let path = format!("/guilds/{guild_id}/scheduled-events/{event_id}/users/@me");
        let route = if interested {
            Route::put(path)
        } else {
            Route::delete(path)
        };
        self.request_empty(&route, None).await
    }
}
