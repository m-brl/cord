//! Captcha solver that shows the challenge in the user's own browser.
//!
//! [`BrowserSolver`] serves a one-off page on `127.0.0.1`, at an unguessable path, that
//! renders the hCaptcha widget with the challenge. Once solved, the page posts the token
//! back to that same path and the solver returns it; the server then stops.
//!
//! hCaptcha checks the page's host name against the ones allowed for the site key: if it
//! refuses `127.0.0.1`, [`BrowserSolver::with_host`] opens the page at a name that the
//! user made resolve to `127.0.0.1` instead.

mod page;
mod server;

use std::ffi::OsString;
use std::fmt;
use std::net::Ipv4Addr;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cord_http::{Captcha, CaptchaError, CaptchaSolution, CaptchaSolver};
use tokio::net::TcpListener;
use tokio::process::Command;

/// The program [`BrowserSolver::new`] opens the page with.
pub const DEFAULT_OPENER: &str = "xdg-open";
/// The host name [`BrowserSolver::new`] puts in the page's URL.
pub const DEFAULT_HOST: &str = "127.0.0.1";
/// How long [`BrowserSolver::new`] waits for the user.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

type Announce = Arc<dyn Fn(&str) + Send + Sync>;

/// Solves captchas through a local page opened in the browser. See the crate docs.
#[derive(Clone)]
pub struct BrowserSolver {
    opener: Option<OsString>,
    host: String,
    timeout: Duration,
    announce: Option<Announce>,
}

impl fmt::Debug for BrowserSolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserSolver")
            .field("opener", &self.opener)
            .field("host", &self.host)
            .field("timeout", &self.timeout)
            .field("announce", &self.announce.is_some())
            .finish()
    }
}

impl Default for BrowserSolver {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserSolver {
    /// Opens the page with [`DEFAULT_OPENER`] at [`DEFAULT_HOST`], and waits
    /// [`DEFAULT_TIMEOUT`].
    pub fn new() -> Self {
        Self {
            opener: Some(DEFAULT_OPENER.into()),
            host: DEFAULT_HOST.to_owned(),
            timeout: DEFAULT_TIMEOUT,
            announce: None,
        }
    }

    /// The program run with the page's URL as its only argument; `None` opens nothing,
    /// and the URL is only given to [`BrowserSolver::on_url`].
    pub fn with_opener(mut self, opener: Option<impl Into<OsString>>) -> Self {
        self.opener = opener.map(Into::into);
        self
    }

    /// The host name in the page's URL. The page is always served on `127.0.0.1`, so
    /// that name has to resolve there (an `/etc/hosts` line, for instance).
    pub fn with_host(mut self, host: impl Into<String>) -> Self {
        self.host = host.into();
        self
    }

    /// How long the user has to solve the challenge.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// How long the user has to solve a challenge.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Called with the page's URL before it is opened, so that the user can be told
    /// where it is (and open it by hand when the opener could not).
    pub fn on_url(mut self, announce: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.announce = Some(Arc::new(announce));
        self
    }

    fn open(&self, opener: &OsString, url: &str) {
        let spawned = Command::new(opener)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        // Not waited for: some openers stay attached to the browser they started.
        if let Err(error) = spawned {
            tracing::warn!(opener = %opener.to_string_lossy(), %error, "could not open the captcha page");
        }
    }
}

#[async_trait]
impl CaptchaSolver for BrowserSolver {
    async fn solve(&self, challenge: &Captcha) -> Result<CaptchaSolution, CaptchaError> {
        let page = page::render(challenge)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|error| CaptchaError(format!("could not serve the captcha page: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| CaptchaError(format!("could not serve the captcha page: {error}")))?
            .port();
        let secret = uuid::Uuid::new_v4().simple().to_string();
        let url = format!("http://{}:{port}/{secret}", self.host);

        if let Some(announce) = &self.announce {
            announce(&url);
        }
        if let Some(opener) = &self.opener {
            self.open(opener, &url);
        }
        tracing::info!(%url, "captcha page served");

        let key = tokio::time::timeout(self.timeout, server::serve(listener, &secret, page))
            .await
            .map_err(|_| {
                CaptchaError(format!(
                    "not solved within {} s",
                    self.timeout.as_secs_f64()
                ))
            })??;
        Ok(CaptchaSolution::for_challenge(challenge, key))
    }
}
