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
    Ban(String),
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
    ("ban", "<mask>"),
    ("invite", "<nick>"),
    ("join", "<channel> [key]"),
    ("kick", "<nick> [reason]"),
    ("me", "<text>"),
    ("mode", "<modes> [parameters]"),
    ("msg", "<nick> [text]"),
    ("nick", "<name>"),
    ("part", "[reason]"),
    ("raw", "<line>"),
    ("topic", "<text>"),
    ("whois", "<nick>"),
];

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
        "ban" => need("ban").map(|()| Input::Ban(own(first)))?,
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
    fn mistakes_are_not_sent_as_messages() {
        assert_eq!(parse("/mgs bob secret"), Err(InputError::UnknownCommand("mgs".into())));
        assert_eq!(parse("/quit\n/join #x"), Err(InputError::SeveralLines));
    }
}
