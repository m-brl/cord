use std::sync::Arc;

use cord_auth::TokenSource;
use cord_behavior::{Behavior, BehaviorChain};
use cord_cache::{Cache, MessageDb};
use cord_gateway::{GatewayConfig, TungsteniteConnector, WsConnector};
use cord_http::{CaptchaSolver, DefaultHeaders, HttpClient, HttpTransport, ReqwestTransport};
use cord_identity::{BuildNumberSource, ClientProperties, DiscordEnv, UserAgent};
use cord_state::StateDb;
use secrecy::SecretString;
use tokio::sync::broadcast;

use crate::{CacheView, Client, ClientEvent, CoreError, defaults, event_pump, system};

/// Configures and connects a [`Client`]. Every collaborator can be replaced; anything not
/// set uses the production default.
#[derive(Debug, Default)]
pub struct ClientBuilder {
    env: Option<DiscordEnv>,
    user_agent: Option<UserAgent>,
    locale: Option<String>,
    timezone: Option<String>,
    token_source: Option<Arc<dyn TokenSource>>,
    build_number: Option<Arc<dyn BuildNumberSource>>,
    ws_connector: Option<Arc<dyn WsConnector>>,
    http_transport: Option<Arc<dyn HttpTransport>>,
    message_capacity: Option<usize>,
    message_db: Option<Arc<MessageDb>>,
    state_db: Option<Arc<StateDb>>,
    event_capacity: Option<usize>,
    behaviors: Vec<Arc<dyn Behavior>>,
    captcha_solver: Option<Arc<dyn CaptchaSolver>>,
}

impl ClientBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn env(mut self, env: DiscordEnv) -> Self {
        self.env = Some(env);
        self
    }

    pub fn user_agent(mut self, user_agent: UserAgent) -> Self {
        self.user_agent = Some(user_agent);
        self
    }

    /// Browser-style locale, e.g. `fr-FR`. Defaults to the system locale.
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = Some(locale.into());
        self
    }

    /// IANA time zone, e.g. `Europe/Paris`. Defaults to the system time zone.
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.timezone = Some(timezone.into());
        self
    }

    pub fn token_source(mut self, source: Arc<dyn TokenSource>) -> Self {
        self.token_source = Some(source);
        self
    }

    pub fn build_number_source(mut self, source: Arc<dyn BuildNumberSource>) -> Self {
        self.build_number = Some(source);
        self
    }

    pub fn ws_connector(mut self, connector: Arc<dyn WsConnector>) -> Self {
        self.ws_connector = Some(connector);
        self
    }

    pub fn http_transport(mut self, transport: Arc<dyn HttpTransport>) -> Self {
        self.http_transport = Some(transport);
        self
    }

    /// Messages kept in memory per channel (default 200).
    pub fn message_capacity(mut self, capacity: usize) -> Self {
        self.message_capacity = Some(capacity);
        self
    }

    /// Where recent messages are kept between sessions (default
    /// `$XDG_CACHE_HOME/cord/cache.db`). [`MessageDb::open_in_memory`] keeps nothing.
    pub fn message_db(mut self, db: Arc<MessageDb>) -> Self {
        self.message_db = Some(db);
        self
    }

    /// The local state (token, starred conversations); default
    /// `$XDG_STATE_HOME/cord/state.db`. [`StateDb::open_in_memory`] keeps nothing.
    pub fn state_db(mut self, db: Arc<StateDb>) -> Self {
        self.state_db = Some(db);
        self
    }

    /// Events buffered per subscriber before it lags (default 1024).
    pub fn event_capacity(mut self, capacity: usize) -> Self {
        self.event_capacity = Some(capacity);
        self
    }

    /// Adds a behavioral module. Outgoing text goes through behaviors in the order they
    /// were added, incoming text in reverse order.
    pub fn behavior(mut self, behavior: Arc<dyn Behavior>) -> Self {
        self.behaviors.push(behavior);
        self
    }

    /// Who solves the captcha challenges Discord answers some requests with (joining a
    /// server, a friend request…); the request is then sent again. Without one, they fail
    /// with [`cord_http::HttpError::CaptchaRequired`].
    pub fn captcha_solver(mut self, solver: Arc<dyn CaptchaSolver>) -> Self {
        self.captcha_solver = Some(solver);
        self
    }

    /// Resolves the token and identity, then starts the gateway and the event pump.
    ///
    /// Returns as soon as the connection task is running; the returned receiver sees
    /// every event from the first one on (including READY). Authentication failures
    /// arrive as [`ClientEvent::Disconnected`] with a fatal action.
    pub async fn connect(self) -> Result<(Client, broadcast::Receiver<ClientEvent>), CoreError> {
        let env = self.env.unwrap_or_default();
        let user_agent = self.user_agent.unwrap_or_default();
        let state = match self.state_db {
            Some(state) => state,
            None => defaults::open_state_db()?,
        };
        let token_source = self
            .token_source
            .unwrap_or_else(|| defaults::token_source(state.clone()));
        let build_number = self
            .build_number
            .unwrap_or_else(|| defaults::build_number_source(&env, &user_agent));

        let token = token_source.token().await?;
        let token = SecretString::from(token.expose().to_owned());
        let build = build_number.build_number().await?;
        let locale = self.locale.unwrap_or_else(system::detect_locale);
        let timezone = self.timezone.unwrap_or_else(system::detect_timezone);
        let properties = ClientProperties::web_linux(build, locale, &user_agent);
        tracing::info!(build, "client identity resolved");

        let http_transport = match self.http_transport {
            Some(transport) => transport,
            None => Arc::new(ReqwestTransport::with_defaults()?),
        };
        let headers = DefaultHeaders::new(token.clone(), &properties, timezone, &env.web_origin);
        let mut http = HttpClient::new(env.api_url(), headers, http_transport);
        if let Some(solver) = self.captcha_solver {
            http = http.with_captcha_solver(solver);
        }

        let connector = self.ws_connector.unwrap_or_else(|| {
            Arc::new(TungsteniteConnector::new(
                user_agent.to_string(),
                &env.web_origin,
            ))
        });
        let gateway = cord_gateway::spawn(GatewayConfig::new(env, token, properties), connector);

        let cache = CacheView::new(match self.message_capacity {
            Some(capacity) => Cache::with_message_capacity(capacity),
            None => Cache::new(),
        });
        let disk = self.message_db.unwrap_or_else(defaults::message_db);
        let behaviors = Arc::new(BehaviorChain::new(self.behaviors));
        let (subscribers, events) = broadcast::channel(self.event_capacity.unwrap_or(1024).max(1));
        let pump = tokio::spawn(event_pump::run(
            gateway.events,
            behaviors.clone(),
            cache.clone(),
            disk.clone(),
            subscribers.clone(),
        ));

        let client = Client {
            http,
            gateway: gateway.handle,
            gateway_task: gateway.task,
            cache,
            disk,
            state,
            behaviors,
            subscribers: subscribers.downgrade(),
            pump,
        };
        Ok((client, events))
    }
}
