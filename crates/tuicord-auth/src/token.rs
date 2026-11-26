use std::fmt;

use secrecy::{ExposeSecret, SecretString};

use crate::AuthError;

/// A Discord user token. Never printed by `Debug`/`Display`.
#[derive(Clone)]
pub struct Token(SecretString);

impl Token {
    /// Validates and wraps a raw token (surrounding whitespace and quotes are stripped).
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        let trimmed = raw.trim().trim_matches('"').trim();
        if trimmed.is_empty() {
            return Err(AuthError::Empty);
        }
        Ok(Self(SecretString::from(trimmed.to_owned())))
    }

    /// The raw token, for the `Authorization` header and `IDENTIFY`.
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_whitespace_and_quotes() {
        // localStorage stores the token JSON-encoded, with quotes.
        assert_eq!(Token::parse("  \"abc.def\"\n").unwrap().expose(), "abc.def");
    }

    #[test]
    fn rejects_empty() {
        assert!(matches!(Token::parse(" \"\" "), Err(AuthError::Empty)));
    }

    #[test]
    fn debug_is_redacted() {
        let token = Token::parse("secret").unwrap();
        assert!(!format!("{token:?}").contains("secret"));
    }
}
