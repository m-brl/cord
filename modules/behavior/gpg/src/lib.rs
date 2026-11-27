//! Behavioral module: OpenPGP encryption of direct messages.
//!
//! A [`LinkStore`] (SQLite) links Discord users to keys of the local GPG keyring by
//! fingerprint. [`GpgBehavior`] encrypts what is sent in a 1:1 DM to a linked user (and
//! to the current user's own key when linked, to read sent messages back), sends the
//! rest in clear, and decrypts every armored message received.
//!
//! The work is done by the `gpg` binary ([`GpgCli`]), so the user's keyring and
//! gpg-agent are used as they are. Decrypting needs the secret key to be unlocked: use a
//! graphical pinentry, or unlock the agent beforehand, since a terminal pinentry would
//! fight with the frontend for the terminal.

mod behavior;
mod cipher;
mod error;
mod fingerprint;
mod message;
mod signature;
mod store;

pub use behavior::{ARMOR_HEADER, DEFAULT_MAX_LEN, GpgBehavior, NAME, is_encrypted};
pub use cipher::{Cipher, GpgCli};
pub use error::GpgError;
pub use fingerprint::Fingerprint;
pub use message::{Armor, Authorship, Protection, Revealed, SIGNED_HEADER, armor, protect, reveal};
pub use signature::{Opened, Signature};
pub use store::{Link, LinkStore};
