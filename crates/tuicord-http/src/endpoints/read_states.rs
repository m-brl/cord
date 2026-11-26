use serde::Serialize;
use tuicord_model::Snowflake;

use crate::{HttpClient, HttpError, JsonBody, Route};

#[derive(Serialize)]
struct Ack {
    /// Legacy ack token; the server accepts `null`.
    token: Option<String>,
}

impl HttpClient {
    /// Marks `channel_id` as read up to `message_id`.
    pub async fn ack_message(
        &self,
        channel_id: Snowflake,
        message_id: Snowflake,
    ) -> Result<(), HttpError> {
        let route = Route::post(format!("/channels/{channel_id}/messages/{message_id}/ack"));
        self.request_empty(&route, Some(JsonBody::new(&Ack { token: None })))
            .await
    }
}
