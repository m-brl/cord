//! Endpoints used before there is a token.

use serde::{Deserialize, Serialize};

use crate::{Body, HttpClient, HttpError, Route};

#[derive(Serialize)]
struct RemoteAuthLogin<'a> {
    ticket: &'a str,
}

#[derive(Deserialize)]
struct RemoteAuthToken {
    encrypted_token: String,
}

impl HttpClient {
    /// Trades the ticket of a scanned QR code for the token, encrypted with the public key
    /// given to the remote auth gateway (`POST /users/@me/remote-auth/login`).
    pub async fn remote_auth_login(&self, ticket: &str) -> Result<String, HttpError> {
        let body = Body::json(&RemoteAuthLogin { ticket });
        let response: RemoteAuthToken = self
            .request(&Route::post("/users/@me/remote-auth/login"), Some(body))
            .await?;
        Ok(response.encrypted_token)
    }
}
