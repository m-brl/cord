use serde::Serialize;
use tuicord_model::{Channel, Snowflake, User};

use crate::{HttpClient, HttpError, JsonBody, Route};

#[derive(Serialize)]
struct CreateDm<'a> {
    recipients: &'a [Snowflake],
}

impl HttpClient {
    pub async fn current_user(&self) -> Result<User, HttpError> {
        self.request(&Route::get("/users/@me"), None).await
    }

    pub async fn private_channels(&self) -> Result<Vec<Channel>, HttpError> {
        self.request(&Route::get("/users/@me/channels"), None).await
    }

    /// Opens (or returns the existing) DM or group DM with `recipients`.
    pub async fn create_dm(&self, recipients: &[Snowflake]) -> Result<Channel, HttpError> {
        let body = JsonBody::new(&CreateDm { recipients });
        self.request(&Route::post("/users/@me/channels"), Some(body))
            .await
    }
}
