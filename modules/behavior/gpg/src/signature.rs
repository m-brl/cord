use crate::{Fingerprint, GpgError};

/// What `gpg` found out about the signature of a message it opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    /// The message carries no signature.
    Unsigned,
    /// A good signature, by a key of the keyring.
    Valid {
        /// The user id of the signing key, as `gpg` names it (`Name <email>`).
        signer: String,
        /// The primary key of the signer.
        primary: Fingerprint,
        /// The (sub)key that made the signature.
        signing: Fingerprint,
    },
    /// Signed by a key that the keyring does not hold: nothing could be checked.
    UnknownKey { key_id: String },
}

/// A message opened by [`crate::Cipher::open`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub text: String,
    pub signature: Signature,
}

/// Reads the status lines `gpg --status-fd` wrote (the other lines are ignored).
///
/// A signature that is bad, expired or revoked is an error: the text must not be shown
/// as if nothing was wrong.
pub(crate) fn parse_status(output: &str) -> Result<Signature, GpgError> {
    let mut signer = None;
    let mut fingerprints = None;
    let mut unknown = None;
    for line in output.lines() {
        let Some(line) = line.strip_prefix("[GNUPG:] ") else {
            continue;
        };
        let (keyword, rest) = line.split_once(' ').unwrap_or((line, ""));
        let uid = || unescape(rest.split_once(' ').map_or("", |(_, uid)| uid));
        match keyword {
            "GOODSIG" => signer = signer.or_else(|| Some(uid())),
            "VALIDSIG" => {
                let fields: Vec<_> = rest.split(' ').collect();
                let signing = fields.first().and_then(|f| f.parse::<Fingerprint>().ok());
                let primary = fields
                    .get(9)
                    .and_then(|f| f.parse::<Fingerprint>().ok())
                    .or_else(|| signing.clone());
                if let (Some(signing), Some(primary)) = (signing, primary) {
                    fingerprints = fingerprints.or(Some((primary, signing)));
                }
            }
            "BADSIG" => {
                return Err(GpgError::BadSignature(format!(
                    "the text does not match what {} signed",
                    uid()
                )));
            }
            "EXPSIG" | "EXPKEYSIG" | "REVKEYSIG" => {
                let why = match keyword {
                    "EXPSIG" => "the signature has expired",
                    "EXPKEYSIG" => "the signing key has expired",
                    _ => "the signing key was revoked",
                };
                return Err(GpgError::BadSignature(format!("{why} ({})", uid())));
            }
            "ERRSIG" => {
                let fields: Vec<_> = rest.split(' ').collect();
                let key_id = fields.first().copied().unwrap_or_default().to_owned();
                // The sixth field is the reason: 9 is "missing public key".
                if fields.get(5) == Some(&"9") {
                    unknown = unknown.or(Some(key_id));
                } else {
                    return Err(GpgError::BadSignature(format!(
                        "the signature of key {key_id} cannot be checked"
                    )));
                }
            }
            _ => {}
        }
    }
    Ok(match (signer, fingerprints, unknown) {
        (Some(signer), Some((primary, signing)), _) => Signature::Valid {
            signer,
            primary,
            signing,
        },
        (Some(_), None, _) => {
            return Err(GpgError::BadSignature(
                "gpg did not say which key signed".to_owned(),
            ));
        }
        (None, _, Some(key_id)) => Signature::UnknownKey { key_id },
        (None, _, None) => Signature::Unsigned,
    })
}

/// `gpg` writes `%XX` for the bytes it escapes in a status line (a line break, `%`).
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: &str = "C9CACF35EC318DA248F0E616E8FDA67D1BDD55F8";
    const SIGNING: &str = "2C831A68480626448E041173BE85EE9F58F33D5A";

    fn valid_output() -> String {
        format!(
            "gpg: Signature made today\n\
             [GNUPG:] NEWSIG\n\
             [GNUPG:] KEY_CONSIDERED {PRIMARY} 0\n\
             [GNUPG:] SIG_ID abc 2026-11-27 1\n\
             [GNUPG:] GOODSIG BE85EE9F58F33D5A Mathieu BOREL <m@example.com>\n\
             [GNUPG:] VALIDSIG {SIGNING} 2026-11-27 1 0 4 0 22 10 00 {PRIMARY}\n\
             [GNUPG:] TRUST_ULTIMATE 0 pgp\n"
        )
    }

    #[test]
    fn a_good_signature_names_the_signer_and_both_keys() {
        assert_eq!(
            parse_status(&valid_output()).unwrap(),
            Signature::Valid {
                signer: "Mathieu BOREL <m@example.com>".to_owned(),
                primary: PRIMARY.parse().unwrap(),
                signing: SIGNING.parse().unwrap(),
            }
        );
    }

    #[test]
    fn no_signature_line_means_unsigned() {
        let output = "[GNUPG:] ENC_TO 1234 18 0\n[GNUPG:] DECRYPTION_OKAY\n";
        assert_eq!(parse_status(output).unwrap(), Signature::Unsigned);
        assert_eq!(parse_status("").unwrap(), Signature::Unsigned);
    }

    #[test]
    fn a_missing_key_is_reported_apart() {
        let output = "[GNUPG:] NEWSIG\n[GNUPG:] ERRSIG 5C70F5FCF16DA5C5 22 10 00 1700000000 9 -\n\
                      [GNUPG:] NO_PUBKEY 5C70F5FCF16DA5C5\n";
        assert_eq!(
            parse_status(output).unwrap(),
            Signature::UnknownKey {
                key_id: "5C70F5FCF16DA5C5".to_owned()
            }
        );
    }

    #[test]
    fn bad_expired_and_revoked_signatures_are_errors() {
        for line in [
            "BADSIG BE85EE9F58F33D5A Someone <s@example.com>",
            "EXPSIG BE85EE9F58F33D5A Someone <s@example.com>",
            "EXPKEYSIG BE85EE9F58F33D5A Someone <s@example.com>",
            "REVKEYSIG BE85EE9F58F33D5A Someone <s@example.com>",
            "ERRSIG BE85EE9F58F33D5A 22 10 00 1700000000 4 -",
        ] {
            let error = parse_status(&format!("[GNUPG:] {line}\n")).unwrap_err();
            assert!(
                matches!(error, GpgError::BadSignature(_)),
                "{line}: {error}"
            );
        }
    }

    #[test]
    fn a_bad_signature_wins_over_a_good_one() {
        let output = format!(
            "{}[GNUPG:] BADSIG 1234567812345678 Other <o@example.com>\n",
            valid_output()
        );
        assert!(matches!(
            parse_status(&output),
            Err(GpgError::BadSignature(_))
        ));
    }

    #[test]
    fn escaped_bytes_of_the_user_id_are_decoded() {
        assert_eq!(unescape("Jos%C3%A9 100%25"), "José 100%");
        assert_eq!(unescape("50% off %zz"), "50% off %zz");
    }
}
