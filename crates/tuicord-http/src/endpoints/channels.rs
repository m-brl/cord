use tuicord_model::{Channel, Snowflake};

use crate::{HttpClient, HttpError, Route};

impl HttpClient {
    pub async fn get_channel(&self, channel_id: Snowflake) -> Result<Channel, HttpError> {
        self.request(&Route::get(format!("/channels/{channel_id}")), None)
            .await
    }

    /// Shows "… is typing" for about 10 seconds.
    pub async fn trigger_typing(&self, channel_id: Snowflake) -> Result<(), HttpError> {
        self.request_empty(&Route::post(format!("/channels/{channel_id}/typing")), None)
            .await
    }
}
