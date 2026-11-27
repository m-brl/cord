use std::ffi::OsString;
use std::fmt::Debug;
use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::{Fingerprint, GpgError};

/// The OpenPGP operations the module needs. [`GpgCli`] is the real one; tests use fakes.
#[async_trait]
pub trait Cipher: Send + Sync + Debug {
    /// Encrypts `plaintext` for every recipient, as ASCII armor.
    async fn encrypt(
        &self,
        plaintext: &str,
        recipients: &[Fingerprint],
    ) -> Result<String, GpgError>;

    /// Decrypts an ASCII-armored message with a secret key of the keyring.
    async fn decrypt(&self, armored: &str) -> Result<String, GpgError>;

    /// Whether the keyring holds a public key with this fingerprint.
    async fn has_public_key(&self, fingerprint: &Fingerprint) -> Result<bool, GpgError>;
}

/// Runs the `gpg` binary, so the user's own keyring and gpg-agent are used.
///
/// Passphrases are asked by gpg-agent's pinentry, never by this process.
#[derive(Debug, Clone)]
pub struct GpgCli {
    program: OsString,
    homedir: Option<PathBuf>,
}

impl Default for GpgCli {
    fn default() -> Self {
        Self {
            program: "gpg".into(),
            homedir: None,
        }
    }
}

impl GpgCli {
    pub fn new() -> Self {
        Self::default()
    }

    /// Binary to run instead of `gpg` from `PATH`.
    pub fn program(mut self, program: impl Into<OsString>) -> Self {
        self.program = program.into();
        self
    }

    /// Keyring directory instead of the default (`$GNUPGHOME` or `~/.gnupg`).
    pub fn homedir(mut self, homedir: impl Into<PathBuf>) -> Self {
        self.homedir = Some(homedir.into());
        self
    }

    /// Runs gpg with `args`, feeding `input` on stdin; returns stdout on success.
    async fn run(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>, GpgError> {
        let mut command = Command::new(&self.program);
        if let Some(homedir) = &self.homedir {
            command.arg("--homedir").arg(homedir);
        }
        command
            .args(["--batch", "--no-tty", "--quiet"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn()?;

        let mut stdin = child.stdin.take().expect("stdin is piped");
        // Write and read concurrently: gpg may fill its stdout before reading all input.
        let write = async move {
            let result = stdin.write_all(input).await;
            drop(stdin);
            result
        };
        let (written, output) = tokio::join!(write, child.wait_with_output());
        let output = output?;
        if !output.status.success() {
            return Err(GpgError::Gpg {
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            });
        }
        written?;
        Ok(output.stdout)
    }
}

#[async_trait]
impl Cipher for GpgCli {
    async fn encrypt(
        &self,
        plaintext: &str,
        recipients: &[Fingerprint],
    ) -> Result<String, GpgError> {
        // The link pins an exact fingerprint chosen by the user: that is the trust
        // decision, so the web of trust is not consulted.
        let mut args = vec!["--armor", "--trust-model", "always", "--encrypt"];
        for recipient in recipients {
            args.extend(["--recipient", recipient.as_str()]);
        }
        let armored = self.run(&args, plaintext.as_bytes()).await?;
        String::from_utf8(armored).map_err(|_| GpgError::NotUtf8)
    }

    async fn decrypt(&self, armored: &str) -> Result<String, GpgError> {
        let plaintext = self.run(&["--decrypt"], armored.as_bytes()).await?;
        String::from_utf8(plaintext).map_err(|_| GpgError::NotUtf8)
    }

    async fn has_public_key(&self, fingerprint: &Fingerprint) -> Result<bool, GpgError> {
        match self
            .run(&["--with-colons", "--list-keys", fingerprint.as_str()], b"")
            .await
        {
            Ok(listing) => Ok(String::from_utf8_lossy(&listing)
                .lines()
                .any(|line| line.starts_with("pub:"))),
            // gpg exits with an error when no key matches.
            Err(GpgError::Gpg { .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }
}
