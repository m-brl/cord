//! End-to-end wiring of the core with in-memory gateway and REST transports.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;
use tuicord_core::auth::{AuthError, Token, TokenSource};
use tuicord_core::gateway::{GatewayError, WsConnector, WsMessage, WsTransport};
use tuicord_core::http::{HttpError, HttpRequest, HttpResponse, HttpTransport};
use tuicord_core::identity::StaticBuildNumber;
use tuicord_core::model::{Event, Snowflake};
use tuicord_core::{ClientBuilder, ClientEvent};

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
        .token_source(Arc::new(FixedToken))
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
