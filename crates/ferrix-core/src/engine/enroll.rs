//! What can be done for an account without being logged in to it. This uses a
//! connection of its own, which ends as soon as the server has answered.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ferrix_auth::{Credentials, Exchange, Method, Secret};
use ferrix_irc::Message;
use ferrix_network::{Endpoint, LineReader, connect};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

use crate::answer::Outcome;
use crate::config::Problem;
use crate::passkey::{self, KeyHolder, KeyProblem, SecurityKey};
use crate::session::outcome;

/// How long a server may think about a password, or about sending a mail.
const ANSWER: Duration = Duration::from_secs(45);

/// How long a person may look for the device with the passkey.
const TOUCH: Duration = Duration::from_secs(90);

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
    /// Log in with a passkey, and get a login token for the next times.
    Passkey {
        /// Empty: whoever the passkey belongs to.
        #[serde(default)]
        account: String,
        /// Of the device, if it has one.
        #[serde(default)]
        pin: Secret,
        /// Only with a passkey that Ferrix keeps itself.
        #[serde(default)]
        own: bool,
    },
    /// Log in with the password once, and with a new passkey from then on.
    AddPasskey {
        account: String,
        password: Secret,
        name: String,
        #[serde(default)]
        pin: Secret,
        /// Ferrix keeps it itself, and needs no other device.
        #[serde(default)]
        own: bool,
    },
}

impl Enroll {
    /// Whether it is about the passkeys that Ferrix keeps itself.
    pub(super) fn own(&self) -> bool {
        matches!(self, Self::Passkey { own: true, .. } | Self::AddPasskey { own: true, .. })
    }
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
    /// Whether it takes passkeys.
    pub passkeys: bool,
}

impl Terms {
    fn read(caps: &str) -> Self {
        let sasl = caps.split(' ').find_map(|cap| cap.strip_prefix("sasl="));
        Self { passkeys: sasl.is_some_and(passkey::offered), ..Self::registration(caps) }
    }

    fn registration(caps: &str) -> Self {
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
            passkeys: false,
        }
    }
}

/// How it ended.
#[derive(Debug, Clone)]
pub enum Enrolled {
    Terms(Terms),
    Answer(Outcome),
    /// With this login token in place of a password.
    Login {
        account: String,
        token: Secret,
    },
    /// There was no connection.
    Failed(Problem),
}

fn request(step: &Enroll) -> Option<Message> {
    Some(match step {
        Enroll::Ask | Enroll::Passkey { .. } | Enroll::AddPasskey { .. } => return None,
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

pub(super) async fn run(
    endpoint: Endpoint,
    limit: Duration,
    step: Enroll,
    key: Option<KeyHolder>,
) -> Enrolled {
    let end = async {
        if matches!(step, Enroll::Passkey { .. } | Enroll::AddPasskey { .. }) {
            return timeout(limit * 2 + ANSWER + TOUCH, login(endpoint, limit, step, key)).await;
        }
        timeout(limit * 2 + ANSWER, talk(endpoint, limit, step)).await
    };
    match end.await {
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

fn refused(code: &str, text: &str) -> Enrolled {
    Enrolled::Answer(Outcome::Refused { code: code.to_owned(), text: ferrix_irc::format::to_plain(text) })
}

/// Lets the device do something that waits for the person.
async fn with_key<T: Send + 'static>(
    key: &KeyHolder,
    act: impl FnOnce(&dyn SecurityKey) -> Result<T, KeyProblem> + Send + 'static,
) -> Result<T, KeyProblem> {
    let key = key.clone();
    let done = tokio::task::spawn_blocking(move || act(&*key.0)).await;
    done.unwrap_or_else(|_| Err(KeyProblem::new("KEY_FAILED")))
}

/// Logs in with a passkey, or with the password to make one, and out again
/// with a login token.
async fn login(
    endpoint: Endpoint,
    limit: Duration,
    step: Enroll,
    key: Option<KeyHolder>,
) -> Result<Enrolled, Problem> {
    let Some(key) = key else { return Ok(refused("NO_KEY", "")) };
    // A passkey would be worth nothing to somebody who listens, but the token is.
    if endpoint.tls.is_none() {
        return Ok(refused("UNPROTECTED", ""));
    }
    let (account, pin, mut new) = match step {
        Enroll::Passkey { account, pin, .. } => (account, pin, None),
        Enroll::AddPasskey { account, password, name, pin, own } => {
            (account, pin, Some((password, name, own)))
        }
        _ => return Ok(refused("IMPOSSIBLE", "")),
    };
    let lost = |error: std::io::Error| Problem::Lost(error.to_string());
    let stream = connect(&endpoint, limit).await?.stream;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = LineReader::new(reader);
    let mut caps = String::new();
    let mut exchange = None;
    let mut challenge = passkey::Login::default();
    let mut asked = false;
    // The id of a passkey, until the server has taken it.
    let mut untaken: Option<Vec<u8>> = None;
    let mut name = account.clone();
    let mut send = vec![Message::new("CAP", ["LS", "302"])];
    loop {
        for message in send.drain(..) {
            let Ok(line) = message.to_line() else { return Ok(refused("UNSENDABLE", "")) };
            writer.write_all(line.as_bytes()).await.map_err(lost)?;
        }
        writer.flush().await.map_err(lost)?;
        let line = reader.next().await.map_err(|error| Problem::Lost(error.to_string()))?;
        let Some(line) = line else { return Err(Problem::Lost(String::new())) };
        let Ok(message) = Message::parse(&line) else { continue };
        match message.command.as_str() {
            "PING" => send.push(Message::new("PONG", [message.last()])),
            "ERROR" => return Err(Problem::Refused(ferrix_irc::format::to_plain(message.last()))),
            "CAP" if message.param(1) == "LS" => {
                caps.push_str(message.last());
                caps.push(' ');
                if message.param(2) == "*" {
                    continue;
                }
                if !Terms::read(&caps).passkeys {
                    return Ok(refused("NO_PASSKEYS", ""));
                }
                send.push(Message::new("CAP", ["REQ", "sasl standard-replies"]));
            }
            "CAP" if message.param(1) == "ACK" => {
                let mechanism = if let Some((password, ..)) = &new {
                    let (account, password) = (account.clone(), password.clone());
                    let credentials = Credentials { account, password, method: Method::Auto };
                    let offered = caps.split(' ').find_map(|cap| cap.strip_prefix("sasl="));
                    let Ok(begun) = Exchange::start(credentials, offered.unwrap_or_default(), true) else {
                        return Ok(refused("IMPOSSIBLE", ""));
                    };
                    exchange.insert(begun).mechanism()
                } else {
                    "WEBAUTHN"
                };
                send.push(Message::new("AUTHENTICATE", [mechanism]));
            }
            "CAP" if message.param(1) == "NAK" => return Ok(refused("IMPOSSIBLE", "")),
            "AUTHENTICATE" if exchange.is_some() => {
                let answer = exchange.as_mut().map(|exchange| exchange.answer(message.param(0)));
                let Some(Ok(parts)) = answer else { return Ok(refused("IMPOSSIBLE", "")) };
                send.extend(parts.into_iter().map(|part| Message::new("AUTHENTICATE", [part])));
            }
            // The first one asks for the name.
            "AUTHENTICATE" if message.param(0) == "+" && !asked => {
                let answer = STANDARD.encode(&account);
                send.push(Message::new("AUTHENTICATE", [if account.is_empty() { "+" } else { &answer }]));
                asked = true;
            }
            "AUTHENTICATE" => {
                let Ok(sign) = challenge.read(message.param(0), &pin) else {
                    return Ok(refused("IMPOSSIBLE", ""));
                };
                let Some(sign) = sign else { continue };
                let what = sign.clone();
                match with_key(&key, move |key| key.sign(&what)).await {
                    Ok(signed) => send.extend(
                        passkey::assertion(&sign, &signed)
                            .into_iter()
                            .map(|part| Message::new("AUTHENTICATE", [part])),
                    ),
                    Err(problem) => return Ok(refused(problem.code, &problem.text)),
                }
            }
            "900" => message.param(2).clone_into(&mut name),
            "902" | "904" | "905" | "906" | "908" => return Ok(refused("LOGIN_REFUSED", message.last())),
            "903" => {
                // A server that does not know the password must not pass for the right one.
                if exchange.as_ref().is_some_and(|exchange| !exchange.may_succeed()) {
                    return Ok(refused("IMPOSSIBLE", ""));
                }
                let nick = format!("ferrix{}", ferrix_irc::time::now() % 100_000);
                send.push(Message::new("NICK", [nick.as_str()]));
                send.push(Message::new("USER", ["ferrix", "0", "*", "Ferrix"]));
                send.push(Message::new("CAP", ["END"]));
            }
            "001" if new.is_some() => send.push(Message::new("ACCOUNT", ["PASSKEY", "CHALLENGE"])),
            "001" => send.push(Message::new("ACCOUNT", ["LOGINTOKEN"])),
            "NOTE" if message.param(0) == "ACCOUNT" && message.param(1) == "PASSKEY_CHALLENGE" => {
                let Some((_, title, own)) = new.take() else { continue };
                let Some(make) = passkey::to_make(&message, Vec::new(), pin.clone(), own) else {
                    return Ok(refused("IMPOSSIBLE", ""));
                };
                let client_data = make.client_data.clone();
                match with_key(&key, move |key| key.make(&make)).await {
                    Ok(made) => {
                        untaken = passkey::made_id(&made).map(<[u8]>::to_vec);
                        send.extend(passkey::to_add(&client_data, &made, &title));
                    }
                    Err(problem) => return Ok(refused(problem.code, &problem.text)),
                }
            }
            "NOTE" if message.param(0) == "ACCOUNT" && message.param(1) == "PASSKEY_ADDED" => {
                untaken = None;
                send.push(Message::new("ACCOUNT", ["LOGINTOKEN"]));
            }
            "NOTE" | "FAIL" if message.param(0) == "ACCOUNT" => {
                let _ = writer.write_all(b"QUIT\r\n").await;
                let _ = writer.shutdown().await;
                if let Some(token) = passkey::token(std::slice::from_ref(&message)) {
                    return Ok(Enrolled::Login { account: name, token });
                }
                if let Some(id) = untaken {
                    key.0.forget(&id);
                }
                return Ok(refused(message.param(1), message.last()));
            }
            "421" | "461" => return Ok(refused("IMPOSSIBLE", "")),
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
        let terms =
            Terms { open: true, email_required: true, min_password: 8, max_password: 0, passkeys: false };
        assert_eq!(Terms::read(caps), terms);
        assert_eq!(Terms::read("batch"), Terms::default());
        assert!(Terms::read("batch sasl=PLAIN,WEBAUTHN").passkeys);
    }
}
