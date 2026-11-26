use tuicord_auth::AuthError;
use tuicord_gateway::GatewayError;
use tuicord_http::HttpError;
use tuicord_identity::BuildNumberError;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("authentication: {0}")]
    Auth(#[from] AuthError),
    #[error("build number: {0}")]
    BuildNumber(#[from] BuildNumberError),
    #[error("http: {0}")]
    Http(#[from] HttpError),
    #[error("gateway: {0}")]
    Gateway(#[from] GatewayError),
    #[error("background task failed: {0}")]
    Task(String),
}
