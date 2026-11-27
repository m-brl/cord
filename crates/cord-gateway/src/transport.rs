//! WebSocket transport abstraction and its tokio-tungstenite implementation.

use std::fmt;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::GatewayError;

/// A message received from the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
    /// The peer closed the connection, with its close code if any.
    Close(Option<u16>),
}

/// An open WebSocket.
#[async_trait]
pub trait WsTransport: Send {
    async fn send(&mut self, text: String) -> Result<(), GatewayError>;
    /// Next message; `None` once the connection is gone.
    async fn recv(&mut self) -> Option<Result<WsMessage, GatewayError>>;
    async fn close(&mut self, code: u16) -> Result<(), GatewayError>;
}

/// Opens WebSockets.
#[async_trait]
pub trait WsConnector: Send + Sync + fmt::Debug {
    async fn connect(&self, url: &str) -> Result<Box<dyn WsTransport>, GatewayError>;
}

/// tokio-tungstenite (rustls) connector sending browser-like handshake headers.
#[derive(Debug, Clone)]
pub struct TungsteniteConnector {
    user_agent: String,
    origin: String,
}

impl TungsteniteConnector {
    pub fn new(user_agent: impl Into<String>, origin: impl Into<String>) -> Self {
        Self {
            user_agent: user_agent.into(),
            origin: origin.into(),
        }
    }
}

fn ws_err(e: tungstenite::Error) -> GatewayError {
    GatewayError::WebSocket(e.to_string())
}

#[async_trait]
impl WsConnector for TungsteniteConnector {
    async fn connect(&self, url: &str) -> Result<Box<dyn WsTransport>, GatewayError> {
        let mut request = url.into_client_request().map_err(ws_err)?;
        let headers = request.headers_mut();
        let header = |v: &str| {
            HeaderValue::from_str(v).map_err(|_| GatewayError::Protocol("invalid header value"))
        };
        headers.insert("User-Agent", header(&self.user_agent)?);
        headers.insert("Origin", header(&self.origin)?);

        let (stream, _) = tokio_tungstenite::connect_async(request)
            .await
            .map_err(ws_err)?;
        Ok(Box::new(TungsteniteTransport { stream }))
    }
}

struct TungsteniteTransport {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

#[async_trait]
impl WsTransport for TungsteniteTransport {
    async fn send(&mut self, text: String) -> Result<(), GatewayError> {
        self.stream.send(Message::text(text)).await.map_err(ws_err)
    }

    async fn recv(&mut self) -> Option<Result<WsMessage, GatewayError>> {
        loop {
            let message = match self.stream.next().await? {
                Ok(m) => m,
                Err(e) => return Some(Err(ws_err(e))),
            };
            return Some(Ok(match message {
                Message::Text(t) => WsMessage::Text(t.to_string()),
                Message::Binary(b) => WsMessage::Binary(b.to_vec()),
                Message::Close(frame) => WsMessage::Close(frame.map(|f| u16::from(f.code))),
                // Pings are answered by tungstenite itself.
                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => continue,
            }));
        }
    }

    async fn close(&mut self, code: u16) -> Result<(), GatewayError> {
        let frame = CloseFrame {
            code: CloseCode::from(code),
            reason: "".into(),
        };
        match self.stream.close(Some(frame)).await {
            Ok(())
            | Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                Ok(())
            }
            Err(e) => Err(ws_err(e)),
        }
    }
}
