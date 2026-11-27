//! Log output setup: a file, since the screen belongs to the UI.

use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;

/// Logs are appended to [`log_path`], filtered by `RUST_LOG` (default `warn`). Without a
/// usable path, nothing is logged.
pub fn init() {
    let Some(file) = log_path().and_then(|path| open(&path)) else {
        return;
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .init();
}

/// `$XDG_STATE_HOME/cord/tui.log`, else `~/.local/state/cord/tui.log`.
fn log_path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(state.join("cord").join("tui.log"))
}

fn open(path: &PathBuf) -> Option<File> {
    fs::create_dir_all(path.parent()?).ok()?;
    OpenOptions::new().create(true).append(true).open(path).ok()
}
