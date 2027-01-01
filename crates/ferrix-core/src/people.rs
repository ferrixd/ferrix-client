//! Profiles, and who is ignored.

use std::collections::BTreeMap;

use ferrix_irc::{CaseMapping, format};
use ferrix_storage::Ignored;

/// What a profile can have, with the longest value the server takes.
pub const PROFILE_KEYS: &[(&str, usize)] = &[
    ("display-name", 64),
    ("pronouns", 32),
    ("status", 128),
    ("bio", 300),
    ("homepage", 256),
    ("location", 64),
    ("timezone", 64),
    ("avatar", 256),
    ("color", 7),
];

/// The fields of a profile that are set.
pub type Profile = BTreeMap<String, String>;

/// Changes one field. Values of others are not trusted: a field that is too
/// long or has a form it must not have counts as missing. Says whether
/// something has changed.
pub(crate) fn set_field(profile: &mut Profile, key: &str, value: Option<&str>) -> bool {
    if !PROFILE_KEYS.iter().any(|(known, _)| *known == key) {
        return false;
    }
    let value = value.map(|value| format::clean(value).trim().to_owned());
    match value.filter(|value| !value.is_empty() && check_field(key, value).is_none()) {
        Some(value) => profile.insert(key.to_owned(), value.clone()).as_ref() != Some(&value),
        None => profile.remove(key).is_some(),
    }
}

/// Why the server would refuse a value, if it would.
#[must_use]
pub fn check_field(key: &str, value: &str) -> Option<&'static str> {
    let (_, max) = PROFILE_KEYS.iter().find(|(known, _)| *known == key)?;
    if value.chars().count() > *max {
        return Some("too-long");
    }
    if value.chars().any(char::is_control) {
        return Some("invalid");
    }
    let hex = |text: &str| text.len() == 6 && text.bytes().all(|b| b.is_ascii_hexdigit());
    match key {
        "avatar" if !value.starts_with("https://") => Some("https"),
        "homepage" if !value.starts_with("https://") && !value.starts_with("http://") => Some("url"),
        "color" if !value.strip_prefix('#').is_some_and(hex) => Some("color"),
        _ => None,
    }
}

/// Who is ignored on one network.
#[derive(Debug, Clone, Default)]
pub(crate) struct IgnoreList(pub(crate) Vec<Ignored>);

impl IgnoreList {
    /// Whether what somebody sends is hidden. Two accounts that are known
    /// decide alone: a nickname can belong to somebody else tomorrow.
    pub(crate) fn has(&self, mapping: CaseMapping, nick: &str, account: Option<&str>) -> bool {
        self.0.iter().any(|ignored| matches(mapping, ignored, nick, account))
    }

    /// Adds or removes somebody. Says whether that changed anything.
    pub(crate) fn set(&mut self, mapping: CaseMapping, nick: &str, account: Option<&str>, on: bool) -> bool {
        let before = self.0.len();
        if !on {
            self.0.retain(|ignored| {
                !matches(mapping, ignored, nick, account) && !mapping.eq(&ignored.nick, nick)
            });
        } else if !self.has(mapping, nick, account) {
            // One entry for each nickname: an older one was for another account.
            self.0.retain(|ignored| !mapping.eq(&ignored.nick, nick));
            self.0.push(Ignored { nick: nick.to_owned(), account: account.map(str::to_owned) });
            return true;
        }
        self.0.len() != before
    }

    /// Somebody has a new nickname. Says whether they are ignored.
    pub(crate) fn renamed(
        &mut self,
        mapping: CaseMapping,
        from: &str,
        to: &str,
        account: Option<&str>,
    ) -> bool {
        let Some(at) = self.0.iter().position(|ignored| matches(mapping, ignored, from, account)) else {
            return false;
        };
        let mut entry = self.0.remove(at);
        self.0.retain(|ignored| !mapping.eq(&ignored.nick, to));
        to.clone_into(&mut entry.nick);
        self.0.push(entry);
        true
    }
}

fn matches(mapping: CaseMapping, ignored: &Ignored, nick: &str, account: Option<&str>) -> bool {
    match (&ignored.account, account) {
        (Some(a), Some(b)) => mapping.eq(a, b),
        _ => mapping.eq(&ignored.nick, nick),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_checked() {
        let mut profile = Profile::new();
        assert!(set_field(&mut profile, "status", Some(" da\u{202e} ")));
        assert_eq!(profile["status"], "da");
        assert!(!set_field(&mut profile, "status", Some("da")));
        for (key, value) in [
            ("avatar", "http://x/y.png"),
            ("avatar", "file:///etc/passwd"),
            ("homepage", "javascript:x"),
            ("color", "#12345g"),
            ("pronouns", &"x".repeat(33)),
            ("secret", "x"),
        ] {
            assert!(!set_field(&mut profile, key, Some(value)), "{key}={value}");
        }
        assert!(set_field(&mut profile, "status", None) && profile.is_empty());
    }

    #[test]
    fn an_account_counts_more_than_a_nickname() {
        let map = CaseMapping::Ascii;
        let mut list = IgnoreList::default();
        assert!(list.set(map, "Eve", Some("eve"), true));
        assert!(!list.set(map, "eve", Some("EVE"), true));
        assert!(list.has(map, "other", Some("eve")), "a new nickname does not help");
        assert!(list.has(map, "eve", None), "not known to be somebody else");
        assert!(!list.has(map, "eve", Some("anna")), "somebody else has the nickname now");
        assert!(list.renamed(map, "eve", "eva", Some("eve")));
        assert_eq!(list.0[0].nick, "eva");
        assert!(list.set(map, "eva", None, false) && list.0.is_empty());
    }
}
