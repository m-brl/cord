//! Where the Discord token comes from.
//!
//! [`TokenSource`] is the extension point: new login methods (QR remote auth, keyring, …)
//! are new implementations, nothing else changes.

mod chain;
mod env;
mod error;
mod file;
mod token;

use std::fmt;

use async_trait::async_trait;

pub use chain::ChainTokenSource;
pub use env::EnvTokenSource;
pub use error::AuthError;
pub use file::FileTokenSource;
pub use token::Token;

/// Provides a user token.
#[async_trait]
pub trait TokenSource: Send + Sync + fmt::Debug {
    async fn token(&self) -> Result<Token, AuthError>;
}
