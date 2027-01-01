//! What a session and the worker that encrypts for it say to each other.

use ferrix_e2ee::{Content, Opened, Place, Sealed};
use serde::{Deserialize, Serialize};

use crate::answer::Answer;

/// What a session wants from its worker.
#[derive(Debug)]
pub(crate) enum Request {
    /// The account is logged in: find out where this device stands.
    Start {
        account: String,
    },
    /// Encrypt something for the devices of these accounts.
    Seal {
        id: i64,
        content: Box<Content>,
        accounts: Vec<String>,
        strict: bool,
    },
    /// Decrypt something. When it has only now come (`live`), its key may
    /// still be on the way.
    Open {
        id: i64,
        sealed: Box<Sealed>,
        live: bool,
    },
    /// A message was deleted.
    Forget {
        msgid: String,
    },
    /// The person, or a message, turned encryption on or off.
    Encrypts {
        place: Place,
        on: bool,
    },
    /// The server says that an account has other devices now.
    Changed {
        account: String,
    },
    /// Something is in the mailbox.
    Receive,
    /// Whether an account has keys, so that somebody who is away can be
    /// written to.
    HasKeys {
        account: String,
    },
    Ask(KeyQuestion),
}

/// What the worker says.
#[derive(Debug)]
pub(crate) enum Reply {
    Standing(Standing),
    Sealed {
        id: i64,
        value: Result<String, Unsealed>,
    },
    Opened {
        id: i64,
        opened: Opened,
    },
    /// There are keys for more messages now.
    Joined,
    /// Nothing if the server does not say.
    HasKeys {
        account: String,
        yes: Option<bool>,
    },
    Answer(Answer),
}

/// Why something could not be encrypted: a code, and sometimes who it is
/// about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unsealed {
    pub(crate) code: &'static str,
    pub(crate) who: String,
}

/// How far the encryption is on a network.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyStatus {
    /// The server does not carry encrypted messages, or there is none.
    #[default]
    Off,
    /// It is for people with an account only.
    Guest,
    Failed,
    Starting,
    /// This device can read and write.
    Ready,
    /// Another device of the account has to approve this one.
    Pending,
    /// Another device of the account has removed this one.
    Removed,
}

/// Where this device stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Standing {
    pub status: KeyStatus,
    /// The code to enter on another device.
    pub code: Option<String>,
    /// How many devices of the account wait to be approved.
    pub waiting: usize,
    /// What is wrong, when it failed.
    pub problem: String,
    #[serde(skip)]
    pub(crate) device: Option<String>,
    /// The encrypted conversations that the devices of the account know.
    #[serde(skip)]
    pub(crate) places: Vec<String>,
}

/// What a person wants to know about keys, or to do with them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "key", rename_all = "kebab-case")]
pub enum KeyQuestion {
    /// Who can read a conversation, by its name.
    Readers {
        conversation: String,
        /// Filled in by the session.
        #[serde(skip)]
        accounts: Vec<String>,
        #[serde(skip)]
        without: Vec<String>,
    },
    /// The number to compare with somebody.
    Safety {
        account: String,
    },
    /// Accept a key, compared or not.
    Trust {
        account: String,
        public: String,
        verified: bool,
    },
    /// The devices of the own account.
    Devices,
    Approve {
        device: String,
        code: String,
    },
    Rename {
        device: String,
        name: String,
    },
    Remove {
        device: String,
    },
    /// Start over with a new key.
    Reset,
    /// Set this device up again after it was removed.
    Rejoin,
}

/// What a conversation has to do with encryption.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Secrecy {
    /// What is written there is encrypted.
    pub on: bool,
    /// It can be turned on and off here.
    pub available: bool,
    /// The server takes nothing else.
    pub required: bool,
    /// The account that a direct conversation is with, if it is known.
    pub peer: Option<String>,
    /// The nickname belongs to this other account now.
    pub stranger: Option<String>,
}
