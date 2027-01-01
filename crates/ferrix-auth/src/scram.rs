//! The client side of SCRAM-SHA-256 (RFC 5802, RFC 7677), on the primitives of
//! aws-lc.

use std::num::NonZeroU32;

use aws_lc_rs::{constant_time, digest, hmac, pbkdf2, rand};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zeroize::Zeroizing;

const LEN: usize = digest::SHA256_OUTPUT_LEN;

/// The fewest iterations accepted, as RFC 7677 demands. Less would make it
/// cheap for a malicious server to guess the password from the proof.
const MIN_ITERATIONS: u32 = 4096;

/// The most iterations accepted: a server must not keep the client busy for
/// minutes.
const MAX_ITERATIONS: u32 = 1_000_000;

/// Why SCRAM failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScramError {
    #[error("the server sent an invalid SCRAM message")]
    Malformed,
    #[error("the server asks for {0} iterations, which is out of bounds")]
    Iterations(u32),
    #[error("the server refused the login: {0}")]
    Refused(String),
    #[error("the server could not prove that it knows the password")]
    ServerNotAuthentic,
    #[error("no random numbers from the system")]
    Random,
    #[error("only ASCII passwords can be used with SCRAM so far")]
    PasswordNotAscii,
}

#[derive(Debug)]
enum State {
    Start,
    SentFirst,
    SentFinal([u8; LEN]),
    Verified,
}

#[derive(Debug)]
pub(crate) struct Client {
    first_bare: String,
    nonce: String,
    state: State,
}

fn hmac(key: &[u8], message: &[u8]) -> [u8; LEN] {
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), message);
    let mut out = [0; LEN];
    out.copy_from_slice(tag.as_ref());
    out
}

fn attribute<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    message.split(',').find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
}

impl Client {
    pub(crate) fn new(account: &str) -> Result<Self, ScramError> {
        let mut nonce = [0u8; 24];
        rand::fill(&mut nonce).map_err(|_| ScramError::Random)?;
        Ok(Self::with_nonce(account, STANDARD.encode(nonce)))
    }

    fn with_nonce(account: &str, nonce: String) -> Self {
        let name = account.replace('=', "=3D").replace(',', "=2C");
        Self { first_bare: format!("n={name},r={nonce}"), nonce, state: State::Start }
    }

    pub(crate) fn is_verified(&self) -> bool {
        matches!(self.state, State::Verified)
    }

    /// Answers one message of the server.
    pub(crate) fn step(&mut self, challenge: &[u8], password: &str) -> Result<Vec<u8>, ScramError> {
        let challenge = std::str::from_utf8(challenge).map_err(|_| ScramError::Malformed)?;
        if let Some(error) = attribute(challenge, "e") {
            return Err(ScramError::Refused(error.chars().take(100).collect()));
        }
        match self.state {
            State::Start => {
                self.state = State::SentFirst;
                Ok(format!("n,,{}", self.first_bare).into_bytes())
            }
            State::SentFirst => {
                let (answer, signature) = self.prove(challenge, password)?;
                self.state = State::SentFinal(signature);
                Ok(answer.into_bytes())
            }
            State::SentFinal(expected) => {
                let signature = attribute(challenge, "v")
                    .and_then(|v| STANDARD.decode(v).ok())
                    .ok_or(ScramError::Malformed)?;
                constant_time::verify_slices_are_equal(&signature, &expected)
                    .map_err(|_| ScramError::ServerNotAuthentic)?;
                self.state = State::Verified;
                Ok(Vec::new())
            }
            State::Verified => Err(ScramError::Malformed),
        }
    }

    fn prove(&self, server_first: &str, password: &str) -> Result<(String, [u8; LEN]), ScramError> {
        // Other passwords would have to be prepared with SASLprep first. A
        // proof from an unprepared one would fail without a reason.
        if !password.bytes().all(|b| (0x20..0x7f).contains(&b)) {
            return Err(ScramError::PasswordNotAscii);
        }
        // An extension that must be understood, and is not.
        if server_first.starts_with("m=") {
            return Err(ScramError::Malformed);
        }
        let nonce = attribute(server_first, "r").ok_or(ScramError::Malformed)?;
        if !nonce.starts_with(&self.nonce) || nonce.len() == self.nonce.len() {
            return Err(ScramError::ServerNotAuthentic);
        }
        let salt = attribute(server_first, "s")
            .and_then(|s| STANDARD.decode(s).ok())
            .ok_or(ScramError::Malformed)?;
        let iterations: u32 =
            attribute(server_first, "i").and_then(|i| i.parse().ok()).ok_or(ScramError::Malformed)?;
        let rounds = NonZeroU32::new(iterations)
            .filter(|n| (MIN_ITERATIONS..=MAX_ITERATIONS).contains(&n.get()))
            .ok_or(ScramError::Iterations(iterations))?;

        let mut salted = Zeroizing::new([0u8; LEN]);
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, rounds, &salt, password.as_bytes(), &mut *salted);
        let client_key = Zeroizing::new(hmac(&*salted, b"Client Key"));
        let stored_key = digest::digest(&digest::SHA256, &*client_key);
        let without_proof = format!("c=biws,r={nonce}");
        let signed = format!("{},{server_first},{without_proof}", self.first_bare);
        let signature = hmac(stored_key.as_ref(), signed.as_bytes());
        let proof: Vec<u8> = client_key.iter().zip(signature).map(|(a, b)| a ^ b).collect();
        let server_key = hmac(&*salted, b"Server Key");
        Ok((format!("{without_proof},p={}", STANDARD.encode(proof)), hmac(&server_key, signed.as_bytes())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The example of RFC 7677, section 3.
    const NONCE: &str = "rOprNGfwEbeRWgbNEkqO";
    const SERVER_FIRST: &str =
        "r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096";

    fn at_final() -> (Client, String) {
        let mut client = Client::with_nonce("user", NONCE.into());
        assert_eq!(client.step(b"", "pencil").unwrap(), b"n,,n=user,r=rOprNGfwEbeRWgbNEkqO");
        let answer = client.step(SERVER_FIRST.as_bytes(), "pencil").unwrap();
        (client, String::from_utf8(answer).unwrap())
    }

    #[test]
    fn matches_the_vector_of_the_rfc() {
        let (mut client, answer) = at_final();
        assert_eq!(
            answer,
            "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,\
             p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ="
        );
        assert!(!client.is_verified());
        client.step(b"v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4=", "pencil").unwrap();
        assert!(client.is_verified());
    }

    #[test]
    fn a_server_without_the_password_is_found_out() {
        let (mut client, _) = at_final();
        let forged = format!("v={}", STANDARD.encode([0u8; LEN]));
        assert_eq!(client.step(forged.as_bytes(), "pencil"), Err(ScramError::ServerNotAuthentic));
        assert!(!client.is_verified());
    }

    #[test]
    fn weak_or_foreign_parameters_are_refused() {
        let refuse = |server_first: &str| {
            let mut client = Client::with_nonce("user", NONCE.into());
            client.step(b"", "pencil").unwrap();
            client.step(server_first.as_bytes(), "pencil").unwrap_err()
        };
        assert_eq!(refuse(&SERVER_FIRST.replace("4096", "1")), ScramError::Iterations(1));
        assert_eq!(
            refuse(&SERVER_FIRST.replace("4096", "4000000000")),
            ScramError::Iterations(4_000_000_000)
        );
        assert_eq!(refuse(&SERVER_FIRST.replace("rOpr", "xxxx")), ScramError::ServerNotAuthentic);
        assert_eq!(refuse("r=rOprNGfwEbeRWgbNEkqO,s=QQ==,i=4096"), ScramError::ServerNotAuthentic);
        assert_eq!(refuse("e=other-error"), ScramError::Refused("other-error".into()));
    }

    #[test]
    fn names_are_escaped() {
        assert!(Client::with_nonce("a,b=c", "n".into()).first_bare.starts_with("n=a=2Cb=3Dc,"));
    }
}
