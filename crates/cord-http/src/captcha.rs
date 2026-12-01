//! Captchas: who solves them, and what a solved one adds to the retried request.
//!
//! When Discord answers a request with a captcha challenge ([`crate::Captcha`]) and the
//! [`crate::HttpClient`] has a [`CaptchaSolver`], the solver is asked for a
//! [`CaptchaSolution`] and the request is sent once more with it.

use std::fmt::Debug;

use async_trait::async_trait;

use crate::Captcha;

/// What a solved challenge sends back to Discord, as request headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptchaSolution {
    /// The token the captcha widget gave once solved.
    pub key: String,
    /// The challenge's `captcha_rqtoken`, echoed back.
    pub rqtoken: Option<String>,
    /// The challenge's `captcha_session_id`, echoed back.
    pub session_id: Option<String>,
}

impl CaptchaSolution {
    /// The solution for `challenge`, given the widget's `key`.
    pub fn for_challenge(challenge: &Captcha, key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            rqtoken: challenge.captcha_rqtoken.clone(),
            session_id: challenge.captcha_session_id.clone(),
        }
    }

    /// Headers the retried request carries.
    pub fn headers(&self) -> Vec<(&'static str, String)> {
        let mut headers = vec![("X-Captcha-Key", self.key.clone())];
        if let Some(rqtoken) = &self.rqtoken {
            headers.push(("X-Captcha-Rqtoken", rqtoken.clone()));
        }
        if let Some(session_id) = &self.session_id {
            headers.push(("X-Captcha-Session-Id", session_id.clone()));
        }
        headers
    }
}

/// Why a challenge was not solved.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct CaptchaError(pub String);

/// Gets a challenge solved, usually by showing it to the user.
#[async_trait]
pub trait CaptchaSolver: Send + Sync + Debug {
    async fn solve(&self, challenge: &Captcha) -> Result<CaptchaSolution, CaptchaError>;
}
