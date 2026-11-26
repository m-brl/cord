use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::{AuthError, Token, TokenSource};

/// Reads the token from a file that only its owner can read.
#[derive(Debug, Clone)]
pub struct FileTokenSource {
    path: PathBuf,
}

impl FileTokenSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[async_trait]
impl TokenSource for FileTokenSource {
    async fn token(&self) -> Result<Token, AuthError> {
        let io_err = |source: std::io::Error| {
            if source.kind() == std::io::ErrorKind::NotFound {
                AuthError::NotFound(format!("{} does not exist", self.path.display()))
            } else {
                AuthError::Io {
                    path: self.path.clone(),
                    source,
                }
            }
        };
        let metadata = tokio::fs::metadata(&self.path).await.map_err(io_err)?;
        check_permissions(&self.path, &metadata)?;
        let raw = tokio::fs::read_to_string(&self.path)
            .await
            .map_err(io_err)?;
        Token::parse(&raw)
    }
}

#[cfg(unix)]
fn check_permissions(path: &Path, metadata: &std::fs::Metadata) -> Result<(), AuthError> {
    use std::os::unix::fs::PermissionsExt;

    let mode = metadata.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(AuthError::InsecurePermissions {
            path: path.to_owned(),
            mode,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_permissions(_: &Path, _: &std::fs::Metadata) -> Result<(), AuthError> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn temp_file(name: &str, content: &str, mode: u32) -> PathBuf {
        let path = std::env::temp_dir().join(format!("tuicord-auth-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[tokio::test]
    async fn reads_private_file() {
        let path = temp_file("ok", "tok123\n", 0o600);
        let token = FileTokenSource::new(&path).token().await.unwrap();
        assert_eq!(token.expose(), "tok123");
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn rejects_world_readable_file() {
        let path = temp_file("open", "tok123", 0o644);
        let err = FileTokenSource::new(&path).token().await.unwrap_err();
        assert!(matches!(
            err,
            AuthError::InsecurePermissions { mode: 0o644, .. }
        ));
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn missing_file_is_not_found() {
        let err = FileTokenSource::new("/nonexistent/tuicord/token")
            .token()
            .await
            .unwrap_err();
        assert!(matches!(err, AuthError::NotFound(_)));
    }
}
