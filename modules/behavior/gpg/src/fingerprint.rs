use std::fmt;
use std::str::FromStr;

use crate::GpgError;

/// A full OpenPGP key fingerprint: 40 hex digits (v4) or 64 (v5/v6), stored uppercase.
///
/// Links always pin a full fingerprint, never a user id or short key id, so that a key
/// imported later with the same name can never be picked instead.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Fingerprint {
    type Err = GpgError;

    /// Accepts the spaced form `gpg --fingerprint` prints, and an optional `0x` prefix.
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        let hex = compact
            .strip_prefix("0x")
            .or_else(|| compact.strip_prefix("0X"))
            .unwrap_or(&compact);
        if matches!(hex.len(), 40 | 64) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            Ok(Self(hex.to_ascii_uppercase()))
        } else {
            Err(GpgError::InvalidFingerprint(raw.to_owned()))
        }
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_spaced_lowercase_form() {
        let fpr: Fingerprint = "0x 5f2a 0000 1111 2222 3333  4444 5555 6666 7777 abcd"
            .parse()
            .unwrap();
        assert_eq!(fpr.as_str(), "5F2A00001111222233334444555566667777ABCD");
    }

    #[test]
    fn accepts_v5_length() {
        assert!("A".repeat(64).parse::<Fingerprint>().is_ok());
    }

    #[test]
    fn rejects_short_ids_and_garbage() {
        for raw in [
            "",
            "DEADBEEF",
            &"A".repeat(39),
            &"G".repeat(40),
            "alice@example.org",
        ] {
            assert!(raw.parse::<Fingerprint>().is_err(), "{raw:?}");
        }
    }
}
