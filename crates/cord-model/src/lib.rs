//! Pure Discord data types.
//!
//! This crate performs no IO. Every type tolerates unknown fields and missing optional
//! fields, because the payloads sent to user clients change frequently.

pub mod channel;
pub mod event;
pub mod guild;
pub mod invite;
pub mod member;
pub mod member_list;
pub mod message;
pub mod presence;
pub mod read_state;
pub mod role;
pub mod scheduled_event;
mod serde_util;
pub mod snowflake;
pub mod user;
pub mod voice;

pub use channel::{Channel, ChannelType, PermissionOverwrite, ThreadMember};
pub use event::{Event, Ready, ReadySupplemental};
pub use guild::Guild;
pub use invite::{Invite, InviteCode, InviteGuild};
pub use member::Member;
pub use member_list::{
    GuildMemberListUpdate, ListedMember, MemberListGroup, MemberListItem, MemberListOp,
};
pub use message::{Attachment, Embed, Message, MessageReference, PartialMessage};
pub use presence::{Activity, Presence, PresenceUser, Status};
pub use read_state::ReadStateEntry;
pub use role::Role;
pub use scheduled_event::{
    ScheduledEvent, ScheduledEventKind, ScheduledEventMetadata, ScheduledEventStatus,
    ScheduledEventUser,
};
pub use snowflake::Snowflake;
pub use user::User;
pub use voice::VoiceState;
