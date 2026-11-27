//! User settings, which Discord stores as a protobuf (`PreloadedUserSettings`).
//!
//! The official client changes your status by patching this proto, not by sending a
//! gateway presence update: the settings are what every one of your clients shows.
//! Only the fields written here are sent; the server merges them with the rest.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cord_model::Status;
use serde::Serialize;

use crate::{Body, HttpClient, HttpError, Route};

/// `PreloadedUserSettings` is the settings type 1.
const PRELOADED_USER_SETTINGS: u8 = 1;

/// Field numbers, from the web client's protobuf definitions.
const SETTINGS_STATUS: u32 = 11;
const STATUS_STATUS: u32 = 1;
const STATUS_CUSTOM_STATUS: u32 = 2;
const STATUS_CREATED_AT_MS: u32 = 5;
const CUSTOM_TEXT: u32 = 1;
const CUSTOM_CREATED_AT_MS: u32 = 5;
const WRAPPER_VALUE: u32 = 1;

const VARINT: u32 = 0;
const FIXED64: u32 = 1;
const LENGTH_DELIMITED: u32 = 2;

#[derive(Serialize)]
struct PatchSettings<'a> {
    settings: &'a str,
}

fn varint(mut value: u64, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn tag(field: u32, wire_type: u32, out: &mut Vec<u8>) {
    varint(u64::from(field << 3 | wire_type), out);
}

fn message(field: u32, body: &[u8], out: &mut Vec<u8>) {
    tag(field, LENGTH_DELIMITED, out);
    varint(body.len() as u64, out);
    out.extend_from_slice(body);
}

/// The name of a status in the settings. A user cannot choose to be "offline": that is
/// what an invisible user looks like to others.
fn status_name(status: Status) -> &'static str {
    match status {
        Status::Online => "online",
        Status::Idle => "idle",
        Status::Dnd => "dnd",
        Status::Invisible | Status::Offline | Status::Unknown => "invisible",
    }
}

/// What to write in the status settings; what is `None` is left as it is.
#[derive(Debug, Clone, Copy)]
pub struct StatusChange<'a> {
    pub status: Option<Status>,
    /// The text shown behind the status; empty clears it.
    pub text: Option<&'a str>,
    /// When the change is made, in Unix ms.
    pub at_ms: u64,
}

/// `PreloadedUserSettings { status: StatusSettings { .. } }`.
///
/// Nothing expires (`expires_at_ms` is left at 0, so it is not written).
fn status_proto(change: &StatusChange<'_>) -> Vec<u8> {
    let mut status = Vec::new();
    if let Some(name) = change.status.map(status_name) {
        let mut value = Vec::new();
        message(WRAPPER_VALUE, name.as_bytes(), &mut value);
        message(STATUS_STATUS, &value, &mut status);
    }
    if let Some(text) = change.text {
        let mut custom = Vec::new();
        if !text.is_empty() {
            message(CUSTOM_TEXT, text.as_bytes(), &mut custom);
            tag(CUSTOM_CREATED_AT_MS, FIXED64, &mut custom);
            custom.extend_from_slice(&change.at_ms.to_le_bytes());
        }
        message(STATUS_CUSTOM_STATUS, &custom, &mut status);
    }
    if change.status.is_some() {
        let mut created = Vec::new();
        tag(WRAPPER_VALUE, VARINT, &mut created);
        varint(change.at_ms, &mut created);
        message(STATUS_CREATED_AT_MS, &created, &mut status);
    }

    let mut settings = Vec::new();
    message(SETTINGS_STATUS, &status, &mut settings);
    settings
}

impl HttpClient {
    /// Changes the status of the account (`PATCH /users/@me/settings-proto/1`). Discord
    /// then tells every session, which show it.
    pub async fn set_status_setting(&self, change: &StatusChange<'_>) -> Result<(), HttpError> {
        let settings = STANDARD.encode(status_proto(change));
        let route = Route::patch(format!(
            "/users/@me/settings-proto/{PRELOADED_USER_SETTINGS}"
        ));
        self.request_empty(
            &route,
            Some(Body::json(&PatchSettings {
                settings: &settings,
            })),
        )
        .await
    }

    /// Sets the status now, and its text if there is one.
    pub async fn set_status_now(
        &self,
        status: Status,
        text: Option<&str>,
    ) -> Result<(), HttpError> {
        let at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        self.set_status_setting(&StatusChange {
            status: Some(status),
            text,
            at_ms,
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(status: Option<Status>, text: Option<&str>) -> Vec<u8> {
        status_proto(&StatusChange {
            status,
            text,
            at_ms: 1,
        })
    }

    #[test]
    fn writes_the_status_the_way_the_web_client_does() {
        // 5a 0b            settings.status (11), 11 bytes
        //   0a 05          status.status (1), 5 bytes
        //     0a 03 dnd    StringValue.value
        //   2a 02          status.status_created_at_ms (5), 2 bytes
        //     08 01        UInt64Value.value
        assert_eq!(
            change(Some(Status::Dnd), None),
            [
                0x5a, 0x0b, 0x0a, 0x05, 0x0a, 0x03, b'd', b'n', b'd', 0x2a, 0x02, 0x08, 0x01
            ]
        );
    }

    #[test]
    fn writes_the_text_behind_the_status() {
        // 5a 0f            settings.status (11), 15 bytes
        //   12 0d          status.custom_status (2), 13 bytes
        //     0a 02 hi     CustomStatus.text
        //     29 <8 bytes> CustomStatus.created_at_ms (5, fixed64)
        assert_eq!(
            change(None, Some("hi")),
            [
                0x5a, 0x0f, 0x12, 0x0d, 0x0a, 0x02, b'h', b'i', 0x29, 1, 0, 0, 0, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn empty_text_clears_the_custom_status() {
        assert_eq!(change(None, Some("")), [0x5a, 0x02, 0x12, 0x00]);
    }

    #[test]
    fn varints_use_seven_bits_per_byte() {
        let mut out = Vec::new();
        varint(300, &mut out);
        assert_eq!(out, [0xac, 0x02]);
    }

    #[test]
    fn offline_is_written_as_invisible() {
        assert_eq!(status_name(Status::Dnd), "dnd");
        assert_eq!(status_name(Status::Offline), "invisible");
    }
}
