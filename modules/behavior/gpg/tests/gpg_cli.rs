//! Round trip through the real `gpg` binary, in a throwaway keyring.
//! Skipped (passes trivially) when `gpg` is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;

use cord_gpg::{
    Armor, Cipher, Fingerprint, GpgCli, GpgError, SIGNED_HEADER, Signature, armor, is_encrypted,
};

/// A temporary GNUPGHOME with one passphrase-less key; removed (and its agent stopped) on drop.
struct TempKeyring {
    home: PathBuf,
    fingerprint: Fingerprint,
}

impl TempKeyring {
    fn create(name: &str) -> Option<Self> {
        let home = std::env::temp_dir().join(format!("cord-gpg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        }

        let generated = gpg(&home)
            .args(["--passphrase", "", "--pinentry-mode", "loopback"])
            .args([
                "--quick-gen-key",
                &format!("{name} <{name}@example.invalid>"),
            ])
            .args(["default", "default", "never"])
            .output()
            .ok()?;
        assert!(
            generated.status.success(),
            "key generation failed: {}",
            String::from_utf8_lossy(&generated.stderr)
        );

        let listing = gpg(&home)
            .args(["--with-colons", "--list-secret-keys"])
            .output()
            .unwrap();
        let fingerprint = String::from_utf8(listing.stdout)
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("fpr:"))
            .and_then(|rest| rest.split(':').find(|field| !field.is_empty()))
            .expect("a fingerprint")
            .parse()
            .unwrap();
        Some(Self { home, fingerprint })
    }

    fn cli(&self) -> GpgCli {
        GpgCli::new().homedir(&self.home)
    }
}

impl Drop for TempKeyring {
    fn drop(&mut self) {
        let _ = Command::new("gpgconf")
            .arg("--homedir")
            .arg(&self.home)
            .args(["--kill", "gpg-agent"])
            .status();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn gpg(home: &Path) -> Command {
    let mut command = Command::new("gpg");
    command
        .arg("--homedir")
        .arg(home)
        .args(["--batch", "--no-tty", "--quiet"]);
    command
}

#[tokio::test]
async fn encrypts_and_decrypts_with_a_real_keyring() {
    let Some(keyring) = TempKeyring::create("roundtrip") else {
        eprintln!("gpg not installed, skipping");
        return;
    };
    let cli = keyring.cli();

    assert!(cli.has_public_key(&keyring.fingerprint).await.unwrap());
    let unknown: Fingerprint = "0".repeat(40).parse().unwrap();
    assert!(!cli.has_public_key(&unknown).await.unwrap());

    let plaintext = "salut 👋 — ceci est secret";
    let armored = cli
        .encrypt(plaintext, std::slice::from_ref(&keyring.fingerprint), None)
        .await
        .unwrap();
    assert!(is_encrypted(&armored), "{armored}");
    assert!(!armored.contains("secret"));
    assert_eq!(cli.decrypt(&armored).await.unwrap(), plaintext);

    let error = cli.encrypt("x", &[unknown], None).await.unwrap_err();
    assert!(matches!(error, cord_gpg::GpgError::Gpg { .. }), "{error}");
}

#[tokio::test]
async fn signs_and_verifies_with_a_real_keyring() {
    let Some(keyring) = TempKeyring::create("signer") else {
        eprintln!("gpg not installed, skipping");
        return;
    };
    let cli = keyring.cli();

    let signed = cli.sign("salut 👋", &keyring.fingerprint).await.unwrap();
    assert!(signed.starts_with(SIGNED_HEADER), "{signed}");
    assert_eq!(armor(&signed), Some(Armor::Signed));
    assert!(
        signed.contains("salut"),
        "a cleartext signature stays readable"
    );

    let opened = cli.open(&signed).await.unwrap();
    assert_eq!(opened.text.trim_end(), "salut 👋");
    let Signature::Valid {
        signer, primary, ..
    } = opened.signature
    else {
        panic!("expected a good signature");
    };
    assert!(signer.contains("signer@example.invalid"), "{signer}");
    assert_eq!(primary, keyring.fingerprint);

    // Altering the text breaks the signature, and the text is not handed over.
    let tampered = signed.replace("salut", "adieu");
    let error = cli.open(&tampered).await.unwrap_err();
    assert!(matches!(error, GpgError::BadSignature(_)), "{error}");
}

#[tokio::test]
async fn encrypts_and_signs_with_a_real_keyring() {
    let Some(keyring) = TempKeyring::create("both") else {
        eprintln!("gpg not installed, skipping");
        return;
    };
    let cli = keyring.cli();
    let me = std::slice::from_ref(&keyring.fingerprint);

    let armored = cli
        .encrypt("top secret", me, Some(&keyring.fingerprint))
        .await
        .unwrap();
    assert_eq!(armor(&armored), Some(Armor::Encrypted));
    let opened = cli.open(&armored).await.unwrap();
    assert_eq!(opened.text, "top secret");
    assert!(
        matches!(opened.signature, Signature::Valid { primary, .. } if primary == keyring.fingerprint)
    );

    // Encrypted without a signature: nothing to verify.
    let armored = cli.encrypt("top secret", me, None).await.unwrap();
    assert_eq!(
        cli.open(&armored).await.unwrap().signature,
        Signature::Unsigned
    );
}

#[tokio::test]
async fn a_signature_by_a_key_outside_the_keyring_cannot_be_checked() {
    let (Some(alice), Some(bob)) = (TempKeyring::create("alice"), TempKeyring::create("bob"))
    else {
        eprintln!("gpg not installed, skipping");
        return;
    };
    let signed = bob.cli().sign("hello", &bob.fingerprint).await.unwrap();
    let opened = alice.cli().open(&signed).await.unwrap();
    assert!(
        matches!(opened.signature, Signature::UnknownKey { .. }),
        "{:?}",
        opened.signature
    );
}
