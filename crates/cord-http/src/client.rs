//! Request pipeline: headers → rate limiter → transport → status mapping → decode, and
//! one more send when a captcha challenge got solved.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep};

use crate::ratelimit::{RateLimitHeaders, RateLimiter};
use crate::{
    CaptchaSolver, DefaultHeaders, HttpError, HttpRequest, HttpResponse, HttpTransport, Route,
};

/// A serialized request body and its content type.
#[derive(Debug, Clone)]
pub struct Body {
    pub(crate) content_type: String,
    pub(crate) bytes: Vec<u8>,
}

impl Body {
    pub fn json<B: Serialize + ?Sized>(body: &B) -> Self {
        Self {
            content_type: "application/json".to_owned(),
            bytes: serde_json::to_vec(body).expect("request bodies always serialize"),
        }
    }

    pub(crate) fn new(content_type: String, bytes: Vec<u8>) -> Self {
        Self {
            content_type,
            bytes,
        }
    }
}

/// 429 response body.
#[derive(Deserialize)]
struct RateLimitedBody {
    retry_after: Option<f64>,
    #[serde(default)]
    global: bool,
}

#[derive(Debug)]
pub struct HttpClient {
    api_url: String,
    headers: DefaultHeaders,
    transport: Arc<dyn HttpTransport>,
    limiter: Mutex<RateLimiter>,
    max_retries: u32,
    captcha_solver: Option<Arc<dyn CaptchaSolver>>,
}

impl HttpClient {
    /// `api_url` is the versioned root, e.g. `https://discord.com/api/v9`.
    pub fn new(
        api_url: impl Into<String>,
        headers: DefaultHeaders,
        transport: Arc<dyn HttpTransport>,
    ) -> Self {
        Self {
            api_url: api_url.into().trim_end_matches('/').to_owned(),
            headers,
            transport,
            limiter: Mutex::new(RateLimiter::new()),
            max_retries: 3,
            captcha_solver: None,
        }
    }

    /// How many times a 429 is retried before giving up.
    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Who solves the captcha challenges Discord answers with. Without one, a challenge
    /// is returned as [`HttpError::CaptchaRequired`].
    pub fn with_captcha_solver(mut self, solver: Arc<dyn CaptchaSolver>) -> Self {
        self.captcha_solver = Some(solver);
        self
    }

    /// Sends a request and decodes a JSON response.
    pub async fn request<T: DeserializeOwned>(
        &self,
        route: &Route,
        body: Option<Body>,
    ) -> Result<T, HttpError> {
        let response = self.execute(route, body).await?;
        Ok(serde_json::from_slice(&response.body)?)
    }

    /// Sends a request whose response body is irrelevant.
    pub async fn request_empty(&self, route: &Route, body: Option<Body>) -> Result<(), HttpError> {
        self.execute(route, body).await.map(drop)
    }

    /// Fetches a file that is not part of the API, such as an attachment on the CDN.
    ///
    /// Only the user agent is sent: the token and the other API headers stay out of
    /// requests to hosts that have no use for them. Not rate limited, and not retried.
    pub async fn download(&self, url: &str) -> Result<Vec<u8>, HttpError> {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Err(HttpError::Transport(format!("not an http(s) url: {url}")));
        }
        let request = HttpRequest {
            method: crate::Method::Get,
            url: url.to_owned(),
            headers: vec![(
                "User-Agent".to_owned(),
                self.headers.user_agent().to_owned(),
            )],
            body: None,
        };
        tracing::debug!("download");
        let response = self.transport.execute(request).await?;
        if (200..300).contains(&response.status) {
            Ok(response.body)
        } else {
            Err(HttpError::from_response(response.status, &response.body))
        }
    }

    /// Runs the pipeline and returns a successful response. A captcha challenge goes to
    /// the solver, if any, and the request is sent once more with the solution; a second
    /// challenge is returned as is.
    async fn execute(&self, route: &Route, body: Option<Body>) -> Result<HttpResponse, HttpError> {
        let challenge = match self.send(route, body.as_ref(), &[]).await {
            Err(HttpError::CaptchaRequired(challenge)) => challenge,
            other => return other,
        };
        let Some(solver) = &self.captcha_solver else {
            return Err(HttpError::CaptchaRequired(challenge));
        };
        tracing::info!(path = %route.path, "captcha required, asking the solver");
        let solution = solver.solve(&challenge).await?;
        self.send(route, body.as_ref(), &solution.headers()).await
    }

    /// One send, with the 429 retries.
    async fn send(
        &self,
        route: &Route,
        body: Option<&Body>,
        extra_headers: &[(&'static str, String)],
    ) -> Result<HttpResponse, HttpError> {
        let key = route.bucket_key();
        let url = format!("{}{}", self.api_url, route.path_and_query());
        let mut attempts = 0;
        loop {
            self.wait_for_slot(&key).await;

            let mut headers = self.headers.to_vec();
            headers.extend(
                route
                    .headers
                    .iter()
                    .chain(extra_headers)
                    .map(|(name, value)| ((*name).to_owned(), value.clone())),
            );
            if let Some(body) = body {
                headers.push(("Content-Type".to_owned(), body.content_type.clone()));
            }
            let request = HttpRequest {
                method: route.method,
                url: url.clone(),
                headers,
                body: body.map(|b| b.bytes.clone()),
            };
            tracing::debug!(method = %route.method, path = %route.path, "api request");
            let response = self.transport.execute(request).await?;

            let now = Instant::now();
            let rate_headers = RateLimitHeaders::from_headers(&response.headers);
            self.limiter().update(&key, &rate_headers, now);

            if response.status != 429 {
                return if (200..300).contains(&response.status) {
                    Ok(response)
                } else {
                    Err(HttpError::from_response(response.status, &response.body))
                };
            }

            let parsed = serde_json::from_slice::<RateLimitedBody>(&response.body).ok();
            let retry_after = parsed
                .as_ref()
                .and_then(|b| b.retry_after)
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(Duration::from_secs_f64)
                .or(rate_headers.retry_after)
                .or(rate_headers.reset_after)
                .unwrap_or(Duration::from_secs(1));
            let global = rate_headers.global || parsed.is_some_and(|b| b.global);
            self.limiter()
                .on_rate_limited(&key, retry_after, global, now);

            attempts += 1;
            if attempts > self.max_retries {
                return Err(HttpError::RateLimited {
                    retry_after,
                    attempts,
                });
            }
            tracing::warn!(bucket = %key, ?retry_after, global, attempts, "rate limited, retrying");
        }
    }

    async fn wait_for_slot(&self, key: &str) {
        loop {
            let wait = self.limiter().try_acquire(key, Instant::now());
            match wait {
                None => return,
                Some(delay) => {
                    tracing::debug!(bucket = %key, ?delay, "waiting for rate limit");
                    sleep(delay).await;
                }
            }
        }
    }

    fn limiter(&self) -> std::sync::MutexGuard<'_, RateLimiter> {
        self.limiter.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
