//! Owned messages: received lines are parsed into them, and lines to send are
//! built from them.

use ferrix_protocol::{Command, Limits};

/// The longest line of a server, without its tags and with CR LF.
pub const MAX_BODY: usize = 512;

/// Budgets for lines of a server. Some networks send longer lines than the
/// classic 512 bytes, so the body gets more room here than a server would give
/// to a client.
const LIMITS: Limits = Limits { max_tag_bytes: 8191, max_body_bytes: 8192 };

/// Why a line could not be read or built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    /// The line is not an IRC message.
    #[error("not an IRC message: {0}")]
    Malformed(String),
    /// A parameter would break out of its place in the line.
    #[error("a parameter has characters that are not allowed there")]
    InvalidParameter,
}

/// Who sent a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    /// A nickname, or the name of a server.
    pub name: String,
    pub user: Option<String>,
    pub host: Option<String>,
}

/// An IRC message that owns its data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub tags: Vec<(String, String)>,
    pub source: Option<Source>,
    /// A command in upper case, or the three digits of a numeric.
    pub command: String,
    pub params: Vec<String>,
}

impl Message {
    /// Reads one line. Bytes that are not UTF-8 are replaced: servers without
    /// `UTF8ONLY` relay any bytes, and one such message must not be lost.
    ///
    /// # Errors
    ///
    /// The line is empty, too long or has no valid command.
    pub fn parse(line: &[u8]) -> Result<Self, MessageError> {
        let text = String::from_utf8_lossy(line);
        let parsed = ferrix_protocol::parse(text.as_bytes(), &LIMITS)
            .map_err(|error| MessageError::Malformed(error.to_string()))?;
        Ok(Self {
            tags: parsed
                .tags
                .iter()
                .map(|tag| {
                    let value = tag.value.as_deref().unwrap_or_default();
                    (tag.key.to_owned(), value.to_owned())
                })
                .collect(),
            source: parsed.source.map(|source| Source {
                name: source.name.to_owned(),
                user: source.user.map(str::to_owned),
                host: source.host.map(str::to_owned),
            }),
            command: match parsed.command {
                Command::Named(name) => name.to_ascii_uppercase(),
                Command::Numeric(number) => format!("{number:03}"),
            },
            params: parsed.params.iter().map(|&p| p.to_owned()).collect(),
        })
    }

    /// A message to send.
    #[must_use]
    pub fn new<I, S>(command: &str, params: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            command: command.to_owned(),
            params: params.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Adds a tag.
    #[must_use]
    pub fn with_tag(mut self, key: &str, value: impl Into<String>) -> Self {
        self.tags.push((key.to_owned(), value.into()));
        self
    }

    /// The value of a tag; an empty one for a tag without a value.
    #[must_use]
    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
    }

    /// A parameter, or an empty string when it is missing.
    #[must_use]
    pub fn param(&self, index: usize) -> &str {
        self.params.get(index).map_or("", String::as_str)
    }

    /// The last parameter, or an empty string.
    #[must_use]
    pub fn last(&self) -> &str {
        self.params.last().map_or("", String::as_str)
    }

    /// The nickname or server this message is from, or an empty string.
    #[must_use]
    pub fn nick(&self) -> &str {
        self.source.as_ref().map_or("", |source| &source.name)
    }

    /// The line to send, with CR LF.
    ///
    /// # Errors
    ///
    /// A parameter contains a line break or NUL, or one that is not the last
    /// is empty, has a space or starts with a colon. Sending such a message
    /// would change its meaning, up to a second command that nobody asked for.
    pub fn to_line(&self) -> Result<String, MessageError> {
        let breaks = |text: &str| text.contains(['\r', '\n', '\0']);
        if self.command.is_empty() || !self.command.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(MessageError::InvalidParameter);
        }
        let mut line = String::new();
        for (index, (key, value)) in self.tags.iter().enumerate() {
            if key.is_empty() || key.contains([';', '=', ' ', '\r', '\n', '\0']) || value.contains('\0') {
                return Err(MessageError::InvalidParameter);
            }
            line.push(if index == 0 { '@' } else { ';' });
            line.push_str(key);
            if !value.is_empty() {
                line.push('=');
                line.push_str(&ferrix_protocol::tags::escape_value(value));
            }
        }
        if !self.tags.is_empty() {
            line.push(' ');
        }
        line.push_str(&self.command);
        for (index, param) in self.params.iter().enumerate() {
            let needs_colon = param.is_empty() || param.contains(' ') || param.starts_with(':');
            if breaks(param) || (needs_colon && index + 1 < self.params.len()) {
                return Err(MessageError::InvalidParameter);
            }
            line.push(' ');
            if needs_colon {
                line.push(':');
            }
            line.push_str(param);
        }
        line.push_str("\r\n");
        Ok(line)
    }
}

/// Cuts a text into parts of at most `max` bytes, at a space where there is
/// one in the second half of a part, and never within a character.
#[must_use]
pub fn split_text(text: &str, max: usize) -> Vec<&str> {
    let max = max.max(4);
    let mut parts = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        let mut cut = rest.floor_char_boundary(max);
        if let Some(space) = rest[..cut].rfind(' ')
            && space >= max / 2
        {
            // The space stays, so that joining the parts gives the text again.
            cut = space + 1;
        }
        let (part, tail) = rest.split_at(cut);
        parts.push(part);
        rest = tail;
    }
    parts.push(rest);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_source_and_params() {
        let m = Message::parse(b"@time=x;+draft/reply=a\\sb;bot :n!u@h privmsg #c :hi there\r\n").unwrap();
        assert_eq!(m.command, "PRIVMSG");
        assert_eq!(m.tag("+draft/reply"), Some("a b"));
        assert_eq!(m.tag("bot"), Some(""));
        assert_eq!(m.nick(), "n");
        assert_eq!(m.params, ["#c", "hi there"]);
        assert_eq!(Message::parse(b":s 5 x").ok(), None);
    }

    #[test]
    fn bytes_that_are_not_utf8_are_replaced() {
        let m = Message::parse(b":n PRIVMSG #c :gr\xfc\xdfe").unwrap();
        assert_eq!(m.last(), "gr\u{fffd}\u{fffd}e");
    }

    #[test]
    fn a_line_cannot_carry_a_second_command() {
        for bad in ["a\r\nQUIT", "a\nQUIT", "a\0"] {
            assert!(Message::new("PRIVMSG", ["#c", bad]).to_line().is_err());
        }
        assert!(Message::new("PRIVMSG", ["#c hidden", "x"]).to_line().is_err());
        assert!(Message::new("JOIN #c", ["x"]).to_line().is_err());
        // In a tag value, line breaks are escaped.
        let m = Message::new("TAGMSG", ["#c"]).with_tag("+x", "a\r\nb;c");
        assert_eq!(m.to_line().unwrap(), "@+x=a\\r\\nb\\:c TAGMSG #c\r\n");
    }

    #[test]
    fn built_lines_read_back_the_same() {
        let m = Message::new("PRIVMSG", ["#c", ":) ok"]).with_tag("label", "1");
        assert_eq!(Message::parse(m.to_line().unwrap().as_bytes()).unwrap(), m);
    }

    #[test]
    fn splits_at_spaces_and_between_characters() {
        let text = "eins zwei drei vier fünf sechs";
        let parts = split_text(text, 12);
        assert!(parts.iter().all(|p| p.len() <= 12), "{parts:?}");
        assert_eq!(parts.concat(), text);
        let emoji = "😀".repeat(9);
        assert_eq!(split_text(&emoji, 10).concat(), emoji);
        assert_eq!(split_text("", 10), [""]);
    }
}
