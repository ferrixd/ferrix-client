//! The part of Ferrix that knows what is going on.
//!
//! [`session::Session`] is one network: it takes lines of the server and
//! requests of the person, and gives back lines to send and what has changed.
//! It does no I/O. [`engine`] runs the sessions, the connections and the
//! database. An interface only sends [`Command`]s and shows [`Update`]s.

mod answer;
mod batch;
pub mod bots;
mod buffer;
mod config;
pub mod engine;
pub mod input;
pub mod passkey;
mod people;
pub mod profiles;
mod secrets;
pub mod session;
mod staff;
pub mod vault;

pub use answer::{
    Act, Answer, Ban, BotVerb, ChannelBot, ChannelInfo, Device, ListedChannel, ModeChange, Outcome, Person,
    Question, Switch,
};
pub use buffer::{Buffer, BufferKind, Member};
pub use config::{NetworkConfig, Problem, Route};
pub use engine::{
    Browse, BufferId, BufferView, Certify, Command, Engine, Enroll, Enrolled, Fetched, FileProblem,
    NetworkView, Purpose, Source, Terms, Update, UploadView, Want,
};
pub use ferrix_e2ee::{DeviceState, OwnDevice, Reader, Safety};
pub use ferrix_network::{CertificateError, ClientCertificate, Fingerprint};
pub use ferrix_storage::{
    Arrangement, Bookmark, ChatMessage, Delivery, EventKind, Form, Hit, Ignored, MessageKind, Preview,
    Reaction, Safe, Seal, Sealed,
};
pub use people::{PROFILE_KEYS, Profile, check_field};
pub use secrets::{KeyQuestion, KeyStatus, Secrecy, Standing};
pub use session::{Arrange, CallAct, Notice, Phase, Subscription};
pub use staff::{
    AccountChange, AccountFacts, BanKind, Counts, LinkedServer, Online, ServerBan, StaffAnswer, StaffQuestion,
};
pub use {ferrix_calls as calls, ferrix_settings as settings};
