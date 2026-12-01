use cord_auth::AuthError;
use cord_behavior::BehaviorError;
use cord_gateway::GatewayError;
use cord_http::HttpError;
use cord_identity::BuildNumberError;
use cord_remote_auth::RemoteAuthError;
use cord_state::StateError;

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
    #[error("behavior: {0}")]
    Behavior(#[from] BehaviorError),
    #[error("QR code login: {0}")]
    RemoteAuth(#[from] RemoteAuthError),
    #[error("local state: {0}")]
    State(#[from] StateError),
    /// A command was given something it cannot use; nothing was sent.
    #[error("{0}")]
    InvalidInput(String),
    #[error("background task failed: {0}")]
    Task(String),
}
