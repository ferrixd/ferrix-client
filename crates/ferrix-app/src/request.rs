//! What the interface asks for, as JSON.

use ferrix_core::{Act, Arrange, Browse, BufferId, Enroll, NetworkConfig, Question};
use ferrix_settings::Settings;
use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::Value;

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

/// What to see in the inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Inbox {
    Mentions,
    Bookmarks,
}

impl From<Inbox> for Browse {
    fn from(inbox: Inbox) -> Self {
        match inbox {
            Inbox::Mentions => Self::Mentions,
            Inbox::Bookmarks => Self::Bookmarks,
        }
    }
}

/// What to do with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Want {
    /// As large as fits into a conversation.
    Picture,
    /// As large as a screen.
    Large,
    Face,
    Save,
}

/// A password on its way in. Never printed.
#[derive(Clone, Default, Deserialize)]
pub(crate) struct Password(pub(crate) String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(…)")
    }
}

/// What to do with the client certificate of a network.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Certificate {
    #[default]
    Keep,
    Make,
    /// The one that was read last.
    Chosen,
    Remove,
}

/// How to write messages to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Written {
    Text,
    Json,
}

/// A look at camera and microphone before a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub(crate) struct Look {
    pub(crate) audio: bool,
    pub(crate) video: bool,
}

/// What to do with a call. `audio` and `video` say what is on at first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "call", rename_all = "kebab-case")]
pub(crate) enum Call {
    Place {
        nick: String,
        audio: bool,
        video: bool,
    },
    Accept {
        id: String,
        audio: bool,
        video: bool,
    },
    Start {
        channel: String,
        audio: bool,
        video: bool,
        encrypted: bool,
    },
    Join {
        id: String,
        audio: bool,
        video: bool,
    },
    Reject {
        id: String,
    },
    HangUp,
    Audio {
        on: bool,
    },
    Video {
        on: bool,
    },
    Hand {
        up: bool,
    },
    /// Shows a screen or a window, or nothing any more.
    Screen {
        surface: Option<String>,
        #[serde(default)]
        sound: bool,
    },
    /// The key to talk is down or up.
    Talk {
        on: bool,
    },
    /// How loud somebody is, only here, in percent.
    Volume {
        sid: String,
        volume: u8,
    },
    /// Turns off the sound that somebody shares, only here.
    Hush {
        sid: String,
        on: bool,
    },
    Invite {
        nick: String,
    },
    Mute {
        nick: String,
        on: bool,
    },
    Remove {
        nick: String,
        ban: bool,
    },
    /// Ends it for everybody.
    End,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub(crate) enum Request {
    Unlock {
        passphrase: Password,
    },
    /// Closes the database until the passphrase comes again.
    Lock,
    /// Plays the tone of a notification.
    Chime,
    /// Sets a passphrase, or takes it away.
    Protect {
        old: Option<Password>,
        new: Option<Password>,
    },
    /// Writes everything to an encrypted file.
    BackUp {
        passphrase: Password,
    },
    Restore {
        file: String,
        passphrase: Password,
    },
    /// Writes messages to a file that is not encrypted.
    WriteMessages {
        form: Written,
        /// Only those of this conversation.
        id: Option<Id>,
    },
    WriteNetworks,
    ReadNetworks {
        file: String,
    },
    /// Adds some of the networks that were read.
    TakeNetworks {
        which: Vec<usize>,
    },
    ReadCertificate {
        file: String,
    },
    ProxyPassword {
        password: Password,
    },
    /// Deletes messages on this device.
    ForgetMessages {
        id: Option<Id>,
    },
    /// Deletes everything on this device.
    Wipe,
    /// A push service has said where it takes messages for a network.
    Pushed {
        network: i64,
    },
    /// A question to the phone that may take a while, see `system.rs`.
    Device {
        what: String,
        details: Value,
    },
    /// The person has chosen another push service.
    PushAnew,
    AddNetwork {
        config: NetworkConfig,
        password: Password,
        channels: Vec<String>,
        #[serde(default)]
        certificate: Certificate,
    },
    EditNetwork {
        id: i64,
        config: NetworkConfig,
        /// Missing when it stays as it is.
        password: Option<Password>,
        #[serde(default)]
        certificate: Certificate,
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
    /// Looks which version of Ferrix is the newest.
    Newest,
    /// Checks the way to a network, step by step.
    Diagnose {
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
    Browse {
        what: Inbox,
    },
    /// Puts a conversation somewhere else in the list, or silences it.
    Arrange {
        id: Id,
        arrange: Arrange,
    },
    /// Opens or closes a part of the list.
    Turn {
        group: String,
    },
    Bookmark {
        id: Id,
        message: i64,
        on: bool,
        /// When to remind the person of it, in milliseconds.
        remind: Option<i64>,
    },
    /// Something in a channel.
    Channel {
        id: Id,
        act: Act,
    },
    Ask {
        network: i64,
        question: Question,
    },
    /// The person starts to type a command.
    WantCommands,
    /// Says to a bot what to do with its work.
    TellBot {
        workflow: u64,
        action: String,
        step: Option<String>,
        text: Option<String>,
    },
    /// Shares a file in a conversation, or what is in the clipboard.
    Attach {
        id: Id,
        /// As an address, `file://…`.
        file: Option<String>,
    },
    /// Shares what the camera shows right now.
    Photo {
        id: Id,
    },
    /// Looks for a QR code in a file, or else in what the camera shows.
    Scan {
        file: Option<String>,
    },
    /// Asks for the messages of a conversation with files.
    Gallery {
        id: Id,
    },
    /// Asks how much was fetched and is kept here, or deletes it.
    Shelf {
        clear: bool,
    },
    /// Uploads a new picture of this person.
    Face {
        network: i64,
        file: String,
    },
    /// Plays the sound that a link leads to, from this time in milliseconds.
    Play {
        network: i64,
        link: String,
        at: u64,
    },
    StopSound,
    /// Gets the video that a link leads to, for the player of the toolkit.
    Watch {
        network: i64,
        link: String,
    },
    StopWatching,
    /// Starts a voice message for a conversation.
    Record {
        id: Id,
    },
    /// Ends it, and sends it if `send` is set.
    EndRecording {
        send: bool,
    },
    RetryUpload {
        id: u64,
    },
    CancelUpload {
        id: u64,
    },
    Fetch {
        network: i64,
        link: String,
        want: Want,
    },
    /// Makes an account, or a new password.
    Enroll {
        config: NetworkConfig,
        step: Enroll,
    },
    Call {
        network: i64,
        call: Call,
    },
    /// Turns on camera and microphone for a look, or off again.
    Look {
        look: Option<Look>,
    },
    /// Which microphones, loudspeakers and cameras there are.
    Devices,
    /// What of the screen can be shown.
    Surfaces,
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
    fn reads_what_the_core_understands() {
        for json in [
            r##"{"do":"channel","id":"1/#a","act":{"act":"ban","who":"x","minutes":60,"kick":true}}"##,
            r##"{"do":"channel","id":"1/#a","act":{"act":"change","modes":[{"mode":"k","on":true,"value":"x"}]}}"##,
            r#"{"do":"ask","network":1,"question":{"ask":"change-password","old":"a","new":"b"}}"#,
            r#"{"do":"call","network":1,"call":{"call":"place","nick":"x","audio":true,"video":false}}"#,
            r#"{"do":"call","network":1,"call":{"call":"screen","surface":null}}"#,
            r#"{"do":"look","look":{"audio":true,"video":false}}"#,
            r#"{"do":"look","look":null}"#,
            r#"{"do":"lock"}"#,
            r#"{"do":"protect","old":null,"new":"x"}"#,
            r##"{"do":"write-messages","form":"json","id":"1/#a"}"##,
            r#"{"do":"forget-messages","id":null}"#,
            r#"{"do":"ask","network":1,"question":{"ask":"add-certificate"}}"#,
            r#"{"do":"add-network","config":{"host":"h","method":"external","route":"proxy"},"password":"","channels":[],"certificate":"make"}"#,
            r#"{"do":"arrange","id":"1/bob","arrange":{"mute":-1}}"#,
            r#"{"do":"bookmark","id":"1/bob","message":5,"on":true,"remind":null}"#,
            r#"{"do":"browse","what":"mentions"}"#,
            r#"{"do":"enroll","config":{"host":"h"},"step":{"step":"forgot","account":"a"}}"#,
        ] {
            serde_json::from_str::<Request>(json).unwrap();
        }
    }

    #[test]
    fn passwords_are_not_printed() {
        let json = r#"{"do":"add-network","config":{"host":"h"},"password":"geheim","channels":[]}"#;
        let request: Request = serde_json::from_str(json).unwrap();
        assert!(!format!("{request:?}").contains("geheim"));
    }
}
