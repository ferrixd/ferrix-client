//! SASL for the client, and the type that holds secrets.

mod scram;
mod secret;

pub use scram::ScramError;
pub use secret::Secret;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// The longest payload of one `AUTHENTICATE` line.
const CHUNK: usize = 400;

/// The most base64 a server may send as one challenge.
const MAX_CHALLENGE: usize = 16_384;

/// What a login token of ferrixd starts with. It stands for the password, but
/// only PLAIN can carry it.
pub const TOKEN: &str = "fxlt1.";

/// A way to log in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// The best one the server offers.
    #[default]
    Auto,
    Plain,
    Scram,
    /// The TLS client certificate.
    External,
}

/// Who logs in, and with what.
#[derive(Debug, Clone, Default)]
pub struct Credentials {
    pub account: String,
    pub password: Secret,
    pub method: Method,
}

/// Why no login is possible. None of these is solved by trying again.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("the server offers none of the login methods that can be used here")]
    NoMechanism,
    #[error("the connection is not encrypted, so the password is not sent")]
    Unprotected,
    #[error(transparent)]
    Scram(#[from] ScramError),
    #[error("the server sent a login step that makes no sense")]
    BadChallenge,
}

#[derive(Debug)]
enum Step {
    Plain,
    External,
    Scram(Box<scram::Client>),
}

/// One login.
#[derive(Debug)]
pub struct Exchange {
    credentials: Credentials,
    step: Step,
    buffer: String,
}

impl Exchange {
    /// Picks a mechanism. `offered` is the value of the `sasl` capability; an
    /// empty one means that the server does not say.
    ///
    /// # Errors
    ///
    /// No mechanism fits, or the only one that does would send the password
    /// over a connection that is not `protected` by TLS.
    pub fn start(credentials: Credentials, offered: &str, protected: bool) -> Result<Self, AuthError> {
        let offers =
            |name: &str| offered.is_empty() || offered.split(',').any(|m| m.eq_ignore_ascii_case(name));
        let plain = || {
            if !offers("PLAIN") {
                Err(AuthError::NoMechanism)
            } else if !protected {
                Err(AuthError::Unprotected)
            } else {
                Ok(Step::Plain)
            }
        };
        let scram = || {
            offers("SCRAM-SHA-256")
                .then(|| scram::Client::new(&credentials.account).map(|client| Step::Scram(Box::new(client))))
        };
        let step = match credentials.method {
            Method::External if offers("EXTERNAL") => Step::External,
            Method::External => return Err(AuthError::NoMechanism),
            Method::Scram => scram().ok_or(AuthError::NoMechanism)??,
            Method::Plain => plain()?,
            Method::Auto if credentials.password.expose().starts_with(TOKEN) => plain()?,
            Method::Auto => match scram() {
                Some(step) => step?,
                None => plain()?,
            },
        };
        Ok(Self { credentials, step, buffer: String::new() })
    }

    /// The name for the first `AUTHENTICATE`.
    #[must_use]
    pub fn mechanism(&self) -> &'static str {
        match self.step {
            Step::Plain => "PLAIN",
            Step::External => "EXTERNAL",
            Step::Scram(_) => "SCRAM-SHA-256",
        }
    }

    /// Takes the payload of an `AUTHENTICATE` line of the server and returns
    /// the payloads to answer with. There are none while a long challenge is
    /// still incomplete.
    ///
    /// # Errors
    ///
    /// The challenge is invalid, or the server could not prove that it knows
    /// the password (SCRAM).
    pub fn answer(&mut self, payload: &str) -> Result<Vec<String>, AuthError> {
        if payload != "+" {
            self.buffer.push_str(payload);
            if self.buffer.len() > MAX_CHALLENGE {
                return Err(AuthError::BadChallenge);
            }
            if payload.len() == CHUNK {
                return Ok(Vec::new());
            }
        }
        let challenge =
            STANDARD.decode(std::mem::take(&mut self.buffer)).map_err(|_| AuthError::BadChallenge)?;
        let response = match &mut self.step {
            Step::Plain => {
                let Credentials { account, password, .. } = &self.credentials;
                Zeroizing::new(format!("\0{account}\0{}", password.expose()).into_bytes())
            }
            Step::External => Zeroizing::new(Vec::new()),
            Step::Scram(client) => {
                Zeroizing::new(client.step(&challenge, self.credentials.password.expose())?)
            }
        };
        Ok(chunks(&STANDARD.encode(&*response)))
    }

    /// Whether a success the server reports can be believed. With SCRAM the
    /// server must have proven itself first.
    #[must_use]
    pub fn may_succeed(&self) -> bool {
        match &self.step {
            Step::Scram(client) => client.is_verified(),
            _ => true,
        }
    }
}

/// Splits a response as SASL 3.1 asks for: a last part of exactly 400 bytes is
/// followed by an empty one.
#[must_use]
pub fn chunks(encoded: &str) -> Vec<String> {
    let mut parts: Vec<String> =
        encoded.as_bytes().chunks(CHUNK).map(|part| String::from_utf8_lossy(part).into_owned()).collect();
    if parts.last().is_none_or(|part| part.len() == CHUNK) {
        parts.push("+".to_owned());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credentials(method: Method) -> Credentials {
        Credentials { account: "alice".into(), password: Secret::new("pw"), method }
    }

    #[test]
    fn prefers_the_method_that_keeps_the_password() {
        let pick = |offered, protected| {
            Exchange::start(credentials(Method::Auto), offered, protected).map(|e| e.mechanism())
        };
        assert_eq!(pick("PLAIN,EXTERNAL,SCRAM-SHA-256", true), Ok("SCRAM-SHA-256"));
        assert_eq!(pick("PLAIN", true), Ok("PLAIN"));
        assert_eq!(pick("PLAIN", false), Err(AuthError::Unprotected));
        assert_eq!(pick("WEBAUTHN", true), Err(AuthError::NoMechanism));
    }

    #[test]
    fn plain_over_plaintext_is_refused_even_on_request() {
        assert!(matches!(
            Exchange::start(credentials(Method::Plain), "PLAIN", false),
            Err(AuthError::Unprotected)
        ));
    }

    #[test]
    fn plain_message() {
        let mut exchange = Exchange::start(credentials(Method::Plain), "", true).unwrap();
        assert_eq!(exchange.answer("+").unwrap(), [STANDARD.encode("\0alice\0pw")]);
    }

    #[test]
    fn external_sends_an_empty_response() {
        let mut exchange = Exchange::start(credentials(Method::External), "EXTERNAL", true).unwrap();
        assert_eq!(exchange.answer("+").unwrap(), ["+"]);
    }

    #[test]
    fn long_responses_are_split() {
        assert_eq!(chunks(&"a".repeat(401)).iter().map(String::len).collect::<Vec<_>>(), [400, 1]);
        assert_eq!(chunks(&"a".repeat(400)).iter().map(String::len).collect::<Vec<_>>(), [400, 1]);
        assert_eq!(chunks(""), ["+"]);
    }

    #[test]
    fn a_flood_of_challenges_is_refused() {
        let mut exchange = Exchange::start(credentials(Method::Scram), "", true).unwrap();
        let chunk = "A".repeat(CHUNK);
        let refused = (0..100).any(|_| exchange.answer(&chunk).is_err());
        assert!(refused);
    }
}
