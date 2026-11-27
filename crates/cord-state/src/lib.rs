//! What cord remembers on this machine, in `$XDG_STATE_HOME/cord/state.db`
//! (or `~/.local/state/cord/state.db`): the login token, and the starred
//! conversations pinned at the top of the sidebar.
//!
//! The file is created readable by its owner only, since it holds the token.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use cord_auth::{AuthError, Token, TokenSource};
use cord_model::Snowflake;
use rusqlite::{Connection, OptionalExtension, params};

/// Schema migrations, applied in order; `PRAGMA user_version` counts those already run.
const MIGRATIONS: &[&str] = &["CREATE TABLE token (
        id    INTEGER PRIMARY KEY CHECK (id = 1),
        value TEXT NOT NULL
    );
    -- A starred guild, or the channel of a starred DM.
    CREATE TABLE stars (
        id         INTEGER PRIMARY KEY,
        position INTEGER NOT NULL
    );"];

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored token: {0}")]
    Token(#[from] AuthError),
    #[error("snowflake {0} out of the database range")]
    IdRange(Snowflake),
}

/// The local state database.
///
/// Queries are short and synchronous: callers must not hold anything across them, and
/// none of them awaits.
#[derive(Debug)]
pub struct StateDb {
    conn: Mutex<Connection>,
}

impl StateDb {
    /// `$XDG_STATE_HOME/cord/state.db` (or `~/.local/state/cord/state.db`).
    pub fn default_path() -> Option<PathBuf> {
        let state = std::env::var_os("XDG_STATE_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })?;
        Some(state.join("cord").join("state.db"))
    }

    /// Opens (or creates, readable by its owner only) the database at `path`.
    pub fn open(path: &Path) -> Result<Self, StateError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        create_private(path)?;
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, StateError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self, StateError> {
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// The saved token, if any.
    pub fn token(&self) -> Result<Option<Token>, StateError> {
        let value: Option<String> = self
            .conn()
            .query_row("SELECT value FROM token WHERE id = 1", [], |row| row.get(0))
            .optional()?;
        Ok(value.map(|raw| Token::parse(&raw)).transpose()?)
    }

    /// Saves the token, replacing the previous one.
    pub fn set_token(&self, token: &Token) -> Result<(), StateError> {
        self.conn().execute(
            "INSERT INTO token (id, value) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET value = excluded.value",
            params![token.expose()],
        )?;
        Ok(())
    }

    /// Forgets the token; `false` if there was none.
    pub fn clear_token(&self) -> Result<bool, StateError> {
        Ok(self.conn().execute("DELETE FROM token", [])? > 0)
    }

    /// Starred guilds and DM channels, the earliest starred first.
    pub fn starred(&self) -> Result<Vec<Snowflake>, StateError> {
        let conn = self.conn();
        let mut statement = conn.prepare_cached("SELECT id FROM stars ORDER BY position")?;
        let ids = statement.query_map([], |row| row.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for id in ids {
            out.push(Snowflake(id? as u64));
        }
        Ok(out)
    }

    /// Stars or unstars `id` (a guild, or the channel of a DM). Starring twice keeps
    /// the first position.
    pub fn set_starred(&self, id: Snowflake, starred: bool) -> Result<(), StateError> {
        let id = sql_id(id)?;
        if starred {
            self.conn().execute(
                "INSERT OR IGNORE INTO stars (id, position)
                 VALUES (?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM stars))",
                params![id],
            )?;
        } else {
            self.conn()
                .execute("DELETE FROM stars WHERE id = ?1", params![id])?;
        }
        Ok(())
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The token kept in the state database. A missing token is [`AuthError::NotFound`], so
/// that a chain moves on to the next source.
#[derive(Debug, Clone)]
pub struct StateTokenSource<D: std::ops::Deref<Target = StateDb> + Send + Sync + std::fmt::Debug>(
    pub D,
);

#[async_trait]
impl<D> TokenSource for StateTokenSource<D>
where
    D: std::ops::Deref<Target = StateDb> + Send + Sync + std::fmt::Debug,
{
    async fn token(&self) -> Result<Token, AuthError> {
        match self.0.token() {
            Ok(Some(token)) => Ok(token),
            Ok(None) => Err(AuthError::NotFound("no token in the state database".into())),
            Err(StateError::Token(error)) => Err(error),
            Err(error) => Err(AuthError::Store(error.to_string())),
        }
    }
}

fn migrate(conn: &mut Connection) -> Result<(), StateError> {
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

/// Snowflakes are stored as integers; every real one fits.
fn sql_id(id: Snowflake) -> Result<i64, StateError> {
    i64::try_from(id.0).map_err(|_| StateError::IdRange(id))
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
    use std::sync::Arc;

    use super::*;

    #[test]
    fn token_round_trip() {
        let db = StateDb::open_in_memory().unwrap();
        assert!(db.token().unwrap().is_none());
        db.set_token(&Token::parse("abc").unwrap()).unwrap();
        db.set_token(&Token::parse("def").unwrap()).unwrap();
        assert_eq!(db.token().unwrap().unwrap().expose(), "def");
        assert!(db.clear_token().unwrap());
        assert!(!db.clear_token().unwrap());
    }

    #[test]
    fn stars_keep_their_order_and_toggle() {
        let db = StateDb::open_in_memory().unwrap();
        db.set_starred(Snowflake(30), true).unwrap();
        db.set_starred(Snowflake(10), true).unwrap();
        db.set_starred(Snowflake(30), true).unwrap();
        assert_eq!(db.starred().unwrap(), [Snowflake(30), Snowflake(10)]);
        db.set_starred(Snowflake(30), false).unwrap();
        assert_eq!(db.starred().unwrap(), [Snowflake(10)]);
    }

    #[tokio::test]
    async fn token_source_reports_a_missing_token_as_not_found() {
        let db = Arc::new(StateDb::open_in_memory().unwrap());
        let source = StateTokenSource(db.clone());
        assert!(matches!(source.token().await, Err(AuthError::NotFound(_))));
        db.set_token(&Token::parse("abc").unwrap()).unwrap();
        assert_eq!(source.token().await.unwrap().expose(), "abc");
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cord-state-{}", std::process::id()));
        let path = dir.join("state.db");
        StateDb::open(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
