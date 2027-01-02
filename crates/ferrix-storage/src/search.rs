//! Search in the saved messages.

use std::collections::BTreeSet;

use rusqlite::types::ToSql;
use rusqlite::{Connection, OptionalExtension as _, params_from_iter};

use crate::{ChatMessage, StorageError, model};

/// What a message must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Has {
    /// A web address.
    Link,
    File,
    Image,
    Video,
    Audio,
    Reaction,
}

impl Has {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "link" => Self::Link,
            "file" => Self::File,
            "image" => Self::Image,
            "video" => Self::Video,
            "audio" => Self::Audio,
            "reaction" => Self::Reaction,
            _ => return None,
        })
    }
}

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Words that must all occur; the start of a word is enough.
    pub words: Vec<String>,
    pub from: Option<String>,
    /// Part of the name of the conversation.
    pub conversation: Option<String>,
    /// Part of the name of the network.
    pub server: Option<String>,
    pub has: BTreeSet<Has>,
    /// Only bookmarks.
    pub bookmarked: bool,
    /// Only messages that name the person.
    pub mention: bool,
    /// Before the start of this day (UTC), in milliseconds.
    pub before: Option<i64>,
    /// From the start of this day (UTC) on, in milliseconds.
    pub after: Option<i64>,
}

/// Divides at spaces. The value of an operator may be in quotes, as in
/// `server:"My network"`.
fn tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let quoted = rest[..end].find(":\"").and_then(|at| {
            let from = at + 2;
            let length = rest[from..].find('"')?;
            Some((&rest[..=at], &rest[from..from + length], from + length + 1))
        });
        let end = if let Some((operator, value, end)) = quoted {
            tokens.push(format!("{operator}{value}"));
            end
        } else {
            tokens.push(rest[..end].to_owned());
            end
        };
        rest = rest[end..].trim_start();
    }
    tokens
}

impl Query {
    /// Reads the operators `from:`, `in:`, `server:`, `has:`, `is:`, `before:`
    /// and `after:`. Anything else is a word to look for.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let day = |value: &str| ferrix_irc::time::parse(&format!("{value}T00:00:00Z"));
        let mut query = Self::default();
        for token in tokens(text) {
            match token.split_once(':') {
                Some(("from", nick)) if !nick.is_empty() => query.from = Some(nick.to_owned()),
                Some(("in", name)) if !name.is_empty() => query.conversation = Some(name.to_owned()),
                Some(("server", name)) if !name.is_empty() => query.server = Some(name.to_owned()),
                Some(("has", what)) if Has::parse(what).is_some() => query.has.extend(Has::parse(what)),
                Some(("is", "bookmarked")) => query.bookmarked = true,
                Some(("is", "mention")) => query.mention = true,
                Some(("before", value)) if day(value).is_some() => query.before = day(value),
                Some(("after", value)) if day(value).is_some() => query.after = day(value),
                _ => query.words.push(token),
            }
        }
        query
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether only this device can answer it: a server does not know about
    /// some of the operators.
    #[must_use]
    pub fn is_local(&self) -> bool {
        self.bookmarked || self.mention || !self.has.is_empty()
    }

    /// Whether to look in a network with this name.
    #[must_use]
    pub fn wants_server(&self, name: &str) -> bool {
        self.server.as_ref().is_none_or(|part| name.to_lowercase().contains(&part.to_lowercase()))
    }
}

/// A network to search in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Searched {
    pub id: i64,
    pub name: String,
    /// What the person is called there, to find mentions.
    pub nick: String,
}

/// A message that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub network: i64,
    /// The key of the conversation.
    pub buffer: String,
    pub message: ChatMessage,
}

fn hit(row: &rusqlite::Row<'_>) -> rusqlite::Result<Hit> {
    let after = model::COLUMN_COUNT;
    Ok(Hit { network: row.get(after)?, buffer: row.get(after + 1)?, message: model::from_row(row)? })
}

/// A word for FTS5. In quotes it is only text, whatever it contains. One
/// without a letter or digit would match nothing at all.
fn quoted(word: &str) -> Option<String> {
    word.contains(char::is_alphanumeric).then(|| format!("\"{}\"", word.replace('"', "\"\"")))
}

pub(crate) fn run(
    db: &Connection,
    query: &Query,
    networks: &[Searched],
    fits: impl Fn(&ChatMessage) -> bool,
    limit: usize,
) -> Result<Vec<Hit>, StorageError> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = String::new();
    let mut values: Vec<Box<dyn ToSql>> = Vec::new();
    let mut matched: Vec<String> = query.words.iter().filter_map(|word| Some(quoted(word)? + "*")).collect();
    if matched.is_empty() && !query.words.is_empty() {
        return Ok(Vec::new());
    }
    if query.server.is_some() {
        let ids: Vec<String> = networks
            .iter()
            .filter(|network| query.wants_server(&network.name))
            .map(|network| network.id.to_string())
            .collect();
        sql.push_str(&format!(" AND m.network IN ({})", ids.join(",")));
    }
    if query.mention {
        // More than that is found here; whether it is really the name is
        // looked at below.
        let nicks: BTreeSet<String> = networks.iter().filter_map(|network| quoted(&network.nick)).collect();
        if nicks.is_empty() {
            return Ok(Vec::new());
        }
        matched.push(format!("({})", nicks.into_iter().collect::<Vec<_>>().join(" OR ")));
        sql.push_str(" AND m.own = 0");
    }
    if !matched.is_empty() {
        sql.push_str(MATCHES);
        values.push(Box::new(matched.join(" AND ")));
    }
    let frequent = !matched.is_empty() && is_frequent(db, &matched.join(" AND "))?;
    if let Some(from) = &query.from {
        sql.push_str(" AND (m.nick = ? COLLATE NOCASE OR m.account = ? COLLATE NOCASE)");
        values.push(Box::new(from.clone()));
        values.push(Box::new(from.clone()));
    }
    if let Some(name) = &query.conversation {
        sql.push_str(" AND instr(m.buffer, ?) > 0");
        values.push(Box::new(name.to_ascii_lowercase()));
    }
    // A file is always an address; which ones are files, `fits` knows.
    if query.has.iter().any(|has| *has != Has::Reaction) {
        sql.push_str(" AND (instr(m.text, 'https://') > 0 OR instr(m.text, 'http://') > 0)");
    }
    if query.has.contains(&Has::Reaction) {
        sql.push_str(
            " AND EXISTS (SELECT 1 FROM reactions r
              WHERE r.network = m.network AND r.buffer = m.buffer AND r.msgid = m.msgid)",
        );
    }
    if query.bookmarked {
        sql.push_str(" AND m.id IN (SELECT message FROM bookmarks)");
    }
    if let Some(before) = query.before {
        sql.push_str(" AND m.time < ?");
        values.push(Box::new(before));
    }
    if let Some(after) = query.after {
        sql.push_str(" AND m.time >= ?");
        values.push(Box::new(after));
    }
    let names = |hit: &Hit| {
        let nick = networks.iter().find(|network| network.id == hit.network).map_or("", |n| n.nick.as_str());
        ferrix_irc::format::mentions(&hit.message.text, nick)
    };
    let look = |part: &str| -> Result<Vec<Hit>, StorageError> {
        let mut statement = db.prepare(&format!(
            "SELECT {}, m.network, m.buffer FROM messages m WHERE 1{part} ORDER BY m.time DESC, m.id DESC",
            model::COLUMNS
        ))?;
        let rows = statement.query_map(params_from_iter(values.iter()), hit)?;
        let wanted = rows.filter(|hit| {
            hit.as_ref().map_or(true, |hit| (!query.mention || names(hit)) && fits(&hit.message))
        });
        Ok(wanted.take(limit).collect::<Result<_, _>>()?)
    };
    if frequent {
        // All matches would have to be read to find the newest. So first only
        // the newest messages are looked through.
        for count in NEWEST {
            let Some((time, first, last)) = newest(db, count)? else { break };
            // The times and numbers are ours, not typed by anybody.
            let some = sql.replace(
                MATCHES,
                &format!(
                    " AND m.time >= {time} AND m.id IN (SELECT rowid FROM messages_index
                     WHERE messages_index MATCH ? AND rowid BETWEEN {first} AND {last})"
                ),
            );
            let hits = look(&some)?;
            if hits.len() >= limit {
                return Ok(hits);
            }
        }
    }
    look(&sql)
}

const MATCHES: &str = " AND m.id IN (SELECT rowid FROM messages_index WHERE messages_index MATCH ?)";

/// From so many matches on it is worth it to start with the newest messages.
const FREQUENT: i64 = 2000;
/// How many of the newest messages are looked through, one after the other.
const NEWEST: [i64; 3] = [2_000, 20_000, 200_000];

fn is_frequent(db: &Connection, matched: &str) -> Result<bool, StorageError> {
    let count: i64 = db.query_row(
        "SELECT count(*) FROM (SELECT 1 FROM messages_index WHERE messages_index MATCH ?1 LIMIT ?2)",
        (matched, FREQUENT),
        |row| row.get(0),
    )?;
    Ok(count >= FREQUENT)
}

/// The time of the oldest of the newest messages, and their lowest and highest
/// id. None when there are not that many.
fn newest(db: &Connection, count: i64) -> Result<Option<(i64, i64, i64)>, StorageError> {
    let time: Option<i64> = db
        .query_row("SELECT time FROM messages ORDER BY time DESC LIMIT 1 OFFSET ?1", [count], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(time) = time else { return Ok(None) };
    Ok(Some(db.query_row("SELECT ?1, min(id), max(id) FROM messages WHERE time >= ?1", [time], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?))
}

/// The messages with a reminder up to this time.
pub(crate) fn due(db: &Connection, now: i64) -> Result<Vec<Hit>, StorageError> {
    let mut statement = db.prepare(&format!(
        "SELECT {}, m.network, m.buffer FROM messages m JOIN bookmarks b ON b.message = m.id
         WHERE b.remind <= ?1 ORDER BY b.remind",
        model::COLUMNS
    ))?;
    let rows = statement.query_map([now], hit)?;
    Ok(rows.collect::<Result<_, _>>()?)
}
