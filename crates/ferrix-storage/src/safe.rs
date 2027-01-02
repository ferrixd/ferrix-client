//! What is done with the database as a whole: another key, a backup, a copy of
//! the messages that other programs can read.

use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, params};
use serde_json::json;
use zeroize::Zeroizing;

use crate::{ChatMessage, Key, MessageKind, Result, StorageError, locked, model};

/// A second handle to an open database. Whoever has the
/// [`Store`](crate::Store) waits while this one works.
#[derive(Debug, Clone)]
pub struct Safe {
    pub(crate) db: Arc<Mutex<Connection>>,
}

/// How messages are written for other programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// For reading.
    Text,
    /// One JSON object in each line.
    Json,
}

/// Makes a file that only this person can read. One that is there is replaced.
fn create(path: &Path) -> Result<fs::File> {
    // What is there may be open to others.
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    Ok(options.open(path)?)
}

impl Safe {
    /// Encrypts the database with another key.
    ///
    /// # Errors
    ///
    /// SQLite fails; the old key still works then.
    pub fn change_key(&self, key: &Key) -> Result<()> {
        let db = locked(&self.db);
        // In the journal, there must be nothing for the old key any more.
        db.pragma_update(None, "journal_mode", "DELETE")?;
        let changed = db.pragma_update(None, "rekey", key.text().as_str());
        db.pragma_update(None, "journal_mode", "WAL")?;
        Ok(changed?)
    }

    /// Writes everything to a new file, encrypted with a passphrase. The keys
    /// of this device stay out: with two devices that have the same ones, the
    /// encryption of messages would not hold any more. So a backup is a new
    /// device for others.
    ///
    /// # Errors
    ///
    /// The file cannot be written, or SQLite fails.
    pub fn back_up(&self, path: &Path, passphrase: &str) -> Result<()> {
        let db = locked(&self.db);
        drop(create(path)?);
        let text = path.to_str().ok_or(StorageError::Path)?;
        db.execute("ATTACH DATABASE ?1 AS backup KEY ?2", params![text, passphrase])?;
        let copy = || -> Result<()> {
            db.query_row("SELECT sqlcipher_export('backup')", [], |_| Ok(()))?;
            db.execute("DELETE FROM backup.keys WHERE key != ?1", [MEMORY])?;
            let version: i64 = db.query_row("PRAGMA main.user_version", [], |row| row.get(0))?;
            db.pragma_update(Some("backup"), "user_version", version)?;
            // What was deleted must not be left in the free parts.
            db.execute_batch("VACUUM backup")?;
            Ok(())
        };
        let copied = copy();
        let detached = db.execute_batch("DETACH DATABASE backup");
        if copied.is_err() {
            let _ = fs::remove_file(path);
        }
        copied?;
        Ok(detached?)
    }

    /// Writes the messages of one conversation, or of all, to a file that is
    /// not encrypted. Returns how many.
    ///
    /// # Errors
    ///
    /// The file cannot be written, or SQLite fails.
    pub fn write_messages(&self, path: &Path, form: Form, only: Option<(i64, &str)>) -> Result<usize> {
        let db = locked(&self.db);
        let mut file = BufWriter::new(create(path)?);
        let mut names = db.prepare(
            "SELECT b.network, b.key, b.name, n.config FROM buffers b JOIN networks n ON n.id = b.network
             ORDER BY b.network, b.key",
        )?;
        let mut messages = db.prepare(&format!(
            "SELECT {} FROM messages m WHERE network = ?1 AND buffer = ?2 ORDER BY time, id",
            model::COLUMNS
        ))?;
        let mut rows = names.query([])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            let (network, key): (i64, String) = (row.get(0)?, row.get(1)?);
            if only.is_some_and(|only| only != (network, &key)) {
                continue;
            }
            let (name, config): (String, String) = (row.get(2)?, row.get(3)?);
            let config: serde_json::Value = serde_json::from_str(&config)?;
            let host = config["host"].as_str().unwrap_or_default();
            let mut first = true;
            let mut found = messages.query(params![network, key])?;
            while let Some(row) = found.next()? {
                let message = model::from_row(row)?;
                match form {
                    Form::Json => writeln!(file, "{}", as_json(host, &name, &message))?,
                    Form::Text => {
                        if first {
                            let space = if count == 0 { "" } else { "\n" };
                            writeln!(file, "{space}{name} ({host})\n")?;
                        }
                        writeln!(file, "{}", as_text(&message))?;
                    }
                }
                first = false;
                count += 1;
            }
        }
        file.flush()?;
        file.get_ref().sync_all()?;
        Ok(count)
    }
}

/// What is known about encrypted conversations. It is no key.
const MEMORY: &str = "memory";

impl Key {
    /// As SQLCipher wants it.
    pub(crate) fn text(&self) -> Zeroizing<String> {
        Zeroizing::new(match self {
            Self::Raw(bytes) => {
                let hex: Zeroizing<String> =
                    Zeroizing::new(bytes.iter().map(|b| format!("{b:02x}")).collect());
                format!("x'{}'", *hex)
            }
            Self::Passphrase(text) => text.to_string(),
        })
    }
}

fn as_json(host: &str, name: &str, message: &ChatMessage) -> serde_json::Value {
    json!({
        "server": host,
        "conversation": name,
        "time": ferrix_irc::time::render(message.time),
        "nick": message.nick,
        "account": message.account,
        "kind": match message.kind {
            MessageKind::Notice => "notice",
            MessageKind::Action => "action",
            MessageKind::Call => "call",
            MessageKind::Text | MessageKind::Event(_) => "text",
        },
        "own": message.own,
        "text": message.text,
        "id": message.msgid,
        "replyTo": message.reply_to,
    })
}

fn as_text(message: &ChatMessage) -> String {
    let time = ferrix_irc::time::render(message.time);
    let text = ferrix_irc::format::to_plain(&message.text).replace('\n', "\n    ");
    match message.kind {
        MessageKind::Action => format!("{time} * {} {text}", message.nick),
        MessageKind::Notice => format!("{time} -{}- {text}", message.nick),
        _ => format!("{time} <{}> {text}", message.nick),
    }
}
