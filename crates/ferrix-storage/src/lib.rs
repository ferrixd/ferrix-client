//! The local database: messages, networks, drafts and what was read.
//!
//! The whole file is encrypted with SQLCipher, the search index included.

mod keys;
mod model;
mod outbox;
mod passkeys;
mod safe;
mod search;

pub use keys::Keys;
pub use model::{Bookmark, ChatMessage, Delivery, EventKind, MessageKind, Preview, Reaction, Seal, Sealed};
pub use passkeys::{Passkeys, SavedPasskey};
pub use safe::{Form, Safe};
pub use search::{Has, Hit, Query, Searched};

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use rusqlite::{Connection, OptionalExtension as _, Row, Transaction, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

/// Why the database could not do something.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// The key is wrong, or the file is not a database of Ferrix.
    #[error("the database cannot be opened with this key")]
    WrongKey,
    #[error("the database was written by a newer version of Ferrix")]
    TooNew,
    #[error("the database failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    File(#[from] std::io::Error),
    #[error("the name of the file is no text")]
    Path,
    #[error("a saved network cannot be read: {0}")]
    Config(#[from] serde_json::Error),
}

type Result<T> = std::result::Result<T, StorageError>;

/// What opens the database.
pub enum Key {
    /// A random key, as kept in the key store of the system.
    Raw(Zeroizing<[u8; 32]>),
    /// A passphrase; SQLCipher derives the key from it.
    Passphrase(Zeroizing<String>),
}

/// A conversation as it is saved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedBuffer {
    /// The name as the server writes it.
    pub name: String,
    /// Time of the newest message that was read.
    pub read: i64,
    pub draft: String,
    /// What lets one into the channel.
    pub channel_key: Option<String>,
    pub place: Arrangement,
}

/// How the person arranged a conversation in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub favorite: bool,
    /// The folder it is in; empty for none.
    pub folder: String,
    pub archived: bool,
    /// Until when it is silent, in milliseconds; [`i64::MAX`] is for good.
    pub muted: i64,
    /// Tell about every message, and not only about those to this person.
    pub every: bool,
}

/// Somebody the person does not want to hear from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Ignored {
    pub nick: String,
    /// Known when they were logged in: then a new nickname does not help them.
    pub account: Option<String>,
}

const SCHEMA: &str = "
CREATE TABLE networks (
    id INTEGER PRIMARY KEY,
    config TEXT NOT NULL,
    password TEXT NOT NULL
);
CREATE TABLE buffers (
    network INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    name TEXT NOT NULL,
    read INTEGER NOT NULL DEFAULT 0,
    draft TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (network, key)
) WITHOUT ROWID;
CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    network INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
    buffer TEXT NOT NULL,
    msgid TEXT,
    time INTEGER NOT NULL,
    nick TEXT NOT NULL,
    account TEXT,
    kind INTEGER NOT NULL,
    own INTEGER NOT NULL,
    bot INTEGER NOT NULL,
    text TEXT NOT NULL,
    plain TEXT,
    reply_to TEXT
);
CREATE UNIQUE INDEX messages_msgid ON messages(network, buffer, msgid) WHERE msgid IS NOT NULL;
CREATE INDEX messages_time ON messages(network, buffer, time, id);
CREATE TABLE reactions (
    network INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
    buffer TEXT NOT NULL,
    msgid TEXT NOT NULL,
    emoji TEXT NOT NULL,
    nick TEXT NOT NULL,
    PRIMARY KEY (network, buffer, msgid, emoji, nick)
) WITHOUT ROWID;
CREATE TABLE sts (
    host TEXT PRIMARY KEY,
    port INTEGER NOT NULL,
    until INTEGER NOT NULL
) WITHOUT ROWID;
CREATE VIEW searchable AS SELECT id, coalesce(plain, text) AS text FROM messages;
CREATE VIRTUAL TABLE messages_index USING fts5(
    text, content='searchable', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER messages_added AFTER INSERT ON messages BEGIN
    INSERT INTO messages_index(rowid, text) VALUES (new.id, coalesce(new.plain, new.text));
END;
CREATE TRIGGER messages_removed AFTER DELETE ON messages BEGIN
    INSERT INTO messages_index(messages_index, rowid, text)
    VALUES ('delete', old.id, coalesce(old.plain, old.text));
    DELETE FROM reactions WHERE network = old.network AND buffer = old.buffer AND msgid = old.msgid;
END;
PRAGMA user_version = 1;
";

/// What each version adds to the one before, from version 2 on.
const CHANGES: &[&str] = &[
    "
ALTER TABLE buffers ADD COLUMN channel_key TEXT;
ALTER TABLE messages ADD COLUMN voice TEXT;
CREATE TABLE ignored (
    network INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
    nick TEXT NOT NULL,
    account TEXT,
    PRIMARY KEY (network, nick)
) WITHOUT ROWID;
",
    "
ALTER TABLE messages ADD COLUMN sealed TEXT;
ALTER TABLE messages ADD COLUMN seal INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER messages_changed AFTER UPDATE OF text, plain ON messages BEGIN
    INSERT INTO messages_index(messages_index, rowid, text)
    VALUES ('delete', old.id, coalesce(old.plain, old.text));
    INSERT INTO messages_index(rowid, text) VALUES (new.id, coalesce(new.plain, new.text));
END;
CREATE TABLE keys (
    network INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
    account TEXT NOT NULL,
    key TEXT NOT NULL,
    value BLOB NOT NULL,
    PRIMARY KEY (network, account, key)
) WITHOUT ROWID;
",
    "
ALTER TABLE buffers ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0;
ALTER TABLE buffers ADD COLUMN folder TEXT NOT NULL DEFAULT '';
ALTER TABLE buffers ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
ALTER TABLE buffers ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;
CREATE TABLE bookmarks (
    message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    remind INTEGER
);
CREATE INDEX bookmarks_remind ON bookmarks(remind) WHERE remind IS NOT NULL;
CREATE TABLE outbox (
    id INTEGER PRIMARY KEY,
    network INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
    buffer TEXT NOT NULL,
    time INTEGER NOT NULL,
    nick TEXT NOT NULL,
    kind INTEGER NOT NULL,
    text TEXT NOT NULL,
    reply_to TEXT,
    voice TEXT,
    state INTEGER NOT NULL,
    reason TEXT NOT NULL,
    code TEXT NOT NULL
);
CREATE INDEX outbox_buffer ON outbox(network, buffer);
",
    "
ALTER TABLE networks ADD COLUMN certificate TEXT;
CREATE TABLE secrets (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
",
    "
CREATE TABLE passkeys (
    number INTEGER PRIMARY KEY,
    id BLOB NOT NULL UNIQUE,
    rp TEXT NOT NULL,
    user_id BLOB NOT NULL,
    key BLOB NOT NULL
);
CREATE INDEX messages_newest ON messages(time, id);
",
    "
ALTER TABLE buffers ADD COLUMN every INTEGER NOT NULL DEFAULT 0;
CREATE TABLE media (
    link TEXT PRIMARY KEY,
    file TEXT NOT NULL UNIQUE,
    sealed TEXT NOT NULL,
    size INTEGER NOT NULL,
    used INTEGER NOT NULL
) WITHOUT ROWID;
",
];

/// A file that is kept next to the database, encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelved {
    /// Its name.
    pub file: String,
    /// The key for it.
    pub sealed: String,
    pub size: i64,
}

/// The database.
#[derive(Debug)]
pub struct Store {
    /// [`Keys`] uses the same connection, from elsewhere.
    db: Arc<Mutex<Connection>>,
}

fn locked(db: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The first connection makes `SQLite` ready. It says that it is before
/// `SQLCipher` is, so a second thread would open a database without encryption
/// and fail. All others wait here.
fn prepare_library() {
    static READY: Once = Once::new();
    READY.call_once(|| {
        // If this fails, the next one does as well, and says why.
        let _ = Connection::open_in_memory();
    });
}

impl Store {
    /// Opens the database, and creates it when there is none.
    ///
    /// # Errors
    ///
    /// The key is wrong, or the file cannot be used.
    pub fn open(path: &Path, key: &Key) -> Result<Self> {
        prepare_library();
        Self::prepare(Connection::open(path)?, key)
    }

    /// A database that is gone when it is closed.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn in_memory() -> Result<Self> {
        prepare_library();
        Self::prepare(Connection::open_in_memory()?, &Key::Raw(Zeroizing::new([0; 32])))
    }

    fn prepare(mut db: Connection, key: &Key) -> Result<Self> {
        let text = key.text();
        // The library has an error of its own for this, which helps nobody.
        if text.is_empty() {
            return Err(StorageError::WrongKey);
        }
        db.pragma_update(None, "key", text.as_str())?;
        // The first read tells whether the key fits.
        let version: i64 =
            db.query_row("PRAGMA user_version", [], |row| row.get(0)).map_err(|_| StorageError::WrongKey)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;
             PRAGMA secure_delete = ON; PRAGMA temp_store = MEMORY;",
        )?;
        let done = usize::try_from(version).map_err(|_| StorageError::TooNew)?;
        let latest = CHANGES.len() + 1;
        if done > latest {
            return Err(StorageError::TooNew);
        }
        let tx = db.transaction()?;
        if done == 0 {
            tx.execute_batch(SCHEMA)?;
        }
        for change in &CHANGES[done.saturating_sub(1)..] {
            tx.execute_batch(change)?;
        }
        tx.pragma_update(None, "user_version", i64::try_from(latest).unwrap_or(i64::MAX))?;
        tx.commit()?;
        Ok(Self { db: Arc::new(Mutex::new(db)) })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        locked(&self.db)
    }

    /// A handle for what is done with the whole database.
    #[must_use]
    pub fn safe(&self) -> Safe {
        Safe { db: Arc::clone(&self.db) }
    }

    /// The passkeys that Ferrix keeps itself.
    #[must_use]
    pub fn passkeys(&self) -> Passkeys {
        Passkeys { db: Arc::clone(&self.db) }
    }

    /// What the encryption keeps for an account on a network.
    #[must_use]
    pub fn keys(&self, network: i64, account: &str) -> Keys {
        Keys { db: Arc::clone(&self.db), network, account: account.to_owned() }
    }

    /// The accounts that have a value under this key, with it.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn key_of_all(&self, network: i64, key: &str) -> Result<Vec<(String, Vec<u8>)>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT account, value FROM keys WHERE network = ?1 AND key = ?2")?;
        let rows = statement.query_map(params![network, key], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The first id that no message has yet.
    ///
    /// # Errors
    ///
    /// SQLite fails; so for all methods below.
    pub fn next_id(&self) -> Result<i64> {
        let db = self.db();
        let next = db.query_row(
            "SELECT 1 + max((SELECT coalesce(max(id), 0) FROM messages),
                            (SELECT coalesce(max(id), 0) FROM outbox))",
            [],
            |row| row.get(0),
        )?;
        Ok(next)
    }

    // --- networks ---

    /// Adds a network and returns its id.
    pub fn add_network<T: Serialize>(&self, config: &T, password: &str) -> Result<i64> {
        let db = self.db();
        db.execute(
            "INSERT INTO networks (config, password) VALUES (?1, ?2)",
            params![serde_json::to_string(config)?, password],
        )?;
        Ok(db.last_insert_rowid())
    }

    /// Changes a network.
    pub fn update_network<T: Serialize>(&self, id: i64, config: &T, password: &str) -> Result<()> {
        self.db().execute(
            "UPDATE networks SET config = ?2, password = ?3 WHERE id = ?1",
            params![id, serde_json::to_string(config)?, password],
        )?;
        Ok(())
    }

    /// Every network with its password.
    pub fn networks<T: DeserializeOwned>(&self) -> Result<Vec<(i64, T, Zeroizing<String>)>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT id, config, password FROM networks ORDER BY id")?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?, Zeroizing::new(row.get(2)?))))?;
        rows.map(|row| {
            let (id, config, password) = row?;
            Ok((id, serde_json::from_str(&config)?, password))
        })
        .collect()
    }

    /// The client certificate of a network with its key, as PEM.
    pub fn certificate(&self, id: i64) -> Result<Option<Zeroizing<String>>> {
        let db = self.db();
        let found = db
            .query_row("SELECT certificate FROM networks WHERE id = ?1", [id], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()?;
        Ok(found.flatten().map(Zeroizing::new))
    }

    /// Changes or removes the client certificate of a network.
    pub fn set_certificate(&self, id: i64, pem: Option<&str>) -> Result<()> {
        self.db().execute("UPDATE networks SET certificate = ?2 WHERE id = ?1", params![id, pem])?;
        Ok(())
    }

    /// A password that belongs to no network.
    pub fn secret(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        let db = self.db();
        let found = db.query_row("SELECT value FROM secrets WHERE name = ?1", [name], |row| row.get(0));
        Ok(found.optional()?.map(Zeroizing::new))
    }

    /// Changes it; an empty one is deleted.
    pub fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        let db = self.db();
        if value.is_empty() {
            db.execute("DELETE FROM secrets WHERE name = ?1", [name])?;
        } else {
            db.execute("INSERT OR REPLACE INTO secrets VALUES (?1, ?2)", [name, value])?;
        }
        Ok(())
    }

    /// Deletes a network with all its messages.
    pub fn remove_network(&mut self, id: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        // Not left to the foreign key: the index must follow each message.
        tx.execute("DELETE FROM messages WHERE network = ?1", [id])?;
        tx.execute("DELETE FROM networks WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    // --- conversations ---

    /// The conversations of a network, with their keys.
    pub fn buffers(&self, network: i64) -> Result<Vec<(String, SavedBuffer)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT key, name, read, draft, channel_key, favorite, folder, archived, muted, every FROM buffers
             WHERE network = ?1 ORDER BY key",
        )?;
        let rows = statement.query_map([network], |row| {
            let buffer = SavedBuffer {
                name: row.get(1)?,
                read: row.get(2)?,
                draft: row.get(3)?,
                channel_key: row.get(4)?,
                place: Arrangement {
                    favorite: row.get(5)?,
                    folder: row.get(6)?,
                    archived: row.get(7)?,
                    muted: row.get(8)?,
                    every: row.get(9)?,
                },
            };
            Ok((row.get(0)?, buffer))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Remembers a conversation.
    pub fn save_buffer(&self, network: i64, key: &str, name: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO buffers (network, key, name) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET name = excluded.name",
            params![network, key, name],
        )?;
        Ok(())
    }

    /// Takes a conversation off the list. Its messages stay until they are too
    /// old, and come back with the conversation.
    pub fn forget_buffer(&self, network: i64, key: &str) -> Result<()> {
        self.db().execute("DELETE FROM buffers WHERE network = ?1 AND key = ?2", params![network, key])?;
        Ok(())
    }

    /// Gives a conversation another name. When there is one of that name
    /// already, both become one.
    pub fn rename_buffer(&mut self, network: i64, from: &str, to: &str, name: &str) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if from != to {
            for table in ["messages", "reactions", "outbox"] {
                tx.execute(
                    &format!("UPDATE OR IGNORE {table} SET buffer = ?3 WHERE network = ?1 AND buffer = ?2"),
                    params![network, from, to],
                )?;
                // What is left was in both.
                tx.execute(
                    &format!("DELETE FROM {table} WHERE network = ?1 AND buffer = ?2"),
                    params![network, from],
                )?;
            }
            tx.execute(
                "INSERT INTO buffers
                   (network, key, name, read, draft, channel_key, favorite, folder, archived, muted,
                    every)
                 SELECT network, ?3, ?4, read, draft, channel_key, favorite, folder, archived, muted,
                    every
                 FROM buffers WHERE network = ?1 AND key = ?2
                 ON CONFLICT DO UPDATE SET read = max(read, excluded.read)",
                params![network, from, to, name],
            )?;
            tx.execute("DELETE FROM buffers WHERE network = ?1 AND key = ?2", params![network, from])?;
        }
        tx.execute(
            "UPDATE buffers SET name = ?3 WHERE network = ?1 AND key = ?2",
            params![network, to, name],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Moves the read position, only ever forward.
    pub fn set_read(&self, network: i64, key: &str, time: i64) -> Result<()> {
        self.db().execute(
            "UPDATE buffers SET read = max(read, ?3) WHERE network = ?1 AND key = ?2",
            params![network, key, time],
        )?;
        Ok(())
    }

    /// Keeps what was written but not sent.
    pub fn set_draft(&self, network: i64, key: &str, text: &str) -> Result<()> {
        self.db().execute(
            "UPDATE buffers SET draft = ?3 WHERE network = ?1 AND key = ?2",
            params![network, key, text],
        )?;
        Ok(())
    }

    /// Remembers what lets one into a channel, or that nothing is needed.
    pub fn set_channel_key(&self, network: i64, key: &str, channel_key: Option<&str>) -> Result<()> {
        self.db().execute(
            "UPDATE buffers SET channel_key = ?3 WHERE network = ?1 AND key = ?2",
            params![network, key, channel_key],
        )?;
        Ok(())
    }

    /// Remembers how the person arranged a conversation.
    pub fn arrange(&self, network: i64, key: &str, place: &Arrangement) -> Result<()> {
        self.db().execute(
            "UPDATE buffers SET favorite = ?3, folder = ?4, archived = ?5, muted = ?6, every = ?7
             WHERE network = ?1 AND key = ?2",
            params![network, key, place.favorite, place.folder, place.archived, place.muted, place.every],
        )?;
        Ok(())
    }

    // --- bookmarks ---

    /// Keeps a message, and reminds of it at a time if there is one. Says
    /// whether there is such a message.
    pub fn bookmark(&self, message: i64, remind: Option<i64>) -> Result<bool> {
        let changed = self.db().execute(
            "INSERT INTO bookmarks (message, remind) SELECT id, ?2 FROM messages WHERE id = ?1
             ON CONFLICT DO UPDATE SET remind = excluded.remind",
            params![message, remind],
        )?;
        Ok(changed > 0)
    }

    /// Does not keep a message any longer than others.
    pub fn remove_bookmark(&self, message: i64) -> Result<()> {
        self.db().execute("DELETE FROM bookmarks WHERE message = ?1", [message])?;
        Ok(())
    }

    /// When the next reminder is due.
    pub fn next_reminder(&self) -> Result<Option<i64>> {
        Ok(self.db().query_row("SELECT min(remind) FROM bookmarks", [], |row| row.get(0))?)
    }

    /// The messages whose time has come, the earliest first. They stay
    /// bookmarks, but there is no reminder for them any more.
    pub fn due_reminders(&mut self, now: i64) -> Result<Vec<Hit>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let hits = search::due(&tx, now)?;
        tx.execute("UPDATE bookmarks SET remind = NULL WHERE remind <= ?1", [now])?;
        tx.commit()?;
        Ok(hits)
    }

    // --- what the server does not have yet ---

    /// Own messages of a conversation that the server never confirmed.
    pub fn outbox(&self, network: i64, buffer: &str) -> Result<Vec<ChatMessage>> {
        outbox::load(&self.db(), network, buffer)
    }

    /// Replaces them.
    pub fn set_outbox<'a>(
        &mut self,
        network: i64,
        buffer: &str,
        messages: impl IntoIterator<Item = &'a ChatMessage>,
    ) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        outbox::replace(&tx, network, buffer, messages)?;
        tx.commit()?;
        Ok(())
    }

    // --- people ---

    /// Who is ignored.
    pub fn ignored(&self, network: i64) -> Result<Vec<Ignored>> {
        let db = self.db();
        let mut statement =
            db.prepare("SELECT nick, account FROM ignored WHERE network = ?1 ORDER BY nick")?;
        let rows =
            statement.query_map([network], |row| Ok(Ignored { nick: row.get(0)?, account: row.get(1)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Replaces the list of those who are ignored.
    pub fn set_ignored(&mut self, network: i64, people: &[Ignored]) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM ignored WHERE network = ?1", [network])?;
        for person in people {
            tx.execute(
                "INSERT OR REPLACE INTO ignored (network, nick, account) VALUES (?1, ?2, ?3)",
                params![network, person.nick, person.account],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // --- messages ---

    /// Saves messages in one transaction. One that is known already (by its
    /// `msgid`) is left as it is.
    pub fn save_messages<'a>(
        &mut self,
        network: i64,
        messages: impl IntoIterator<Item = (&'a str, &'a ChatMessage)>,
    ) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        for (buffer, message) in messages {
            save(&tx, network, buffer, message)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Up to `limit` messages before a position (time and id), oldest first.
    /// Without a position, the newest.
    pub fn messages(
        &self,
        network: i64,
        buffer: &str,
        before: Option<(i64, i64)>,
        limit: usize,
    ) -> Result<Vec<ChatMessage>> {
        let (time, id) = before.unwrap_or((i64::MAX, i64::MAX));
        let db = self.db();
        let mut statement = db.prepare_cached(&format!(
            "SELECT {} FROM messages m
             WHERE network = ?1 AND buffer = ?2 AND (time, id) < (?3, ?4)
             ORDER BY time DESC, id DESC LIMIT ?5",
            model::COLUMNS
        ))?;
        let rows = statement.query_map(
            params![network, buffer, time, id, i64::try_from(limit).unwrap_or(i64::MAX)],
            model::from_row,
        )?;
        let mut messages = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        messages.reverse();
        let mut statement = db.prepare_cached(
            "SELECT emoji, nick FROM reactions WHERE network = ?1 AND buffer = ?2 AND msgid = ?3
             ORDER BY emoji, nick",
        )?;
        for message in &mut messages {
            let Some(msgid) = &message.msgid else { continue };
            let rows = statement.query_map(params![network, buffer, msgid], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (emoji, nick) = row?;
                message.react(&emoji, &nick);
            }
        }
        Ok(messages)
    }

    /// Deletes one message for good, its entry in the search index included.
    pub fn redact(&self, network: i64, buffer: &str, msgid: &str) -> Result<()> {
        self.db().execute(
            "DELETE FROM messages WHERE network = ?1 AND buffer = ?2 AND msgid = ?3",
            params![network, buffer, msgid],
        )?;
        Ok(())
    }

    /// Saves what an encrypted message says, once it could be read.
    pub fn unseal(&self, network: i64, buffer: &str, message: &ChatMessage) -> Result<()> {
        let plain = ferrix_irc::format::to_plain(&message.text);
        self.db().execute(
            "UPDATE messages SET kind = ?4, text = ?5, plain = ?6, reply_to = ?7, voice = ?8, sealed = ?9,
             seal = ?10 WHERE network = ?1 AND buffer = ?2 AND msgid = ?3",
            params![
                network,
                buffer,
                message.msgid,
                message.kind.to_number(),
                message.text,
                (plain != message.text).then_some(plain),
                message.reply_to,
                message.voice,
                message.sealed.as_ref().map(|sealed| &sealed.value).filter(|value| !value.is_empty()),
                model::seal_to_number(message.sealed.as_deref()),
            ],
        )?;
        Ok(())
    }

    /// Adds or takes back a reaction.
    pub fn react(
        &self,
        network: i64,
        buffer: &str,
        msgid: &str,
        emoji: &str,
        nick: &str,
        on: bool,
    ) -> Result<()> {
        let sql = if on {
            "INSERT OR IGNORE INTO reactions (network, buffer, msgid, emoji, nick) VALUES (?1, ?2, ?3, ?4, ?5)"
        } else {
            "DELETE FROM reactions WHERE network = ?1 AND buffer = ?2 AND msgid = ?3 AND emoji = ?4 AND nick = ?5"
        };
        self.db().execute(sql, params![network, buffer, msgid, emoji, nick])?;
        Ok(())
    }

    /// The id of a saved message.
    pub fn id_of(&self, network: i64, buffer: &str, msgid: &str) -> Result<Option<i64>> {
        let db = self.db();
        let mut statement =
            db.prepare_cached("SELECT id FROM messages WHERE network = ?1 AND buffer = ?2 AND msgid = ?3")?;
        Ok(statement.query_row((network, buffer, msgid), |row| row.get(0)).optional()?)
    }

    /// Deletes messages older than a time and returns how many. Bookmarks stay.
    pub fn prune(&self, before: i64) -> Result<usize> {
        Ok(self.db().execute(
            "DELETE FROM messages WHERE time < ?1 AND id NOT IN (SELECT message FROM bookmarks)",
            [before],
        )?)
    }

    /// Deletes all messages in one conversation, or in all of them, bookmarks
    /// included.
    pub fn forget_messages(&mut self, only: Option<(i64, &str)>) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if let Some((network, buffer)) = only {
            tx.execute("DELETE FROM messages WHERE network = ?1 AND buffer = ?2", params![network, buffer])?;
        } else {
            tx.execute("DELETE FROM messages", [])?;
        }
        // An index keeps words of deleted messages until it is made anew.
        tx.execute("INSERT INTO messages_index(messages_index) VALUES ('rebuild')", [])?;
        tx.commit()?;
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Searches the saved messages in these networks, newest first. `fits`
    /// has the last word on each message.
    pub fn search(
        &self,
        query: &Query,
        networks: &[Searched],
        fits: impl Fn(&ChatMessage) -> bool,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        search::run(&self.db(), query, networks, fits, limit)
    }

    // --- files that are kept ---

    /// Where the database is; `None` if it is only in memory.
    #[must_use]
    pub fn path(&self) -> Option<PathBuf> {
        self.db().path().filter(|path| !path.is_empty()).map(PathBuf::from)
    }

    /// The file for a link, and remembers that it was used now.
    pub fn shelved(&self, link: &str, now: i64) -> Result<Option<Shelved>> {
        let db = self.db();
        let sql = "UPDATE media SET used = ?2 WHERE link = ?1 RETURNING file, sealed, size";
        let row = |row: &Row<'_>| Ok(Shelved { file: row.get(0)?, sealed: row.get(1)?, size: row.get(2)? });
        Ok(db.query_row(sql, params![link, now], row).optional()?)
    }

    /// Remembers a file. The file it takes the place of is the answer.
    pub fn shelve(&self, link: &str, file: &Shelved, now: i64) -> Result<Option<String>> {
        let db = self.db();
        let old =
            db.query_row("SELECT file FROM media WHERE link = ?1", [link], |row| row.get(0)).optional()?;
        db.execute(
            "INSERT OR REPLACE INTO media (link, file, sealed, size, used) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![link, file.file, file.sealed, file.size, now],
        )?;
        Ok(old)
    }

    /// Forgets those that were not used for longest, until the others have
    /// at most so many bytes. Their files are the answer.
    pub fn clear_shelf(&self, limit: i64) -> Result<Vec<String>> {
        let db = self.db();
        let sql = "DELETE FROM media WHERE link IN (SELECT link FROM
            (SELECT link, sum(size) OVER (ORDER BY used DESC, link) AS total FROM media)
            WHERE total > ?1) RETURNING file";
        let mut statement = db.prepare(sql)?;
        Ok(statement.query_map([limit], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The names of all files that are kept, and how many bytes they have.
    pub fn shelf(&self) -> Result<(Vec<String>, i64)> {
        let db = self.db();
        let mut statement = db.prepare("SELECT file, size FROM media")?;
        let all: Vec<(String, i64)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let size = all.iter().map(|(_, size)| size).sum();
        Ok((all.into_iter().map(|(file, _)| file).collect(), size))
    }

    /// The newest messages of a conversation that `fits` wants, of those with
    /// a web address.
    pub fn with_links(
        &self,
        network: i64,
        buffer: &str,
        fits: impl Fn(&ChatMessage) -> bool,
        limit: usize,
    ) -> Result<Vec<ChatMessage>> {
        let db = self.db();
        let mut statement = db.prepare(&format!(
            "SELECT {} FROM messages m WHERE m.network = ?1 AND m.buffer = ?2
             AND (instr(m.text, 'https://') > 0 OR instr(m.text, 'http://') > 0)
             ORDER BY m.time DESC, m.id DESC",
            model::COLUMNS
        ))?;
        let rows = statement.query_map(params![network, buffer], model::from_row)?;
        Ok(rows
            .filter(|row| row.as_ref().map_or(true, &fits))
            .take(limit)
            .collect::<rusqlite::Result<_>>()?)
    }

    // --- strict transport security ---

    /// Keeps the promise of a host to be reachable with TLS, until a time in
    /// milliseconds. A time in the past takes the promise back.
    pub fn set_sts(&self, host: &str, port: u16, until: i64) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO sts (host, port, until) VALUES (?1, ?2, ?3)",
            params![host.to_ascii_lowercase(), port, until],
        )?;
        Ok(())
    }

    /// The TLS port of a host that promised one.
    pub fn sts(&self, host: &str, now: i64) -> Result<Option<u16>> {
        Ok(self
            .db()
            .query_row(
                "SELECT port FROM sts WHERE host = ?1 AND until > ?2",
                params![host.to_ascii_lowercase(), now],
                |row| row.get(0),
            )
            .optional()?)
    }
}

fn save(tx: &Transaction<'_>, network: i64, buffer: &str, message: &ChatMessage) -> Result<()> {
    let plain = ferrix_irc::format::to_plain(&message.text);
    tx.prepare_cached(
        "INSERT OR IGNORE INTO messages
         (id, network, buffer, msgid, time, nick, account, kind, own, bot, text, plain, reply_to, voice,
          sealed, seal)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
    )?
    .execute(params![
        message.id,
        network,
        buffer,
        message.msgid,
        message.time,
        message.nick,
        message.account,
        message.kind.to_number(),
        message.own,
        message.bot,
        message.text,
        (plain != message.text).then_some(plain),
        message.reply_to,
        message.voice,
        message.sealed.as_ref().map(|sealed| &sealed.value).filter(|value| !value.is_empty()),
        model::seal_to_number(message.sealed.as_deref()),
    ])?;
    if let Some(msgid) = &message.msgid {
        for reaction in &message.reactions {
            for nick in &reaction.nicks {
                tx.prepare_cached("INSERT OR IGNORE INTO reactions VALUES (?1, ?2, ?3, ?4, ?5)")?
                    .execute(params![network, buffer, msgid, reaction.emoji, nick])?;
            }
        }
    }
    Ok(())
}
