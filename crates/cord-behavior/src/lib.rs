//! Extension point for behavioral modules.
//!
//! A [`Behavior`] transforms message text on its way out (before it is sent) and on its
//! way in (before the cache and the UI see it) — e.g. end-to-end encryption. The core
//! owns a [`BehaviorChain`] and calls it; modules only implement the trait and never
//! depend on the core. Frontends choose which behaviors to register.

mod behavior;
mod chain;
mod error;

pub use behavior::{Behavior, IncomingText, OutgoingText, SendTarget};
pub use chain::BehaviorChain;
pub use error::BehaviorError;
