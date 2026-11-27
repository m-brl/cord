use std::ffi::OsString;
use std::fmt::Debug;
use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::signature::parse_status;
use crate::{Fingerprint, GpgError, Opened, Signature};

/// The OpenPGP operations the module needs. [`GpgCli`] is the real one; tests use fakes.
#[async_trait]
pub trait Cipher: Send + Sync + Debug {
    /// Encrypts `plaintext` for every recipient, as ASCII armor; also signed with the
    /// key of `signer` when there is one.
    async fn encrypt(
        &self,
        plaintext: &str,
        recipients: &[Fingerprint],
        signer: Option<&Fingerprint>,
    ) -> Result<String, GpgError>;

    /// Signs `plaintext` with the key of `signer`, leaving it readable (a cleartext
    /// signature, armored).
    async fn sign(&self, plaintext: &str, signer: &Fingerprint) -> Result<String, GpgError>;

    /// Opens an armored message, encrypted and/or signed, and says what is known of its
    /// signature. A signature that is bad, expired or revoked is an error.
    async fn open(&self, armored: &str) -> Result<Opened, GpgError>;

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
        let output = self.exec(args, input).await?;
        if !output.status.success() {
            return Err(failure(&output));
        }
        Ok(output.stdout)
    }

    /// Runs gpg with `args`, feeding `input` on stdin; whatever the exit status.
    async fn exec(&self, args: &[&str], input: &[u8]) -> Result<std::process::Output, GpgError> {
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
        // A gpg that failed early stops reading: a broken pipe is then no news.
        if output.status.success() {
            written?;
        }
        Ok(output)
    }
}

/// `gpg` ran but failed: its own explanation, without the machine-readable status lines.
fn failure(output: &std::process::Output) -> GpgError {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let human: Vec<_> = stderr
        .lines()
        .filter(|line| !line.starts_with("[GNUPG:] "))
        .collect();
    GpgError::Gpg {
        code: output.status.code(),
        stderr: human.join("\n").trim().to_owned(),
    }
}

#[async_trait]
impl Cipher for GpgCli {
    async fn encrypt(
        &self,
        plaintext: &str,
        recipients: &[Fingerprint],
        signer: Option<&Fingerprint>,
    ) -> Result<String, GpgError> {
        // The link pins an exact fingerprint chosen by the user: that is the trust
        // decision, so the web of trust is not consulted.
        let mut args = vec!["--armor", "--trust-model", "always", "--encrypt"];
        for recipient in recipients {
            args.extend(["--recipient", recipient.as_str()]);
        }
        if let Some(signer) = signer {
            args.extend(["--sign", "--local-user", signer.as_str()]);
        }
        let armored = self.run(&args, plaintext.as_bytes()).await?;
        String::from_utf8(armored).map_err(|_| GpgError::NotUtf8)
    }

    async fn sign(&self, plaintext: &str, signer: &Fingerprint) -> Result<String, GpgError> {
        let args = ["--armor", "--clearsign", "--local-user", signer.as_str()];
        let armored = self.run(&args, plaintext.as_bytes()).await?;
        String::from_utf8(armored).map_err(|_| GpgError::NotUtf8)
    }

    async fn open(&self, armored: &str) -> Result<Opened, GpgError> {
        let output = self
            .exec(&["--status-fd", "2", "--decrypt"], armored.as_bytes())
            .await?;
        // gpg exits with an error on a bad signature but still prints the text: the
        // signature is judged first, so that the text is never handed over with it.
        let status = String::from_utf8_lossy(&output.stderr);
        let signature = parse_status(&status)?;
        // A signature by a key that is not in the keyring also makes gpg exit with an
        // error, with the text printed all the same: that case is not a failure.
        let unverifiable = matches!(signature, Signature::UnknownKey { .. })
            && !status.lines().any(|line| {
                line.starts_with("[GNUPG:] DECRYPTION_FAILED") || line.starts_with("[GNUPG:] ERROR")
            });
        if !output.status.success() && !unverifiable {
            return Err(failure(&output));
        }
        let text = String::from_utf8(output.stdout).map_err(|_| GpgError::NotUtf8)?;
        Ok(Opened { text, signature })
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
