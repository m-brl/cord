use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum SnippetError {
    #[error("cannot read {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    /// A line of the snippet file that cannot be used. Counted from 1.
    #[error("line {line}: {reason}")]
    Syntax { line: usize, reason: String },
}
