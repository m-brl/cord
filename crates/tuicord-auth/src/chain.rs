use async_trait::async_trait;

use crate::{AuthError, Token, TokenSource};

/// Tries several sources in order.
///
/// Only `NotFound` moves on to the next source: a source that exists but is broken
/// (bad permissions, IO error, empty token) is reported immediately rather than masked.
#[derive(Debug, Default)]
pub struct ChainTokenSource {
    sources: Vec<Box<dyn TokenSource>>,
}

impl ChainTokenSource {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with(mut self, source: impl TokenSource + 'static) -> Self {
        self.sources.push(Box::new(source));
        self
    }
}

#[async_trait]
impl TokenSource for ChainTokenSource {
    async fn token(&self) -> Result<Token, AuthError> {
        let mut misses = Vec::new();
        for source in &self.sources {
            match source.token().await {
                Ok(token) => return Ok(token),
                Err(e @ AuthError::NotFound(_)) => misses.push(e),
                Err(e) => return Err(e),
            }
        }
        Err(AuthError::AllFailed(misses))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Fixed(Result<&'static str, fn() -> AuthError>);

    #[async_trait]
    impl TokenSource for Fixed {
        async fn token(&self) -> Result<Token, AuthError> {
            match self.0 {
                Ok(t) => Token::parse(t),
                Err(make) => Err(make()),
            }
        }
    }

    fn not_found() -> AuthError {
        AuthError::NotFound("x".into())
    }

    #[tokio::test]
    async fn skips_missing_sources() {
        let chain = ChainTokenSource::new()
            .with(Fixed(Err(not_found)))
            .with(Fixed(Ok("tok")));
        assert_eq!(chain.token().await.unwrap().expose(), "tok");
    }

    #[tokio::test]
    async fn stops_on_real_error() {
        let chain = ChainTokenSource::new()
            .with(Fixed(Err(|| AuthError::Empty)))
            .with(Fixed(Ok("tok")));
        assert!(matches!(chain.token().await, Err(AuthError::Empty)));
    }

    #[tokio::test]
    async fn reports_all_misses() {
        let chain = ChainTokenSource::new().with(Fixed(Err(not_found)));
        assert!(matches!(chain.token().await, Err(AuthError::AllFailed(v)) if v.len() == 1));
    }
}
