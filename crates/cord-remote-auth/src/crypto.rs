//! The key pair of one login, and the encodings Discord expects.
//!
//! These follow the web client's login page: RSA-2048 with OAEP/SHA-256, the public key
//! sent as base64 of its SPKI DER, its fingerprint the base64url (no padding) SHA-256 of
//! that DER.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rsa::pkcs8::EncodePublicKey;
use rsa::rand_core::OsRng;
use rsa::{Oaep, RsaPrivateKey, RsaPublicKey};
use sha2::{Digest, Sha256};

use crate::RemoteAuthError;

pub struct KeyPair {
    private: RsaPrivateKey,
    public_der: Vec<u8>,
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyPair([REDACTED])")
    }
}

impl KeyPair {
    /// Takes a moment: run it off the async threads.
    pub fn generate() -> Result<Self, RemoteAuthError> {
        let private = RsaPrivateKey::new(&mut OsRng, 2048).map_err(crypto)?;
        let public_der = RsaPublicKey::from(&private)
            .to_public_key_der()
            .map_err(|e| RemoteAuthError::Crypto(e.to_string()))?
            .into_vec();
        Ok(Self {
            private,
            public_der,
        })
    }

    /// What `init` carries.
    pub fn encoded_public_key(&self) -> String {
        STANDARD.encode(&self.public_der)
    }

    /// What the server answers with, and what the QR code carries.
    pub fn fingerprint(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(&self.public_der))
    }

    fn decrypt(&self, ciphertext: &str) -> Result<Vec<u8>, RemoteAuthError> {
        let ciphertext = STANDARD
            .decode(ciphertext)
            .map_err(|e| RemoteAuthError::Crypto(e.to_string()))?;
        self.private
            .decrypt(Oaep::new::<Sha256>(), &ciphertext)
            .map_err(crypto)
    }

    /// The proof of the nonce: it decrypted, base64url encoded.
    pub fn nonce_proof(&self, encrypted_nonce: &str) -> Result<String, RemoteAuthError> {
        Ok(URL_SAFE_NO_PAD.encode(self.decrypt(encrypted_nonce)?))
    }

    /// A text (the user record, the token) encrypted for this key.
    pub fn decrypt_text(&self, ciphertext: &str) -> Result<String, RemoteAuthError> {
        String::from_utf8(self.decrypt(ciphertext)?)
            .map_err(|_| RemoteAuthError::Crypto("the decrypted text is not UTF-8".to_owned()))
    }
}

fn crypto(error: rsa::Error) -> RemoteAuthError {
    RemoteAuthError::Crypto(error.to_string())
}

#[cfg(test)]
pub(crate) fn encrypt_for(encoded_public_key: &str, plaintext: &[u8]) -> String {
    use rsa::pkcs8::DecodePublicKey;

    let der = STANDARD.decode(encoded_public_key).unwrap();
    let public = RsaPublicKey::from_public_key_der(&der).unwrap();
    let encrypted = public
        .encrypt(&mut OsRng, Oaep::new::<Sha256>(), plaintext)
        .unwrap();
    STANDARD.encode(encrypted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fingerprints_the_key() {
        let keys = KeyPair::generate().unwrap();
        let encrypted = encrypt_for(&keys.encoded_public_key(), b"secret");
        assert_eq!(keys.decrypt_text(&encrypted).unwrap(), "secret");
        // SHA-256 is 32 bytes: 43 base64url characters, without padding.
        let fingerprint = keys.fingerprint();
        assert_eq!(fingerprint.len(), 43);
        assert!(!fingerprint.contains(['=', '+', '/']));
    }

    #[test]
    fn nonce_proof_is_base64url_without_padding() {
        let keys = KeyPair::generate().unwrap();
        // 0xfb 0xff encodes to "+/8=" in standard base64.
        let encrypted = encrypt_for(&keys.encoded_public_key(), &[0xfb, 0xff]);
        assert_eq!(keys.nonce_proof(&encrypted).unwrap(), "-_8");
    }
}
