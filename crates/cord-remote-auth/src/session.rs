//! One login attempt: the handshake, the wait for the scan and the token exchange.

use std::time::Duration;

use cord_auth::Token;
use cord_gateway::{WsConnector, WsMessage, WsTransport};
use cord_http::HttpClient;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep_until};

use crate::crypto::KeyPair;
use crate::protocol::{Incoming, Outgoing, parse_user_record};
use crate::{RemoteAuthError, Step};

/// Used until `hello` says otherwise.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Where the QR code leads (the mobile app opens it).
const SCAN_URL: &str = "https://discord.com/ra";

#[derive(Debug)]
pub struct RemoteAuth<'a> {
    connector: &'a dyn WsConnector,
    /// Anonymous: there is no token yet.
    http: &'a HttpClient,
    gateway_url: String,
}

impl<'a> RemoteAuth<'a> {
    pub fn new(
        connector: &'a dyn WsConnector,
        http: &'a HttpClient,
        gateway_url: impl Into<String>,
    ) -> Self {
        Self {
            connector,
            http,
            gateway_url: gateway_url.into(),
        }
    }

    /// Runs one attempt until the token is in hand. `on_step` is told what to show.
    pub async fn login(&self, mut on_step: impl FnMut(Step)) -> Result<Token, RemoteAuthError> {
        let keys = tokio::task::spawn_blocking(KeyPair::generate)
            .await
            .map_err(|e| RemoteAuthError::Task(e.to_string()))??;
        let mut ws = self.connector.connect(&self.gateway_url).await?;
        let result = self.run(ws.as_mut(), &keys, &mut on_step).await;
        // Best effort: the outcome is already known.
        let _ = ws.close(1000).await;
        result
    }

    async fn run(
        &self,
        ws: &mut dyn WsTransport,
        keys: &KeyPair,
        on_step: &mut impl FnMut(Step),
    ) -> Result<Token, RemoteAuthError> {
        send(
            ws,
            &Outgoing::Init {
                encoded_public_key: &keys.encoded_public_key(),
            },
        )
        .await?;

        let mut deadline = Instant::now() + DEFAULT_TIMEOUT;
        // Heartbeats start with `hello`; until then this never fires.
        let mut heartbeat = interval_at(
            Instant::now() + Duration::from_secs(86_400),
            Duration::from_secs(86_400),
        );
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut acked = true;

        loop {
            let message = tokio::select! {
                message = ws.recv() => message,
                _ = heartbeat.tick() => {
                    if !acked {
                        return Err(RemoteAuthError::Closed);
                    }
                    acked = false;
                    send(ws, &Outgoing::Heartbeat).await?;
                    continue;
                }
                () = sleep_until(deadline) => return Err(RemoteAuthError::Expired),
            };
            let text = match message {
                Some(Ok(WsMessage::Text(text))) => text,
                Some(Ok(WsMessage::Binary(_))) => continue,
                Some(Ok(WsMessage::Close(_))) | None => return Err(RemoteAuthError::Closed),
                Some(Err(error)) => return Err(error.into()),
            };
            let incoming: Incoming = serde_json::from_str(&text)
                .map_err(|_| RemoteAuthError::Protocol("unreadable message"))?;
            match incoming {
                Incoming::Hello {
                    heartbeat_interval,
                    timeout_ms,
                } => {
                    deadline = Instant::now() + Duration::from_millis(timeout_ms);
                    let every = Duration::from_millis(heartbeat_interval.max(1));
                    heartbeat = interval_at(Instant::now() + every / 2, every);
                    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
                }
                Incoming::NonceProof { encrypted_nonce } => {
                    let nonce = keys.nonce_proof(&encrypted_nonce)?;
                    send(ws, &Outgoing::NonceProof { nonce: &nonce }).await?;
                }
                Incoming::PendingRemoteInit { fingerprint } => {
                    if fingerprint != keys.fingerprint() {
                        return Err(RemoteAuthError::Protocol("the fingerprint is not ours"));
                    }
                    on_step(Step::Qr {
                        url: format!("{SCAN_URL}/{fingerprint}"),
                    });
                }
                Incoming::PendingTicket {
                    encrypted_user_payload,
                } => {
                    let record = keys.decrypt_text(&encrypted_user_payload)?;
                    let user = parse_user_record(&record)
                        .ok_or(RemoteAuthError::Protocol("unreadable user record"))?;
                    on_step(Step::Scanned { user });
                }
                Incoming::PendingLogin { ticket } => {
                    let ticket =
                        ticket.ok_or(RemoteAuthError::Protocol("login without a ticket"))?;
                    let encrypted = self.http.remote_auth_login(&ticket).await?;
                    return Ok(Token::parse(&keys.decrypt_text(&encrypted)?)?);
                }
                Incoming::Cancel => return Err(RemoteAuthError::Cancelled),
                Incoming::HeartbeatAck => acked = true,
                Incoming::Unknown => tracing::debug!("ignoring an unknown remote auth message"),
            }
        }
    }
}

async fn send(ws: &mut dyn WsTransport, message: &Outgoing<'_>) -> Result<(), RemoteAuthError> {
    let text = serde_json::to_string(message)
        .map_err(|_| RemoteAuthError::Protocol("unwritable message"))?;
    Ok(ws.send(text).await?)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use cord_gateway::GatewayError;
    use cord_http::{DefaultHeaders, HttpError, HttpRequest, HttpResponse, HttpTransport};
    use cord_identity::{ClientProperties, UserAgent};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use tokio::sync::mpsc;

    use super::*;
    use crate::crypto::encrypt_for;

    /// What the fake Discord does once the client has introduced itself.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Script {
        /// Scanned and confirmed.
        Confirm,
        /// Scanned, then refused on the phone.
        Cancel,
        /// Discord never answers: no `hello`, nothing after `init`.
        Silent,
    }

    #[derive(Debug)]
    struct FakeConnector {
        script: Script,
        public_key: Arc<Mutex<Option<String>>>,
    }

    struct FakeSocket {
        script: Script,
        public_key: Arc<Mutex<Option<String>>>,
        replies: mpsc::UnboundedSender<String>,
        inbox: mpsc::UnboundedReceiver<String>,
    }

    #[async_trait]
    impl WsConnector for FakeConnector {
        async fn connect(&self, url: &str) -> Result<Box<dyn WsTransport>, GatewayError> {
            assert_eq!(url, "wss://remote-auth.test/?v=2");
            let (replies, inbox) = mpsc::unbounded_channel();
            if self.script != Script::Silent {
                let hello = json!({"op":"hello","heartbeat_interval":60000,"timeout_ms":120000});
                replies.send(hello.to_string()).unwrap();
            }
            Ok(Box::new(FakeSocket {
                script: self.script,
                public_key: self.public_key.clone(),
                replies,
                inbox,
            }))
        }
    }

    #[async_trait]
    impl WsTransport for FakeSocket {
        async fn send(&mut self, text: String) -> Result<(), GatewayError> {
            if self.script == Script::Silent {
                return Ok(());
            }
            let message: Value = serde_json::from_str(&text).unwrap();
            let reply = |value: Value| self.replies.send(value.to_string()).unwrap();
            match message["op"].as_str().unwrap() {
                "init" => {
                    let key = message["encoded_public_key"].as_str().unwrap().to_owned();
                    reply(json!({
                        "op": "nonce_proof",
                        "encrypted_nonce": encrypt_for(&key, b"nonce-bytes"),
                    }));
                    *self.public_key.lock().unwrap() = Some(key);
                }
                "nonce_proof" => {
                    assert_eq!(message["nonce"], URL_SAFE_NO_PAD.encode(b"nonce-bytes"));
                    let key = self.public_key.lock().unwrap().clone().unwrap();
                    let der = STANDARD.decode(&key).unwrap();
                    reply(json!({
                        "op": "pending_remote_init",
                        "fingerprint": URL_SAFE_NO_PAD.encode(Sha256::digest(der)),
                    }));
                    reply(json!({
                        "op": "pending_ticket",
                        "encrypted_user_payload": encrypt_for(&key, b"1:0:abc:alice"),
                    }));
                    reply(match self.script {
                        Script::Cancel => json!({"op": "cancel"}),
                        _ => json!({"op": "pending_login", "ticket": "the-ticket"}),
                    });
                }
                other => panic!("unexpected {other}"),
            }
            Ok(())
        }

        async fn recv(&mut self) -> Option<Result<WsMessage, GatewayError>> {
            self.inbox
                .recv()
                .await
                .map(|text| Ok(WsMessage::Text(text)))
        }

        async fn close(&mut self, _: u16) -> Result<(), GatewayError> {
            Ok(())
        }
    }

    /// The REST side: trades the ticket for the token, encrypted for the client's key.
    #[derive(Debug)]
    struct FakeApi {
        public_key: Arc<Mutex<Option<String>>>,
    }

    #[async_trait]
    impl HttpTransport for FakeApi {
        async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
            assert_eq!(
                request.url,
                "https://api.test/v9/users/@me/remote-auth/login"
            );
            assert_eq!(
                request.body.as_deref(),
                Some(br#"{"ticket":"the-ticket"}"#.as_slice())
            );
            assert!(
                request
                    .headers
                    .iter()
                    .all(|(name, _)| name != "Authorization"),
                "there is no token yet"
            );
            let key = self.public_key.lock().unwrap().clone().unwrap();
            let body = json!({"encrypted_token": encrypt_for(&key, b"the.secret.token")});
            Ok(HttpResponse {
                status: 200,
                headers: HashMap::new(),
                body: body.to_string().into_bytes(),
            })
        }
    }

    async fn attempt(script: Script) -> (Result<Token, RemoteAuthError>, Vec<Step>) {
        let public_key = Arc::new(Mutex::new(None));
        let connector = FakeConnector {
            script,
            public_key: public_key.clone(),
        };
        let user_agent = UserAgent::chrome_linux(142);
        let properties = ClientProperties::web_linux(1, "en-US", &user_agent);
        let headers = DefaultHeaders::anonymous(&properties, "Europe/Paris", "https://discord.com");
        let http = HttpClient::new(
            "https://api.test/v9",
            headers,
            Arc::new(FakeApi { public_key }),
        );
        let mut steps = Vec::new();
        let result = RemoteAuth::new(&connector, &http, "wss://remote-auth.test/?v=2")
            .login(|step| steps.push(step))
            .await;
        (result, steps)
    }

    #[tokio::test]
    async fn logs_in_once_the_code_is_scanned_and_confirmed() {
        let (result, steps) = attempt(Script::Confirm).await;
        assert_eq!(result.unwrap().expose(), "the.secret.token");
        assert!(
            matches!(&steps[0], Step::Qr { url } if url.starts_with("https://discord.com/ra/"))
        );
        assert_eq!(
            steps[1],
            Step::Scanned {
                user: "alice".to_owned()
            }
        );
    }

    #[tokio::test]
    async fn stops_when_refused_on_the_phone() {
        let (result, steps) = attempt(Script::Cancel).await;
        assert!(matches!(result, Err(RemoteAuthError::Cancelled)));
        assert_eq!(steps.len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_nobody_scans() {
        let (result, steps) = attempt(Script::Silent).await;
        assert!(matches!(result, Err(RemoteAuthError::Expired)));
        assert!(steps.is_empty());
    }
}
