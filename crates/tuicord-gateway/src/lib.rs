//! Discord gateway connection for user clients.
//!
//! Decision logic lives in small pure state machines (`heartbeat`, `session`, `reconnect`,
//! `close_code`, `inflate`, `decoder`); `connection` only orchestrates them over a
//! [`transport::WsTransport`].

pub mod close_code;
pub mod connection;
pub mod decoder;
pub mod error;
pub mod heartbeat;
pub mod inflate;
pub mod opcode;
pub mod payload;
pub mod reconnect;
pub mod session;
pub mod transport;

pub use close_code::CloseAction;
pub use connection::{Gateway, GatewayConfig, GatewayEvent, GatewayHandle, spawn};
pub use error::GatewayError;
pub use opcode::Opcode;
pub use transport::{TungsteniteConnector, WsConnector, WsMessage, WsTransport};
