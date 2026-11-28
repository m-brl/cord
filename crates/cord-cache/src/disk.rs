//! Messages kept on disk between sessions, the way the Discord client does it.
//!
//! Only recent messages are kept, never whole histories:
//! - each new message received (MESSAGE_CREATE) is stored, and edits and deletions
//!   follow it;
//! - the latest page fetched when a conversation is opened replaces what was stored
//!   for that channel (anything deleted meanwhile disappears);
//! - after every write the channel is trimmed to its save limit: [`RECENT_LIMIT`]
//!   messages for DMs and for the [`OPENED_CAPACITY`] channels opened most recently,
//!   a single message (the latest) for every other channel.
//!
//! Messages are stored as received from Discord, *before* behaviors transform them:
//! text that a behavior decrypts never reaches the disk in clear.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use cord_model::{Event, Message, Snowflake};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// Messages kept per DM or recently opened channel (Discord's `saveLimit`).
pub const RECENT_LIMIT: usize = 25;

/// Messages kept for any other channel: the latest one.
pub const OTHER_LIMIT: usize = 1;

/// Recently opened channels whose messages get [`RECENT_LIMIT`] (Discord keeps 750).
pub const OPENED_CAPACITY: usize = 750;

/// Schema migrations, applied in order; `PRAGMA user_version` counts those already run.
const MIGRATIONS: &[&str] = &["CREATE TABLE messages (
        channel_id INTEGER NOT NULL,
        message_id INTEGER NOT NULL,
        guild_id   INTEGER,
        data       TEXT NOT NULL,
        PRIMARY KEY (channel_id, message_id)
    ) WITHOUT ROWID;
    CREATE INDEX messages_by_guild ON messages (guild_id);
    CREATE TABLE opened_channels (
        channel_id INTEGER PRIMARY KEY,
        guild_id   INTEGER,
        opened_at  INTEGER NOT NULL
    );"];

#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored message: {0}")]
    Json(#[from] serde_json::Error),
    #[error("snowflake {0} out of the database range")]
    IdRange(Snowflake),
}

/// The on-disk message cache, in SQLite.
///
/// Queries are short and synchronous: callers must not hold anything across them, and
/// none of them awaits.
#[derive(Debug)]
pub struct MessageDb {
    conn: Mutex<Connection>,
}

impl MessageDb {
    /// `$XDG_CACHE_HOME/cord/cache.db` (or `~/.cache/cord/cache.db`).
    pub fn default_path() -> Option<PathBuf> {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
        Some(cache.join("cord").join("cache.db"))
    }

    /// Opens (or creates, readable by its owner only) the database at `path`.
    pub fn open(path: &Path) -> Result<Self, DiskError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        create_private(path)?;
        let conn = Connection::open(path)?;
        // Writes happen on every message received: WAL keeps them cheap.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, DiskError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self, DiskError> {
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// The latest stored messages of a channel, newest first (like the API).
    pub fn latest(&self, channel_id: Snowflake, limit: usize) -> Result<Vec<Message>, DiskError> {
        let conn = self.conn();
        let mut statement = conn.prepare_cached(
            "SELECT data FROM messages WHERE channel_id = ?1
             ORDER BY message_id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![sql_id(channel_id)?, limit as i64], |row| {
            row.get::<_, String>(0)
        })?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(serde_json::from_str(&row?)?);
        }
        Ok(messages)
    }

    /// Every stored message, as received, grouped by channel and oldest first within a
    /// channel. A row that no longer decodes (the model changed since it was written) is
    /// left out rather than hiding all the others.
    pub fn all(&self) -> Result<Vec<Message>, DiskError> {
        let conn = self.conn();
        let mut statement =
            conn.prepare_cached("SELECT data FROM messages ORDER BY channel_id, message_id")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut messages = Vec::new();
        for row in rows {
            if let Ok(message) = serde_json::from_str(&row?) {
                messages.push(message);
            }
        }
        Ok(messages)
    }

    /// Marks a channel as opened: from now on it keeps [`RECENT_LIMIT`] messages, until
    /// [`OPENED_CAPACITY`] channels have been opened more recently.
    pub fn record_opened(
        &self,
        channel_id: Snowflake,
        guild_id: Option<Snowflake>,
    ) -> Result<(), DiskError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO opened_channels (channel_id, guild_id, opened_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (channel_id) DO UPDATE
             SET guild_id = excluded.guild_id, opened_at = excluded.opened_at",
            params![sql_id(channel_id)?, opt_sql_id(guild_id)?, now_millis()],
        )?;
        tx.execute(
            "DELETE FROM opened_channels WHERE channel_id NOT IN (
                SELECT channel_id FROM opened_channels
                ORDER BY opened_at DESC, channel_id DESC LIMIT ?1
             )",
            params![OPENED_CAPACITY as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Stores a page fetched over REST (any order). `latest` is the page that ends at
    /// the newest message (no `before`/`after`/`around`): it replaces what was stored
    /// for the channel. `guild_id` is needed because REST messages do not carry it.
    pub fn store_page(
        &self,
        guild_id: Option<Snowflake>,
        channel_id: Snowflake,
        messages: &[Message],
        latest: bool,
    ) -> Result<(), DiskError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if latest {
            tx.execute(
                "DELETE FROM messages WHERE channel_id = ?1",
                params![sql_id(channel_id)?],
            )?;
        }
        for message in messages.iter().filter(|m| m.channel_id == channel_id) {
            put(&tx, guild_id, message)?;
        }
        trim(&tx, guild_id, channel_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Follows a gateway event (as received, before behaviors). Other events are ignored.
    pub fn apply(&self, event: &Event) -> Result<(), DiskError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        match event {
            Event::MessageCreate(message) => {
                put(&tx, message.guild_id, message)?;
                trim(&tx, message.guild_id, message.channel_id)?;
            }
            Event::MessageUpdate(update) => {
                // Only messages already stored are updated: an edit is not a new message.
                let stored: Option<(String, Option<i64>)> = tx
                    .query_row(
                        "SELECT data, guild_id FROM messages
                         WHERE channel_id = ?1 AND message_id = ?2",
                        params![sql_id(update.channel_id)?, sql_id(update.id)?],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                if let Some((data, guild_id)) = stored {
                    let mut message: Message = serde_json::from_str(&data)?;
                    message.apply_update(update);
                    let guild_id = guild_id.map(|id| Snowflake(id as u64));
                    put(&tx, guild_id, &message)?;
                }
            }
            Event::MessageDelete(d) => delete_messages(&tx, d.channel_id, &[d.id])?,
            Event::MessageDeleteBulk(d) => delete_messages(&tx, d.channel_id, &d.ids)?,
            Event::ChannelDelete(c) | Event::ThreadDelete(c) => {
                let id = sql_id(c.id)?;
                tx.execute("DELETE FROM messages WHERE channel_id = ?1", params![id])?;
                tx.execute(
                    "DELETE FROM opened_channels WHERE channel_id = ?1",
                    params![id],
                )?;
            }
            // An outage is not a departure: the guild will come back.
            Event::GuildDelete(g) if !g.unavailable => {
                let id = sql_id(g.id)?;
                tx.execute("DELETE FROM messages WHERE guild_id = ?1", params![id])?;
                tx.execute(
                    "DELETE FROM opened_channels WHERE guild_id = ?1",
                    params![id],
                )?;
            }
            _ => return Ok(()),
        }
        tx.commit()?;
        Ok(())
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic mid-query leaves SQLite consistent (each write is a transaction).
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn put(
    tx: &Transaction<'_>,
    guild_id: Option<Snowflake>,
    message: &Message,
) -> Result<(), DiskError> {
    tx.prepare_cached(
        "INSERT INTO messages (channel_id, message_id, guild_id, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (channel_id, message_id) DO UPDATE
         SET guild_id = excluded.guild_id, data = excluded.data",
    )?
    .execute(params![
        sql_id(message.channel_id)?,
        sql_id(message.id)?,
        opt_sql_id(guild_id.or(message.guild_id))?,
        serde_json::to_string(message)?,
    ])?;
    Ok(())
}

/// Keeps only the newest messages of the channel, up to its save limit.
fn trim(
    tx: &Transaction<'_>,
    guild_id: Option<Snowflake>,
    channel_id: Snowflake,
) -> Result<(), DiskError> {
    let channel = sql_id(channel_id)?;
    let opened = tx
        .query_row(
            "SELECT 1 FROM opened_channels WHERE channel_id = ?1",
            params![channel],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let limit = if guild_id.is_none() || opened {
        RECENT_LIMIT
    } else {
        OTHER_LIMIT
    };
    tx.prepare_cached(
        "DELETE FROM messages WHERE channel_id = ?1 AND message_id NOT IN (
            SELECT message_id FROM messages WHERE channel_id = ?1
            ORDER BY message_id DESC LIMIT ?2
         )",
    )?
    .execute(params![channel, limit as i64])?;
    Ok(())
}

fn delete_messages(
    tx: &Transaction<'_>,
    channel_id: Snowflake,
    ids: &[Snowflake],
) -> Result<(), DiskError> {
    let mut statement =
        tx.prepare_cached("DELETE FROM messages WHERE channel_id = ?1 AND message_id = ?2")?;
    let channel = sql_id(channel_id)?;
    for id in ids {
        statement.execute(params![channel, sql_id(*id)?])?;
    }
    Ok(())
}

/// Snowflakes are stored as integers so that SQLite orders them; every real one fits.
fn sql_id(id: Snowflake) -> Result<i64, DiskError> {
    i64::try_from(id.0).map_err(|_| DiskError::IdRange(id))
}

fn opt_sql_id(id: Option<Snowflake>) -> Result<Option<i64>, DiskError> {
    id.map(sql_id).transpose()
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn migrate(conn: &mut Connection) -> Result<(), DiskError> {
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

/// Creates the file with mode 0600 if it does not exist yet (SQLite would use the umask):
/// it holds private conversations.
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
