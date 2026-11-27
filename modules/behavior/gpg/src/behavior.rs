use std::sync::Arc;

use async_trait::async_trait;
use cord_behavior::{Behavior, BehaviorError, IncomingText, OutgoingText};
use cord_model::ChannelType;

use crate::{Cipher, GpgError, LinkStore};

/// Name used in logs and errors.
pub const NAME: &str = "gpg";

/// First line of an ASCII-armored OpenPGP message.
pub const ARMOR_HEADER: &str = "-----BEGIN PGP MESSAGE-----";

/// Longest message Discord accepts without Nitro.
pub const DEFAULT_MAX_LEN: usize = 2000;

/// Encrypts direct messages to linked users, decrypts armored messages received.
///
/// Outgoing, in a 1:1 DM only: if the other user is linked to a key, the text is
/// encrypted for that key, and for the current user's own key when they are linked too
/// (so that they can read their own messages back). Otherwise it is sent as is. Group
/// DMs and guild channels are never encrypted.
///
/// Once a link exists, every failure aborts the send: the text never falls back to
/// clear text silently.
#[derive(Debug)]
pub struct GpgBehavior {
    store: Arc<LinkStore>,
    cipher: Arc<dyn Cipher>,
    max_len: usize,
}

impl GpgBehavior {
    pub fn new(store: Arc<LinkStore>, cipher: Arc<dyn Cipher>) -> Self {
        Self {
            store,
            cipher,
            max_len: DEFAULT_MAX_LEN,
        }
    }

    /// Longest armored message allowed (e.g. 4000 with Nitro).
    pub fn max_len(mut self, max_len: usize) -> Self {
        self.max_len = max_len;
        self
    }
}

/// Whether `content` is an armored OpenPGP message.
pub fn is_encrypted(content: &str) -> bool {
    content.trim_start().starts_with(ARMOR_HEADER)
}

fn fail(context: &str, error: GpgError) -> BehaviorError {
    BehaviorError::new(NAME, format!("{context}: {error}"))
}

#[async_trait]
impl Behavior for GpgBehavior {
    fn name(&self) -> &str {
        NAME
    }

    async fn outgoing(&self, text: OutgoingText<'_>) -> Result<(), BehaviorError> {
        let target = text.target;
        if target.kind != Some(ChannelType::Dm) {
            return Ok(());
        }
        let [recipient] = target.recipients.as_slice() else {
            return Ok(());
        };
        let lookup = |user| self.store.get(user).map_err(|e| fail("link lookup", e));
        let Some(key) = lookup(*recipient)? else {
            tracing::debug!(%recipient, "no gpg link, sending in clear");
            return Ok(());
        };

        let mut keys = vec![key];
        match target.author_id {
            Some(me) => match lookup(me)? {
                Some(own) if own != keys[0] => keys.push(own),
                Some(_) => {}
                None => tracing::debug!("own user not linked, sent message will not be readable"),
            },
            None => tracing::debug!("current user unknown, not encrypting to self"),
        }

        let armored = self
            .cipher
            .encrypt(text.content, &keys, None)
            .await
            .map_err(|e| fail("encryption failed", e))?;
        let len = armored.chars().count();
        if len > self.max_len {
            return Err(fail(
                "message not sent",
                GpgError::TooLong {
                    len,
                    max: self.max_len,
                },
            ));
        }
        *text.content = armored;
        Ok(())
    }

    async fn incoming(&self, text: IncomingText<'_>) -> Result<(), BehaviorError> {
        if !is_encrypted(text.content) {
            return Ok(());
        }
        let plaintext = self
            .cipher
            .decrypt(text.content.trim())
            .await
            .map_err(|e| fail("decryption failed", e))?;
        *text.content = plaintext;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use cord_behavior::{BehaviorChain, SendTarget};
    use cord_model::{Message, Snowflake};

    use super::*;
    use crate::Fingerprint;

    const ME: Snowflake = Snowflake(1);
    const FRIEND: Snowflake = Snowflake(2);
    const OTHER: Snowflake = Snowflake(3);

    /// "Encrypts" by writing the header, the recipients, then the text; records calls.
    #[derive(Debug, Default)]
    struct FakeCipher {
        encrypted_for: Mutex<Vec<Vec<Fingerprint>>>,
        fail: bool,
    }

    #[async_trait]
    impl Cipher for FakeCipher {
        async fn encrypt(
            &self,
            plaintext: &str,
            recipients: &[Fingerprint],
            _signer: Option<&Fingerprint>,
        ) -> Result<String, GpgError> {
            if self.fail {
                return Err(GpgError::Gpg {
                    code: Some(2),
                    stderr: "no public key".into(),
                });
            }
            self.encrypted_for.lock().unwrap().push(recipients.to_vec());
            Ok(format!("{ARMOR_HEADER}\n{plaintext}"))
        }

        async fn decrypt(&self, armored: &str) -> Result<String, GpgError> {
            armored
                .strip_prefix(&format!("{ARMOR_HEADER}\n"))
                .map(str::to_owned)
                .ok_or(GpgError::NotUtf8)
        }

        async fn sign(&self, _: &str, _: &Fingerprint) -> Result<String, GpgError> {
            unimplemented!("the behavior never signs")
        }

        async fn open(&self, _: &str) -> Result<crate::Opened, GpgError> {
            unimplemented!("the behavior never opens")
        }

        async fn has_public_key(&self, _: &Fingerprint) -> Result<bool, GpgError> {
            Ok(true)
        }
    }

    fn fpr(c: char) -> Fingerprint {
        c.to_string().repeat(40).parse().unwrap()
    }

    fn setup(links: &[(Snowflake, char)], cipher: FakeCipher) -> (BehaviorChain, Arc<FakeCipher>) {
        let store = LinkStore::open_in_memory().unwrap();
        for (user, c) in links {
            store.link(*user, &fpr(*c)).unwrap();
        }
        let cipher = Arc::new(cipher);
        let behavior = GpgBehavior::new(Arc::new(store), cipher.clone());
        (BehaviorChain::new(vec![Arc::new(behavior)]), cipher)
    }

    fn target(kind: ChannelType, recipients: &[Snowflake]) -> SendTarget {
        SendTarget {
            channel_id: Snowflake(20),
            kind: Some(kind),
            author_id: Some(ME),
            recipients: recipients.to_vec(),
        }
    }

    fn dm(recipient: Snowflake) -> SendTarget {
        target(ChannelType::Dm, &[recipient])
    }

    async fn send(chain: &BehaviorChain, target: &SendTarget) -> Result<String, BehaviorError> {
        let mut content = "secret".to_owned();
        chain.on_send(target, &mut content).await?;
        Ok(content)
    }

    #[tokio::test]
    async fn unlinked_recipient_gets_clear_text() {
        let (chain, cipher) = setup(&[(ME, 'A')], FakeCipher::default());
        assert_eq!(send(&chain, &dm(FRIEND)).await.unwrap(), "secret");
        assert!(cipher.encrypted_for.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn linked_recipient_is_encrypted_for_them_and_me() {
        let (chain, cipher) = setup(&[(ME, 'A'), (FRIEND, 'B')], FakeCipher::default());
        let sent = send(&chain, &dm(FRIEND)).await.unwrap();
        assert!(is_encrypted(&sent));
        assert_eq!(
            *cipher.encrypted_for.lock().unwrap(),
            vec![vec![fpr('B'), fpr('A')]]
        );
    }

    #[tokio::test]
    async fn unlinked_self_still_encrypts_for_recipient() {
        let (chain, cipher) = setup(&[(FRIEND, 'B')], FakeCipher::default());
        assert!(is_encrypted(&send(&chain, &dm(FRIEND)).await.unwrap()));
        assert_eq!(*cipher.encrypted_for.lock().unwrap(), vec![vec![fpr('B')]]);
    }

    #[tokio::test]
    async fn group_dms_and_guild_channels_stay_clear() {
        let (chain, _) = setup(
            &[(ME, 'A'), (FRIEND, 'B'), (OTHER, 'C')],
            FakeCipher::default(),
        );
        for target in [
            target(ChannelType::GroupDm, &[FRIEND, OTHER]),
            // A group DM left with a single other member is still not a DM.
            target(ChannelType::GroupDm, &[FRIEND]),
            target(ChannelType::GuildText, &[]),
            SendTarget::new(Snowflake(99)),
        ] {
            assert_eq!(send(&chain, &target).await.unwrap(), "secret", "{target:?}");
        }
    }

    #[tokio::test]
    async fn encryption_failure_aborts_instead_of_sending_clear() {
        let failing = FakeCipher {
            fail: true,
            ..FakeCipher::default()
        };
        let (chain, _) = setup(&[(FRIEND, 'B')], failing);
        let error = send(&chain, &dm(FRIEND)).await.unwrap_err();
        assert_eq!(error.behavior, NAME);
        assert!(error.message.contains("no public key"), "{}", error.message);
    }

    #[tokio::test]
    async fn too_long_armor_aborts() {
        let store = LinkStore::open_in_memory().unwrap();
        store.link(FRIEND, &fpr('B')).unwrap();
        let behavior =
            GpgBehavior::new(Arc::new(store), Arc::new(FakeCipher::default())).max_len(10);
        let chain = BehaviorChain::new(vec![Arc::new(behavior)]);
        let error = send(&chain, &dm(FRIEND)).await.unwrap_err();
        assert!(
            error.message.contains("more than the 10"),
            "{}",
            error.message
        );
    }

    fn message(content: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": "100", "channel_id": "20",
            "author": {"id": "2", "username": "friend"},
            "content": content,
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn incoming_armor_is_decrypted_and_clear_text_untouched() {
        let (chain, _) = setup(&[], FakeCipher::default());

        let mut encrypted = message(&format!("{ARMOR_HEADER}\nhello"));
        chain.on_message(&mut encrypted).await;
        assert_eq!(encrypted.content, "hello");

        let mut clear = message("just text");
        chain.on_message(&mut clear).await;
        assert_eq!(clear.content, "just text");
    }
}
