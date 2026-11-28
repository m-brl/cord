//! Local Discord state, rebuilt from gateway events.
//!
//! Each entity has its own store implementing [`ApplyEvent`]; a store only reacts to
//! the events that concern its entity. [`Cache`] owns the stores, forwards every event
//! to each of them, and answers the few queries that span several stores.
//!
//! [`MessageDb`] keeps recent messages on disk between sessions (see [`disk`]).

mod cache;
pub mod disk;
pub mod store;

pub use cache::Cache;
use cord_model::Event;
pub use disk::{DiskError, MessageDb};
pub use store::{
    ChannelStore, GuildStore, MemberList, MemberListStore, MemberStore, MessageStore,
    PresenceStore, ReadStateStore, ScheduledEventStore, UserStore, VoiceStateStore, words,
};

/// Updates state from a gateway event. Events that do not concern the implementor are
/// ignored.
pub trait ApplyEvent {
    fn apply(&mut self, event: &Event);
}
