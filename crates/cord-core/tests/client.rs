//! End-to-end wiring of the core with in-memory gateway and REST transports.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cord_core::auth::{AuthError, Token, TokenSource};
use cord_core::behavior::{Behavior, BehaviorError, IncomingText, OutgoingText, SendTarget};
use cord_core::cache::MessageDb;
use cord_core::gateway::{GatewayError, WsConnector, WsMessage, WsTransport};
use cord_core::http::{HttpError, HttpRequest, HttpResponse, HttpTransport};
use cord_core::identity::StaticBuildNumber;
use cord_core::model::{ChannelType, Event, Snowflake};
use cord_core::{ClientBuilder, ClientEvent, CoreError};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

const TOKEN: &str = "test.token.value";

#[derive(Debug)]
struct FixedToken;

#[async_trait]
impl TokenSource for FixedToken {
    async fn token(&self) -> Result<Token, AuthError> {
        Token::parse(TOKEN)
    }
}

/// Server side of one in-memory WebSocket.
struct ServerSide {
    to_client: mpsc::UnboundedSender<WsMessage>,
    from_client: mpsc::UnboundedReceiver<String>,
}

impl ServerSide {
    fn send(&self, payload: Value) {
        self.to_client
            .send(WsMessage::Text(payload.to_string()))
            .unwrap();
    }

    async fn recv(&mut self) -> Value {
        let text = timeout(Duration::from_secs(5), self.from_client.recv())
            .await
            .expect("client payload in time")
            .expect("connection open");
        serde_json::from_str(&text).unwrap()
    }
}

struct ClientSide {
    from_server: mpsc::UnboundedReceiver<WsMessage>,
    to_server: mpsc::UnboundedSender<String>,
}

#[async_trait]
impl WsTransport for ClientSide {
    async fn send(&mut self, text: String) -> Result<(), GatewayError> {
        self.to_server
            .send(text)
            .map_err(|_| GatewayError::WebSocket("server gone".into()))
    }

    async fn recv(&mut self) -> Option<Result<WsMessage, GatewayError>> {
        self.from_server.recv().await.map(Ok)
    }

    async fn close(&mut self, _code: u16) -> Result<(), GatewayError> {
        self.from_server.close();
        Ok(())
    }
}

/// Hands each new connection's server side to the test.
#[derive(Debug)]
struct MemoryConnector {
    accepted: mpsc::UnboundedSender<ServerSide>,
}

#[async_trait]
impl WsConnector for MemoryConnector {
    async fn connect(&self, _url: &str) -> Result<Box<dyn WsTransport>, GatewayError> {
        let (to_client, from_server) = mpsc::unbounded_channel();
        let (to_server, from_client) = mpsc::unbounded_channel();
        self.accepted
            .send(ServerSide {
                to_client,
                from_client,
            })
            .map_err(|_| GatewayError::WebSocket("test over".into()))?;
        Ok(Box::new(ClientSide {
            from_server,
            to_server,
        }))
    }
}

/// Answers every request with the same JSON body and records requests.
#[derive(Debug)]
struct RecordingHttp {
    body: Value,
    requests: Mutex<Vec<HttpRequest>>,
}

#[async_trait]
impl HttpTransport for RecordingHttp {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.requests.lock().unwrap().push(request);
        Ok(HttpResponse {
            status: 200,
            headers: HashMap::new(),
            body: self.body.to_string().into_bytes(),
        })
    }
}

/// A reversible transform standing in for encryption.
#[derive(Debug)]
struct Rot13;

fn rot13(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

#[async_trait]
impl Behavior for Rot13 {
    fn name(&self) -> &str {
        "rot13"
    }

    async fn outgoing(&self, text: OutgoingText<'_>) -> Result<(), BehaviorError> {
        *text.content = rot13(text.content);
        Ok(())
    }

    async fn incoming(&self, text: IncomingText<'_>) -> Result<(), BehaviorError> {
        *text.content = rot13(text.content);
        Ok(())
    }
}

async fn next_event(events: &mut broadcast::Receiver<ClientEvent>) -> ClientEvent {
    timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("event in time")
        .expect("open")
}

#[tokio::test]
async fn connects_fills_cache_and_sends_messages() {
    let (accepted_tx, mut accepted) = mpsc::unbounded_channel();
    let http = Arc::new(RecordingHttp {
        body: json!({
            "id": "500", "channel_id": "11", "content": "hello",
            "author": {"id": "1", "username": "me"}, "timestamp": "2026-01-01T00:00:00+00:00"
        }),
        requests: Mutex::new(Vec::new()),
    });

    let (client, mut events) = ClientBuilder::new()
        .state_db(std::sync::Arc::new(
            cord_core::state::StateDb::open_in_memory().unwrap(),
        ))
        .token_source(Arc::new(FixedToken))
        .message_db(Arc::new(MessageDb::open_in_memory().unwrap()))
        .build_number_source(Arc::new(StaticBuildNumber(4242)))
        .locale("fr-FR")
        .timezone("Europe/Paris")
        .ws_connector(Arc::new(MemoryConnector {
            accepted: accepted_tx,
        }))
        .http_transport(http.clone())
        .connect()
        .await
        .unwrap();

    let mut server = timeout(Duration::from_secs(5), accepted.recv())
        .await
        .unwrap()
        .unwrap();
    server.send(json!({"op": 10, "d": {"heartbeat_interval": 45000}}));

    let identify = server.recv().await;
    assert_eq!(identify["op"], 2);
    assert_eq!(identify["d"]["token"], TOKEN);
    assert_eq!(identify["d"]["properties"]["client_build_number"], 4242);
    assert_eq!(identify["d"]["properties"]["system_locale"], "fr-FR");

    server.send(json!({"op": 0, "s": 1, "t": "READY", "d": {
        "v": 9, "user": {"id": "1", "username": "me"}, "session_id": "sess",
        "guilds": [{"id": "10", "properties": {"name": "Guild"},
                    "channels": [{"id": "11", "type": 0, "name": "general"}]}]
    }}));

    assert!(matches!(
        next_event(&mut events).await,
        ClientEvent::Connected
    ));
    let ClientEvent::Dispatch(ready) = next_event(&mut events).await else {
        panic!("expected READY");
    };
    assert!(matches!(*ready, Event::Ready(_)));
    assert!(matches!(
        next_event(&mut events).await,
        ClientEvent::MessagesRestored
    ));
    {
        let cache = client.cache().read();
        assert_eq!(cache.guilds().get(Snowflake(10)).unwrap().name, "Guild");
        assert_eq!(cache.users().current_user_id(), Some(Snowflake(1)));
    }

    let sent = client.send_message(Snowflake(11), "hello").await.unwrap();
    assert_eq!(sent.id, Snowflake(500));
    assert!(
        client
            .cache()
            .read()
            .messages()
            .get(Snowflake(11), Snowflake(500))
            .is_some()
    );
    {
        let requests = http.requests.lock().unwrap();
        let request = &requests[0];
        assert_eq!(
            request.url,
            "https://discord.com/api/v9/channels/11/messages"
        );
        let headers: HashMap<_, _> = request.headers.iter().cloned().collect();
        assert_eq!(headers["Authorization"], TOKEN);
        assert_eq!(headers["X-Discord-Timezone"], "Europe/Paris");
        assert_eq!(headers["X-Discord-Locale"], "fr-FR");
    }

    let with_file = client
        .send_message_with_files(
            Snowflake(11),
            "",
            vec![cord_core::http::Upload {
                filename: "a.txt".to_owned(),
                data: b"x".to_vec(),
            }],
        )
        .await
        .unwrap();
    assert_eq!(with_file.id, Snowflake(500));
    {
        let requests = http.requests.lock().unwrap();
        let headers: HashMap<_, _> = requests[1].headers.iter().cloned().collect();
        assert!(headers["Content-Type"].starts_with("multipart/form-data; boundary="));
    }

    client
        .send_reply(Snowflake(11), Snowflake(77), "answer", Vec::new())
        .await
        .unwrap();
    {
        let requests = http.requests.lock().unwrap();
        let body: Value = serde_json::from_slice(requests[2].body.as_ref().unwrap()).unwrap();
        assert_eq!(body["content"], "answer");
        assert_eq!(
            body["message_reference"],
            json!({"message_id": "77", "channel_id": "11", "guild_id": "10"})
        );
    }

    client
        .subscribe_guild(Snowflake(10), &[Snowflake(11)])
        .await
        .unwrap();
    let subscribe = server.recv().await;
    assert_eq!(subscribe["op"], 37);
    assert_eq!(
        subscribe["d"]["subscriptions"]["10"]["channels"]["11"],
        json!([[0, 99]])
    );

    client.shutdown().await.unwrap();
    assert!(matches!(
        timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap(),
        Err(broadcast::error::RecvError::Closed)
    ));
}

#[tokio::test]
async fn behaviors_transform_outgoing_and_incoming_text() {
    let (accepted_tx, mut accepted) = mpsc::unbounded_channel();
    // The server stores and echoes what it received: the transformed text.
    let http = Arc::new(RecordingHttp {
        body: json!({
            "id": "500", "channel_id": "11", "content": "uryyb",
            "author": {"id": "1", "username": "me"}, "timestamp": "2026-01-01T00:00:00+00:00"
        }),
        requests: Mutex::new(Vec::new()),
    });

    let disk = Arc::new(MessageDb::open_in_memory().unwrap());
    let (client, mut events) = ClientBuilder::new()
        .state_db(std::sync::Arc::new(
            cord_core::state::StateDb::open_in_memory().unwrap(),
        ))
        .token_source(Arc::new(FixedToken))
        .message_db(disk.clone())
        .build_number_source(Arc::new(StaticBuildNumber(4242)))
        .ws_connector(Arc::new(MemoryConnector {
            accepted: accepted_tx,
        }))
        .http_transport(http.clone())
        .behavior(Arc::new(Rot13))
        .connect()
        .await
        .unwrap();

    let sent = client.send_message(Snowflake(11), "hello").await.unwrap();
    assert_eq!(sent.content, "hello", "the echo is decoded for the caller");
    {
        let requests = http.requests.lock().unwrap();
        let body: Value = serde_json::from_slice(requests[0].body.as_ref().unwrap()).unwrap();
        assert_eq!(
            body["content"], "uryyb",
            "Discord only sees the encoded text"
        );
    }

    let mut server = timeout(Duration::from_secs(5), accepted.recv())
        .await
        .unwrap()
        .unwrap();
    server.send(json!({"op": 10, "d": {"heartbeat_interval": 45000}}));
    assert_eq!(server.recv().await["op"], 2);
    server.send(json!({"op": 0, "s": 1, "t": "MESSAGE_CREATE", "d": {
        "id": "600", "channel_id": "11", "content": "jbeyq",
        "author": {"id": "2", "username": "friend"}, "timestamp": "2026-01-01T00:00:00+00:00"
    }}));

    assert!(matches!(
        next_event(&mut events).await,
        ClientEvent::Connected
    ));
    let ClientEvent::Dispatch(event) = next_event(&mut events).await else {
        panic!("expected MESSAGE_CREATE");
    };
    let Event::MessageCreate(message) = &*event else {
        panic!("expected MESSAGE_CREATE");
    };
    assert_eq!(message.content, "world");
    assert_eq!(
        client
            .cache()
            .read()
            .messages()
            .get(Snowflake(11), Snowflake(600))
            .unwrap()
            .content,
        "world"
    );

    // The disk only ever holds what Discord sent: behaviors run after it.
    let stored = disk.latest(Snowflake(11), 10).unwrap();
    assert_eq!(stored[0].content, "jbeyq");
    // Opening the conversation decodes what was stored.
    let opened = client.open_channel(Snowflake(11)).await;
    assert_eq!(opened[0].content, "world");

    client.shutdown().await.unwrap();
}

/// Records where each outgoing message was going.
#[derive(Debug, Default)]
struct RecordTargets(Mutex<Vec<SendTarget>>);

#[async_trait]
impl Behavior for RecordTargets {
    fn name(&self) -> &str {
        "record"
    }

    async fn outgoing(&self, text: OutgoingText<'_>) -> Result<(), BehaviorError> {
        self.0.lock().unwrap().push(text.target.clone());
        Ok(())
    }
}

#[tokio::test]
async fn behaviors_see_dm_recipients_and_author() {
    let (accepted_tx, mut accepted) = mpsc::unbounded_channel();
    let http = Arc::new(RecordingHttp {
        body: json!({
            "id": "500", "channel_id": "20", "content": "hi",
            "author": {"id": "1", "username": "me"}, "timestamp": "2026-01-01T00:00:00+00:00"
        }),
        requests: Mutex::new(Vec::new()),
    });
    let recorder = Arc::new(RecordTargets::default());

    let (client, mut events) = ClientBuilder::new()
        .state_db(std::sync::Arc::new(
            cord_core::state::StateDb::open_in_memory().unwrap(),
        ))
        .token_source(Arc::new(FixedToken))
        .message_db(Arc::new(MessageDb::open_in_memory().unwrap()))
        .build_number_source(Arc::new(StaticBuildNumber(4242)))
        .ws_connector(Arc::new(MemoryConnector {
            accepted: accepted_tx,
        }))
        .http_transport(http)
        .behavior(recorder.clone())
        .connect()
        .await
        .unwrap();

    let mut server = timeout(Duration::from_secs(5), accepted.recv())
        .await
        .unwrap()
        .unwrap();
    server.send(json!({"op": 10, "d": {"heartbeat_interval": 45000}}));
    assert_eq!(server.recv().await["op"], 2);
    server.send(json!({"op": 0, "s": 1, "t": "READY", "d": {
        "v": 9, "user": {"id": "1", "username": "me"}, "session_id": "sess",
        "guilds": [{"id": "10", "properties": {"name": "Guild"},
                    "channels": [{"id": "11", "type": 0, "name": "general"}]}],
        "private_channels": [{"id": "20", "type": 1, "recipient_ids": ["2"]}],
        "users": [{"id": "2", "username": "friend"}]
    }}));
    assert!(matches!(
        next_event(&mut events).await,
        ClientEvent::Connected
    ));
    assert!(matches!(
        next_event(&mut events).await,
        ClientEvent::Dispatch(_)
    ));

    client.send_message(Snowflake(20), "hi").await.unwrap();
    client.send_message(Snowflake(11), "hi").await.unwrap();
    let targets = recorder.0.lock().unwrap().clone();
    assert_eq!(
        targets,
        vec![
            SendTarget {
                channel_id: Snowflake(20),
                kind: Some(ChannelType::Dm),
                author_id: Some(Snowflake(1)),
                recipients: vec![Snowflake(2)],
            },
            SendTarget {
                channel_id: Snowflake(11),
                kind: Some(ChannelType::GuildText),
                author_id: Some(Snowflake(1)),
                recipients: vec![],
            },
        ]
    );

    client.shutdown().await.unwrap();
}

#[tokio::test]
async fn joins_through_an_invite_and_creates_guilds() {
    let (accepted_tx, mut accepted) = mpsc::unbounded_channel();
    // One body for every request: an invite, which is also a guild (`id`, `name`).
    let http = Arc::new(RecordingHttp {
        body: json!({
            "id": "20", "name": "My server",
            "code": "abc",
            "guild": {"id": "10", "name": "Rust"},
            "channel": {"id": "11", "type": 0, "name": "general"}
        }),
        requests: Mutex::new(Vec::new()),
    });
    let (client, mut events) = ClientBuilder::new()
        .state_db(Arc::new(
            cord_core::state::StateDb::open_in_memory().unwrap(),
        ))
        .token_source(Arc::new(FixedToken))
        .message_db(Arc::new(MessageDb::open_in_memory().unwrap()))
        .build_number_source(Arc::new(StaticBuildNumber(4242)))
        .ws_connector(Arc::new(MemoryConnector {
            accepted: accepted_tx,
        }))
        .http_transport(http.clone())
        .connect()
        .await
        .unwrap();

    let mut server = timeout(Duration::from_secs(5), accepted.recv())
        .await
        .unwrap()
        .unwrap();
    server.send(json!({"op": 10, "d": {"heartbeat_interval": 45000}}));
    assert_eq!(server.recv().await["op"], 2);
    server.send(json!({"op": 0, "s": 1, "t": "READY", "d": {
        "v": 9, "user": {"id": "1", "username": "me"}, "session_id": "sess"
    }}));
    while !matches!(next_event(&mut events).await, ClientEvent::Dispatch(_)) {}

    let joined = client
        .join_guild("https://discord.gg/abc?event=5")
        .await
        .unwrap();
    assert_eq!(joined.target_name(), "Rust");
    {
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests.len(), 2, "resolved, then accepted");
        assert!(
            requests[0]
                .url
                .starts_with("https://discord.com/api/v9/invites/abc?")
        );
        let accept = &requests[1];
        assert_eq!(accept.url, "https://discord.com/api/v9/invites/abc");
        let body: Value = serde_json::from_slice(accept.body.as_ref().unwrap()).unwrap();
        assert_eq!(body, json!({"session_id": "sess"}));
        let headers: HashMap<_, _> = accept.headers.iter().cloned().collect();
        assert_eq!(
            headers["X-Context-Properties"],
            cord_core::identity::context_properties::join_guild(Some(10), Some((11, 0)))
        );
    }

    for refused in ["", "a b", "https://discord.gg/"] {
        assert!(matches!(
            client.join_guild(refused).await,
            Err(CoreError::InvalidInput(_))
        ));
    }
    for refused in ["", " x ", &"x".repeat(101)] {
        assert!(matches!(
            client.create_guild(refused).await,
            Err(CoreError::InvalidInput(_))
        ));
    }
    assert_eq!(http.requests.lock().unwrap().len(), 2, "nothing sent");

    let created = client.create_guild("  My server ").await.unwrap();
    assert_eq!(created.id, Snowflake(20));
    {
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests[2].url, "https://discord.com/api/v9/guilds");
        let body: Value = serde_json::from_slice(requests[2].body.as_ref().unwrap()).unwrap();
        assert_eq!(body["name"], "My server");
    }

    client.shutdown().await.unwrap();
}
