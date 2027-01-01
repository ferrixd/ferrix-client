//! What the interface asks for, as JSON.

use ferrix_core::{BufferId, NetworkConfig};
use ferrix_settings::Settings;
use serde::{Deserialize, Deserializer, de::Error as _};

/// The id of a conversation as the interface writes it: `<network>/<key>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Id(pub(crate) BufferId);

impl Id {
    pub(crate) fn text(id: &BufferId) -> String {
        format!("{}/{}", id.network, id.key)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let id = text.split_once('/').and_then(|(network, key)| {
            Some(BufferId { network: network.parse().ok()?, key: key.to_owned() })
        });
        id.map(Self).ok_or_else(|| D::Error::custom("not the id of a conversation"))
    }
}

/// A password on its way in. Never printed.
#[derive(Clone, Default, Deserialize)]
pub(crate) struct Password(pub(crate) String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(…)")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub(crate) enum Request {
    Unlock {
        passphrase: Password,
    },
    AddNetwork {
        config: NetworkConfig,
        password: Password,
        channels: Vec<String>,
    },
    EditNetwork {
        id: i64,
        config: NetworkConfig,
        /// Missing when it stays as it is.
        password: Option<Password>,
    },
    RemoveNetwork {
        id: i64,
    },
    Connect {
        id: i64,
    },
    Disconnect {
        id: i64,
    },
    Trust {
        id: i64,
        fingerprint: String,
    },
    ShowNetwork {
        id: i64,
    },
    Open {
        id: Id,
    },
    /// To the conversation so many places further down in the list.
    Step {
        by: isize,
        unread: bool,
    },
    Close {
        id: Id,
    },
    LoadOlder,
    Send {
        id: Id,
        text: String,
        reply: Option<String>,
    },
    Retry {
        message: i64,
    },
    Discard {
        message: i64,
    },
    React {
        msgid: String,
        emoji: String,
        on: bool,
    },
    Redact {
        msgid: String,
    },
    Typing {
        active: bool,
    },
    Read,
    Draft {
        id: Id,
        text: String,
    },
    Search {
        text: String,
    },
    Settings {
        settings: Box<Settings>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_requests() {
        let request = serde_json::from_str(r##"{"do":"open","id":"3/#a/b"}"##).unwrap();
        let Request::Open { id: Id(id) } = request else { panic!("{request:?}") };
        assert_eq!((id.network, id.key.as_str()), (3, "#a/b"));
        assert!(serde_json::from_str::<Request>(r#"{"do":"open","id":"x"}"#).is_err());
    }

    #[test]
    fn passwords_are_not_printed() {
        let json = r#"{"do":"add-network","config":{"host":"h"},"password":"geheim","channels":[]}"#;
        let request: Request = serde_json::from_str(json).unwrap();
        assert!(!format!("{request:?}").contains("geheim"));
    }
}
