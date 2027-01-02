//! What those who run a server can ask and do there, as IRC operators.
//!
//! Everything goes over the connection of the person, by the commands ferrixd
//! documents for it. There is no second way in, and no password is kept.

use std::net::IpAddr;

use ferrix_auth::Secret;
use ferrix_irc::{Message, format};
use serde::{Deserialize, Serialize};

/// The kinds of server notices (`MODE <nick> +s`).
pub(crate) const TOPICS: &[&str] =
    &["connect", "ban", "kill", "oper", "link", "flood", "override", "account", "plugin"];

/// Something only operators of the server can ask for.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "staff", rename_all = "kebab-case")]
pub enum StaffQuestion {
    /// Become an operator. The password is used once and not kept.
    Enter {
        name: String,
        password: Secret,
    },
    /// Stop being one.
    Leave,
    /// How the server is. This alone does not count as being active.
    Overview {
        /// Also what hardly changes: the version and the other servers.
        #[serde(default)]
        all: bool,
    },
    /// Who is there, or those who fit to a text.
    Users {
        text: String,
    },
    /// End somebody's connection.
    Kill {
        nick: String,
        reason: String,
    },
    /// Change the host others see of somebody.
    Host {
        nick: String,
        host: String,
    },
    Bans,
    /// How many of those who are there a ban would hit.
    Preview {
        kind: BanKind,
        mask: String,
    },
    Ban {
        kind: BanKind,
        mask: String,
        #[serde(default)]
        reason: String,
        /// When it ends by itself.
        minutes: Option<u32>,
        /// Also if it hits nearly everybody.
        #[serde(default)]
        force: bool,
    },
    Lift {
        kind: BanKind,
        mask: String,
    },
    Account {
        name: String,
    },
    ChangeAccount {
        name: String,
        change: AccountChange,
    },
    /// Go into a channel past its bans, and become its operator.
    TakeChannel {
        channel: String,
    },
    /// Say something to everybody.
    Announce {
        text: String,
    },
    /// Read the configuration again.
    Rehash,
    Connect {
        server: String,
    },
    Disconnect {
        server: String,
    },
    /// End the server, or start it anew. The password is asked for again.
    Stop {
        restart: bool,
        password: Secret,
    },
    /// What to be told about from now on.
    Watch {
        topics: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BanKind {
    /// By the mask of a person, on this server.
    Kline,
    /// By the mask of a person, on all servers of the network.
    Gline,
    /// By address, before anything else happens.
    Dline,
}

impl BanKind {
    pub(crate) const ALL: [Self; 3] = [Self::Kline, Self::Gline, Self::Dline];

    pub(crate) const fn command(self) -> &'static str {
        match self {
            Self::Kline => "KLINE",
            Self::Gline => "GLINE",
            Self::Dline => "DLINE",
        }
    }

    /// How `STATS` calls it.
    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Self::Kline => "k",
            Self::Gline => "g",
            Self::Dline => "d",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "change", rename_all = "kebab-case")]
pub enum AccountChange {
    Password {
        new: Secret,
    },
    /// Empty for none.
    Email {
        address: String,
    },
    /// Take the address as confirmed.
    Confirm,
    RemoveCertificate {
        fingerprint: String,
    },
    Delete,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "kebab-case")]
pub enum StaffAnswer {
    Counts(Counts),
    Uptime {
        seconds: u64,
    },
    Version {
        version: String,
    },
    Servers {
        servers: Vec<LinkedServer>,
    },
    Users {
        text: String,
        users: Vec<Online>,
        /// How many there are; `users` may hold fewer.
        total: usize,
        /// There are too many to list them without a text.
        large: bool,
    },
    Bans {
        kind: BanKind,
        /// None if this person may not see them.
        bans: Option<Vec<ServerBan>>,
    },
    Preview {
        kind: BanKind,
        mask: String,
        /// The nicknames a ban would hit; none if there are too many people
        /// to say.
        hits: Option<Vec<String>>,
    },
    Account(AccountFacts),
    /// Something happened on the server.
    Event {
        topic: String,
        text: String,
        at: i64,
    },
    /// Ferrix gave the rights back, because nobody used them.
    Idle,
}

/// How many there are. What the server did not say is missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub users: Option<u32>,
    pub most_users: Option<u32>,
    pub local: Option<u32>,
    pub servers: Option<u32>,
    pub operators: Option<u32>,
    /// Connections that have not logged in yet.
    pub unknown: Option<u32>,
    pub channels: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkedServer {
    pub name: String,
    /// The server it is linked to; empty for the one of this connection.
    pub uplink: String,
    pub hops: u32,
    pub about: String,
}

/// Somebody on the network.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Online {
    pub nick: String,
    pub user: String,
    /// What others see.
    pub host: String,
    /// Only known for people on the same server.
    pub address: Option<String>,
    pub server: String,
    pub account: Option<String>,
    pub realname: String,
    pub away: bool,
    pub operator: bool,
    pub bot: bool,
    /// Seconds without doing anything.
    pub idle: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerBan {
    pub mask: String,
    pub reason: String,
    pub by: String,
    /// In how many seconds it ends by itself.
    pub ends: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AccountFacts {
    pub name: String,
    pub found: bool,
    /// As the server words it: `configured`, `self-registered` or
    /// `central login`.
    pub kind: String,
    pub since: String,
    pub email: String,
    pub certificates: Vec<String>,
    /// This person may not ask.
    pub refused: bool,
}

/// The answer to `LUSERS`.
pub(crate) fn read_counts(answer: &[Message]) -> Counts {
    let mut counts = Counts::default();
    for message in answer {
        let number = |at: usize| message.param(at).parse().ok();
        match message.command.as_str() {
            "251" => {
                // "There are 3 users and 1 invisible on 2 servers"
                let numbers: Vec<u32> = message.last().split(' ').filter_map(|w| w.parse().ok()).collect();
                if let [visible, invisible, servers, ..] = numbers[..] {
                    counts.users = counts.users.or(Some(visible.saturating_add(invisible)));
                    counts.servers = Some(servers);
                }
            }
            "252" => counts.operators = number(1),
            "253" => counts.unknown = number(1),
            "254" => counts.channels = number(1),
            "265" => counts.local = number(1),
            "266" => (counts.users, counts.most_users) = (number(1).or(counts.users), number(2)),
            _ => {}
        }
    }
    counts
}

/// "Server Up 3 days 04:05:06"
pub(crate) fn read_uptime(text: &str) -> Option<u64> {
    let (days, time) = text.split_once(" days ").or_else(|| text.split_once(" days, "))?;
    let days: u64 = days.rsplit(' ').next()?.parse().ok()?;
    let mut seconds = 0;
    for part in time.trim().split(':') {
        seconds = seconds * 60 + part.parse::<u64>().ok().filter(|n| *n < 100)?;
    }
    days.checked_mul(86_400)?.checked_add(seconds)
}

pub(crate) fn read_servers(answer: &[Message]) -> Vec<LinkedServer> {
    let links = answer.iter().filter(|m| m.command == "364");
    links
        .map(|m| {
            let (hops, about) = m.last().split_once(' ').unwrap_or((m.last(), ""));
            let (name, uplink) = (format::clean(m.param(1)), format::clean(m.param(2)));
            LinkedServer {
                uplink: if uplink == name { String::new() } else { uplink },
                name,
                hops: hops.parse().unwrap_or(0),
                about: format::to_plain(about),
            }
        })
        .collect()
}

/// What to ask `WHO` for, and the number that marks the answer.
pub(crate) const WHO_FIELDS: &str = "%tuihsnflar,914";

pub(crate) fn read_users(answer: &[Message]) -> Vec<Online> {
    let read = |m: &Message| {
        let flags = |flags: &str| (flags.starts_with('G'), flags.contains('*'), flags.contains('B'));
        let known = |text: &str, unknown: &str| {
            Some(text).filter(|t| !t.is_empty() && *t != unknown).map(format::clean)
        };
        match m.command.as_str() {
            "354" if m.param(1) == "914" => {
                let (away, operator, bot) = flags(m.param(7));
                Some(Online {
                    user: format::clean(m.param(2)),
                    address: known(m.param(3), "255.255.255.255"),
                    host: format::clean(m.param(4)),
                    server: format::clean(m.param(5)),
                    nick: format::clean(m.param(6)),
                    idle: m.param(8).parse().ok(),
                    account: known(m.param(9), "0"),
                    realname: format::to_plain(m.param(10)),
                    away,
                    operator,
                    bot,
                })
            }
            "352" => {
                let (away, operator, bot) = flags(m.param(6));
                Some(Online {
                    user: format::clean(m.param(2)),
                    host: format::clean(m.param(3)),
                    server: format::clean(m.param(4)),
                    nick: format::clean(m.param(5)),
                    realname: format::to_plain(m.last().split_once(' ').map_or("", |(_, name)| name)),
                    away,
                    operator,
                    bot,
                    ..Online::default()
                })
            }
            _ => None,
        }
    };
    let mut users: Vec<Online> = answer.iter().filter_map(read).collect();
    users.sort_by_cached_key(|user| user.nick.to_lowercase());
    users
}

/// The answer to `STATS`, or none if it was refused.
pub(crate) fn read_bans(answer: &[Message]) -> Option<Vec<ServerBan>> {
    answer.iter().any(|m| m.command == "219").then(|| {
        answer
            .iter()
            .filter(|m| matches!(m.command.as_str(), "216" | "225" | "247") && m.params.len() > 3)
            .map(|m| {
                // "<reason> (set by <who>, ends in 1d 2h)"
                let text = format::to_plain(m.last());
                let (reason, rest) = text.rsplit_once(" (set by ").unwrap_or((&text, ""));
                let rest = rest.strip_suffix(')').unwrap_or(rest);
                let (by, end) =
                    rest.split_once(", ends in ").map_or((rest, None), |(by, end)| (by, Some(end)));
                ServerBan {
                    mask: format::clean(m.param(2)),
                    reason: reason.to_owned(),
                    by: by.to_owned(),
                    ends: end.and_then(read_duration),
                }
            })
            .collect()
    })
}

/// "1d 2h"
fn read_duration(text: &str) -> Option<u64> {
    text.split(' ').try_fold(0_u64, |sum, part| {
        let (number, unit) = part.split_at_checked(part.len().checked_sub(1)?)?;
        let unit = match unit {
            "d" => 86_400,
            "h" => 3600,
            "m" => 60,
            "s" => 1,
            _ => return None,
        };
        sum.checked_add(number.parse::<u64>().ok()?.checked_mul(unit)?)
    })
}

pub(crate) fn read_account(name: &str, answer: &[Message]) -> AccountFacts {
    let mut facts = AccountFacts { name: name.to_owned(), ..AccountFacts::default() };
    facts.refused = answer.iter().any(|m| matches!(m.command.as_str(), "481" | "723"));
    for m in answer.iter().filter(|m| m.command == "NOTE" && m.param(0) == "ACCOUNT" && m.param(1) == "INFO")
    {
        facts.found = true;
        facts.name = format::clean(m.param(2));
        let value = format::clean(m.param(4));
        match m.param(3) {
            "type" => facts.kind = value,
            "registered" => facts.since = value,
            "email" if value != "-" => facts.email = value,
            "certfp" => facts.certificates.push(value),
            _ => {}
        }
    }
    facts
}

/// Whether a ban would hit somebody. This is only to show beforehand what it
/// does: the server decides, and it also knows names of hosts.
pub(crate) fn hits(kind: BanKind, mask: &str, user: &Online) -> bool {
    let mask = mask.to_lowercase();
    let address = user.address.as_deref().unwrap_or_default().to_lowercase();
    if kind == BanKind::Dline {
        return !address.is_empty() && fits_host(&mask, &address);
    }
    // Only a G-line is for the people on other servers as well.
    if address.is_empty() && kind == BanKind::Kline {
        return false;
    }
    let (name, host) = mask.rsplit_once('@').unwrap_or(("*", &mask));
    let (nick, login) = name.split_once('!').unwrap_or(("*", name));
    fits(nick, &user.nick.to_lowercase())
        && fits(login, &user.user.to_lowercase())
        && [address, user.host.to_lowercase()].iter().any(|real| !real.is_empty() && fits_host(host, real))
}

fn fits_host(mask: &str, host: &str) -> bool {
    match mask.split_once('/') {
        Some((net, length)) => {
            let (Ok(net), Ok(length), Ok(host)) = (net.parse(), length.parse::<u32>(), host.parse()) else {
                return false;
            };
            let same = |a: u128, b: u128, bits: u32| {
                length <= bits && (length == 0 || (a ^ b) >> (bits - length) == 0)
            };
            match (net, host) {
                (IpAddr::V4(a), IpAddr::V4(b)) => same(u32::from(a).into(), u32::from(b).into(), 32),
                (IpAddr::V6(a), IpAddr::V6(b)) => same(a.into(), b.into(), 128),
                _ => false,
            }
        }
        None => fits(mask, host),
    }
}

/// `*` stands for any text, `?` for one character.
fn fits(mask: &str, text: &str) -> bool {
    let (mask, text): (Vec<char>, Vec<char>) = (mask.chars().collect(), text.chars().collect());
    let (mut m, mut t) = (0, 0);
    // Where the last `*` stands, and how far it reaches.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match mask.get(m) {
            Some('*') => {
                star = Some((m, t));
                m += 1;
            }
            Some(c) if *c == '?' || *c == text[t] => (m, t) = (m + 1, t + 1),
            _ => {
                let Some((at, reach)) = star else { return false };
                star = Some((at, reach + 1));
                (m, t) = (at + 1, reach + 1);
            }
        }
    }
    mask[m..].iter().all(|c| *c == '*')
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn lines(lines: &[&str]) -> Vec<Message> {
        lines.iter().map(|line| Message::parse(line.as_bytes()).unwrap()).collect()
    }

    #[test]
    fn reads_what_the_server_counts() {
        let counts = read_counts(&lines(&[
            ":s 251 me :There are 3 users and 1 invisible on 2 servers",
            ":s 252 me 1 :operator(s) online",
            ":s 254 me 7 :channels formed",
            ":s 265 me 4 9 :Current local users 4, max 9",
            ":s 266 me 5 12 :Current global users 5, max 12",
        ]));
        let expected = Counts {
            users: Some(5),
            most_users: Some(12),
            local: Some(4),
            servers: Some(2),
            operators: Some(1),
            unknown: None,
            channels: Some(7),
        };
        assert_eq!(counts, expected);
        assert_eq!(read_uptime("Server Up 2 days 01:00:05"), Some(176_405));
        assert_eq!(read_uptime("Server Up x"), None);
    }

    #[test]
    fn reads_server_bans() {
        let bans = read_bans(&lines(&[
            ":s 216 me K *!*@bad * :Spam (again) (set by sam, ends in 1d 2h)",
            ":s 216 me K *!*@worse * :no end (set by config)",
            ":s 219 me k :End",
        ]))
        .unwrap();
        assert_eq!(
            (bans[0].reason.as_str(), bans[0].by.as_str(), bans[0].ends),
            ("Spam (again)", "sam", Some(93_600))
        );
        assert_eq!((bans[1].by.as_str(), bans[1].ends), ("config", None));
        assert_eq!(read_bans(&lines(&[":s 723 me inspect :no"])), None);
    }

    #[test]
    fn says_whom_a_ban_hits() {
        let user = |host: &str, address: Option<&str>| Online {
            nick: "Bob".into(),
            user: "b".into(),
            host: host.into(),
            address: address.map(str::to_owned),
            ..Online::default()
        };
        let here = user("cloak.x", Some("203.0.113.7"));
        let away = user("far.example", None);
        for (kind, mask, a, b) in [
            (BanKind::Kline, "bob!*@*", true, false),
            (BanKind::Gline, "bob!*@*", true, true),
            (BanKind::Kline, "*!*@203.0.113.0/24", true, false),
            (BanKind::Kline, "*!*@203.0.112.0/24", false, false),
            (BanKind::Gline, "*!*@*.example", false, true),
            (BanKind::Kline, "*!x@*", false, false),
            (BanKind::Dline, "203.0.113.*", true, false),
            (BanKind::Dline, "0.0.0.0/0", true, false),
            (BanKind::Dline, "203.0.113.7/99", false, false),
            (BanKind::Dline, "2001:db8::/32", false, false),
        ] {
            assert_eq!((hits(kind, mask, &here), hits(kind, mask, &away)), (a, b), "{kind:?} {mask}");
        }
        assert!(hits(BanKind::Dline, "2001:db8::/32", &user("x", Some("2001:db8::1"))));
    }
}
