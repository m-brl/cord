//! API errors, mapped from Discord's JSON error bodies.

use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("transport error: {0}")]
    Transport(String),
    #[error("the token was rejected (401)")]
    Unauthorized,
    /// The action needs a solved captcha; retrying blindly will not help.
    #[error("captcha required")]
    CaptchaRequired(Box<Captcha>),
    /// A captcha solver was asked, and could not get the challenge solved.
    #[error("captcha not solved: {0}")]
    CaptchaUnsolved(#[from] crate::CaptchaError),
    #[error("still rate limited after {attempts} attempts (retry after {retry_after:?})")]
    RateLimited {
        retry_after: Duration,
        attempts: u32,
    },
    #[error("Discord API error {status}: {message} (code {code})")]
    Api {
        status: u16,
        code: u64,
        message: String,
        errors: Option<serde_json::Value>,
    },
    #[error("unexpected HTTP status {status}")]
    Status { status: u16, body: String },
    #[error("could not decode response: {0}")]
    Decode(#[from] serde_json::Error),
}

/// Captcha challenge returned instead of performing the action.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Captcha {
    #[serde(default)]
    pub captcha_key: Vec<String>,
    pub captcha_sitekey: Option<String>,
    pub captcha_service: Option<String>,
    pub captcha_rqdata: Option<String>,
    pub captcha_rqtoken: Option<String>,
    pub captcha_session_id: Option<String>,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    code: u64,
    message: String,
    errors: Option<serde_json::Value>,
}

impl HttpError {
    /// Maps a non-success response.
    pub fn from_response(status: u16, body: &[u8]) -> Self {
        if status == 401 {
            return Self::Unauthorized;
        }
        if let Ok(captcha) = serde_json::from_slice::<Captcha>(body)
            && (!captcha.captcha_key.is_empty() || captcha.captcha_sitekey.is_some())
        {
            return Self::CaptchaRequired(Box::new(captcha));
        }
        match serde_json::from_slice::<ApiErrorBody>(body) {
            Ok(e) => Self::Api {
                status,
                code: e.code,
                message: e.message,
                errors: e.errors,
            },
            Err(_) => Self::Status {
                status,
                body: String::from_utf8_lossy(body).into_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_error_bodies() {
        assert!(matches!(
            HttpError::from_response(401, b"{}"),
            HttpError::Unauthorized
        ));
        let e = HttpError::from_response(403, br#"{"code":50001,"message":"Missing Access"}"#);
        assert!(matches!(
            e,
            HttpError::Api {
                status: 403,
                code: 50001,
                ..
            }
        ));
        let e = HttpError::from_response(
            400,
            br#"{"captcha_key":["captcha-required"],"captcha_sitekey":"s","captcha_service":"hcaptcha"}"#,
        );
        assert!(
            matches!(e, HttpError::CaptchaRequired(c) if c.captcha_sitekey.as_deref() == Some("s"))
        );
        assert!(matches!(
            HttpError::from_response(502, b"<html>"),
            HttpError::Status { status: 502, .. }
        ));
    }
}
