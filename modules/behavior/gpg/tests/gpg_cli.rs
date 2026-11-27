//! Round trip through the real `gpg` binary, in a throwaway keyring.
//! Skipped (passes trivially) when `gpg` is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;

use cord_gpg::{Cipher, Fingerprint, GpgCli, is_encrypted};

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
        .encrypt(plaintext, std::slice::from_ref(&keyring.fingerprint))
        .await
        .unwrap();
    assert!(is_encrypted(&armored), "{armored}");
    assert!(!armored.contains("secret"));
    assert_eq!(cli.decrypt(&armored).await.unwrap(), plaintext);

    let error = cli.encrypt("x", &[unknown]).await.unwrap_err();
    assert!(matches!(error, cord_gpg::GpgError::Gpg { .. }), "{error}");
}
