use std::time::{SystemTime, UNIX_EPOCH};

use cord_model::{Message, MessageReference, Snowflake};
use serde::Serialize;

use crate::multipart::{self, Upload};
use crate::{Body, HttpClient, HttpError, Route};

/// Pagination for [`HttpClient::get_messages`]. Use at most one of before/after/around.
#[derive(Debug, Clone, Default)]
pub struct GetMessages {
    /// 1–100; Discord defaults to 50.
    pub limit: Option<u8>,
    pub before: Option<Snowflake>,
    pub after: Option<Snowflake>,
    pub around: Option<Snowflake>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateMessage {
    pub content: String,
    /// Lets the gateway echo be matched with the local pending message.
    pub nonce: String,
    pub tts: bool,
    pub flags: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_reference: Option<MessageReference>,
    /// Describes the uploaded files; filled by [`HttpClient::create_message_with_files`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<AttachmentRef>,
}

#[derive(Debug, Clone, Serialize)]
struct AttachmentRef {
    id: usize,
    filename: String,
}

impl CreateMessage {
    /// A plain text message with a fresh nonce (a snowflake of the current time,
    /// as the web client does).
    pub fn text(content: impl Into<String>) -> Self {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        Self {
            content: content.into(),
            nonce: Snowflake::from_timestamp_ms(now_ms).to_string(),
            tts: false,
            flags: 0,
            message_reference: None,
            attachments: Vec::new(),
        }
    }

    pub fn reply_to(mut self, reference: MessageReference) -> Self {
        self.message_reference = Some(reference);
        self
    }
}

#[derive(Serialize)]
struct EditMessage<'a> {
    content: &'a str,
}

impl HttpClient {
    pub async fn get_messages(
        &self,
        channel_id: Snowflake,
        page: &GetMessages,
    ) -> Result<Vec<Message>, HttpError> {
        let route = Route::get(format!("/channels/{channel_id}/messages"))
            .with_query("before", page.before)
            .with_query("after", page.after)
            .with_query("around", page.around)
            .with_query("limit", page.limit);
        self.request(&route, None).await
    }

    pub async fn create_message(
        &self,
        channel_id: Snowflake,
        message: &CreateMessage,
    ) -> Result<Message, HttpError> {
        let route = Route::post(format!("/channels/{channel_id}/messages"));
        self.request(&route, Some(Body::json(message))).await
    }

    /// Sends a message with files, as a `multipart/form-data` request.
    pub async fn create_message_with_files(
        &self,
        channel_id: Snowflake,
        message: &CreateMessage,
        files: &[Upload],
    ) -> Result<Message, HttpError> {
        let mut message = message.clone();
        message.attachments = files
            .iter()
            .enumerate()
            .map(|(id, file)| AttachmentRef {
                id,
                filename: file.filename.clone(),
            })
            .collect();
        let payload = serde_json::to_vec(&message).expect("request bodies always serialize");
        let body = multipart::message_with_files(&payload, files);
        let route = Route::post(format!("/channels/{channel_id}/messages"));
        self.request(&route, Some(body)).await
    }

    pub async fn edit_message(
        &self,
        channel_id: Snowflake,
        message_id: Snowflake,
        content: &str,
    ) -> Result<Message, HttpError> {
        let route = Route::patch(format!("/channels/{channel_id}/messages/{message_id}"));
        self.request(&route, Some(Body::json(&EditMessage { content })))
            .await
    }

    pub async fn delete_message(
        &self,
        channel_id: Snowflake,
        message_id: Snowflake,
    ) -> Result<(), HttpError> {
        let route = Route::delete(format!("/channels/{channel_id}/messages/{message_id}"));
        self.request_empty(&route, None).await
    }
}
