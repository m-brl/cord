//! The Discord client core: the only crate a user interface depends on.
//!
//! [`ClientBuilder`] composes the building blocks (token source, identity, gateway, REST,
//! cache); [`Client`] exposes read access to the cache, a stream of [`ClientEvent`]s
//! emitted *after* the cache has been updated, and the user commands.

mod builder;
mod cache_view;
mod client;
mod defaults;
mod error;
mod event;
mod event_pump;
pub mod system;

pub use builder::ClientBuilder;
pub use cache_view::CacheView;
pub use client::Client;
pub use error::CoreError;
pub use event::ClientEvent;

/// Re-exports so that a UI only needs this crate.
pub use tuicord_auth as auth;
pub use tuicord_cache as cache;
pub use tuicord_gateway as gateway;
pub use tuicord_http as http;
pub use tuicord_identity as identity;
pub use tuicord_model as model;
