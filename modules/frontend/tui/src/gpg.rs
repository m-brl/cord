//! The GPG module as wired by the TUI: one link store and one cipher, behind the
//! behavior registered on the client.

use std::io;
use std::sync::Arc;

use cord_gpg::{Cipher, GpgBehavior, GpgCli, GpgError, LinkStore};

#[derive(Debug, Clone)]
pub struct Gpg {
    pub store: Arc<LinkStore>,
    pub cipher: Arc<dyn Cipher>,
}

impl Gpg {
    /// The link database at its default location, and the `gpg` binary from `PATH`.
    pub fn open_default() -> Result<Self, GpgError> {
        let path = LinkStore::default_path().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "neither XDG_DATA_HOME nor HOME is set: nowhere to store gpg links",
            )
        })?;
        Ok(Self {
            store: Arc::new(LinkStore::open(&path)?),
            cipher: Arc::new(GpgCli::new()),
        })
    }

    pub fn behavior(&self) -> Arc<GpgBehavior> {
        Arc::new(GpgBehavior::new(self.store.clone(), self.cipher.clone()))
    }
}
