use cord_model::Snowflake;
use serde::Deserialize;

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

    /// The ids of users interested in an event, in increasing order, `limit` at most and
    /// all after `after` if given.
    pub async fn event_interested_users(
        &self,
        guild_id: Snowflake,
        event_id: Snowflake,
        after: Option<Snowflake>,
        limit: u8,
    ) -> Result<Vec<Snowflake>, HttpError> {
        #[derive(Deserialize)]
        struct Entry {
            user_id: Option<Snowflake>,
            user: Option<WhoIs>,
        }
        #[derive(Deserialize)]
        struct WhoIs {
            id: Snowflake,
        }
        let route = Route::get(format!(
            "/guilds/{guild_id}/scheduled-events/{event_id}/users"
        ))
        .with_query("limit", Some(limit))
        .with_query("with_member", Some(false))
        .with_query("after", after);
        let entries: Vec<Entry> = self.request(&route, None).await?;
        Ok(entries
            .into_iter()
            .filter_map(|e| e.user_id.or(e.user.map(|u| u.id)))
            .collect())
    }
}
