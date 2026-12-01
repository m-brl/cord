//! Typed endpoints, one module per API area. Each only builds a [`crate::Route`] and
//! body, then delegates to [`crate::HttpClient`].

pub mod auth;
pub mod channels;
pub mod guilds;
pub mod invites;
pub mod messages;
pub mod read_states;
pub mod scheduled_events;
pub mod settings;
pub mod users;
