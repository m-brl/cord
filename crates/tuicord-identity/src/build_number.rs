//! Discovery of the web client build number.
//!
//! The build number changes with every Discord deploy and is sent in the client
//! properties. Sources are composable: a live lookup, a static fallback, a TTL cache.

use std::fmt;
use std::sync::LazyLock;
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use tokio::sync::Mutex;
use tokio::time::Instant;

/// Build number observed in the web client at the time of writing.
pub const KNOWN_BUILD_NUMBER: u32 = 681_625;

#[derive(Debug, thiserror::Error)]
pub enum BuildNumberError {
    #[error("failed to fetch the web app: {0}")]
    Http(#[from] reqwest::Error),
    #[error("BUILD_NUMBER not found in the web app page")]
    NotFound,
}

/// Something that can tell the current client build number.
#[async_trait]
pub trait BuildNumberSource: Send + Sync + fmt::Debug {
    async fn build_number(&self) -> Result<u32, BuildNumberError>;
}

/// A fixed build number.
#[derive(Debug, Clone, Copy)]
pub struct StaticBuildNumber(pub u32);

impl Default for StaticBuildNumber {
    fn default() -> Self {
        Self(KNOWN_BUILD_NUMBER)
    }
}

#[async_trait]
impl BuildNumberSource for StaticBuildNumber {
    async fn build_number(&self) -> Result<u32, BuildNumberError> {
        Ok(self.0)
    }
}

/// Extracts `GLOBAL_ENV.BUILD_NUMBER` from the web app HTML.
pub fn extract_build_number(html: &str) -> Option<u32> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""BUILD_NUMBER"\s*:\s*"(\d+)""#).expect("valid regex"));
    RE.captures(html)?.get(1)?.as_str().parse().ok()
}

/// Reads the build number from the live `discord.com/app` page.
#[derive(Debug, Clone)]
pub struct WebAppBuildNumber {
    http: reqwest::Client,
    app_url: String,
    user_agent: String,
}

impl WebAppBuildNumber {
    pub fn new(
        http: reqwest::Client,
        app_url: impl Into<String>,
        user_agent: impl Into<String>,
    ) -> Self {
        Self {
            http,
            app_url: app_url.into(),
            user_agent: user_agent.into(),
        }
    }
}

#[async_trait]
impl BuildNumberSource for WebAppBuildNumber {
    async fn build_number(&self) -> Result<u32, BuildNumberError> {
        let html = self
            .http
            .get(&self.app_url)
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        extract_build_number(&html).ok_or(BuildNumberError::NotFound)
    }
}

/// Tries `primary`, and falls back to `fallback` on error.
#[derive(Debug)]
pub struct FallbackBuildNumber<P, F> {
    primary: P,
    fallback: F,
}

impl<P, F> FallbackBuildNumber<P, F> {
    pub fn new(primary: P, fallback: F) -> Self {
        Self { primary, fallback }
    }
}

#[async_trait]
impl<P: BuildNumberSource, F: BuildNumberSource> BuildNumberSource for FallbackBuildNumber<P, F> {
    async fn build_number(&self) -> Result<u32, BuildNumberError> {
        match self.primary.build_number().await {
            Ok(n) => Ok(n),
            Err(e) => {
                tracing::warn!(error = %e, "build number lookup failed, using fallback");
                self.fallback.build_number().await
            }
        }
    }
}

/// Caches another source's answer for `ttl`.
#[derive(Debug)]
pub struct CachedBuildNumber<S> {
    inner: S,
    ttl: Duration,
    cached: Mutex<Option<(u32, Instant)>>,
}

impl<S> CachedBuildNumber<S> {
    pub fn new(inner: S, ttl: Duration) -> Self {
        Self {
            inner,
            ttl,
            cached: Mutex::new(None),
        }
    }
}

#[async_trait]
impl<S: BuildNumberSource> BuildNumberSource for CachedBuildNumber<S> {
    async fn build_number(&self) -> Result<u32, BuildNumberError> {
        let mut cached = self.cached.lock().await;
        if let Some((n, at)) = *cached
            && at.elapsed() < self.ttl
        {
            return Ok(n);
        }
        let n = self.inner.build_number().await?;
        *cached = Some((n, Instant::now()));
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn extracts_from_global_env() {
        let html = r#"<script>window.GLOBAL_ENV = {"API_VERSION":9,"BUILD_NUMBER":"681625","RELEASE_CHANNEL":"stable"}</script>"#;
        assert_eq!(extract_build_number(html), Some(681625));
        assert_eq!(extract_build_number("<html></html>"), None);
    }

    #[derive(Debug, Default)]
    struct Counting(AtomicU32);

    #[async_trait]
    impl BuildNumberSource for Counting {
        async fn build_number(&self) -> Result<u32, BuildNumberError> {
            Ok(self.0.fetch_add(1, Ordering::SeqCst) + 1)
        }
    }

    #[derive(Debug)]
    struct Failing;

    #[async_trait]
    impl BuildNumberSource for Failing {
        async fn build_number(&self) -> Result<u32, BuildNumberError> {
            Err(BuildNumberError::NotFound)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cache_respects_ttl() {
        let cached = CachedBuildNumber::new(Counting::default(), Duration::from_secs(60));
        assert_eq!(cached.build_number().await.unwrap(), 1);
        assert_eq!(cached.build_number().await.unwrap(), 1);
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(cached.build_number().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn fallback_on_error() {
        let source = FallbackBuildNumber::new(Failing, StaticBuildNumber(7));
        assert_eq!(source.build_number().await.unwrap(), 7);
    }
}
