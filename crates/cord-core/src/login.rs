//! First login: when there is no token yet, get one by scanning a QR code or by pasting it.

use std::future::Future;
use std::sync::Arc;

use cord_auth::{AuthError, Token};
use cord_gateway::TungsteniteConnector;
use cord_http::{CaptchaSolver, DefaultHeaders, HttpClient, ReqwestTransport};
use cord_identity::{ClientProperties, DiscordEnv, UserAgent};
use cord_remote_auth::{RemoteAuth, RemoteAuthError, Step};
use cord_state::StateDb;

use crate::{CoreError, defaults, system};

/// How many QR codes are shown (each lasts about two minutes) before giving up.
const ATTEMPTS: u32 = 3;

/// Makes sure that [`crate::ClientBuilder::connect`] will find a token.
///
/// A token from `$DISCORD_TOKEN` or the state database is used as it is. When there is
/// none, the user logs in by scanning a QR code with the Discord mobile app: `on_step` is told what to
/// show, and the token is saved in the state database, so that this happens once.
///
/// Discord may ask for a captcha once the code is scanned: it goes to `captcha_solver`,
/// or the login fails with [`cord_http::HttpError::CaptchaRequired`] when there is none.
pub async fn ensure_token(
    state: &Arc<StateDb>,
    captcha_solver: Option<Arc<dyn CaptchaSolver>>,
    on_step: impl FnMut(Step),
) -> Result<(), CoreError> {
    ensure_token_or_paste(state, captcha_solver, on_step, std::future::pending()).await
}

/// Like [`ensure_token`], with a second way to log in next to the QR code: `pasted`
/// resolves with a token typed or pasted by the user. Whichever finishes first wins and
/// the other is dropped. A `None` means the frontend has nothing to offer (no terminal,
/// closed input): the QR code stays the only way.
pub async fn ensure_token_or_paste(
    state: &Arc<StateDb>,
    captcha_solver: Option<Arc<dyn CaptchaSolver>>,
    on_step: impl FnMut(Step),
    pasted: impl Future<Output = Option<String>>,
) -> Result<(), CoreError> {
    match defaults::token_source(state.clone()).token().await {
        Err(AuthError::AllFailed(_)) => {}
        other => return other.map(drop).map_err(CoreError::from),
    }

    let pasted = async {
        match pasted.await {
            Some(raw) => raw,
            None => std::future::pending().await,
        }
    };
    let scanned = scan_qr(captcha_solver, on_step);
    tokio::pin!(scanned, pasted);
    let token = tokio::select! {
        token = &mut scanned => token?,
        raw = &mut pasted => Token::parse(&raw)?,
    };
    state.set_token(&token)?;
    Ok(())
}

/// The QR code login, retried while the codes expire.
async fn scan_qr(
    captcha_solver: Option<Arc<dyn CaptchaSolver>>,
    mut on_step: impl FnMut(Step),
) -> Result<Token, CoreError> {
    let env = DiscordEnv::default();
    let user_agent = UserAgent::default();
    let build = defaults::build_number_source(&env, &user_agent)
        .build_number()
        .await?;
    let properties = ClientProperties::web_linux(build, system::detect_locale(), &user_agent);
    let headers =
        DefaultHeaders::anonymous(&properties, system::detect_timezone(), &env.web_origin);
    let mut http = HttpClient::new(
        env.api_url(),
        headers,
        Arc::new(ReqwestTransport::with_defaults()?),
    );
    if let Some(solver) = captcha_solver {
        http = http.with_captcha_solver(solver);
    }
    let connector = TungsteniteConnector::new(user_agent.to_string(), &env.web_origin);
    let remote_auth = RemoteAuth::new(&connector, &http, env.remote_auth_url());

    let mut attempt = 1;
    let token = loop {
        match remote_auth.login(&mut on_step).await {
            Ok(token) => break token,
            Err(RemoteAuthError::Expired) if attempt < ATTEMPTS => attempt += 1,
            Err(error) => return Err(error.into()),
        }
    };
    Ok(token)
}
