//! The capabilities Ferrix knows, and which of them it asks for.
//!
//! Nothing here looks at the version of a server: what a connection can do is
//! decided by what the server offers. [`KNOWN`] is the single list; the files
//! in `docs/compatibility` are checked against it.

use std::collections::{BTreeMap, BTreeSet};

/// Whether Ferrix uses a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Asked for whenever the server offers it.
    Used,
    /// Known, but not asked for: the client could not handle yet what the
    /// server would then send.
    NotYet,
    /// Not asked for, and that is better so; the file in `docs` says why.
    Unwanted,
    /// Only information, never asked for.
    Advisory,
}

/// One capability.
#[derive(Debug, Clone, Copy)]
pub struct Known {
    pub name: &'static str,
    pub support: Support,
    /// Capabilities it is of no use without.
    pub needs: &'static [&'static str],
}

const fn used(name: &'static str, needs: &'static [&'static str]) -> Known {
    Known { name, support: Support::Used, needs }
}

/// Every capability Ferrix knows.
pub const KNOWN: &[Known] = &[
    used("sasl", &[]),
    used("message-tags", &[]),
    used("server-time", &[]),
    used("echo-message", &[]),
    used("account-tag", &[]),
    used("account-notify", &[]),
    used("away-notify", &[]),
    used("extended-join", &[]),
    used("chghost", &[]),
    used("setname", &[]),
    used("multi-prefix", &[]),
    used("userhost-in-names", &[]),
    used("cap-notify", &[]),
    used("invite-notify", &[]),
    used("batch", &[]),
    used("labeled-response", &["batch", "message-tags"]),
    used("standard-replies", &[]),
    used("draft/chathistory", &["batch", "server-time", "message-tags"]),
    used("draft/multiline", &["batch", "message-tags"]),
    used("draft/read-marker", &[]),
    used("draft/message-redaction", &["message-tags"]),
    used("draft/channel-rename", &[]),
    used("draft/extended-isupport", &["batch"]),
    used("extended-monitor", &[]),
    Known { name: "no-implicit-names", support: Support::Unwanted, needs: &[] },
    used("draft/metadata-3", &["batch"]),
    used("draft/metadata-2", &["batch"]),
    used("draft/account-registration", &[]),
    used("draft/event-playback", &["draft/chathistory"]),
    used("draft/pre-away", &[]),
    used("draft/oper-tag", &["message-tags"]),
    used("draft/named-modes", &[]),
    used("draft/webpush", &[]),
    used("soju.im/webpush", &[]),
    used("soju.im/search", &["batch", "labeled-response"]),
    used("draft/bot-cmds", &["batch", "message-tags", "echo-message"]),
    used("draft/bot-tools", &["message-tags"]),
    used("obby.world/channel-bots", &["labeled-response"]),
    used("obby.world/whois", &["batch", "labeled-response"]),
    used("obsidianirc/cmdslist", &[]),
    used("ferrix.chat/calls", &["message-tags"]),
    used("ferrix.chat/e2ee", &["batch", "echo-message", "labeled-response", "message-tags"]),
    Known { name: "sts", support: Support::Advisory, needs: &[] },
];

/// What the server offers, and what is switched on.
#[derive(Debug, Clone, Default)]
pub struct CapSet {
    offered: BTreeMap<String, String>,
    enabled: BTreeSet<String>,
}

impl CapSet {
    /// Takes over the list of a `CAP LS` or `CAP NEW` line.
    pub fn offer(&mut self, list: &str) {
        for token in list.split_ascii_whitespace() {
            let (name, value) = token.split_once('=').unwrap_or((token, ""));
            self.offered.insert(name.to_owned(), value.to_owned());
        }
    }

    /// Forgets what `CAP DEL` names.
    pub fn withdraw(&mut self, list: &str) {
        for name in list.split_ascii_whitespace() {
            self.offered.remove(name);
            self.enabled.remove(name);
        }
    }

    /// Takes over a `CAP ACK`.
    pub fn acknowledge(&mut self, list: &str) {
        for name in list.split_ascii_whitespace() {
            if let Some(name) = name.strip_prefix('-') {
                self.enabled.remove(name);
            } else {
                self.enabled.insert(name.to_owned());
            }
        }
    }

    /// The value of an offered capability.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<&str> {
        self.offered.get(name).map(String::as_str)
    }

    /// Whether a capability is switched on.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.enabled.contains(name)
    }

    /// Everything that is switched on, sorted.
    pub fn enabled(&self) -> impl Iterator<Item = &str> {
        self.enabled.iter().map(String::as_str)
    }

    /// A number from a value such as `max-bytes=4096,max-lines=100`.
    #[must_use]
    pub fn number(&self, name: &str, key: &str) -> Option<usize> {
        self.value(name)?
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.parse().ok())
    }

    /// What to ask for now: offered, used by Ferrix, not on yet, and with
    /// everything it needs.
    #[must_use]
    pub fn wanted(&self) -> Vec<&'static str> {
        KNOWN
            .iter()
            .filter(|cap| cap.support == Support::Used)
            .filter(|cap| self.offered.contains_key(cap.name) && !self.has(cap.name))
            // The older name only where there is no newer one.
            .filter(|cap| {
                let newer = match cap.name {
                    "draft/metadata-2" => "draft/metadata-3",
                    "soju.im/webpush" => "draft/webpush",
                    _ => return true,
                };
                !self.offered.contains_key(newer)
            })
            .filter(|cap| cap.needs.iter().all(|need| self.offered.contains_key(*need)))
            .map(|cap| cap.name)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_what_is_offered_and_usable() {
        let mut caps = CapSet::default();
        caps.offer(
            "sasl=PLAIN labeled-response draft/chathistory vendor/unknown soju.im/search draft/metadata-2",
        );
        // Without `batch`, a labeled response or a history page cannot arrive.
        assert_eq!(caps.wanted(), ["sasl"]);
        caps.offer(
            "batch draft/metadata-3 message-tags server-time draft/multiline=max-bytes=4096,max-lines=100",
        );
        let wanted = caps.wanted();
        assert!(wanted.contains(&"draft/chathistory") && wanted.contains(&"labeled-response"));
        assert!(!wanted.contains(&"draft/metadata-2"));
        assert_eq!(caps.number("draft/multiline", "max-lines"), Some(100));
        caps.acknowledge(&wanted.join(" "));
        assert!(caps.wanted().is_empty());
        caps.withdraw("batch");
        assert!(!caps.has("batch"));
    }

    #[test]
    fn each_need_is_known_and_named_once() {
        let names: BTreeSet<_> = KNOWN.iter().map(|cap| cap.name).collect();
        assert_eq!(names.len(), KNOWN.len());
        assert!(KNOWN.iter().flat_map(|cap| cap.needs).all(|need| names.contains(need)));
    }
}
