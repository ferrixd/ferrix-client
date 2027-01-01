//! Putting batches together.

use std::collections::HashMap;

use ferrix_irc::Message;

/// More open batches than any server needs. Beyond, the oldest rule wins: new
/// ones are not opened, and their messages are handled one by one.
const MAX_OPEN: usize = 64;

/// More messages than any answer has; the rest of such a batch is dropped.
const MAX_ITEMS: usize = 20_000;

#[derive(Debug)]
pub(crate) enum Item {
    Message(Message),
    Batch(Batch),
}

/// A batch with everything in it.
#[derive(Debug)]
pub(crate) struct Batch {
    pub(crate) kind: String,
    pub(crate) params: Vec<String>,
    /// The line that opened it, with its tags and source.
    pub(crate) opening: Message,
    pub(crate) items: Vec<Item>,
}

#[derive(Debug, Default)]
pub(crate) struct Batches {
    open: HashMap<String, Batch>,
}

impl Batches {
    /// Takes a message and returns what is complete now: the message itself
    /// when it belongs to no batch, or a batch that it closes.
    pub(crate) fn add(&mut self, message: Message) -> Option<Item> {
        if message.command == "BATCH" {
            let reference = message.param(0).to_owned();
            if let Some(reference) = reference.strip_prefix('+') {
                if self.open.len() < MAX_OPEN {
                    let batch = Batch {
                        kind: message.param(1).to_owned(),
                        params: message.params.iter().skip(2).cloned().collect(),
                        opening: message,
                        items: Vec::new(),
                    };
                    self.open.insert(reference.to_owned(), batch);
                }
                return None;
            }
            let batch = self.open.remove(reference.strip_prefix('-')?)?;
            return match batch.opening.tag("batch").map(str::to_owned) {
                Some(parent) if self.open.contains_key(&parent) => {
                    self.put(&parent, Item::Batch(batch));
                    None
                }
                _ => Some(Item::Batch(batch)),
            };
        }
        match message.tag("batch").map(str::to_owned) {
            Some(reference) if self.open.contains_key(&reference) => {
                self.put(&reference, Item::Message(message));
                None
            }
            _ => Some(Item::Message(message)),
        }
    }

    fn put(&mut self, reference: &str, item: Item) {
        if let Some(batch) = self.open.get_mut(reference)
            && batch.items.len() < MAX_ITEMS
        {
            batch.items.push(item);
        }
    }
}

impl Batch {
    /// Makes one message of a `draft/multiline` batch.
    pub(crate) fn into_multiline(self) -> Option<Message> {
        let mut text = String::new();
        let mut command = None;
        for item in self.items {
            let Item::Message(line) = item else { continue };
            if command.is_some() && line.tag("draft/multiline-concat").is_none() {
                text.push('\n');
            }
            text.push_str(line.last());
            command.get_or_insert((line.command, line.source));
        }
        let (command, source) = command?;
        Some(Message {
            source: self.opening.source.or(source),
            tags: self.opening.tags,
            command,
            params: vec![self.params.into_iter().next()?, text],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(lines: &[&str]) -> Vec<Item> {
        let mut batches = Batches::default();
        lines.iter().filter_map(|l| batches.add(Message::parse(l.as_bytes()).unwrap())).collect()
    }

    #[test]
    fn nested_batches_arrive_as_one() {
        let done = feed(&[
            ":s BATCH +h chathistory #c",
            "@batch=h;msgid=1 :a PRIVMSG #c one",
            "@batch=h;msgid=2;time=t :a BATCH +m draft/multiline #c",
            "@batch=m :a PRIVMSG #c :two",
            ":b PRIVMSG #c live",
            "@batch=m;draft/multiline-concat :a PRIVMSG #c :.5",
            "@batch=m :a PRIVMSG #c :three",
            ":s BATCH -m",
            ":s BATCH -h",
        ]);
        assert_eq!(done.len(), 2);
        assert!(matches!(&done[0], Item::Message(m) if m.last() == "live"));
        let Item::Batch(history) = done.into_iter().nth(1).unwrap() else { panic!() };
        let Some(Item::Batch(multiline)) = history.items.into_iter().nth(1) else { panic!() };
        let message = multiline.into_multiline().unwrap();
        assert_eq!(message.params, ["#c", "two.5\nthree"]);
        assert_eq!(message.tag("msgid"), Some("2"));
    }

    #[test]
    fn strange_batches_do_no_harm() {
        assert!(feed(&["BATCH -x", "BATCH", "BATCH x"]).is_empty());
        // An unknown reference: better to show the message than to lose it.
        assert_eq!(feed(&["@batch=zz PRIVMSG #c hi"]).len(), 1);
        let mut batches = Batches::default();
        for i in 0..1000 {
            batches.add(Message::new("BATCH", [format!("+{i}"), "x".into()]));
        }
        assert_eq!(batches.open.len(), MAX_OPEN);
    }
}
