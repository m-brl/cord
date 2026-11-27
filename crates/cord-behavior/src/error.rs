use std::error::Error;

/// A behavior refused or failed to transform a message.
#[derive(Debug, thiserror::Error)]
#[error("{behavior}: {message}")]
pub struct BehaviorError {
    pub behavior: String,
    pub message: String,
    #[source]
    pub source: Option<Box<dyn Error + Send + Sync>>,
}

impl BehaviorError {
    pub fn new(behavior: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            behavior: behavior.into(),
            message: message.into(),
            source: None,
        }
    }

    pub fn with_source(mut self, source: impl Error + Send + Sync + 'static) -> Self {
        self.source = Some(Box::new(source));
        self
    }
}
