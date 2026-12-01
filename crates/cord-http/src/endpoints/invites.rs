use cord_model::{Invite, InviteCode};
use serde::Serialize;

use crate::{Body, HttpClient, HttpError, Route};

#[derive(Serialize)]
struct AcceptInvite<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
}

impl HttpClient {
    /// What an invite leads to, with the member counts, without joining.
    pub async fn get_invite(&self, code: &InviteCode) -> Result<Invite, HttpError> {
        let route = Route::get(format!("/invites/{code}"))
            .with_query("with_counts", Some(true))
            .with_query("with_expiration", Some(true));
        self.request(&route, None).await
    }

    /// Joins what the invite leads to. The gateway then sends GUILD_CREATE.
    ///
    /// `session_id` is the gateway session's, and `context` the `X-Context-Properties`
    /// header (see `cord_identity::context_properties`); the web client sends both.
    pub async fn accept_invite(
        &self,
        code: &InviteCode,
        session_id: Option<&str>,
        context: Option<String>,
    ) -> Result<Invite, HttpError> {
        let route =
            Route::post(format!("/invites/{code}")).with_header("X-Context-Properties", context);
        let body = Body::json(&AcceptInvite { session_id });
        self.request(&route, Some(body)).await
    }
}
