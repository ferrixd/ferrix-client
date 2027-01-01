//! Search on the server (`soju.im/search`).

use std::fmt::Write as _;

use ferrix_irc::{Message, time};
use ferrix_storage::{ChatMessage, Query};

use super::ask::Asked;
use super::{BufferKind, Session};

const LIMIT: &str = "100";

/// The attributes of a request, in the syntax of message tags.
fn attributes(query: &Query, conversation: Option<&str>) -> String {
    let at = |ms: Option<i64>| ms.map(time::render);
    let words = Some(query.words.join(" ")).filter(|words| !words.is_empty());
    let mut out = String::new();
    for (key, value) in [
        ("in", conversation.map(str::to_owned)),
        ("from", query.from.clone()),
        ("after", at(query.after)),
        ("before", at(query.before)),
        ("text", words),
        ("limit", Some(LIMIT.to_owned())),
    ] {
        let Some(value) = value else { continue };
        let _ = write!(out, "{}{key}=", if out.is_empty() { "" } else { ";" });
        for c in value.chars() {
            match c {
                ';' => out.push_str("\\:"),
                ' ' => out.push_str("\\s"),
                '\\' => out.push_str("\\\\"),
                '\r' => out.push_str("\\r"),
                '\n' => out.push_str("\\n"),
                c => out.push(c),
            }
        }
    }
    out
}

impl Session {
    /// Lets the server look for messages, also those that were never loaded
    /// here. `text` is what was typed.
    pub fn search(&mut self, text: &str, query: &Query) {
        // What is looked for may tell what is talked about in secret. What was
        // decrypted here is found here.
        if self.has_secrets() || query.is_empty() || query.is_local() || !self.link.caps.has("soju.im/search")
        {
            return;
        }
        // The server wants the whole name.
        let name = match &query.conversation {
            Some(part) => {
                let part = part.to_lowercase();
                let fits = |name: &str| name.to_lowercase().contains(&part);
                let of = || self.buffers.values().filter(|b| b.kind != BufferKind::Server && fits(&b.name));
                let whole = of().find(|b| b.name.to_lowercase() == part);
                match whole.or_else(|| of().next()) {
                    Some(buffer) => Some(buffer.name.clone()),
                    None => return,
                }
            }
            None => None,
        };
        let message = Message::new("SEARCH", [attributes(query, name.as_deref())]);
        self.ask(Asked::Search(text.to_owned()), message);
    }

    pub(super) fn on_found(&mut self, text: String, answer: &[Message]) {
        self.found_ids.clear();
        let mut hits: Vec<(String, ChatMessage)> = Vec::new();
        for message in answer.iter().filter(|m| matches!(m.command.as_str(), "PRIVMSG" | "NOTICE")) {
            let at = message.tag("time").and_then(time::parse).unwrap_or(0);
            let Some(chat) = self.chat_message(message, at) else { continue };
            if chat.sealed.is_some() {
                continue;
            }
            // Loaded later, the message has the same id: then it can be found.
            if let Some(msgid) = &chat.msgid {
                self.found_ids.insert(msgid.clone(), chat.id);
            }
            hits.push((self.target_key(message, message.param(0)), chat));
        }
        self.changes.found = Some((text, hits));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_to_look_for() {
        let query = Query::parse("from:anna a;b c after:2026-01-01");
        assert_eq!(
            attributes(&query, Some("#c")),
            "in=#c;from=anna;after=2026-01-01T00:00:00.000Z;text=a\\:b\\sc;limit=100"
        );
    }
}
