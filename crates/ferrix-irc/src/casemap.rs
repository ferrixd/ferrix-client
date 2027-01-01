//! Comparing nicknames and channel names the way the server does.

/// The `CASEMAPPING` of a server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CaseMapping {
    Ascii,
    /// `{}|^` are the lower case of `[]\~`. The default when a server does not
    /// say what it uses.
    #[default]
    Rfc1459,
    Rfc1459Strict,
}

impl CaseMapping {
    /// Reads the value of the `ISUPPORT` token. An unknown one counts as
    /// ASCII, which never takes two names for the same that are not.
    #[must_use]
    pub fn from_token(token: &str) -> Self {
        match token {
            "rfc1459" => Self::Rfc1459,
            "rfc1459-strict" => Self::Rfc1459Strict,
            _ => Self::Ascii,
        }
    }

    /// The form of a name to compare and to use as a key.
    #[must_use]
    pub fn fold(self, name: &str) -> String {
        name.chars()
            .map(|c| match (self, c) {
                (Self::Ascii, _) => c.to_ascii_lowercase(),
                (_, '[') => '{',
                (_, ']') => '}',
                (_, '\\') => '|',
                (Self::Rfc1459, '~') => '^',
                _ => c.to_ascii_lowercase(),
            })
            .collect()
    }

    /// Whether two names are the same for the server.
    #[must_use]
    pub fn eq(self, a: &str, b: &str) -> bool {
        self.fold(a) == self.fold(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_as_the_server_does() {
        assert!(CaseMapping::Rfc1459.eq("Nick[a]~", "nick{A}^"));
        assert!(!CaseMapping::Rfc1459Strict.eq("a~", "a^"));
        assert!(!CaseMapping::Ascii.eq("a[", "a{"));
        // Only ASCII letters have a case on IRC.
        assert!(!CaseMapping::Ascii.eq("Ä", "ä"));
        assert_eq!(CaseMapping::from_token("rfc7613"), CaseMapping::Ascii);
    }
}
