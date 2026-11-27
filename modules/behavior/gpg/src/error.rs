/// What can go wrong in the GPG module.
#[derive(Debug, thiserror::Error)]
pub enum GpgError {
    #[error("link database: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("{0}")]
    Io(#[from] std::io::Error),

    /// `gpg` ran but failed; `stderr` is its own explanation.
    #[error("gpg failed ({}): {stderr}", code.map_or_else(|| "killed".to_owned(), |c| format!("exit {c}")))]
    Gpg { code: Option<i32>, stderr: String },

    #[error("gpg output is not valid UTF-8")]
    NotUtf8,

    #[error("invalid fingerprint {0:?} (expected 40 or 64 hexadecimal digits)")]
    InvalidFingerprint(String),

    /// The armored message would not fit in a Discord message.
    #[error("encrypted message is {len} characters, more than the {max} Discord accepts")]
    TooLong { len: usize, max: usize },
}
