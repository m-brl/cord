//! First login: when there is no token yet, get one by scanning a QR code.

use std::sync::Arc;

use cord_auth::AuthError;
use cord_gateway::TungsteniteConnector;
use cord_http::{DefaultHeaders, HttpClient, ReqwestTransport};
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
pub async fn ensure_token(
    state: &Arc<StateDb>,
    mut on_step: impl FnMut(Step),
) -> Result<(), CoreError> {
    match defaults::token_source(state.clone()).token().await {
        Err(AuthError::AllFailed(_)) => {}
        other => return other.map(drop).map_err(CoreError::from),
    }

    let env = DiscordEnv::default();
    let user_agent = UserAgent::default();
    let build = defaults::build_number_source(&env, &user_agent)
        .build_number()
        .await?;
    let properties = ClientProperties::web_linux(build, system::detect_locale(), &user_agent);
    let headers =
        DefaultHeaders::anonymous(&properties, system::detect_timezone(), &env.web_origin);
    let http = HttpClient::new(
        env.api_url(),
        headers,
        Arc::new(ReqwestTransport::with_defaults()?),
    );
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
    state.set_token(&token)?;
    Ok(())
}
