#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error("websocket error: {0}")]
    WebSocket(String),
    #[error("decompression error: {0}")]
    Inflate(String),
    #[error("invalid payload: {0}")]
    Json(#[from] serde_json::Error),
    #[error("protocol violation: {0}")]
    Protocol(&'static str),
    #[error("gateway closed the session for good (close code {0})")]
    Fatal(u16),
}
