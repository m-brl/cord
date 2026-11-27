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

    /// The signature of a message is wrong, or cannot be trusted.
    #[error("bad signature: {0}")]
    BadSignature(String),

    /// Someone needed for the operation has no key linked; the text says who and how.
    #[error("{0}")]
    Unlinked(&'static str),

    /// Only DMs and group DMs have participants whose keys to encrypt for.
    #[error("only DMs and group DMs can be encrypted")]
    NotPrivate,

    /// Nothing was sent because these participants have no key linked. Frontends can show
    /// names instead of the ids.
    #[error("keys are missing for {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))]
    MissingKeys(Vec<cord_model::Snowflake>),

    /// The armored message would not fit in a Discord message.
    #[error("encrypted message is {len} characters, more than the {max} Discord accepts")]
    TooLong { len: usize, max: usize },
}
