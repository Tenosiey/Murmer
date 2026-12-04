//! Database connection, schema initialization and domain-specific queries.
//!
//! Persistence uses an embedded SQLite database. The connection runs on a
//! dedicated thread (via `tokio-rusqlite`); [`Db`] is a cheap clonable handle
//! that serializes all queries onto that thread.
//!
//! Channels are identified by an auto-incrementing integer `id`. The `name`
//! column remains for display purposes. Messages reference channels via
//! `channel_id`.
//!
//! Submodules group queries by domain and document themselves.

mod audit;
mod automod;
mod channel_keys;
mod channel_overrides;
mod channels;
mod chat_settings;
mod direct_messages;
mod emojis;
mod identity;
mod invites;
mod maintenance;
mod messages;
mod moderation;
mod pins;
mod polls;
mod reactions;
mod read_markers;
mod reports;
mod roles;
mod scheduled;
mod screenshare;
mod soundboard;
mod stats;
mod uploads;
mod users;
mod voice_defaults;
mod wiki;

pub use audit::*;
pub use automod::*;
pub use channel_keys::*;
pub use channel_overrides::*;
pub use channels::*;
pub use chat_settings::*;
pub use direct_messages::*;
pub use emojis::*;
pub use identity::*;
pub use invites::*;
pub use maintenance::*;
pub use messages::*;
pub use moderation::*;
pub use pins::*;
pub use polls::*;
pub use reactions::*;
pub use read_markers::*;
pub use reports::*;
pub use roles::*;
pub use scheduled::*;
pub use screenshare::*;
pub use soundboard::*;
pub use stats::*;
pub use uploads::*;
pub use users::*;
pub use voice_defaults::*;
pub use wiki::*;

use rusqlite::OptionalExtension;
use std::path::Path;
use tracing::error;

/// Handle to the SQLite connection thread. Clonable and shared across tasks.
pub type Db = tokio_rusqlite::Connection;
/// Error type returned by all database operations.
pub type DbError = tokio_rusqlite::Error;

/// Runs a closure on the connection thread with the error type pinned to
/// [`rusqlite::Error`], which the generic `Connection::call` cannot infer
/// when a closure never propagates an error.
pub trait DbCall {
    fn call_db<F, R>(&self, f: F) -> impl std::future::Future<Output = Result<R, DbError>> + Send
    where
        F: FnOnce(&mut rusqlite::Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static;
}

impl DbCall for Db {
    async fn call_db<F, R>(&self, f: F) -> Result<R, DbError>
    where
        F: FnOnce(&mut rusqlite::Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        // Every query in the process funnels through here, so this is the
        // one place database latency can be measured without a timer at
        // every call site. What is timed is the wait a caller actually
        // experiences, the queue for the connection thread included — see
        // [`crate::metrics::db_call`].
        let started = std::time::Instant::now();
        let result = self.call(f).await;
        crate::metrics::db_call(started.elapsed());
        result
    }
}

/// Read one value from the generic `server_settings` key-value table.
fn read_setting(conn: &rusqlite::Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.prepare_cached("SELECT value FROM server_settings WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()
}

/// Upsert one value in the generic `server_settings` key-value table.
fn write_setting(conn: &rusqlite::Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO server_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )?
    .execute([key, value])?;
    Ok(())
}

/// Timestamps are stored as RFC 3339 TEXT in UTC so they parse back into
/// `chrono::DateTime<Utc>` and sort correctly as strings.
const NOW_UTC: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";

/// Open (or create) the SQLite database at `db_path` and ensure the schema
/// exists. Parent directories are created if missing.
#[tracing::instrument(skip(db_path))]
pub async fn init(db_path: &str) -> Result<Db, DbError> {
    if let Some(parent) = Path::new(db_path).parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            error!("failed to create database directory: {e}");
            DbError::Error(rusqlite::Error::InvalidPath(parent.to_path_buf()))
        })?;
    }

    let conn = Db::open(db_path).await?;

    conn.call_db(|conn| {
        // WAL keeps readers non-blocking; the busy timeout covers the rare
        // moment a checkpoint holds the write lock.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // Zero freed content, so a deleted message or DM is gone from the file
        // rather than left for `strings` to find in a copy or backup. `FAST`
        // skips pages that would cost extra I/O, which is exactly the gap a
        // leaked database falls through, so it is `ON`.
        conn.pragma_update(None, "secure_delete", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;

        // Every query in the process shares this one connection, so its page
        // cache is the only one there is. SQLite's 2 MB default is small for a
        // server that repeatedly reads the same channel/role/message pages;
        // the negative value means "kibibytes" rather than "pages".
        conn.pragma_update(None, "cache_size", -16_000)?;
        // Read pages straight out of the page cache instead of copying them
        // through a read() syscall. Capped at 256 MB, and it is only an upper
        // bound — SQLite maps what the file actually needs.
        conn.pragma_update(None, "mmap_size", 268_435_456i64)?;
        // Sorting and the FTS merge use temporary b-trees; keeping them in
        // memory avoids writing scratch files under the database directory.
        conn.pragma_update(None, "temp_store", "MEMORY")?;

        // Prepared statements are cached per connection (see the `prepare_cached`
        // call sites in the db submodules). The default capacity of 16 is well
        // below the number of distinct statements this schema uses, which would
        // make the cache thrash and silently re-compile the hot queries.
        conn.set_prepared_statement_cache_capacity(128);
        Ok(())
    })
    .await?;

    run_schema(&conn).await.map_err(|e| {
        error!("Failed to initialize database schema: {e}");
        e
    })?;

    Ok(conn)
}

/// Fold the write-ahead log back into the main database file and truncate it.
///
/// Until this runs, recent writes live only in `murmer.db-wal`, so a copy of
/// `murmer.db` alone is empty or stale. SQLite's own auto-checkpoint waits for
/// 1000 pages, which a small server may not write for days, and the process
/// exits without closing the connection that would checkpoint on its own.
pub async fn checkpoint(db: &Db) -> Result<(), DbError> {
    db.call_db(|conn| {
        // Returns (busy, wal pages, checkpointed pages); with one connection
        // nothing can hold it busy, so the row carries nothing worth acting on.
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    })
    .await
}

/// Checkpoint every few minutes, so a file copy taken while the server runs
/// lags by at most that much rather than by everything since startup.
pub fn spawn_checkpoint(db: Db) {
    tokio::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_secs(CHECKPOINT_INTERVAL_SECONDS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if let Err(e) = checkpoint(&db).await {
                error!("WAL checkpoint failed: {e}");
            }
        }
    });
}

const CHECKPOINT_INTERVAL_SECONDS: u64 = 300;

/// Add `column` to `table` if it does not exist yet. SQLite has no
/// `ADD COLUMN IF NOT EXISTS`, so the schema is inspected first.
fn ensure_column(
    conn: &rusqlite::Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> rusqlite::Result<()> {
    let exists: i64 = conn.query_row(
        // `xinfo`, because `table_info` leaves generated columns out.
        &format!("SELECT COUNT(*) FROM pragma_table_xinfo('{table}') WHERE name = ?1"),
        [column],
        |row| row.get(0),
    )?;
    if exists == 0 {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition};"
        ))?;
    }
    Ok(())
}

/// Create any missing tables, indexes and triggers, and backfill the
/// full-text index. Idempotent; runs on every startup so schema additions
/// apply to existing databases.
pub async fn run_schema(db: &Db) -> Result<(), DbError> {
    db.call_db(|conn| {
        conn.execute_batch(&format!(
            r#"CREATE TABLE IF NOT EXISTS categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS channels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    description TEXT NOT NULL DEFAULT '',
    position INTEGER NOT NULL DEFAULT 0,
    e2ee INTEGER NOT NULL DEFAULT 0
);
-- `breakout_parent` is the voice channel a breakout room was split off
-- from, and NULL for every ordinary channel. Rooms are ephemeral: the sweep
-- further down deletes them on every startup.
CREATE TABLE IF NOT EXISTS voice_channels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    quality TEXT NOT NULL DEFAULT 'standard',
    bitrate INTEGER,
    category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    position INTEGER NOT NULL DEFAULT 0,
    breakout_parent INTEGER,
    user_limit INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_id INTEGER NOT NULL REFERENCES channels(id),
    content TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_messages_channel_id ON messages (channel_id);
CREATE TABLE IF NOT EXISTS reactions (
    message_id INTEGER NOT NULL,
    user_name TEXT NOT NULL,
    emoji TEXT NOT NULL,
    PRIMARY KEY (message_id, user_name, emoji)
);
CREATE TABLE IF NOT EXISTS poll_votes (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    user_name TEXT NOT NULL,
    option INTEGER NOT NULL,
    PRIMARY KEY (message_id, user_name)
);
CREATE TABLE IF NOT EXISTS roles (
    public_key TEXT PRIMARY KEY,
    role TEXT NOT NULL,
    color TEXT
);
CREATE TABLE IF NOT EXISTS role_definitions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    color TEXT,
    permissions INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL DEFAULT 0,
    is_default INTEGER NOT NULL DEFAULT 0,
    is_owner INTEGER NOT NULL DEFAULT 0,
    icon TEXT
);
CREATE TABLE IF NOT EXISTS user_roles (
    public_key TEXT NOT NULL,
    role_id INTEGER NOT NULL REFERENCES role_definitions(id) ON DELETE CASCADE,
    PRIMARY KEY (public_key, role_id)
);
CREATE INDEX IF NOT EXISTS idx_user_roles_role_id ON user_roles (role_id);
CREATE TABLE IF NOT EXISTS channel_overrides (
    channel_kind TEXT NOT NULL,
    channel_id INTEGER NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT NOT NULL,
    target_label TEXT NOT NULL DEFAULT '',
    allow INTEGER NOT NULL DEFAULT 0,
    deny INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (channel_kind, channel_id, target_type, target_id)
);
-- Wrapped keys of end-to-end encrypted channels. Every row is one channel
-- key sealed for one member; the server can open none of them. `epoch`
-- versions the key, so removing a member is a matter of opening a new epoch
-- and not wrapping it for them.
CREATE TABLE IF NOT EXISTS channel_keys (
    channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    epoch INTEGER NOT NULL,
    recipient_key TEXT NOT NULL,
    sender_key TEXT NOT NULL,
    nonce TEXT NOT NULL,
    wrapped_key TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC}),
    PRIMARY KEY (channel_id, epoch, recipient_key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS user_keys (
    user_name TEXT PRIMARY KEY,
    public_key TEXT NOT NULL,
    avatar TEXT NOT NULL DEFAULT '',
    display_name TEXT NOT NULL DEFAULT '',
    nickname TEXT NOT NULL DEFAULT '',
    about TEXT NOT NULL DEFAULT '',
    status_text TEXT NOT NULL DEFAULT '',
    status_expires_at INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
-- Roles, bans and mutes key on the public key and are resolved back to an
-- account name; without this each such lookup scans the whole table.
CREATE INDEX IF NOT EXISTS idx_user_keys_public_key ON user_keys (public_key);
CREATE TABLE IF NOT EXISTS bans (
    public_key TEXT PRIMARY KEY,
    user_name TEXT NOT NULL,
    banned_by TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
-- `is_banned` matches on the name as well as the key, and runs on every
-- authentication; without this the name arm scans the whole table.
CREATE INDEX IF NOT EXISTS idx_bans_user_name ON bans (user_name);
CREATE TABLE IF NOT EXISTS mutes (
    public_key TEXT PRIMARY KEY,
    user_name TEXT NOT NULL,
    muted_by TEXT NOT NULL DEFAULT '',
    muted_until TEXT,
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
CREATE TABLE IF NOT EXISTS direct_messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sender TEXT NOT NULL,
    recipient TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
CREATE INDEX IF NOT EXISTS idx_direct_messages_participants
    ON direct_messages (sender, recipient, id);
CREATE TABLE IF NOT EXISTS pins (
    message_id INTEGER PRIMARY KEY,
    channel_id INTEGER NOT NULL,
    pinned_by TEXT NOT NULL DEFAULT '',
    pinned_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
CREATE INDEX IF NOT EXISTS idx_pins_channel_id ON pins (channel_id);
CREATE TABLE IF NOT EXISTS emojis (
    name TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    uploaded_by TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
CREATE TABLE IF NOT EXISTS bots (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    owner_key TEXT NOT NULL DEFAULT '',
    permissions INTEGER NOT NULL DEFAULT 0,
    description TEXT NOT NULL DEFAULT '',
    active INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT ({NOW_UTC})
);
INSERT OR IGNORE INTO channels (name) VALUES ('general');
"#
        ))?;

        // A message's author and send time, read out of its JSON by SQLite
        // instead of by every query that filters on them: search, retention
        // and `from:`/`before:` each parsed every row of the table on the one
        // connection thread. VIRTUAL, so they cost no storage, need no
        // backfill and can never disagree with `content`; the indexes are
        // what make them cheap. `sent_at` is a Julian day number, so rows
        // stamped `…Z` and `…+00:00` compare correctly. The GLOB guard keeps
        // `julianday('now')`, which SQLite refuses in an index, out of reach
        // of a crafted timestamp.
        ensure_column(
            conn,
            "messages",
            "author",
            "TEXT GENERATED ALWAYS AS (CASE WHEN json_valid(content) \
             THEN json_extract(content, '$.user') END) VIRTUAL",
        )?;
        ensure_column(
            conn,
            "messages",
            "sent_at",
            "REAL GENERATED ALWAYS AS (CASE WHEN json_valid(content) \
             AND json_extract(content, '$.timestamp') GLOB '[0-9]*' \
             THEN julianday(json_extract(content, '$.timestamp')) END) VIRTUAL",
        )?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_messages_channel_sent ON messages (channel_id, sent_at);
             CREATE INDEX IF NOT EXISTS idx_messages_channel_author ON messages (channel_id, author);
             CREATE INDEX IF NOT EXISTS idx_messages_sent ON messages (sent_at);",
        )?;

        conn.execute_batch(&invites::invites_schema())?;
        conn.execute_batch(&reports::reports_schema())?;
        conn.execute_batch(&stats::stats_schema())?;
        conn.execute_batch(&audit::audit_schema())?;
        conn.execute_batch(&automod::automod_schema())?;
        conn.execute_batch(&wiki::wiki_schema())?;
        conn.execute_batch(&soundboard::soundboard_schema())?;
        // Depends on `channels`, created above: a scheduled message references
        // the channel it is bound for.
        conn.execute_batch(&scheduled::scheduled_schema())?;
        // Its trigger hangs off `messages`, created above.
        conn.execute_batch(uploads::uploads_schema())?;
        // Depends on `direct_messages`, created above: it indexes it and seeds
        // the DM markers from it.
        read_markers::read_markers_schema(conn)?;

        // Seed built-in roles and migrate any legacy single-role assignments
        // into role_definitions/user_roles. Runs once (marker-guarded); depends
        // on server_settings, created by stats_schema above.
        roles::migrate_roles(conn)?;
        // Grant the soundboard flags to pre-soundboard databases so an existing
        // server behaves like a freshly seeded one. Marker-guarded, runs once.
        roles::migrate_soundboard_permissions(conn)?;
        // Grant the nickname flag to roles that already moderate members, so
        // an existing server's moderators keep the capability set they had
        // when nicknames shipped. Marker-guarded, runs once.
        roles::migrate_nickname_permissions(conn)?;
        // Give the audit log to roles that already administer the server, so
        // an existing server can read it without an owner hand-editing every
        // role first. Marker-guarded, runs once.
        roles::migrate_audit_log_permissions(conn)?;
        // And the same for the invite flag, which shipped with server-issued
        // invite codes. Marker-guarded, runs once.
        roles::migrate_invite_permissions(conn)?;
        // And for group mentions, which shipped after them. Marker-guarded,
        // runs once.
        roles::migrate_group_mention_permissions(conn)?;
        // And for moving members between voice channels.
        roles::migrate_move_members_permissions(conn)?;

        // Columns added after a table first shipped; CREATE TABLE IF NOT
        // EXISTS does not extend existing tables.
        ensure_column(conn, "channels", "position", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(
            conn,
            "voice_channels",
            "position",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(conn, "user_keys", "avatar", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(conn, "channels", "e2ee", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(conn, "role_definitions", "icon", "TEXT")?;
        ensure_column(
            conn,
            "user_keys",
            "display_name",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column(conn, "user_keys", "about", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(conn, "user_keys", "nickname", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(conn, "user_keys", "status_text", "TEXT NOT NULL DEFAULT ''")?;
        // 0 is "never expires", which is what an empty status already means.
        ensure_column(
            conn,
            "user_keys",
            "status_expires_at",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            conn,
            "user_stats",
            "sounds_played",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        // Empty is "no post-quantum keys published", true of every
        // existing member until their client next connects.
        ensure_column(conn, "user_keys", "pq_keys", "TEXT NOT NULL DEFAULT ''")?;
        // Nullable on purpose: NULL is "not a breakout room", which is what
        // every existing row is.
        ensure_column(conn, "voice_channels", "breakout_parent", "INTEGER")?;
        // 0 is "no limit of its own", which is what every existing channel had.
        ensure_column(
            conn,
            "voice_channels",
            "user_limit",
            "INTEGER NOT NULL DEFAULT 0",
        )?;

        // Breakout rooms exist only for as long as the session that opened
        // them. Nobody is in one after a restart, and an empty room nobody
        // remembers opening would linger in the sidebar forever, so they are
        // swept here rather than being closed by whoever notices. Their
        // overrides go first: they are keyed by channel id, and an id SQLite
        // will hand out again would otherwise resurrect them on a channel
        // that has nothing to do with the room.
        conn.execute_batch(
            r#"DELETE FROM channel_overrides WHERE channel_kind = 'voice' AND channel_id IN
    (SELECT id FROM voice_channels WHERE breakout_parent IS NOT NULL);
DELETE FROM voice_channels WHERE breakout_parent IS NOT NULL;"#,
        )?;

        // One-time wipe of pre-E2EE plaintext direct messages: DMs are
        // end-to-end encrypted now, so old plaintext rows can neither be
        // rendered by the client nor converted server-side. The marker in
        // server_settings keeps the wipe from ever running twice.
        conn.execute_batch(
            r#"DELETE FROM direct_messages
    WHERE NOT EXISTS (SELECT 1 FROM server_settings WHERE key = 'dm_e2ee');
INSERT OR IGNORE INTO server_settings (key, value) VALUES ('dm_e2ee', '1');"#,
        )?;

        // Full-text index over the `text` field of the message JSON, kept in
        // sync by triggers. `json_valid` guards the triggers because a
        // malformed row would otherwise abort the write.
        //
        // Whether the index needs backfilling is decided by whether it exists
        // *before* this run creates it: once the table is there the triggers
        // keep it current, so a backfill is only ever owed by a database that
        // predates the index. The creation and the backfill run in one
        // transaction, which is what makes "the table exists" and "the
        // backfill completed" the same fact even across a crash.
        let fts_existed: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'messages_fts'",
                [],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);

        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(text);
CREATE TRIGGER IF NOT EXISTS messages_fts_insert AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (rowid, text)
    VALUES (new.id, CASE WHEN json_valid(new.content)
        THEN coalesce(json_extract(new.content, '$.text'), '') ELSE '' END);
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_update AFTER UPDATE OF content ON messages BEGIN
    UPDATE messages_fts SET text = CASE WHEN json_valid(new.content)
        THEN coalesce(json_extract(new.content, '$.text'), '') ELSE '' END
    WHERE rowid = new.id;
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_delete AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = old.id;
END;
"#,
        )?;
        // The pragma above does not reach FTS5: without this a delete only
        // appends a tombstone and the words stay in the index segments until
        // some later merge. Persisted in the index, so this is a no-op after
        // the first startup.
        tx.execute(
            "INSERT INTO messages_fts (messages_fts, rank) VALUES ('secure-delete', 1)",
            [],
        )?;

        // Skipped on every normal startup. The anti-join it avoids scans every
        // message row and every indexed row to find the (by then always zero)
        // rows still missing, which was the dominant cost of starting a server
        // with a long message history.
        if !fts_existed {
            tx.execute_batch(
                r#"INSERT INTO messages_fts (rowid, text)
SELECT id, CASE WHEN json_valid(content)
    THEN coalesce(json_extract(content, '$.text'), '') ELSE '' END
FROM messages WHERE id NOT IN (SELECT rowid FROM messages_fts);"#,
            )?;
        }
        tx.commit()?;
        Ok(())
    })
    .await
}
