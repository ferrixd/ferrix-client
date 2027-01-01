//! Own messages that the server never confirmed.

use rusqlite::{Connection, Transaction, params};

use crate::model::MessageKind;
use crate::{ChatMessage, Delivery, StorageError};

/// Why a message was not sent. Codes of an older or newer version become the
/// last one.
const CODES: &[&str] = &[
    "off",
    "guest",
    "starting",
    "failed",
    "pending",
    "removed",
    "stranger",
    "no-account",
    "changed",
    "nobody",
    "too-many",
    "raw",
    "undecided",
    "offline",
    "late",
    "error",
];

fn code(text: &str) -> &'static str {
    CODES.iter().find(|code| **code == text).copied().unwrap_or("error")
}

pub(crate) fn load(db: &Connection, network: i64, buffer: &str) -> Result<Vec<ChatMessage>, StorageError> {
    let mut statement = db.prepare_cached(
        "SELECT id, time, nick, kind, text, reply_to, voice, state, reason, code FROM outbox
         WHERE network = ?1 AND buffer = ?2 ORDER BY id",
    )?;
    let rows = statement.query_map(params![network, buffer], |row| {
        let reason: String = row.get(8)?;
        let state: i64 = row.get(7)?;
        Ok(ChatMessage {
            id: row.get(0)?,
            time: row.get(1)?,
            nick: row.get(2)?,
            kind: MessageKind::from_number(row.get(3)?),
            text: row.get(4)?,
            reply_to: row.get(5)?,
            voice: row.get(6)?,
            own: true,
            delivery: match state {
                1 => Delivery::Queued,
                2 => Delivery::Failed(reason),
                3 => Delivery::Unsealed { code: code(&row.get::<_, String>(9)?), who: reason },
                _ => Delivery::Unknown,
            },
            ..ChatMessage::default()
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn replace<'a>(
    tx: &Transaction<'_>,
    network: i64,
    buffer: &str,
    messages: impl IntoIterator<Item = &'a ChatMessage>,
) -> Result<(), StorageError> {
    tx.execute("DELETE FROM outbox WHERE network = ?1 AND buffer = ?2", params![network, buffer])?;
    for message in messages {
        let (state, reason, code) = match &message.delivery {
            // What was on its way when Ferrix ended may have arrived.
            Delivery::Sending | Delivery::Unknown => (0, "", ""),
            Delivery::Queued => (1, "", ""),
            Delivery::Failed(reason) => (2, reason.as_str(), ""),
            Delivery::Unsealed { code, who } => (3, who.as_str(), *code),
            Delivery::Confirmed | Delivery::Sent => continue,
        };
        tx.prepare_cached(
            "INSERT OR REPLACE INTO outbox
             (id, network, buffer, time, nick, kind, text, reply_to, voice, state, reason, code)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?
        .execute(params![
            message.id,
            network,
            buffer,
            message.time,
            message.nick,
            message.kind.to_number(),
            message.text,
            message.reply_to,
            message.voice,
            state,
            reason,
            code,
        ])?;
    }
    Ok(())
}
