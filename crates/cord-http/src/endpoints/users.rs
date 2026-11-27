use cord_model::{Channel, Snowflake, User};
use serde::Serialize;

use crate::{Body, HttpClient, HttpError, Route};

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
        let body = Body::json(&CreateDm { recipients });
        self.request(&Route::post("/users/@me/channels"), Some(body))
            .await
    }
}
