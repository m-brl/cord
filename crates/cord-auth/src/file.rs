use std::path::{Path, PathBuf};

use async_trait::async_trait;
use tokio::io::AsyncWriteExt;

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

impl FileTokenSource {
    /// Saves `token` in the file, readable by its owner only (the directory is created).
    pub async fn write(&self, token: &Token) -> Result<(), AuthError> {
        let io = |source| AuthError::Io {
            path: self.path.clone(),
            source,
        };
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(io)?;
        }
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&self.path).await.map_err(io)?;
        // A file that already existed keeps its old mode: tighten it before the token goes in.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .await
                .map_err(io)?;
        }
        file.write_all(token.expose().as_bytes())
            .await
            .map_err(io)?;
        file.flush().await.map_err(io)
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
        let path = std::env::temp_dir().join(format!("cord-auth-{}-{name}", std::process::id()));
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
    async fn writes_a_file_only_its_owner_can_read() {
        let dir = std::env::temp_dir().join(format!("cord-auth-{}-dir", std::process::id()));
        let source = FileTokenSource::new(dir.join("nested").join("token"));
        // An older, world-readable token file is tightened, not trusted.
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(source.path(), "old").unwrap();
        std::fs::set_permissions(source.path(), std::fs::Permissions::from_mode(0o644)).unwrap();

        source
            .write(&Token::parse("tok456").unwrap())
            .await
            .unwrap();

        let mode = std::fs::metadata(source.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(source.token().await.unwrap().expose(), "tok456");
        std::fs::remove_dir_all(dir).unwrap();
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
        let err = FileTokenSource::new("/nonexistent/cord/token")
            .token()
            .await
            .unwrap_err();
        assert!(matches!(err, AuthError::NotFound(_)));
    }
}
