//! Notification module: which incoming messages deserve to interrupt the user
//! ([`Policy`]), and how a notification reaches the desktop ([`Notifier`]).
//!
//! The module does not listen to anything by itself: a frontend asks the policy for each
//! message it receives and, when it says yes, builds the [`Notification`] it wants (it
//! knows how to label a channel and render a preview) and hands it to a [`Notifier`].

mod error;
mod notifier;
mod policy;

pub use error::NotifyError;
pub use notifier::{DEFAULT_PROGRAM, DesktopNotifier, Notification, Notifier, escape_markup};
pub use policy::Policy;
