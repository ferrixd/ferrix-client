//! What others see of calls, and what goes between the signalling and the
//! transport.

use serde_json::Value;

use crate::keys::MediaKey;

/// The stream that the screen is sent in. The other side learns its name from
/// what we say about our media.
pub const SCREEN: &str = "ferrix-screen";

/// Who one may be called by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Privacy {
    #[default]
    All,
    Accounts,
    Channels,
    Nobody,
}

impl Privacy {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Accounts => "accounts",
            Self::Channels => "channels",
            Self::Nobody => "none",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::All, Self::Accounts, Self::Channels, Self::Nobody].into_iter().find(|it| it.name() == name)
    }
}

/// Whether calls are encrypted from one end to the other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Policy {
    Off,
    #[default]
    Optional,
    Required,
}

/// Who may do something in the calls of a channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Member,
    Voice,
    #[default]
    Op,
}

/// What the server says about calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Whether channels can have calls.
    pub group: bool,
    pub ring_timeout: u64,
    pub start_level: Level,
    pub moderate_level: Level,
    pub screen_share: bool,
    pub policy: Policy,
}

impl Default for Info {
    fn default() -> Self {
        Self {
            group: true,
            ring_timeout: 45,
            start_level: Level::Member,
            moderate_level: Level::Op,
            screen_share: true,
            policy: Policy::Optional,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The other person did not answer yet.
    Outgoing,
    Connecting,
    Connected,
    Reconnecting,
}

/// The way of sound and pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Direct,
    /// Everybody is connected with everybody.
    Mesh,
    /// Through a media server.
    Server,
}

/// The call this person takes part in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Active {
    /// Empty until the server lets the person into a channel call.
    pub id: String,
    /// The other person, or the channel.
    pub peer: String,
    pub group: bool,
    pub mode: Mode,
    pub status: Status,
    /// The other side knows of the call by now: it rings there.
    pub rings: bool,
    /// Started with pictures.
    pub video: bool,
    /// When it was connected, in milliseconds since 1970; 0 before.
    pub since: i64,
    pub encrypted: bool,
    /// The same for everybody, if nobody is in between.
    pub code: Option<String>,
}

/// Somebody calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ringing {
    pub id: String,
    pub from: String,
    /// The channel this person is invited to.
    pub channel: Option<String>,
    pub video: bool,
}

/// Somebody in the call; this person is not among them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Participant {
    /// Names them for the transport.
    pub sid: String,
    pub nick: String,
    pub audio: bool,
    pub video: bool,
    pub screen: bool,
    /// Muted by a moderator.
    pub muted: bool,
    /// Whether the connection to them works right now.
    pub connected: bool,
    pub hand: bool,
}

/// What this person sends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Local {
    pub audio: bool,
    pub video: bool,
    pub screen: bool,
    /// Muted by a moderator.
    pub muted: bool,
    pub hand: bool,
}

/// A call that goes on in a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCall {
    pub id: String,
    pub channel: String,
    pub video: bool,
    pub count: u32,
    pub by: String,
}

/// Everything there is to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    /// Whether this server has calls.
    pub available: bool,
    pub info: Info,
    pub privacy: Privacy,
    pub active: Option<Active>,
    pub ringing: Vec<Ringing>,
    pub participants: Vec<Participant>,
    pub local: Local,
    pub channels: Vec<ChannelCall>,
}

/// Where sound or a picture comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    Microphone,
    Camera,
    Screen,
    ScreenAudio,
}

impl Source {
    #[must_use]
    pub const fn is_video(self) -> bool {
        matches!(self, Self::Camera | Self::Screen)
    }
}

/// How to get through firewalls.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ice {
    #[serde(rename = "iceServers")]
    pub servers: Vec<IceServer>,
    /// `relay`: no other way may be used, so that nobody learns an address.
    #[serde(rename = "iceTransportPolicy")]
    pub policy: String,
    pub max_bitrate_kbps: Option<u32>,
}

impl Ice {
    #[must_use]
    pub fn relay_only(&self) -> bool {
        self.policy == "relay"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct IceServer {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
}

/// What the transport has to do. A link is the connection to one participant,
/// named by its `sid`.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// Starts a call: everything of an earlier one is gone.
    Begin {
        ice: Ice,
        encrypted: bool,
    },
    /// A connection where we make the offer. `polite` gives way if both sides
    /// make one at the same time.
    Connect {
        link: String,
        polite: bool,
    },
    /// A connection for an offer that came.
    Answer {
        link: String,
        offer: Value,
    },
    /// A description or a candidate of the other side.
    Signal {
        link: String,
        payload: Value,
    },
    Keys {
        link: String,
        send: MediaKey,
        receive: MediaKey,
    },
    /// This link goes on without our encryption.
    Plain {
        link: String,
    },
    Drop {
        link: String,
    },
    /// Looks for new ways on all links.
    Restart,
    /// Connects to a media server, in place of an earlier one.
    Server {
        url: String,
        token: String,
    },
    OurKey {
        key: MediaKey,
        index: u8,
    },
    TheirKey {
        who: String,
        key: MediaKey,
        index: u8,
    },
    /// What may leave this device. Anything else is dropped.
    Send(Local),
    End,
}

/// What comes from the transport.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Something for the other side of a link: its type and the JSON.
    Signal {
        link: String,
        kind: SignalKind,
        payload: Value,
    },
    Link {
        link: String,
        state: LinkState,
    },
    Server(LinkState),
    /// Something of this participant could not be decrypted.
    Undecipherable {
        link: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalKind {
    Offer,
    Answer,
    Candidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Connected,
    Reconnecting,
    Failed,
}

/// An encoded piece of sound or a picture that leaves this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub source: Source,
    /// Opus or VP8.
    pub data: Vec<u8>,
    /// In steps of 1/48000 s for sound and 1/90000 s for pictures.
    pub time: u64,
}

/// What the codecs have for the transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToNet {
    Frame(Frame),
    /// Nothing can be shown before the next whole picture.
    NeedPicture {
        who: String,
        source: Source,
    },
}

/// What the transport has for the codecs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromNet {
    /// `who` is the `sid` of a participant. With a `gap`, something before it
    /// is missing.
    Frame { who: String, frame: Frame, gap: bool },
    /// Somebody needs a whole picture of this.
    NeedPicture(Source),
    /// So many bits a second fit through for pictures.
    Bitrate(u64),
    /// Nothing of them is to be heard or seen any more.
    Gone { who: String },
    /// The call is over.
    End,
}
