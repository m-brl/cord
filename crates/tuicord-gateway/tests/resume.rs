//! End-to-end against a mock gateway: HELLO → IDENTIFY → READY → op 7 → reconnect
//! to `resume_gateway_url` → RESUME with the latest seq → RESUMED.

use std::sync::Arc;
use std::time::Duration;

use flate2::{Compress, Compression, FlushCompress};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tuicord_gateway::reconnect::ReconnectPolicy;
use tuicord_gateway::{GatewayConfig, GatewayEvent, TungsteniteConnector, spawn};
use tuicord_identity::{CAPABILITIES, ClientProperties, DiscordEnv, UserAgent};
use tuicord_model::Event;

const STEP: Duration = Duration::from_secs(5);

/// One server-side connection, compressing like Discord (shared zlib stream, sync flush).
struct MockConn {
    ws: WebSocketStream<TcpStream>,
    zlib: Compress,
    path: String,
}

impl MockConn {
    #[allow(clippy::result_large_err)] // callback signature is imposed by tungstenite
    async fn accept(listener: &TcpListener) -> Self {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
        let (tcp, _) = timeout(STEP, listener.accept())
            .await
            .expect("client connects")
            .unwrap();
        let mut path = String::new();
        let ws = tokio_tungstenite::accept_hdr_async(tcp, |req: &Request, res: Response| {
            path = req.uri().to_string();
            Ok(res)
        })
        .await
        .unwrap();
        Self {
            ws,
            zlib: Compress::new(Compression::default(), true),
            path,
        }
    }

    async fn send(&mut self, payload: Value) {
        let input = payload.to_string();
        let mut out = Vec::with_capacity(input.len() + 1024);
        let mut rest = input.as_bytes();
        loop {
            let before = self.zlib.total_in();
            self.zlib
                .compress_vec(rest, &mut out, FlushCompress::Sync)
                .unwrap();
            rest = &rest[(self.zlib.total_in() - before) as usize..];
            if rest.is_empty() && out.ends_with(&[0, 0, 0xff, 0xff]) {
                break;
            }
            out.reserve(out.capacity());
        }
        self.ws.send(Message::binary(out)).await.unwrap();
    }

    /// Next client payload, skipping heartbeats.
    async fn recv(&mut self) -> Value {
        loop {
            let msg = timeout(STEP, self.ws.next())
                .await
                .expect("client sends")
                .unwrap()
                .unwrap();
            let Message::Text(text) = msg else { continue };
            let v: Value = serde_json::from_str(&text).unwrap();
            if v["op"] != 1 {
                return v;
            }
        }
    }

    /// Waits for the client to close, returning its close code.
    async fn closed_by_client(&mut self) -> Option<u16> {
        loop {
            match timeout(STEP, self.ws.next()).await.expect("client closes") {
                Some(Ok(Message::Close(frame))) => return frame.map(|f| u16::from(f.code)),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return None,
            }
        }
    }
}

async fn next_dispatch(events: &mut tokio::sync::mpsc::Receiver<GatewayEvent>) -> Event {
    loop {
        match timeout(STEP, events.recv())
            .await
            .expect("event arrives")
            .expect("gateway alive")
        {
            GatewayEvent::Dispatch(e) => return e,
            _ => continue,
        }
    }
}

#[tokio::test]
async fn identifies_then_resumes_after_reconnect_request() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("ws://{}", listener.local_addr().unwrap());

    let env = DiscordEnv {
        gateway: base.clone(),
        ..DiscordEnv::stable()
    };
    let ua = UserAgent::chrome_linux(142);
    let properties = ClientProperties::web_linux(681_625, "en-US", &ua);
    let mut config = GatewayConfig::new(env, "tok.en".to_owned().into(), properties);
    config.reconnect = ReconnectPolicy::new(Duration::from_millis(10), Duration::from_millis(50));

    let connector = Arc::new(TungsteniteConnector::new(
        ua.to_string(),
        "https://discord.com",
    ));
    let mut gateway = spawn(config, connector);

    // First connection: IDENTIFY.
    let mut conn = MockConn::accept(&listener).await;
    assert!(conn.path.contains("encoding=json") && conn.path.contains("compress=zlib-stream"));
    conn.send(json!({"op":10,"d":{"heartbeat_interval":45000}}))
        .await;

    let identify = conn.recv().await;
    assert_eq!(identify["op"], 2);
    let d = &identify["d"];
    assert_eq!(d["token"], "tok.en");
    assert_eq!(d["capabilities"], CAPABILITIES);
    assert_eq!(d["client_state"], json!({"guild_versions":{}}));
    assert_eq!(d["properties"]["client_build_number"], 681_625);
    assert!(d.get("intents").is_none() && d.get("presence").is_none());

    conn.send(json!({"op":0,"s":1,"t":"READY","d":{
        "v":9, "session_id":"sess", "resume_gateway_url": base,
        "user":{"id":"10","username":"me","discriminator":"0"},
        "guilds":[], "private_channels":[], "users":[], "merged_members":[],
        "read_state":{"version":1,"partial":false,"entries":[]}
    }}))
    .await;
    let ready = next_dispatch(&mut gateway.events).await;
    assert!(
        matches!(ready, Event::Ready(ref r) if r.session_id == "sess"),
        "{ready:?}"
    );

    conn.send(json!({"op":0,"s":2,"t":"MESSAGE_CREATE","d":{
        "id":"100","channel_id":"5","content":"hi","timestamp":"2026-01-01T00:00:00Z",
        "author":{"id":"11","username":"you","discriminator":"0"}
    }}))
    .await;
    let message = next_dispatch(&mut gateway.events).await;
    assert!(
        matches!(message, Event::MessageCreate(ref m) if m.content == "hi"),
        "{message:?}"
    );

    // Server asks for a reconnect: the client must close with a non-1000 code.
    conn.send(json!({"op":7,"d":null})).await;
    let code = conn.closed_by_client().await;
    assert_ne!(code, Some(1000), "closing with 1000 would kill the session");

    // Second connection: RESUME with the latest seq.
    let mut conn = MockConn::accept(&listener).await;
    conn.send(json!({"op":10,"d":{"heartbeat_interval":45000}}))
        .await;
    let resume = conn.recv().await;
    assert_eq!(resume["op"], 6);
    assert_eq!(
        resume["d"],
        json!({"token":"tok.en","session_id":"sess","seq":2})
    );

    conn.send(json!({"op":0,"s":3,"t":"RESUMED","d":{}})).await;
    assert!(matches!(
        next_dispatch(&mut gateway.events).await,
        Event::Resumed
    ));

    // Clean shutdown closes with 1000 and ends the task.
    gateway.handle.shutdown().await;
    assert_eq!(conn.closed_by_client().await, Some(1000));
    timeout(STEP, gateway.task).await.unwrap().unwrap().unwrap();
}

#[tokio::test]
async fn authentication_failure_is_fatal() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let env = DiscordEnv {
        gateway: format!("ws://{}", listener.local_addr().unwrap()),
        ..DiscordEnv::stable()
    };
    let ua = UserAgent::chrome_linux(142);
    let config = GatewayConfig::new(
        env,
        "bad".to_owned().into(),
        ClientProperties::web_linux(1, "en-US", &ua),
    );
    let mut gateway = spawn(
        config,
        Arc::new(TungsteniteConnector::new(ua.to_string(), "x")),
    );

    let mut conn = MockConn::accept(&listener).await;
    conn.send(json!({"op":10,"d":{"heartbeat_interval":45000}}))
        .await;
    assert_eq!(conn.recv().await["op"], 2);
    conn.ws
        .close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
            code: 4004.into(),
            reason: "Authentication failed.".into(),
        }))
        .await
        .unwrap();

    let result = timeout(STEP, gateway.task).await.unwrap().unwrap();
    assert!(
        matches!(result, Err(tuicord_gateway::GatewayError::Fatal(4004))),
        "{result:?}"
    );
    while let Ok(Some(event)) = timeout(STEP, gateway.events.recv()).await {
        if let GatewayEvent::Disconnected { action, code } = event {
            assert_eq!(action, tuicord_gateway::CloseAction::Fatal);
            assert_eq!(code, Some(4004));
            return;
        }
    }
    panic!("no Disconnected event");
}
