//! How cord presents itself to Discord.
//!
//! Everything here mirrors what the official web client sends (observed in the
//! `discord.com/app` bundle), so that requests look like a regular browser session.

pub mod build_number;
pub mod capabilities;
pub mod context_properties;
pub mod env;
pub mod properties;
pub mod super_properties;
pub mod user_agent;

pub use build_number::{
    BuildNumberError, BuildNumberSource, CachedBuildNumber, FallbackBuildNumber, StaticBuildNumber,
    WebAppBuildNumber,
};
pub use capabilities::CAPABILITIES;
pub use env::DiscordEnv;
pub use properties::ClientProperties;
pub use user_agent::UserAgent;
