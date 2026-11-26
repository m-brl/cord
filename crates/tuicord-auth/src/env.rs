use async_trait::async_trait;

use crate::{AuthError, Token, TokenSource};

/// Reads the token from an environment variable (`DISCORD_TOKEN` by default).
#[derive(Debug, Clone)]
pub struct EnvTokenSource {
    var: String,
}

impl Default for EnvTokenSource {
    fn default() -> Self {
        Self::new("DISCORD_TOKEN")
    }
}

impl EnvTokenSource {
    pub fn new(var: impl Into<String>) -> Self {
        Self { var: var.into() }
    }
}

#[async_trait]
impl TokenSource for EnvTokenSource {
    async fn token(&self) -> Result<Token, AuthError> {
        let raw = std::env::var(&self.var).map_err(|_| {
            AuthError::NotFound(format!("environment variable {} is not set", self.var))
        })?;
        Token::parse(&raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_variable_is_not_found() {
        let source = EnvTokenSource::new("TUICORD_TEST_SURELY_UNSET_VARIABLE");
        assert!(matches!(source.token().await, Err(AuthError::NotFound(_))));
    }
}
