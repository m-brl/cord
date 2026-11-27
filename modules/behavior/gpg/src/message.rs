//! Protecting one message on its way out, and opening one that came in.
//!
//! This is what a frontend does when the user asks for it (as opposed to
//! [`crate::GpgBehavior`], which does it for every message).

use cord_model::Snowflake;

use crate::{Cipher, Fingerprint, GpgError, LinkStore, Signature};

/// First line of an armored cleartext signature.
pub const SIGNED_HEADER: &str = "-----BEGIN PGP SIGNED MESSAGE-----";

/// What an armored message holds, as far as its first line tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Armor {
    /// Encrypted (and possibly signed as well).
    Encrypted,
    /// A cleartext signature.
    Signed,
}

/// The kind of armored OpenPGP message `content` is, if it is one.
pub fn armor(content: &str) -> Option<Armor> {
    let content = content.trim_start();
    if content.starts_with(crate::ARMOR_HEADER) {
        Some(Armor::Encrypted)
    } else if content.starts_with(SIGNED_HEADER) {
        Some(Armor::Signed)
    } else {
        None
    }
}

/// How the next message must be protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Protection {
    pub encrypt: bool,
    pub sign: bool,
}

impl Protection {
    pub fn is_none(self) -> bool {
        !self.encrypt && !self.sign
    }
}

/// Turns `text` into the armored message to send.
///
/// `to` are the other participants of a DM or group DM (empty anywhere else) and `me` the
/// current user. Signing needs `me` to be linked to a key. Encrypting needs every user of
/// `to` to be linked, and `me` too, so that the sender can read the message back; if
/// some keys are missing the error ([`GpgError::MissingKeys`]) lists those users. Nothing
/// falls back to clear text: any problem is an error.
pub async fn protect(
    store: &LinkStore,
    cipher: &dyn Cipher,
    protection: Protection,
    to: &[Snowflake],
    me: Option<Snowflake>,
    text: &str,
    max_len: usize,
) -> Result<String, GpgError> {
    if protection.is_none() {
        return Ok(text.to_owned());
    }
    let own = me.map(|me| store.get(me)).transpose()?.flatten();
    let signer = if protection.sign {
        Some(own.clone().ok_or(GpgError::Unlinked(
            "you are not linked to a key: :gpg link me <fingerprint>",
        ))?)
    } else {
        None
    };
    let armored = if protection.encrypt {
        if to.is_empty() {
            return Err(GpgError::NotPrivate);
        }
        let mut keys = Vec::with_capacity(to.len() + 1);
        let mut missing = Vec::new();
        for &user in to {
            match store.get(user)? {
                Some(key) => keys.push(key),
                None => missing.push(user),
            }
        }
        if !missing.is_empty() {
            return Err(GpgError::MissingKeys(missing));
        }
        let own = own.ok_or(GpgError::Unlinked(
            "you are not linked to a key, you could not read your own message: :gpg link me <fingerprint>",
        ))?;
        keys.push(own);
        // Two users may share a key.
        let mut seen = std::collections::HashSet::new();
        keys.retain(|key| seen.insert(key.clone()));
        cipher.encrypt(text, &keys, signer.as_ref()).await?
    } else {
        let signer = signer.expect("signing was asked for");
        cipher.sign(text, &signer).await?
    };
    let len = armored.chars().count();
    if len > max_len {
        return Err(GpgError::TooLong { len, max: max_len });
    }
    Ok(armored)
}

/// Who a message was signed by, set against who sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Authorship {
    Unsigned,
    /// A good signature by the key linked to the author of the message.
    Verified {
        signer: String,
    },
    /// A good signature, but by a key that is not the one linked to the author (or the
    /// author is linked to none): it proves who signed, not who sent.
    NotLinked {
        signer: String,
        fingerprint: Fingerprint,
    },
    /// Signed by a key the keyring does not hold.
    UnknownKey {
        key_id: String,
    },
}

/// An opened message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revealed {
    pub text: String,
    pub authorship: Authorship,
}

/// Opens an armored message sent by `author`. A bad signature is an
/// [`GpgError::BadSignature`]: the text is not handed over.
pub async fn reveal(
    store: &LinkStore,
    cipher: &dyn Cipher,
    armored: &str,
    author: Option<Snowflake>,
) -> Result<Revealed, GpgError> {
    let opened = cipher.open(armored.trim()).await?;
    let authorship = match opened.signature {
        Signature::Unsigned => Authorship::Unsigned,
        Signature::UnknownKey { key_id } => Authorship::UnknownKey { key_id },
        Signature::Valid {
            signer,
            primary,
            signing,
        } => {
            let linked = author
                .map(|author| store.get(author))
                .transpose()?
                .flatten();
            // A link may pin the primary key or the signing subkey itself.
            if linked.as_ref() == Some(&primary) || linked.as_ref() == Some(&signing) {
                Authorship::Verified { signer }
            } else {
                Authorship::NotLinked {
                    signer,
                    fingerprint: primary,
                }
            }
        }
    };
    Ok(Revealed {
        text: opened.text,
        authorship,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::Opened;

    const ME: Snowflake = Snowflake(1);
    const FRIEND: Snowflake = Snowflake(2);
    const OTHER: Snowflake = Snowflake(3);

    fn fpr(c: char) -> Fingerprint {
        c.to_string().repeat(40).parse().unwrap()
    }

    #[derive(Debug, Default)]
    struct FakeCipher {
        /// (recipients, signer) of each encryption.
        encrypted: Mutex<Vec<(Vec<Fingerprint>, Option<Fingerprint>)>>,
        signed: Mutex<Vec<Fingerprint>>,
        opened: Mutex<Option<Result<Opened, GpgError>>>,
    }

    #[async_trait]
    impl Cipher for FakeCipher {
        async fn encrypt(
            &self,
            plaintext: &str,
            recipients: &[Fingerprint],
            signer: Option<&Fingerprint>,
        ) -> Result<String, GpgError> {
            self.encrypted
                .lock()
                .unwrap()
                .push((recipients.to_vec(), signer.cloned()));
            Ok(format!("{}\n{plaintext}", crate::ARMOR_HEADER))
        }

        async fn sign(&self, plaintext: &str, signer: &Fingerprint) -> Result<String, GpgError> {
            self.signed.lock().unwrap().push(signer.clone());
            Ok(format!("{SIGNED_HEADER}\n{plaintext}"))
        }

        async fn open(&self, _: &str) -> Result<Opened, GpgError> {
            self.opened
                .lock()
                .unwrap()
                .take()
                .expect("an answer was set")
        }

        async fn decrypt(&self, _: &str) -> Result<String, GpgError> {
            unimplemented!()
        }

        async fn has_public_key(&self, _: &Fingerprint) -> Result<bool, GpgError> {
            Ok(true)
        }
    }

    fn store(links: &[(Snowflake, char)]) -> LinkStore {
        let store = LinkStore::open_in_memory().unwrap();
        for (user, c) in links {
            store.link(*user, &fpr(*c)).unwrap();
        }
        store
    }

    const ENCRYPT: Protection = Protection {
        encrypt: true,
        sign: false,
    };
    const SIGN: Protection = Protection {
        encrypt: false,
        sign: true,
    };
    const BOTH: Protection = Protection {
        encrypt: true,
        sign: true,
    };

    async fn protect_with(
        store: &LinkStore,
        cipher: &FakeCipher,
        protection: Protection,
        to: &[Snowflake],
    ) -> Result<String, GpgError> {
        protect(store, cipher, protection, to, Some(ME), "hi", 2000).await
    }

    #[tokio::test]
    async fn nothing_asked_means_the_text_as_it_is() {
        let cipher = FakeCipher::default();
        let sent = protect_with(&store(&[]), &cipher, Protection::default(), &[]).await;
        assert_eq!(sent.unwrap(), "hi");
    }

    #[tokio::test]
    async fn encrypts_for_the_recipient_and_for_me() {
        let cipher = FakeCipher::default();
        let store = store(&[(ME, 'A'), (FRIEND, 'B')]);
        let sent = protect_with(&store, &cipher, ENCRYPT, &[FRIEND])
            .await
            .unwrap();
        assert!(sent.starts_with(crate::ARMOR_HEADER));
        assert_eq!(
            *cipher.encrypted.lock().unwrap(),
            [(vec![fpr('B'), fpr('A')], None)]
        );
    }

    #[tokio::test]
    async fn encrypting_and_signing_signs_with_my_key() {
        let cipher = FakeCipher::default();
        let store = store(&[(ME, 'A'), (FRIEND, 'B')]);
        protect_with(&store, &cipher, BOTH, &[FRIEND])
            .await
            .unwrap();
        assert_eq!(
            *cipher.encrypted.lock().unwrap(),
            [(vec![fpr('B'), fpr('A')], Some(fpr('A')))]
        );
    }

    #[tokio::test]
    async fn the_same_key_twice_is_one_recipient() {
        let cipher = FakeCipher::default();
        let store = store(&[(ME, 'A'), (FRIEND, 'A')]);
        protect_with(&store, &cipher, ENCRYPT, &[FRIEND])
            .await
            .unwrap();
        assert_eq!(cipher.encrypted.lock().unwrap()[0].0, [fpr('A')]);
    }

    #[tokio::test]
    async fn group_is_encrypted_for_every_member_and_me() {
        let cipher = FakeCipher::default();
        let store = store(&[(ME, 'A'), (FRIEND, 'B'), (OTHER, 'C')]);
        let sent = protect_with(&store, &cipher, ENCRYPT, &[FRIEND, OTHER])
            .await
            .unwrap();
        assert!(sent.starts_with(crate::ARMOR_HEADER));
        assert_eq!(
            *cipher.encrypted.lock().unwrap(),
            [(vec![fpr('B'), fpr('C'), fpr('A')], None)]
        );
    }

    #[tokio::test]
    async fn group_with_missing_keys_lists_them_and_sends_nothing() {
        let cipher = FakeCipher::default();
        let third = Snowflake(4);
        let store = store(&[(ME, 'A'), (FRIEND, 'B')]);
        let error = protect_with(&store, &cipher, ENCRYPT, &[FRIEND, OTHER, third])
            .await
            .unwrap_err();
        assert!(
            matches!(&error, GpgError::MissingKeys(users) if users == &[OTHER, third]),
            "{error}"
        );
        assert!(cipher.encrypted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn signing_alone_leaves_the_text_readable_and_needs_no_recipient() {
        let cipher = FakeCipher::default();
        let store = store(&[(ME, 'A')]);
        let sent = protect_with(&store, &cipher, SIGN, &[]).await.unwrap();
        assert!(sent.starts_with(SIGNED_HEADER) && sent.ends_with("hi"));
        assert_eq!(*cipher.signed.lock().unwrap(), [fpr('A')]);
    }

    #[tokio::test]
    async fn refuses_instead_of_sending_in_clear() {
        let cipher = FakeCipher::default();
        // Not a DM.
        let both = store(&[(ME, 'A'), (FRIEND, 'B')]);
        let error = protect_with(&both, &cipher, ENCRYPT, &[])
            .await
            .unwrap_err();
        assert!(matches!(error, GpgError::NotPrivate), "{error}");
        // The recipient is not linked.
        let error = protect_with(&store(&[(ME, 'A')]), &cipher, ENCRYPT, &[FRIEND])
            .await
            .unwrap_err();
        assert!(
            matches!(&error, GpgError::MissingKeys(users) if users == &[FRIEND]),
            "{error}"
        );
        // I am not linked: no signing, and no encrypting either.
        for protection in [SIGN, ENCRYPT] {
            let error = protect_with(&store(&[(FRIEND, 'B')]), &cipher, protection, &[FRIEND])
                .await
                .unwrap_err();
            assert!(error.to_string().contains("you are not linked"), "{error}");
        }
        assert!(cipher.encrypted.lock().unwrap().is_empty());
        assert!(cipher.signed.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_message_too_long_for_discord_is_refused() {
        let cipher = FakeCipher::default();
        let store = store(&[(ME, 'A')]);
        let error = protect(&store, &cipher, SIGN, &[], Some(ME), "hi", 10)
            .await
            .unwrap_err();
        assert!(
            matches!(error, GpgError::TooLong { max: 10, .. }),
            "{error}"
        );
    }

    fn valid(primary: char, signing: char) -> Opened {
        Opened {
            text: "hello".to_owned(),
            signature: Signature::Valid {
                signer: "Friend <f@example.com>".to_owned(),
                primary: fpr(primary),
                signing: fpr(signing),
            },
        }
    }

    async fn reveal_with(
        links: &[(Snowflake, char)],
        opened: Result<Opened, GpgError>,
    ) -> Result<Revealed, GpgError> {
        let cipher = FakeCipher::default();
        *cipher.opened.lock().unwrap() = Some(opened);
        reveal(&store(links), &cipher, "armored", Some(FRIEND)).await
    }

    #[tokio::test]
    async fn a_signature_by_the_linked_key_of_the_author_is_verified() {
        for (primary, signing) in [('B', 'C'), ('C', 'B')] {
            let revealed = reveal_with(&[(FRIEND, 'B')], Ok(valid(primary, signing)))
                .await
                .unwrap();
            assert_eq!(revealed.text, "hello");
            assert_eq!(
                revealed.authorship,
                Authorship::Verified {
                    signer: "Friend <f@example.com>".to_owned()
                }
            );
        }
    }

    #[tokio::test]
    async fn a_signature_by_another_key_only_says_who_signed() {
        for links in [&[(FRIEND, 'D')][..], &[]] {
            let revealed = reveal_with(links, Ok(valid('B', 'C'))).await.unwrap();
            assert_eq!(
                revealed.authorship,
                Authorship::NotLinked {
                    signer: "Friend <f@example.com>".to_owned(),
                    fingerprint: fpr('B')
                }
            );
        }
    }

    #[tokio::test]
    async fn unsigned_unknown_and_bad_signatures() {
        let unsigned = Opened {
            text: "hello".to_owned(),
            signature: Signature::Unsigned,
        };
        let revealed = reveal_with(&[], Ok(unsigned)).await.unwrap();
        assert_eq!(revealed.authorship, Authorship::Unsigned);

        let unknown = Opened {
            text: "hello".to_owned(),
            signature: Signature::UnknownKey {
                key_id: "1234".to_owned(),
            },
        };
        let revealed = reveal_with(&[], Ok(unknown)).await.unwrap();
        assert_eq!(
            revealed.authorship,
            Authorship::UnknownKey {
                key_id: "1234".to_owned()
            }
        );

        let error = reveal_with(&[], Err(GpgError::BadSignature("altered".to_owned())))
            .await
            .unwrap_err();
        assert!(matches!(error, GpgError::BadSignature(_)));
    }

    #[test]
    fn tells_the_armored_kinds_apart() {
        assert_eq!(
            armor("-----BEGIN PGP MESSAGE-----\nx"),
            Some(Armor::Encrypted)
        );
        assert_eq!(
            armor("\n  -----BEGIN PGP SIGNED MESSAGE-----\nx"),
            Some(Armor::Signed)
        );
        assert_eq!(armor("hello -----BEGIN PGP MESSAGE-----"), None);
    }
}
