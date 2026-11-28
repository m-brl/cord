//! The Discord client core: the only crate a user interface depends on.
//!
//! [`ClientBuilder`] composes the building blocks (token source, identity, gateway, REST,
//! cache, behaviors); [`Client`] exposes read access to the cache, a stream of [`ClientEvent`]s
//! emitted *after* the cache has been updated, and the user commands.

mod builder;
mod cache_view;
mod client;
mod defaults;
mod error;
mod event;
mod event_pump;
mod login;
pub mod system;

pub use builder::ClientBuilder;
pub use cache_view::CacheView;
pub use client::Client;
pub use defaults::{TOKEN_ENV_VAR, open_state_db};
pub use error::CoreError;
pub use event::ClientEvent;
pub use login::{ensure_token, ensure_token_or_paste};

/// Re-exports so that a UI only needs this crate.
pub use cord_auth as auth;
pub use cord_behavior as behavior;
pub use cord_cache as cache;
pub use cord_gateway as gateway;
pub use cord_http as http;
pub use cord_identity as identity;
pub use cord_model as model;
pub use cord_remote_auth as remote_auth;
pub use cord_state as state;
