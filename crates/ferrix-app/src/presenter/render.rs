//! Single things as JSON.

use std::sync::Arc;

use ferrix_core::bots::Workflow;
use ferrix_core::{
    Answer, BufferKind, BufferView, ChatMessage, Delivery, Enrolled, EventKind, Hit, Member, MessageKind,
    NetworkView, Notice, Phase, Problem, Profile, Seal,
};
use ferrix_irc::format;
use ferrix_network::Distrust;
use serde_json::{Value, json};

use crate::rows::Row;
use crate::{clock, emoji, files, markdown};

/// Messages of the same person within this time belong together.
const GROUP: i64 = 5 * 60_000;

/// How many colors there are for names.
const NAME_COLORS: u32 = 8;

const PREVIEW: usize = 160;

/// What a row takes from the other messages.
#[derive(Debug, Clone)]
pub(super) struct Around {
    /// The time of the message before, for the change of the day.
    pub(super) previous: i64,
    /// Whether it starts a group, with the name above it.
    pub(super) starts: bool,
    pub(super) reply: Option<Arc<ChatMessage>>,
    pub(super) first_unread: bool,
    pub(super) nick: String,
    /// Whether to show Markdown, and what the server says about links.
    pub(super) markdown: bool,
    pub(super) previews: bool,
    pub(super) profile: Option<Arc<Profile>>,
    /// What a bot does because of it.
    pub(super) work: Vec<Workflow>,
}

impl Around {
    pub(super) fn same(&self, other: &Self) -> bool {
        let same_reply = match (&self.reply, &other.reply) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_reply
            && self.profile == other.profile
            && self.work == other.work
            && (self.previous, self.starts, self.first_unread, &self.nick, self.markdown, self.previews)
                == (
                    other.previous,
                    other.starts,
                    other.first_unread,
                    &other.nick,
                    other.markdown,
                    other.previews,
                )
    }
}

pub(super) fn starts_group(previous: &ChatMessage, message: &ChatMessage) -> bool {
    let groups = |m: &ChatMessage| matches!(m.kind, MessageKind::Text | MessageKind::Notice);
    !groups(previous)
        || !groups(message)
        || previous.kind != message.kind
        || previous.nick != message.nick
        || message.reply_to.is_some()
        || message.time - previous.time > GROUP
}

/// Whether an event is one of the many that most people do not want to see.
pub(super) const fn is_minor(kind: EventKind) -> bool {
    matches!(kind, EventKind::Join | EventKind::Part | EventKind::Quit | EventKind::Nick)
}

fn preview(text: &str) -> String {
    let plain = markdown::to_plain(text).replace('\n', " ");
    match plain.char_indices().nth(PREVIEW) {
        Some((at, _)) => format!("{}…", &plain[..at]),
        None => plain,
    }
}

/// The same color for the same person on every device and every day.
pub(super) fn name_color(name: &str) -> u32 {
    let hash = name
        .to_lowercase()
        .bytes()
        .fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    (hash ^ (hash >> 15)) % NAME_COLORS
}

const fn event(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Join => "join",
        EventKind::Part => "part",
        EventKind::Quit => "quit",
        EventKind::Kick => "kick",
        EventKind::Nick => "nick",
        EventKind::Topic => "topic",
        EventKind::Mode => "mode",
        EventKind::Rename => "rename",
        EventKind::Info => "info",
        EventKind::Invite => "invite",
        EventKind::Wallops => "wallops",
        EventKind::Work => "work",
    }
}

const fn seal(seal: Seal) -> &'static str {
    match seal {
        Seal::Waiting => "waiting",
        Seal::Verified => "verified",
        Seal::Known => "known",
        Seal::Changed => "changed",
        Seal::Unknown => "unknown",
        Seal::Foreign => "foreign",
        Seal::Replay => "replay",
        Seal::Broken => "broken",
    }
}

pub(super) fn message(message: &ChatMessage, around: &Around) -> Row {
    let (kind, event) = match message.kind {
        MessageKind::Text => ("text", ""),
        MessageKind::Notice => ("notice", ""),
        MessageKind::Action => ("action", ""),
        MessageKind::Call => ("call", ""),
        MessageKind::Event(kind) => ("event", event(kind)),
    };
    let (state, reason) = match &message.delivery {
        Delivery::Confirmed => ("confirmed", ""),
        Delivery::Sending => ("sending", ""),
        Delivery::Queued => ("queued", ""),
        Delivery::Sent => ("sent", ""),
        Delivery::Unknown => ("unknown", ""),
        Delivery::Failed(reason) => ("failed", reason.as_str()),
        Delivery::Unsealed { who, .. } => ("unsealed", who.as_str()),
    };
    let code = match &message.delivery {
        Delivery::Unsealed { code, .. } => code,
        _ => "",
    };
    let reply = message.reply_to.as_ref().map(|id| match &around.reply {
        Some(original) => json!({
            "msgid": id,
            "id": original.id,
            "nick": format::clean(&original.nick),
            "text": preview(&original.text),
        }),
        // Deleted, or older than what is loaded.
        None => json!({ "msgid": id }),
    });
    let reactions = message.reactions.iter().map(|reaction| {
        json!({
            "emoji": reaction.emoji,
            "count": reaction.nicks.len(),
            "own": reaction.nicks.iter().any(|nick| nick.eq_ignore_ascii_case(&around.nick)),
            "nicks": reaction.nicks.iter().map(|nick| format::clean(nick)).collect::<Vec<_>>(),
        })
    });
    let color = name_color(message.account.as_deref().unwrap_or(&message.nick));
    let mentions = !message.own
        && !matches!(message.kind, MessageKind::Event(_))
        && format::mentions(&message.text, &around.nick);
    let speaks = matches!(message.kind, MessageKind::Text | MessageKind::Notice);
    let html = if speaks && around.markdown {
        markdown::to_rich(&message.text)
    } else {
        format::to_rich(&message.text)
    };
    let html = emoji::mark(&html);
    let preview =
        message.preview.as_ref().filter(|_| around.previews).map(
            |preview| json!({ "title": preview.title, "snippet": preview.snippet, "image": preview.image }),
        );
    let value = json!({
        "id": message.id,
        "msgid": message.msgid,
        "time": message.time,
        "previous": around.previous,
        "nick": format::clean(&message.nick),
        "account": message.account.as_deref().map(format::clean),
        "color": color,
        "kind": kind,
        "event": event,
        "html": html,
        "text": format::to_plain(&message.text),
        // Only for what did not get through: it can be written anew.
        "source": message.delivery.is_lost().then_some(&message.text),
        "own": message.own,
        "bot": message.bot,
        "state": state,
        "reason": reason,
        "code": code,
        "seal": message.sealed.as_ref().map(|sealed| seal(sealed.seal)),
        "starts": around.starts,
        "firstUnread": around.first_unread,
        "mentions": mentions,
        "reply": reply,
        "reactions": reactions.collect::<Vec<_>>(),
        "aside": message.aside,
        "profile": around.profile,
        "work": around.work,
        "preview": preview,
        "bookmark": message.bookmark.map(|bookmark| json!({ "remind": bookmark.remind })),
        "canBookmark": !message.aside
            && message.delivery.is_done()
            && !matches!(message.kind, MessageKind::Event(_)),
        "files": files::links(&message.text, message.voice.as_deref()),
    });
    Row::new(message.id.to_string(), &value)
}

pub(super) fn members(members: &[Member], profile: impl Fn(&str) -> Option<Arc<Profile>>) -> Vec<Row> {
    let rank = |member: &Member| member.prefixes.chars().next().map(String::from).unwrap_or_default();
    let mut before = None;
    let rows = members.iter().map(|member| {
        let own = rank(member);
        let heads = before.as_ref() != Some(&own);
        let count = if heads { members.iter().filter(|m| rank(m) == own).count() } else { 0 };
        let value = json!({
            "nick": format::clean(&member.nick),
            "account": member.account.as_deref().map(format::clean),
            "color": name_color(member.account.as_deref().unwrap_or(&member.nick)),
            "id": member.id,
            "away": member.away,
            "bot": member.bot,
            "oper": member.oper,
            "profile": profile(&member.nick),
            "rank": own,
            "heads": heads,
            "count": count,
        });
        before = Some(own);
        Row::new(member.nick.clone(), &value)
    });
    rows.collect()
}

pub(super) fn hit(hit: &Hit, name: &str, network: &str) -> Value {
    json!({
        "id": hit.message.id,
        "conversation": format!("{}/{}", hit.network, hit.buffer),
        "name": name,
        "nick": format::clean(&hit.message.nick),
        "color": name_color(hit.message.account.as_deref().unwrap_or(&hit.message.nick)),
        "time": hit.message.time,
        "text": preview(&hit.message.text),
        "network": network,
        "bookmark": hit.message.bookmark.map(|bookmark| json!({ "remind": bookmark.remind })),
    })
}

pub(super) const fn kind(kind: BufferKind) -> &'static str {
    match kind {
        BufferKind::Server => "server",
        BufferKind::Channel => "channel",
        BufferKind::Direct => "direct",
    }
}

pub(super) fn conversation(buffer: &BufferView) -> Value {
    json!({
        "id": format!("{}/{}", buffer.id.network, buffer.id.key),
        "name": buffer.name,
        "kind": kind(buffer.kind),
        "joined": buffer.joined,
        "unread": buffer.unread,
        "mentions": buffer.mentions,
        "online": buffer.online,
        "away": buffer.away,
        "color": name_color(&buffer.name),
        "secret": buffer.secrecy.on,
        "favorite": buffer.place.favorite,
        "folder": buffer.place.folder,
        "archived": buffer.place.archived,
        "muted": buffer.muted,
        "every": buffer.place.every,
        // For good if there is no time.
        "mutedUntil": (buffer.place.muted != i64::MAX).then_some(buffer.place.muted),
        "last": buffer.last.as_deref().map(last),
    })
}

/// The newest message, for the list of conversations.
fn last(message: &ChatMessage) -> Value {
    let files = files::links(&message.text, message.voice.as_deref());
    // The address of a file says nothing.
    let file = files.first().filter(|file| file["link"].as_str() == Some(message.text.trim()));
    json!({
        "nick": format::clean(&message.nick),
        "own": message.own,
        "time": message.time,
        "text": if file.is_some() { String::new() } else { preview(&message.text) },
        "file": file.map(|file| &file["kind"]),
        "seal": message.sealed.as_ref().map(|sealed| seal(sealed.seal)),
        "waits": message.delivery.is_waiting(),
        "lost": message.delivery.is_lost(),
    })
}

pub(super) fn notice(network: i64, notice: &Notice) -> Value {
    match notice {
        Notice::Mentioned { key, conversation, direct, message } => json!({
            "what": "mentioned",
            "id": format!("{network}/{key}"),
            "conversation": format::clean(conversation),
            "direct": direct,
            "nick": format::clean(&message.nick),
            "text": preview(&message.text),
        }),
        Notice::Refused(text) => {
            json!({ "what": "refused", "network": network, "detail": format::to_plain(text) })
        }
        Notice::Invited { by, channel } => json!({
            "what": "invited",
            "network": network,
            "by": format::clean(by),
            "channel": format::clean(channel),
        }),
        Notice::Wallops { by, text } => json!({ "what": "wallops", "by": by, "text": text }),
        Notice::KeyWanted { channel } => {
            json!({ "what": "key-wanted", "network": network, "channel": format::clean(channel) })
        }
        Notice::NotBanned { who, channel, mute } => {
            json!({ "what": "not-banned", "who": who, "channel": format::clean(channel), "mute": mute })
        }
        Notice::NotEncrypted { code, who } => {
            json!({ "what": "not-encrypted", "code": code, "who": format::clean(who) })
        }
        Notice::NoAccount { nick } => {
            json!({ "what": "not-encrypted", "code": "no-account", "who": format::clean(nick) })
        }
        Notice::DeviceWaits => json!({ "what": "device-waits", "network": network }),
        Notice::BanCannotEnd => json!({ "what": "ban-cannot-end" }),
        Notice::SomebodyElse { nick } => json!({ "what": "somebody-else", "nick": format::clean(nick) }),
        Notice::Ignored { nick, on } => json!({ "what": "ignoring", "nick": format::clean(nick), "on": on }),
        Notice::Bot { code, channel, nick, by, text } => json!({
            "what": "bot", "network": network, "code": code, "channel": channel,
            "nick": nick, "by": by, "text": text,
        }),
        Notice::CallEnded { peer, reason } => json!({
            "what": "call-ended", "network": network, "peer": format::clean(peer), "reason": reason,
        }),
        Notice::Call { code } => json!({ "what": "call", "network": network, "code": code }),
        Notice::Show { what, text } => {
            json!({ "what": "show", "network": network, "pane": what, "text": text })
        }
    }
}

/// An answer as an event; its own field `answer` says what it is.
pub(super) fn answer(network: i64, answer: &Answer) -> Option<Value> {
    let mut value = match serde_json::to_value(answer) {
        Ok(value) => value,
        Err(error) => {
            tracing::error!("an answer: {error}");
            return None;
        }
    };
    value["what"] = json!("answer");
    value["network"] = json!(network);
    if let Answer::Done { what, .. } = answer {
        value["about"] = json!(what);
    }
    if let Answer::Person(person) = answer {
        value["color"] = json!(name_color(person.account.as_deref().unwrap_or(&person.nick)));
        value["offset"] = json!(person.profile.get("timezone").and_then(|zone| clock::offset(zone)));
    }
    Some(value)
}

pub(super) fn enrolled(host: &str, result: &Enrolled) -> Value {
    let mut value = match result {
        Enrolled::Terms(terms) => json!({ "terms": terms }),
        Enrolled::Answer(outcome) => json!({ "result": outcome }),
        // It goes the same way as a password that is typed in.
        Enrolled::Login { account, token } => {
            json!({ "login": { "account": account, "token": token.expose() } })
        }
        Enrolled::Failed(why) => json!({ "problem": problem(why) }),
    };
    value["what"] = json!("enrolled");
    value["host"] = json!(host);
    value
}

fn problem(problem: &Problem) -> Value {
    let (kind, detail) = match problem {
        Problem::HostNotFound => ("host-not-found", ""),
        Problem::Unreachable(text) => ("unreachable", text.as_str()),
        Problem::Timeout => ("timeout", ""),
        Problem::Certificate { reason, fingerprint } => {
            let (reason, detail) = match reason {
                Distrust::Changed => ("changed", ""),
                Distrust::UnknownIssuer => ("unknown-issuer", ""),
                Distrust::Expired => ("expired", ""),
                Distrust::NotYetValid => ("not-yet-valid", ""),
                Distrust::WrongHost => ("wrong-host", ""),
                Distrust::Other(text) => ("other", text.as_str()),
            };
            return json!({
                "kind": "certificate",
                "reason": reason,
                "detail": detail,
                "fingerprint": fingerprint.map(|f| f.to_string()),
                "permanent": true,
            });
        }
        Problem::Tls(text) => ("tls", text.as_str()),
        Problem::Proxy(text) => ("proxy", text.as_str()),
        Problem::NeedsProxy => ("needs-proxy", ""),
        Problem::PasswordMissing => ("password-missing", ""),
        Problem::CertificateMissing => ("certificate-missing", ""),
        Problem::PlaintextForbidden => ("plaintext-forbidden", ""),
        Problem::Settings(text) => ("settings", text.as_str()),
        Problem::LoginRefused(text) => ("login-refused", text.as_str()),
        Problem::LoginImpossible(text) => ("login-impossible", text.as_str()),
        Problem::AccountRequired => ("account-required", ""),
        Problem::Refused(text) => ("refused", text.as_str()),
        Problem::Lost(text) => ("lost", text.as_str()),
    };
    json!({ "kind": kind, "detail": format::to_plain(detail), "permanent": problem.is_permanent() })
}

pub(super) fn network(network: &NetworkView) -> Value {
    let phase = match network.phase {
        Phase::Offline => "offline",
        Phase::Connecting => "connecting",
        Phase::Negotiating => "negotiating",
        Phase::Authenticating => "authenticating",
        Phase::Registering => "registering",
        Phase::Online => "online",
        Phase::Waiting => "waiting",
    };
    // What protects the way to the server. Whether messages are protected from
    // the server itself is a matter of each conversation.
    let security = match &network.tls {
        Some(tls) if tls.hybrid => "hybrid",
        Some(_) => "tls",
        None if network.phase == Phase::Online => "none",
        None => "unknown",
    };
    json!({
        "id": network.id,
        "name": format::clean(&network.name),
        "config": network.config,
        "phase": phase,
        "nick": format::clean(&network.nick),
        "account": network.account,
        "security": security,
        "tls": network.tls.as_ref().map(|tls| json!({
            "version": tls.version,
            "cipher": tls.cipher,
            "group": tls.group,
            "fingerprint": tls.fingerprint.map(|f| f.to_string()),
        })),
        "problem": network.problem.as_ref().map(problem),
        "caps": network.caps,
        "away": network.away,
        "staff": network.staff,
        "passwordless": network.passwordless,
        "commands": network.commands,
        "files": network.files,
        "icon": network.icon,
        "keys": network.keys,
        "certificate": network.certificate.map(|f| f.to_string()),
        "proxied": network.proxied,
    })
}
