//! What a person writes into the input field.

/// What the input means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Say(String),
    Action(String),
    /// Channels to join, and their keys.
    Join(String, Option<String>),
    /// Leaves this channel, with a reason.
    Part(String),
    /// Opens a conversation, and sends a first message.
    Query(String, String),
    Nick(String),
    Topic(String),
    Invite(String),
    Kick(String, String),
    /// Mode letters with their parameters, for this channel.
    Mode(Vec<String>),
    Ban {
        who: String,
        mute: bool,
        minutes: Option<u32>,
    },
    Unban {
        who: String,
        mute: bool,
    },
    /// Gives or takes a rank: its letter, and to whom.
    Rank {
        mode: char,
        on: bool,
        nicks: Vec<String>,
    },
    /// Hides what somebody writes, or shows it again. Without a name, tells
    /// who is ignored.
    Ignore {
        nick: Option<String>,
        on: bool,
    },
    /// Shows the channels of the network.
    List(String),
    /// Shows the settings of the channel, with its bots.
    Channel,
    Help,
    Away(String),
    Whois(String),
    /// A line for the server as it is.
    Raw(String),
}

/// Why the input was not sent. It stays in the input field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    /// There is no such command. It is not sent as a message: a mistyped
    /// command can contain a password.
    UnknownCommand(String),
    /// A command with several lines, which is likely pasted by mistake.
    SeveralLines,
    /// Something is missing after this command.
    Incomplete(&'static str),
}

/// The commands with their parameters, for the completion.
pub const COMMANDS: &[(&str, &str)] = &[
    ("away", "[reason]"),
    ("ban", "<nick|mask> [2h|1d|1w]"),
    ("bots", ""),
    ("deop", "<nick>…"),
    ("devoice", "<nick>…"),
    ("help", ""),
    ("ignore", "[nick]"),
    ("invite", "<nick>"),
    ("join", "<channel> [key]"),
    ("kick", "<nick> [reason]"),
    ("list", "[words]"),
    ("me", "<text>"),
    ("mode", "<modes> [parameters]"),
    ("msg", "<nick> [text]"),
    ("mute", "<nick|mask> [2h|1d|1w]"),
    ("nick", "<name>"),
    ("op", "<nick>…"),
    ("part", "[reason]"),
    ("raw", "<line>"),
    ("topic", "<text>"),
    ("unban", "<nick|mask>"),
    ("unignore", "<nick>"),
    ("unmute", "<nick|mask>"),
    ("voice", "<nick>…"),
    ("whois", "<nick>"),
];

/// Whether Ferrix has a command of this name itself.
#[must_use]
pub fn is_command(name: &str) -> bool {
    !matches!(parse(&format!("/{name}")), Err(InputError::UnknownCommand(_)))
}

/// The minutes in `90`, `30m`, `2h`, `1d` or `1w`.
#[must_use]
pub fn minutes_of(word: &str) -> Option<u32> {
    let digits = word.trim_end_matches(['m', 'h', 'd', 'w']);
    let unit = match &word[digits.len()..] {
        "" | "m" => 1,
        "h" => 60,
        "d" => 24 * 60,
        "w" => 7 * 24 * 60,
        _ => return None,
    };
    if digits.len() > 7 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()?.checked_mul(unit).filter(|&minutes| minutes > 0)
}

/// Reads the input. A text that starts with `//` is sent with one slash.
///
/// # Errors
///
/// See [`InputError`].
pub fn parse(text: &str) -> Result<Input, InputError> {
    let text = text.trim_end();
    let Some(command) = text.strip_prefix('/') else {
        return Ok(Input::Say(text.to_owned()));
    };
    if command.starts_with('/') {
        return Ok(Input::Say(command.to_owned()));
    }
    if command.contains(['\n', '\r']) {
        return Err(InputError::SeveralLines);
    }
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    let rest = rest.trim();
    let (first, more) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
    let own = str::to_owned;
    let need = |name| if first.is_empty() { Err(InputError::Incomplete(name)) } else { Ok(()) };
    Ok(match name.to_ascii_lowercase().as_str() {
        "me" => need("me").map(|()| Input::Action(own(rest)))?,
        "join" | "j" => {
            need("join").map(|()| Input::Join(own(first), (!more.is_empty()).then(|| own(more))))?
        }
        "part" | "leave" | "close" => Input::Part(own(rest)),
        "msg" | "query" => need("msg").map(|()| Input::Query(own(first), own(more)))?,
        "nick" => need("nick").map(|()| Input::Nick(own(first)))?,
        "topic" => need("topic").map(|()| Input::Topic(own(rest)))?,
        "invite" => need("invite").map(|()| Input::Invite(own(first)))?,
        "kick" => need("kick").map(|()| Input::Kick(own(first), own(more)))?,
        "mode" => need("mode").map(|()| Input::Mode(rest.split_whitespace().map(own).collect()))?,
        name @ ("ban" | "mute") => {
            need(if name == "ban" { "ban" } else { "mute" })?;
            // (Anything else than a length is a reason, which bans do not have.)
            let minutes = more.split(' ').next().and_then(minutes_of);
            Input::Ban { who: own(first), mute: name == "mute", minutes }
        }
        name @ ("unban" | "unmute") => {
            need(if name == "unban" { "unban" } else { "unmute" })?;
            Input::Unban { who: own(first), mute: name == "unmute" }
        }
        name @ ("op" | "deop" | "voice" | "devoice") => {
            need(COMMANDS.iter().find(|(known, _)| *known == name).map_or("op", |(known, _)| known))?;
            Input::Rank {
                mode: if name.ends_with("op") { 'o' } else { 'v' },
                on: !name.starts_with("de"),
                nicks: rest.split_whitespace().map(own).collect(),
            }
        }
        "ignore" => Input::Ignore { nick: (!first.is_empty()).then(|| own(first)), on: true },
        "unignore" => need("unignore").map(|()| Input::Ignore { nick: Some(own(first)), on: false })?,
        "list" => Input::List(own(rest)),
        "bots" | "channel" => Input::Channel,
        "help" => Input::Help,
        "back" => Input::Away(String::new()),
        "away" => Input::Away(own(rest)),
        "whois" => need("whois").map(|()| Input::Whois(own(first)))?,
        "raw" | "quote" => need("raw").map(|()| Input::Raw(own(rest)))?,
        _ => return Err(InputError::UnknownCommand(own(name))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commands() {
        assert_eq!(parse("hi /there\nyou"), Ok(Input::Say("hi /there\nyou".into())));
        assert_eq!(parse("//etc/passwd"), Ok(Input::Say("/etc/passwd".into())));
        assert_eq!(parse("/ME  waves "), Ok(Input::Action("waves".into())));
        assert_eq!(parse("/join #a key"), Ok(Input::Join("#a".into(), Some("key".into()))));
        assert_eq!(parse("/kick bob too loud"), Ok(Input::Kick("bob".into(), "too loud".into())));
        assert_eq!(parse("/join"), Err(InputError::Incomplete("join")));
    }

    #[test]
    fn reads_what_operators_do() {
        let ban = |who: &str, mute, minutes| Ok(Input::Ban { who: who.into(), mute, minutes });
        assert_eq!(parse("/ban bob 2h"), ban("bob", false, Some(120)));
        assert_eq!(parse("/mute *!*@x nerves"), ban("*!*@x", true, None));
        assert_eq!(
            parse("/devoice a b"),
            Ok(Input::Rank { mode: 'v', on: false, nicks: vec!["a".into(), "b".into()] })
        );
        assert_eq!(parse("/unignore"), Err(InputError::Incomplete("unignore")));
        for (word, minutes) in [
            ("90", Some(90)),
            ("1w", Some(10_080)),
            ("0m", None),
            ("h", None),
            ("2y", None),
            ("9999999w", None),
        ] {
            assert_eq!(minutes_of(word), minutes, "{word}");
        }
        for (name, _) in COMMANDS {
            assert!(is_command(name), "{name}");
        }
        assert!(!is_command("weather"));
    }

    #[test]
    fn mistakes_are_not_sent_as_messages() {
        assert_eq!(parse("/mgs bob secret"), Err(InputError::UnknownCommand("mgs".into())));
        assert_eq!(parse("/quit\n/join #x"), Err(InputError::SeveralLines));
    }
}
