//! What can be done for an account without being logged in to it. This uses a
//! connection of its own, which ends as soon as the server has answered.

use std::time::Duration;

use ferrix_auth::Secret;
use ferrix_irc::Message;
use ferrix_network::{Endpoint, LineReader, connect};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

use crate::answer::Outcome;
use crate::config::Problem;
use crate::session::outcome;

/// How long a server may think about a password, or about sending a mail.
const ANSWER: Duration = Duration::from_secs(45);

/// What to do for an account.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "step", rename_all = "kebab-case")]
pub enum Enroll {
    /// Only finds out what the server wants.
    Ask,
    Register {
        account: String,
        #[serde(default)]
        email: String,
        password: Secret,
    },
    /// With the code that came by mail.
    Verify {
        account: String,
        code: String,
    },
    /// Have a code sent to the address of the account.
    Forgot {
        account: String,
    },
    Reset {
        account: String,
        code: String,
        password: Secret,
    },
}

/// What a server wants for a new account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Terms {
    /// Whether it makes accounts at all.
    pub open: bool,
    pub email_required: bool,
    pub min_password: u32,
    pub max_password: u32,
}

impl Terms {
    fn read(caps: &str) -> Self {
        let cap = caps.split(' ').find_map(|cap| cap.strip_prefix("draft/account-registration"));
        let Some(value) = cap else { return Self::default() };
        let items = || value.trim_start_matches('=').split(',');
        let number = |name: &str| {
            items().find_map(|item| item.strip_prefix(name)?.strip_prefix('=')?.parse().ok()).unwrap_or(0)
        };
        Self {
            open: items().any(|item| item == "before-connect"),
            email_required: items().any(|item| item == "email-required"),
            min_password: number("min-password-length"),
            max_password: number("max-password-length"),
        }
    }
}

/// How it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Enrolled {
    Terms(Terms),
    Answer(Outcome),
    /// There was no connection.
    Failed(Problem),
}

fn request(step: &Enroll) -> Option<Message> {
    Some(match step {
        Enroll::Ask => return None,
        Enroll::Register { account, email, password } => {
            let email = if email.trim().is_empty() { "*" } else { email.trim() };
            Message::new("REGISTER", [account, email, password.expose()])
        }
        Enroll::Verify { account, code } => Message::new("VERIFY", [account.as_str(), code.trim()]),
        Enroll::Forgot { account } => Message::new("ACCOUNT", ["RESET", account]),
        Enroll::Reset { account, code, password } => {
            Message::new("ACCOUNT", ["RESET", account, code.trim(), password.expose()])
        }
    })
}

pub(super) async fn run(endpoint: Endpoint, limit: Duration, step: Enroll) -> Enrolled {
    match timeout(limit * 2 + ANSWER, talk(endpoint, limit, step)).await {
        Ok(Ok(end)) => end,
        Ok(Err(problem)) => Enrolled::Failed(problem),
        Err(_) => Enrolled::Failed(Problem::Timeout),
    }
}

async fn talk(endpoint: Endpoint, limit: Duration, step: Enroll) -> Result<Enrolled, Problem> {
    let refused =
        |code: &str| Ok(Enrolled::Answer(Outcome::Refused { code: code.to_owned(), text: String::new() }));
    let request = match request(&step).map(|message| message.to_line()) {
        Some(Ok(line)) => Some(line),
        Some(Err(_)) => return refused("UNSENDABLE"),
        None => None,
    };
    let lost = |error: std::io::Error| Problem::Lost(error.to_string());
    let stream = connect(&endpoint, limit).await?.stream;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = LineReader::new(reader);
    writer.write_all(b"CAP LS 302\r\n").await.map_err(lost)?;
    writer.flush().await.map_err(lost)?;
    let mut caps = String::new();
    let mut sent = false;
    loop {
        let line = reader.next().await.map_err(|error| Problem::Lost(error.to_string()))?;
        let Some(line) = line else { return Err(Problem::Lost(String::new())) };
        let Ok(message) = Message::parse(&line) else { continue };
        match message.command.as_str() {
            "PING" => {
                let pong = Message::new("PONG", [message.last()]).to_line().unwrap_or_default();
                writer.write_all(pong.as_bytes()).await.map_err(lost)?;
            }
            "ERROR" => return Err(Problem::Refused(ferrix_irc::format::to_plain(message.last()))),
            "CAP" if message.param(1) == "LS" && !sent => {
                caps.push_str(message.last());
                caps.push(' ');
                if message.param(2) == "*" {
                    continue;
                }
                let terms = Terms::read(&caps);
                let Some(request) = &request else { return Ok(Enrolled::Terms(terms)) };
                if matches!(step, Enroll::Register { .. }) && !terms.open {
                    return refused("CLOSED");
                }
                // Without this, a refusal would be only a text.
                let lines = format!("CAP REQ :standard-replies\r\n{request}");
                writer.write_all(lines.as_bytes()).await.map_err(lost)?;
                writer.flush().await.map_err(lost)?;
                sent = true;
            }
            "FAIL" | "NOTE" | "REGISTER" | "VERIFY" if sent => {
                let command = match step {
                    Enroll::Register { .. } => "REGISTER",
                    Enroll::Verify { .. } => "VERIFY",
                    _ => "ACCOUNT",
                };
                let about = if matches!(message.command.as_str(), "FAIL" | "NOTE") {
                    message.param(0)
                } else {
                    &message.command
                };
                if about == command {
                    let _ = writer.write_all(b"QUIT\r\n").await;
                    let _ = writer.shutdown().await;
                    return Ok(Enrolled::Answer(outcome(command, &[message])));
                }
            }
            "421" | "451" | "461" if sent => return refused("IMPOSSIBLE"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_terms() {
        let caps =
            "batch draft/account-registration=before-connect,email-required,min-password-length=8 sasl";
        let terms = Terms { open: true, email_required: true, min_password: 8, max_password: 0 };
        assert_eq!(Terms::read(caps), terms);
        assert_eq!(Terms::read("batch"), Terms::default());
    }
}
