use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use cord_model::Snowflake;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{Fingerprint, GpgError};

/// Schema migrations, applied in order; `PRAGMA user_version` counts those already run.
const MIGRATIONS: &[&str] = &["CREATE TABLE gpg_links (
        user_id     TEXT PRIMARY KEY,
        fingerprint TEXT NOT NULL,
        created_at  INTEGER NOT NULL
    );"];

/// One user ↔ key link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub user_id: Snowflake,
    pub fingerprint: Fingerprint,
}

/// The links between Discord users and keys of the local GPG keyring, in SQLite.
///
/// Queries are short and synchronous: callers must not hold anything across them, and
/// none of them awaits.
#[derive(Debug)]
pub struct LinkStore {
    conn: Mutex<Connection>,
}

impl LinkStore {
    /// `$XDG_DATA_HOME/cord/cord.db` (or `~/.local/share/cord/cord.db`).
    pub fn default_path() -> Option<PathBuf> {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })?;
        Some(data.join("cord").join("cord.db"))
    }

    /// Opens (or creates, readable by its owner only) the database at `path`.
    pub fn open(path: &Path) -> Result<Self, GpgError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        create_private(path)?;
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, GpgError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self, GpgError> {
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Links `user_id` to `fingerprint`, replacing any previous link of that user.
    pub fn link(&self, user_id: Snowflake, fingerprint: &Fingerprint) -> Result<(), GpgError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.conn().execute(
            "INSERT INTO gpg_links (user_id, fingerprint, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (user_id) DO UPDATE
             SET fingerprint = excluded.fingerprint, created_at = excluded.created_at",
            params![user_id.to_string(), fingerprint.as_str(), now as i64],
        )?;
        Ok(())
    }

    /// Removes the link of `user_id`; `false` if there was none.
    pub fn unlink(&self, user_id: Snowflake) -> Result<bool, GpgError> {
        let removed = self.conn().execute(
            "DELETE FROM gpg_links WHERE user_id = ?1",
            params![user_id.to_string()],
        )?;
        Ok(removed > 0)
    }

    pub fn get(&self, user_id: Snowflake) -> Result<Option<Fingerprint>, GpgError> {
        let raw: Option<String> = self
            .conn()
            .query_row(
                "SELECT fingerprint FROM gpg_links WHERE user_id = ?1",
                params![user_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|raw| raw.parse()).transpose()
    }

    /// Every link, by user id.
    pub fn list(&self) -> Result<Vec<Link>, GpgError> {
        let conn = self.conn();
        let mut statement = conn.prepare("SELECT user_id, fingerprint FROM gpg_links")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut links = Vec::new();
        for row in rows {
            let (user_id, fingerprint) = row?;
            let user_id = user_id.parse().map_err(|_| {
                rusqlite::Error::InvalidColumnType(0, "user_id".into(), rusqlite::types::Type::Text)
            })?;
            links.push(Link {
                user_id,
                fingerprint: fingerprint.parse()?,
            });
        }
        links.sort_by_key(|link| link.user_id);
        Ok(links)
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        // A panic mid-query leaves SQLite consistent (each statement is atomic).
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn migrate(conn: &mut Connection) -> Result<(), GpgError> {
    let tx = conn.transaction()?;
    let applied: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let applied = usize::try_from(applied).unwrap_or(0);
    for migration in MIGRATIONS.iter().skip(applied) {
        tx.execute_batch(migration)?;
    }
    tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
    tx.commit()?;
    Ok(())
}

/// Creates the file with mode 0600 if it does not exist yet (SQLite would use the umask).
#[cfg(unix)]
fn create_private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map(drop)
}

#[cfg(not(unix))]
fn create_private(_: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fpr(c: char) -> Fingerprint {
        c.to_string().repeat(40).parse().unwrap()
    }

    #[test]
    fn link_get_replace_unlink() {
        let store = LinkStore::open_in_memory().unwrap();
        assert_eq!(store.get(Snowflake(1)).unwrap(), None);

        store.link(Snowflake(1), &fpr('A')).unwrap();
        assert_eq!(store.get(Snowflake(1)).unwrap(), Some(fpr('A')));

        store.link(Snowflake(1), &fpr('B')).unwrap();
        assert_eq!(store.get(Snowflake(1)).unwrap(), Some(fpr('B')));

        assert!(store.unlink(Snowflake(1)).unwrap());
        assert!(!store.unlink(Snowflake(1)).unwrap());
        assert_eq!(store.get(Snowflake(1)).unwrap(), None);
    }

    #[test]
    fn list_is_sorted_and_keeps_large_snowflakes() {
        let store = LinkStore::open_in_memory().unwrap();
        let big = Snowflake(u64::MAX);
        store.link(big, &fpr('C')).unwrap();
        store.link(Snowflake(7), &fpr('D')).unwrap();
        let users: Vec<_> = store
            .list()
            .unwrap()
            .into_iter()
            .map(|l| l.user_id)
            .collect();
        assert_eq!(users, vec![Snowflake(7), big]);
    }

    #[test]
    fn reopening_keeps_links_and_private_mode() {
        let dir = std::env::temp_dir().join(format!("cord-gpg-store-{}", std::process::id()));
        let path = dir.join("nested").join("cord.db");
        let _ = std::fs::remove_dir_all(&dir);

        LinkStore::open(&path)
            .unwrap()
            .link(Snowflake(3), &fpr('E'))
            .unwrap();
        let store = LinkStore::open(&path).unwrap();
        assert_eq!(store.get(Snowflake(3)).unwrap(), Some(fpr('E')));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
