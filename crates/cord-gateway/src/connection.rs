//! The gateway connection task: wires transport, inflate, heartbeat, session,
//! reconnect and decoder together. It holds no protocol decisions of its own.

use std::sync::Arc;
use std::time::Duration;

use cord_identity::{CAPABILITIES, ClientProperties, DiscordEnv};
use cord_model::Event;
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::close_code::{self, CLIENT_RECONNECT, CLIENT_SHUTDOWN, CloseAction};
use crate::heartbeat::Heartbeater;
use crate::inflate::{Decompressor, ZlibStream};
use crate::payload::{
    self, ClientState, GatewayPayload, GuildSubscriptionsBulk, Hello, Identify, Outgoing,
    PresenceUpdate, ReadySession, RequestLastMessages, Resume,
};
use crate::reconnect::ReconnectPolicy;
use crate::session::{Handshake, SessionState};
use crate::transport::{WsConnector, WsMessage, WsTransport};
use crate::{GatewayError, Opcode, decoder};

const HELLO_TIMEOUT: Duration = Duration::from_secs(20);

/// Everything needed to open a gateway session.
#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub env: DiscordEnv,
    pub token: SecretString,
    pub properties: ClientProperties,
    pub capabilities: u64,
    pub reconnect: ReconnectPolicy,
    /// Capacity of the event channel (backpressure on the socket when full).
    pub event_buffer: usize,
}

impl GatewayConfig {
    pub fn new(env: DiscordEnv, token: SecretString, properties: ClientProperties) -> Self {
        Self {
            env,
            token,
            properties,
            capabilities: CAPABILITIES,
            reconnect: ReconnectPolicy::default(),
            event_buffer: 1024,
        }
    }
}

/// What the connection reports to its owner.
#[derive(Debug, Clone)]
pub enum GatewayEvent {
    /// HELLO received and handshake sent.
    Connected,
    Dispatch(Event),
    Disconnected {
        action: CloseAction,
        code: Option<u16>,
    },
    Reconnecting {
        attempt: u32,
        delay: Duration,
    },
}

#[derive(Debug)]
enum Command {
    Send(String),
    Shutdown,
}

/// Sends commands to a running connection. Cheap to clone.
#[derive(Debug, Clone)]
pub struct GatewayHandle {
    commands: mpsc::Sender<Command>,
}

impl GatewayHandle {
    /// Sends an arbitrary op. Commands issued while reconnecting are dropped.
    pub async fn send<T: Serialize>(&self, op: Opcode, d: T) -> Result<(), GatewayError> {
        self.commands
            .send(Command::Send(Outgoing::new(op, d).to_json()))
            .await
            .map_err(|_| GatewayError::Protocol("gateway task has stopped"))
    }

    pub async fn subscribe_guilds(
        &self,
        subs: &GuildSubscriptionsBulk,
    ) -> Result<(), GatewayError> {
        self.send(Opcode::GuildSubscriptionsBulk, subs).await
    }

    /// Changes the status of the session (online, idle, do not disturb, invisible).
    pub async fn update_presence(&self, update: &PresenceUpdate) -> Result<(), GatewayError> {
        self.send(Opcode::PresenceUpdate, update).await
    }

    pub async fn request_last_messages(
        &self,
        req: &RequestLastMessages,
    ) -> Result<(), GatewayError> {
        self.send(Opcode::RequestLastMessages, req).await
    }

    /// Closes the session for good. The event channel closes afterwards.
    pub async fn shutdown(&self) {
        let _ = self.commands.send(Command::Shutdown).await;
    }
}

/// A running gateway connection.
#[derive(Debug)]
pub struct Gateway {
    pub handle: GatewayHandle,
    pub events: mpsc::Receiver<GatewayEvent>,
    /// Ends with `Ok` on shutdown, or `Err(Fatal)` when the server refuses the session.
    pub task: JoinHandle<Result<(), GatewayError>>,
}

/// Spawns the connection task on the current tokio runtime.
pub fn spawn(config: GatewayConfig, connector: Arc<dyn WsConnector>) -> Gateway {
    let (event_tx, events) = mpsc::channel(config.event_buffer.max(1));
    let (command_tx, commands) = mpsc::channel(64);
    let driver = Driver {
        reconnect: config.reconnect.clone(),
        config,
        connector,
        events: event_tx,
        commands,
        session: SessionState::new(),
    };
    Gateway {
        handle: GatewayHandle {
            commands: command_tx,
        },
        events,
        task: tokio::spawn(driver.run()),
    }
}

enum Exit {
    Reconnect {
        action: CloseAction,
        code: Option<u16>,
    },
    Shutdown,
}

impl Exit {
    fn resume() -> Self {
        Self::Reconnect {
            action: CloseAction::Resume,
            code: None,
        }
    }
}

enum Incoming {
    Payload(GatewayPayload),
    Closed(Option<u16>),
}

struct Driver {
    config: GatewayConfig,
    connector: Arc<dyn WsConnector>,
    events: mpsc::Sender<GatewayEvent>,
    commands: mpsc::Receiver<Command>,
    session: SessionState,
    reconnect: ReconnectPolicy,
}

impl Driver {
    async fn run(mut self) -> Result<(), GatewayError> {
        loop {
            let (action, code) = match self.connect_once().await {
                Exit::Shutdown => return Ok(()),
                Exit::Reconnect { action, code } => (action, code),
            };
            tracing::info!(?action, ?code, "gateway disconnected");
            if !self.emit(GatewayEvent::Disconnected { action, code }).await {
                return Ok(());
            }
            match action {
                CloseAction::Fatal => return Err(GatewayError::Fatal(code.unwrap_or_default())),
                CloseAction::Reidentify => self.session.invalidate(),
                CloseAction::Resume => {}
            }

            let attempt = self.reconnect.attempt() + 1;
            let delay = self.reconnect.next_delay(fastrand::f64());
            if !self
                .emit(GatewayEvent::Reconnecting { attempt, delay })
                .await
                || self.wait_unless_shutdown(delay).await
            {
                return Ok(());
            }
        }
    }

    /// Runs one WebSocket connection until it ends.
    async fn connect_once(&mut self) -> Exit {
        let url = self.config.env.gateway_url(self.session.resume_url());
        tracing::debug!(%url, "connecting to gateway");
        let mut ws = match self.connector.connect(&url).await {
            Ok(ws) => ws,
            Err(error) => {
                tracing::warn!(%error, "gateway connection failed");
                return Exit::resume();
            }
        };
        let mut inflater = ZlibStream::new();

        let interval = match timeout(HELLO_TIMEOUT, next_payload(ws.as_mut(), &mut inflater)).await
        {
            Ok(Ok(Incoming::Payload(p))) if p.op == Opcode::Hello => {
                match p
                    .d
                    .as_deref()
                    .map(|d| serde_json::from_str::<Hello>(d.get()))
                {
                    Some(Ok(hello)) => Duration::from_millis(hello.heartbeat_interval),
                    _ => return self.abort(ws, "malformed HELLO").await,
                }
            }
            Ok(Ok(Incoming::Closed(code))) => return closed(code),
            Ok(Ok(Incoming::Payload(_))) => return self.abort(ws, "expected HELLO").await,
            Ok(Err(error)) => {
                tracing::warn!(%error, "error before HELLO");
                return Exit::resume();
            }
            Err(_) => return self.abort(ws, "HELLO timed out").await,
        };

        let mut heartbeater = Heartbeater::new(interval, Instant::now(), fastrand::f64());
        if ws.send(self.handshake()).await.is_err() {
            return Exit::resume();
        }
        if !self.emit(GatewayEvent::Connected).await {
            let _ = ws.close(CLIENT_SHUTDOWN).await;
            return Exit::Shutdown;
        }

        loop {
            tokio::select! {
                () = sleep_until(heartbeater.next_beat()) => {
                    if heartbeater.on_scheduled_beat(Instant::now()).is_err() {
                        return self.abort(ws, "heartbeat not acknowledged (zombie connection)").await;
                    }
                    if ws.send(payload::heartbeat(self.session.seq())).await.is_err() {
                        return Exit::resume();
                    }
                }
                incoming = next_payload(ws.as_mut(), &mut inflater) => match incoming {
                    Ok(Incoming::Payload(p)) => {
                        if let Some(exit) = self.handle(p, ws.as_mut(), &mut heartbeater).await {
                            return exit;
                        }
                    }
                    Ok(Incoming::Closed(code)) => return closed(code),
                    Err(error) => {
                        tracing::warn!(%error, "gateway receive error");
                        return Exit::resume();
                    }
                },
                command = self.commands.recv() => match command {
                    Some(Command::Send(json)) => {
                        if ws.send(json).await.is_err() {
                            return Exit::resume();
                        }
                    }
                    Some(Command::Shutdown) | None => {
                        let _ = ws.close(CLIENT_SHUTDOWN).await;
                        return Exit::Shutdown;
                    }
                },
            }
        }
    }

    /// Reacts to one payload. Returns `Some` when the connection must end.
    async fn handle(
        &mut self,
        p: GatewayPayload,
        ws: &mut dyn WsTransport,
        heartbeater: &mut Heartbeater,
    ) -> Option<Exit> {
        match p.op {
            Opcode::Dispatch => {
                if let Some(seq) = p.s {
                    self.session.on_sequence(seq);
                }
                let (Some(name), Some(d)) = (p.t, p.d) else {
                    return None;
                };
                match name.as_str() {
                    "READY" => {
                        match serde_json::from_str::<ReadySession>(d.get()) {
                            Ok(r) => self.session.on_ready(r.session_id, r.resume_gateway_url),
                            Err(error) => tracing::error!(%error, "READY without a usable session"),
                        }
                        self.reconnect.reset();
                    }
                    "RESUMED" => self.reconnect.reset(),
                    _ => {}
                }
                if !self
                    .emit(GatewayEvent::Dispatch(decoder::decode(&name, d)))
                    .await
                {
                    let _ = ws.close(CLIENT_SHUTDOWN).await;
                    return Some(Exit::Shutdown);
                }
            }
            Opcode::Heartbeat => {
                heartbeater.on_requested_beat(Instant::now());
                if ws
                    .send(payload::heartbeat(self.session.seq()))
                    .await
                    .is_err()
                {
                    return Some(Exit::resume());
                }
            }
            Opcode::HeartbeatAck => heartbeater.on_ack(Instant::now()),
            Opcode::Reconnect => {
                tracing::info!("gateway requested a reconnect");
                let _ = ws.close(CLIENT_RECONNECT).await;
                return Some(Exit::resume());
            }
            Opcode::InvalidSession => {
                let resumable = p.d.is_some_and(|d| d.get().trim() == "true");
                tracing::info!(resumable, "session invalidated");
                let _ = ws.close(CLIENT_RECONNECT).await;
                // Discord asks clients to wait 1–5 s before identifying again.
                sleep(Duration::from_millis(1000 + fastrand::u64(..4000))).await;
                let action = if resumable {
                    CloseAction::Resume
                } else {
                    CloseAction::Reidentify
                };
                return Some(Exit::Reconnect { action, code: None });
            }
            other => tracing::trace!(?other, "ignored gateway op"),
        }
        None
    }

    fn handshake(&self) -> String {
        let token = self.config.token.expose_secret();
        match self.session.next_handshake() {
            Handshake::Identify => {
                tracing::debug!("sending IDENTIFY");
                Outgoing::new(
                    Opcode::Identify,
                    Identify {
                        token,
                        capabilities: self.config.capabilities,
                        properties: &self.config.properties,
                        client_state: ClientState::default(),
                    },
                )
                .to_json()
            }
            Handshake::Resume { session_id, seq } => {
                tracing::debug!(seq, "sending RESUME");
                Outgoing::new(
                    Opcode::Resume,
                    Resume {
                        token,
                        session_id: &session_id,
                        seq,
                    },
                )
                .to_json()
            }
        }
    }

    async fn abort(&self, mut ws: Box<dyn WsTransport>, reason: &str) -> Exit {
        tracing::warn!(reason, "dropping gateway connection");
        let _ = ws.close(CLIENT_RECONNECT).await;
        Exit::resume()
    }

    /// Returns `false` when nobody listens anymore.
    async fn emit(&self, event: GatewayEvent) -> bool {
        self.events.send(event).await.is_ok()
    }

    /// Sleeps for `delay`; returns `true` if a shutdown was requested meanwhile.
    async fn wait_unless_shutdown(&mut self, delay: Duration) -> bool {
        let deadline = sleep(delay);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                () = &mut deadline => return false,
                command = self.commands.recv() => match command {
                    Some(Command::Send(_)) => tracing::warn!("dropping gateway command sent while disconnected"),
                    Some(Command::Shutdown) | None => return true,
                },
            }
        }
    }
}

fn closed(code: Option<u16>) -> Exit {
    Exit::Reconnect {
        action: code.map_or(CloseAction::Resume, close_code::action),
        code,
    }
}

/// Reads frames until a full payload (or a close) is available. Cancel-safe: partial
/// compressed data stays in `inflater`.
async fn next_payload(
    ws: &mut dyn WsTransport,
    inflater: &mut dyn Decompressor,
) -> Result<Incoming, GatewayError> {
    loop {
        let text = match ws.recv().await {
            None => return Ok(Incoming::Closed(None)),
            Some(Err(e)) => return Err(e),
            Some(Ok(WsMessage::Close(code))) => return Ok(Incoming::Closed(code)),
            Some(Ok(WsMessage::Text(text))) => text,
            Some(Ok(WsMessage::Binary(bytes))) => match inflater.push(&bytes)? {
                Some(text) => text,
                None => continue,
            },
        };
        return Ok(Incoming::Payload(serde_json::from_str(&text)?));
    }
}
