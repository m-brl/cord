use cord_core::CoreError;

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// Malformed command line.
    #[error("{0}")]
    Usage(String),
    /// The session ended or was refused before the command could run.
    #[error("{0}")]
    Session(String),
    #[error(transparent)]
    Core(#[from] CoreError),
}
