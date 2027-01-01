//! What a server says about itself in `RPL_ISUPPORT` (005).

use std::collections::BTreeMap;

use crate::CaseMapping;

/// The tokens of a server, with the defaults of RFC 1459 for missing ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Isupport {
    tokens: BTreeMap<String, String>,
}

/// What a letter of a `MODE` change means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeKind {
    /// A list such as bans: always with a parameter to change it.
    List,
    /// A setting with a parameter in both directions, such as `k`.
    Always,
    /// A setting with a parameter only when it is set, such as `l`.
    WhenSet,
    /// On or off.
    Flag,
    /// A rank of a member, such as `o`.
    Rank,
}

impl Isupport {
    /// Takes over the tokens of one 005 line (without nick and last text).
    pub fn apply<'a>(&mut self, tokens: impl IntoIterator<Item = &'a str>) {
        for token in tokens {
            if let Some(name) = token.strip_prefix('-') {
                self.tokens.remove(name);
            } else {
                let (name, value) = token.split_once('=').unwrap_or((token, ""));
                self.tokens.insert(name.to_owned(), unescape(value));
            }
        }
    }

    /// The value of a token, if the server sent it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.tokens.get(name).map(String::as_str)
    }

    fn number(&self, name: &str) -> Option<usize> {
        self.get(name)?.parse().ok()
    }

    #[must_use]
    pub fn casemapping(&self) -> CaseMapping {
        self.get("CASEMAPPING").map_or_else(CaseMapping::default, CaseMapping::from_token)
    }

    /// Whether a name is that of a channel.
    #[must_use]
    pub fn is_channel(&self, name: &str) -> bool {
        name.starts_with(|c| self.get("CHANTYPES").unwrap_or("#&").contains(c))
    }

    /// The ranks as pairs of mode letter and prefix, highest first.
    #[must_use]
    pub fn ranks(&self) -> Vec<(char, char)> {
        let value = self.get("PREFIX").unwrap_or("(ov)@+");
        let Some((modes, prefixes)) = value.strip_prefix('(').and_then(|v| v.split_once(')')) else {
            return Vec::new();
        };
        modes.chars().zip(prefixes.chars()).collect()
    }

    /// Takes the channel out of a target such as `@#channel` (`STATUSMSG`).
    #[must_use]
    pub fn strip_status<'a>(&self, target: &'a str) -> &'a str {
        let status = self.get("STATUSMSG").unwrap_or("");
        let rest = target.trim_start_matches(|c| status.contains(c));
        if rest.len() < target.len() && self.is_channel(rest) { rest } else { target }
    }

    /// What a channel mode is, or `None` for a letter the server did not name.
    #[must_use]
    pub fn mode_kind(&self, mode: char) -> Option<ModeKind> {
        if self.ranks().iter().any(|&(letter, _)| letter == mode) {
            return Some(ModeKind::Rank);
        }
        let kinds = [ModeKind::List, ModeKind::Always, ModeKind::WhenSet, ModeKind::Flag];
        self.get("CHANMODES")
            .unwrap_or("b,k,l,imnpst")
            .split(',')
            .zip(kinds)
            .find(|(letters, _)| letters.contains(mode))
            .map(|(_, kind)| kind)
    }

    /// Most messages one `CHATHISTORY` answer can have, if there is a limit.
    #[must_use]
    pub fn history_limit(&self) -> Option<usize> {
        self.number("CHATHISTORY").filter(|&n| n > 0)
    }

    /// The name of the network.
    #[must_use]
    pub fn network(&self) -> Option<&str> {
        self.get("NETWORK").filter(|name| !name.is_empty())
    }
}

/// Resolves `\x20` and the like.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find("\\x") {
        out.push_str(&rest[..at]);
        let code = rest.get(at + 2..at + 4).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(code) = code.filter(u8::is_ascii) {
            out.push(char::from(code));
            rest = &rest[at + 4..];
        } else {
            out.push_str("\\x");
            rest = &rest[at + 2..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tokens_of_ferrixd() {
        let mut s = Isupport::default();
        assert_eq!(s.casemapping(), CaseMapping::Rfc1459);
        s.apply([
            "CHANTYPES=#&+!",
            "CHANMODES=beI,k,l,imnst",
            "PREFIX=(ov)@+",
            "STATUSMSG=@+",
            "CHATHISTORY=100",
            "CASEMAPPING=ascii",
            "NETWORK=Ferrix\\x20Net",
        ]);
        assert_eq!(s.network(), Some("Ferrix Net"));
        assert_eq!(s.ranks(), [('o', '@'), ('v', '+')]);
        assert_eq!(s.history_limit(), Some(100));
        assert_eq!(s.mode_kind('o'), Some(ModeKind::Rank));
        assert_eq!(s.mode_kind('b'), Some(ModeKind::List));
        assert_eq!(s.mode_kind('l'), Some(ModeKind::WhenSet));
        assert_eq!(s.mode_kind('Z'), None);
        assert_eq!(s.strip_status("@#c"), "#c");
        // `+c` is a channel of its own here, and `@nick` is no channel.
        assert_eq!(s.strip_status("@nick"), "@nick");
        s.apply(["-CHATHISTORY"]);
        assert_eq!(s.history_limit(), None);
    }

    #[test]
    fn broken_escapes_do_no_harm() {
        assert_eq!(unescape("a\\xzz\\x2"), "a\\xzz\\x2");
        assert_eq!(unescape("\\xü"), "\\xü");
    }
}
