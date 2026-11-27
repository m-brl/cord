//! Gateway capability flags.

/// Capability bitfield sent in `IDENTIFY` by the web client (build 681625).
///
/// Notably enables deduplicated user objects, versioned read states and
/// `CLIENT_STATE_V2` guild payloads, which `cord-model` expects.
pub const CAPABILITIES: u64 = 1_767_421;
