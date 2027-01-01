//! Search in the saved messages.

use rusqlite::types::ToSql;
use rusqlite::{Connection, params_from_iter};

use crate::{ChatMessage, StorageError, model};

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Words that must all occur; the start of a word is enough.
    pub words: Vec<String>,
    pub from: Option<String>,
    /// Part of the name of the conversation.
    pub conversation: Option<String>,
    /// Only messages with a web address.
    pub has_link: bool,
    /// Before the start of this day (UTC), in milliseconds.
    pub before: Option<i64>,
    /// From the start of this day (UTC) on, in milliseconds.
    pub after: Option<i64>,
}

impl Query {
    /// Reads `from:`, `in:`, `has:link`, `before:` and `after:`. Anything else
    /// is a word to look for.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let day = |value: &str| ferrix_irc::time::parse(&format!("{value}T00:00:00Z"));
        let mut query = Self::default();
        for token in text.split_whitespace() {
            match token.split_once(':') {
                Some(("from", nick)) if !nick.is_empty() => query.from = Some(nick.to_owned()),
                Some(("in", name)) if !name.is_empty() => query.conversation = Some(name.to_owned()),
                Some(("has", "link")) => query.has_link = true,
                Some(("before", value)) if day(value).is_some() => query.before = day(value),
                Some(("after", value)) if day(value).is_some() => query.after = day(value),
                _ => query.words.push(token.to_owned()),
            }
        }
        query
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A message that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub network: i64,
    /// The key of the conversation.
    pub buffer: String,
    pub message: ChatMessage,
}

pub(crate) fn run(db: &Connection, query: &Query, limit: usize) -> Result<Vec<Hit>, StorageError> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = format!("SELECT {}, m.network, m.buffer FROM messages m WHERE 1", model::COLUMNS);
    let mut values: Vec<Box<dyn ToSql>> = Vec::new();
    // Quoted, a word is only text for FTS5, whatever it contains. One without
    // a letter or digit would match nothing at all.
    let words: Vec<String> = query
        .words
        .iter()
        .filter(|word| word.contains(char::is_alphanumeric))
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    if words.is_empty() && !query.words.is_empty() {
        return Ok(Vec::new());
    }
    if !words.is_empty() {
        sql.push_str(" AND m.id IN (SELECT rowid FROM messages_index WHERE messages_index MATCH ?)");
        values.push(Box::new(words.join(" ")));
    }
    if let Some(from) = &query.from {
        sql.push_str(" AND (m.nick = ? COLLATE NOCASE OR m.account = ? COLLATE NOCASE)");
        values.push(Box::new(from.clone()));
        values.push(Box::new(from.clone()));
    }
    if let Some(name) = &query.conversation {
        sql.push_str(" AND instr(m.buffer, ?) > 0");
        values.push(Box::new(name.to_ascii_lowercase()));
    }
    if query.has_link {
        sql.push_str(" AND (instr(m.text, 'https://') > 0 OR instr(m.text, 'http://') > 0)");
    }
    if let Some(before) = query.before {
        sql.push_str(" AND m.time < ?");
        values.push(Box::new(before));
    }
    if let Some(after) = query.after {
        sql.push_str(" AND m.time >= ?");
        values.push(Box::new(after));
    }
    sql.push_str(" ORDER BY m.time DESC, m.id DESC LIMIT ?");
    values.push(Box::new(i64::try_from(limit).unwrap_or(i64::MAX)));
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(values), |row| {
        Ok(Hit { network: row.get(10)?, buffer: row.get(11)?, message: model::from_row(row)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
