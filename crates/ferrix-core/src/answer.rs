//! What a person can ask for, and what comes back.
//!
//! An interface sends these as JSON, so that it has to know only one form.

use ferrix_auth::Secret;
use ferrix_e2ee::{OwnDevice, Reader, Safety};
use ferrix_storage::Ignored;
use serde::{Deserialize, Serialize};

use crate::passkey::Passkey;
use crate::people::Profile;
use crate::secrets::KeyQuestion;
use crate::staff::{StaffAnswer, StaffQuestion};

/// Something to do in a channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "act", rename_all = "kebab-case")]
pub enum Act {
    /// Ask for its modes, bans and bots.
    Look,
    /// Change what is given. A mode is its letter, or its name if it has none.
    Change {
        topic: Option<String>,
        #[serde(default)]
        modes: Vec<ModeChange>,
    },
    Kick {
        nick: String,
        #[serde(default)]
        reason: String,
        member: Option<i64>,
    },
    /// Keep somebody out, or only silent, by nickname or by mask.
    Ban {
        who: String,
        #[serde(default)]
        mute: bool,
        /// When it ends by itself.
        minutes: Option<u32>,
        /// Also kick them.
        #[serde(default)]
        kick: bool,
        member: Option<i64>,
    },
    Unban {
        who: String,
        #[serde(default)]
        mute: bool,
    },
    /// Remove an entry of the list as the server wrote it.
    Lift {
        mask: String,
    },
    /// Give or take a rank such as `o` or `v`.
    Rank {
        nicks: Vec<String>,
        mode: char,
        on: bool,
        member: Option<i64>,
    },
    Invite {
        nick: String,
    },
    /// Add, remove, ask for or refuse a bot.
    Bot {
        verb: BotVerb,
        nick: String,
        #[serde(default)]
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModeChange {
    pub mode: String,
    pub on: bool,
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BotVerb {
    Add,
    Del,
    Ask,
    Deny,
}

/// Something to ask a network, or to change there.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "ask", rename_all = "kebab-case")]
pub enum Question {
    Person {
        nick: String,
    },
    /// The public channels, those that fit to a text.
    Channels {
        text: String,
    },
    /// Hide what somebody writes, or show it again.
    Ignore {
        nick: String,
        account: Option<String>,
        on: bool,
    },
    Ignored,
    /// Change fields of the own profile; an empty value removes one.
    Profile {
        fields: Vec<(String, String)>,
    },
    Away {
        reason: Option<String>,
    },
    Devices,
    Email,
    ChangeEmail {
        address: String,
    },
    VerifyEmail {
        code: String,
    },
    ChangePassword {
        old: Secret,
        new: Secret,
    },
    EndLogins,
    /// The passkeys of the account.
    Passkeys,
    AddPasskey {
        name: String,
        /// Of the device, if it has one.
        #[serde(default)]
        pin: Secret,
        /// Ferrix keeps it itself, and needs no other device.
        #[serde(default)]
        own: bool,
    },
    RenamePasskey {
        id: String,
        name: String,
    },
    RemovePasskey {
        id: String,
    },
    /// The client certificates that log in to the account.
    Certificates,
    /// Lets this device log in with a certificate from now on.
    AddCertificate {
        /// The engine knows it.
        #[serde(skip)]
        fingerprint: String,
    },
    RemoveCertificate {
        fingerprint: String,
    },
    DeleteAccount {
        password: Secret,
    },
    /// About the keys of encrypted messages.
    Keys(KeyQuestion),
    /// For those who run the server.
    Staff(StaffQuestion),
    /// Write encrypted in a conversation from now on, or not any more.
    Encrypt {
        conversation: String,
        on: bool,
    },
    /// Go on with the account that has the nickname now.
    AcceptStranger {
        conversation: String,
    },
}

/// What was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "answer", rename_all = "kebab-case")]
pub enum Answer {
    Channel(Box<ChannelInfo>),
    Bans {
        channel: String,
        bans: Vec<Ban>,
    },
    Bots {
        channel: String,
        bots: Vec<ChannelBot>,
    },
    /// Something about the bots of a channel has changed.
    BotsChanged {
        channel: String,
    },
    Person(Box<Person>),
    Channels {
        text: String,
        channels: Vec<ListedChannel>,
        /// The server searched: there are too many to list them all.
        large: bool,
    },
    Ignored {
        people: Vec<Ignored>,
    },
    Devices {
        devices: Vec<Device>,
    },
    Email {
        address: Option<String>,
    },
    /// None if the server has no passkeys, or the account cannot have any.
    Passkeys {
        passkeys: Option<Vec<Passkey>>,
    },
    /// Their fingerprints; none if the server has no such login.
    Certificates {
        certificates: Option<Vec<String>>,
    },
    /// Who can read a conversation, and the members who cannot, because they
    /// have no account.
    Readers {
        conversation: String,
        readers: Vec<Reader>,
        without: Vec<String>,
        /// Whether the server said.
        complete: bool,
    },
    /// The number to compare. There is none for somebody without a key, or
    /// with several.
    Safety {
        account: String,
        safety: Option<Safety>,
        /// Whether the server said.
        known: bool,
    },
    /// The devices of the account that have keys.
    KeyDevices {
        devices: Vec<OwnDevice>,
    },
    /// What was said about keys may be out of date.
    KeysChanged,
    /// For those who run the server.
    Staff(StaffAnswer),
    /// How a change of the account or the profile ended.
    Done {
        what: &'static str,
        #[serde(flatten)]
        outcome: Outcome,
    },
}

/// Whether the server did it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum Outcome {
    /// The code of the server, such as `VERIFICATION_REQUIRED`.
    Done { code: String },
    /// The code and the words of the server; `NO_ANSWER` has no words.
    Refused { code: String, text: String },
}

/// What can be set in a channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub channel: String,
    pub topic: String,
    pub topic_length: Option<usize>,
    /// Whether this person is an operator there.
    pub operator: bool,
    pub switches: Vec<Switch>,
    pub key: String,
    pub limit: String,
    /// Whether bans can end by themselves.
    pub can_end: bool,
    /// Whether the server has bots to offer.
    pub has_bots: bool,
}

/// A mode that is on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Switch {
    /// Its letter, or its name if it has none.
    pub mode: String,
    /// The name the server has for it, if any.
    pub name: String,
    pub on: bool,
}

/// An entry of the ban list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ban {
    /// As the server lists it.
    pub mask: String,
    /// Whom it is about, without what stands before it.
    pub who: String,
    pub mute: bool,
    pub by: String,
    /// When it was set, in milliseconds; 0 if unknown.
    pub at: i64,
    /// When it ends by itself; 0 if it does not.
    pub until: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelBot {
    pub nick: String,
    /// `present`, `offered`, `requested` or `denied`.
    pub state: String,
    /// Who asked, if the server says so.
    pub by: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedChannel {
    pub name: String,
    pub people: u32,
    pub topic: String,
    pub joined: bool,
}

/// What is known about somebody.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Person {
    pub nick: String,
    pub found: bool,
    pub me: bool,
    pub account: Option<String>,
    pub profile: Profile,
    pub user: String,
    pub host: String,
    pub realname: String,
    pub server: String,
    pub away: Option<String>,
    pub channels: Vec<String>,
    pub secure: bool,
    pub operator: bool,
    pub bot: bool,
    /// Seconds without doing anything, and when they came (milliseconds).
    pub idle: Option<i64>,
    pub since: Option<i64>,
    /// Anything else the server says.
    pub more: Vec<String>,
    pub ignored: bool,
}

/// One of the own connections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Device {
    pub here: bool,
    pub since: i64,
    pub active: i64,
    pub address: String,
    pub secure: bool,
}
