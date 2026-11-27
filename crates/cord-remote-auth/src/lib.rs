//! QR code login, as the web client's login page does it.
//!
//! The client opens a WebSocket to Discord's remote auth gateway and proves it holds a
//! fresh RSA key. Discord answers with a fingerprint, which goes in the QR code
//! (`https://discord.com/ra/<fingerprint>`). Once the mobile app scans and confirms,
//! the gateway sends a ticket, which the REST API trades for the token, encrypted with
//! that key.
//!
//! [`RemoteAuth::login`] runs one such attempt and reports what the user must do through
//! [`Step`]s. A QR code is only valid for a couple of minutes ([`RemoteAuthError::Expired`]):
//! the caller starts a new attempt for a new code.

mod crypto;
mod protocol;
mod qr;
mod session;

use cord_gateway::GatewayError;
use cord_http::HttpError;

pub use qr::render_qr;
pub use session::RemoteAuth;

/// What the user is asked to do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Show this code (and its address) and scan it with the Discord mobile app.
    Qr { url: String },
    /// The code was scanned by `user`; the login must be confirmed on the phone.
    Scanned { user: String },
}

impl Step {
    /// What to print for this step: the code and its instructions, or who to confirm.
    pub fn describe(&self) -> String {
        match self {
            Self::Qr { url } => format!(
                "Scan this QR code from the Discord mobile app (User Settings > Scan QR Code).\n\
                 A phone camera or a browser cannot use it: only the app's own scanner can.\n\n\
                 {}\n{url}",
                render_qr(url).unwrap_or_default()
            ),
            Self::Scanned { user } => {
                format!("Scanned by {user}: confirm the login on your phone.")
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RemoteAuthError {
    #[error("the QR code expired")]
    Expired,
    #[error("the login was cancelled on the phone")]
    Cancelled,
    #[error("the remote auth gateway closed the connection")]
    Closed,
    #[error("gateway: {0}")]
    Gateway(#[from] GatewayError),
    #[error("http: {0}")]
    Http(#[from] HttpError),
    #[error("encryption: {0}")]
    Crypto(String),
    #[error("unexpected message from Discord: {0}")]
    Protocol(&'static str),
    #[error("task failed: {0}")]
    Task(String),
    #[error(transparent)]
    Token(#[from] cord_auth::AuthError),
}
