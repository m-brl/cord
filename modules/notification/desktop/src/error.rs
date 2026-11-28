use std::io;

#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("cannot run `{program}`: {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("`{program}` failed ({status})")]
    Failed { program: String, status: String },
}
