//! Local Discord state, rebuilt from gateway events.
//!
//! Each entity has its own store implementing [`ApplyEvent`]; a store only reacts to
//! the events that concern its entity. [`Cache`] owns the stores, forwards every event
//! to each of them, and answers the few queries that span several stores.

mod cache;
pub mod store;

pub use cache::Cache;
pub use store::{
    ChannelStore, GuildStore, MemberStore, MessageStore, PresenceStore, ReadStateStore, UserStore,
};
use tuicord_model::Event;

/// Updates state from a gateway event. Events that do not concern the implementor are
/// ignored.
pub trait ApplyEvent {
    fn apply(&mut self, event: &Event);
}
