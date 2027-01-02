//! Passkeys: what goes between a server and the device that holds the key.
//!
//! The device itself is behind [`SecurityKey`], so that this part needs no
//! hardware and no library for it.

mod own;

use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ferrix_auth::Secret;
use ferrix_irc::Message;
use serde::{Deserialize, Serialize};

pub(crate) use own::OwnKeys;

/// How many bytes of a line the payload may take.
pub(crate) const CHUNK: usize = 400;

/// The most a server may send as one challenge.
const MAX_CHALLENGE: usize = 65_536;

/// What a login token of ferrixd starts with.
const TOKEN: &str = ferrix_auth::TOKEN;

/// A device that makes and uses passkeys.
pub trait SecurityKey: Send + Sync {
    /// Makes a passkey. This waits for the person.
    ///
    /// # Errors
    ///
    /// There is no device, or it refused.
    fn make(&self, make: &Make) -> Result<Made, KeyProblem>;

    /// Signs with a passkey. This waits for the person.
    ///
    /// # Errors
    ///
    /// There is no device, it refused, or it has no passkey for this.
    fn sign(&self, sign: &Sign) -> Result<Signed, KeyProblem>;

    /// The server did not take a new passkey, so nobody needs it. Devices
    /// that cannot do that keep it.
    fn forget(&self, _id: &[u8]) {}
}

/// The device, for [`crate::Command::UseKey`].
#[derive(Clone)]
pub struct KeyHolder(pub Arc<dyn SecurityKey>);

impl fmt::Debug for KeyHolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyHolder")
    }
}

/// A passkey to make.
#[derive(Debug, Clone)]
pub struct Make {
    /// Whom the passkey is for, as a domain.
    pub rp: String,
    pub user_id: Vec<u8>,
    pub user: String,
    /// What is signed is the SHA-256 of this.
    pub client_data: Vec<u8>,
    /// A device with one of these does not get another.
    pub exclude: Vec<Vec<u8>>,
    /// Empty if the person gave none.
    pub pin: Secret,
    /// Ferrix keeps it itself, and needs no other device.
    pub own: bool,
}

#[derive(Debug, Clone)]
pub struct Made {
    /// The authenticator data, with the new public key.
    pub auth_data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Sign {
    pub rp: String,
    pub client_data: Vec<u8>,
    /// Empty: any passkey that the device knows for the domain.
    pub allow: Vec<Vec<u8>>,
    pub pin: Secret,
}

#[derive(Debug, Clone)]
pub struct Signed {
    pub id: Vec<u8>,
    pub auth_data: Vec<u8>,
    pub signature: Vec<u8>,
    /// Whose passkey it is, if the device says.
    pub user_id: Option<Vec<u8>>,
}

/// Why the device did not do it: a code for the interface, and the words of
/// the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyProblem {
    pub code: &'static str,
    pub text: String,
}

impl KeyProblem {
    #[must_use]
    pub const fn new(code: &'static str) -> Self {
        Self { code, text: String::new() }
    }
}

/// A passkey as the server lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passkey {
    pub id: String,
    pub name: String,
    /// In milliseconds; 0 if never.
    pub created: i64,
    pub last_used: i64,
    /// Kept by a service for several devices, and not only in one.
    pub synced: bool,
    /// Whether Ferrix keeps it, on this device.
    pub here: bool,
}

/// What the server asks at a login.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Challenge {
    challenge: String,
    rp_id: String,
    #[serde(default)]
    allow_credentials: Vec<String>,
}

/// Collects the challenge of a login, which comes in several lines.
#[derive(Debug, Default)]
pub(crate) struct Login {
    buffer: String,
}

impl Login {
    /// Takes the payload of an `AUTHENTICATE` line. Returns what to sign once
    /// it is complete; an error if it makes no sense.
    pub(crate) fn read(&mut self, payload: &str, pin: &Secret) -> Result<Option<Sign>, ()> {
        if payload != "+" {
            self.buffer.push_str(payload);
            if self.buffer.len() > MAX_CHALLENGE {
                return Err(());
            }
            if payload.len() == CHUNK {
                return Ok(None);
            }
        }
        let json = STANDARD.decode(std::mem::take(&mut self.buffer)).map_err(|_| ())?;
        let asked: Challenge = serde_json::from_slice(&json).map_err(|_| ())?;
        let allow =
            asked.allow_credentials.iter().map(|id| decode(id).ok_or(())).collect::<Result<_, _>>()?;
        let client_data = client_data("webauthn.get", &asked.challenge, &asked.rp_id).ok_or(())?;
        Ok(Some(Sign { rp: asked.rp_id, client_data, allow, pin: pin.clone() }))
    }
}

/// The answer to the challenge of a login, as the lines to send.
pub(crate) fn assertion(sign: &Sign, signed: &Signed) -> Vec<String> {
    let text = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    let answer = serde_json::json!({
        "id": text(&signed.id),
        "clientDataJSON": text(&sign.client_data),
        "authenticatorData": text(&signed.auth_data),
        "signature": text(&signed.signature),
        "userHandle": signed.user_id.as_deref().map(text),
    });
    ferrix_auth::chunks(&STANDARD.encode(answer.to_string()))
}

/// What is to be made, from the answer to `ACCOUNT PASSKEY CHALLENGE`.
pub(crate) fn to_make(note: &Message, exclude: Vec<Vec<u8>>, pin: Secret, own: bool) -> Option<Make> {
    let (user, challenge, rp, handle) = (note.param(2), note.param(3), note.param(4), note.param(5));
    Some(Make {
        rp: rp.to_owned(),
        user_id: decode(handle)?,
        user: user.to_owned(),
        client_data: client_data("webauthn.create", challenge, rp)?,
        exclude,
        pin,
        own,
    })
}

/// A new passkey in the form of the command `ACCOUNT PASSKEY DATA`.
fn attestation(client_data: &[u8], made: &Made) -> String {
    // A map of CBOR with three entries: which maker stands for the device is
    // nobody's business, so there is no statement about it.
    let mut object = vec![0xa3];
    object.extend_from_slice(b"\x63fmt\x64none\x67attStmt\xa0\x68authData");
    let length = u32::try_from(made.auth_data.len()).unwrap_or(u32::MAX);
    object.push(0x5a);
    object.extend_from_slice(&length.to_be_bytes());
    object.extend_from_slice(&made.auth_data);
    format!("{}.{}", URL_SAFE_NO_PAD.encode(client_data), URL_SAFE_NO_PAD.encode(object))
}

/// The id of a new passkey: behind the head, the maker and its length.
pub(crate) fn made_id(made: &Made) -> Option<&[u8]> {
    let length = made.auth_data.get(53..55)?;
    made.auth_data.get(55..)?.get(..usize::from(u16::from_be_bytes([length[0], length[1]])))
}

/// The lines that give a new passkey to the account.
pub(crate) fn to_add(client_data: &[u8], made: &Made, name: &str) -> Vec<Message> {
    let data = attestation(client_data, made);
    let parts = data.as_bytes().chunks(CHUNK).map(String::from_utf8_lossy);
    let mut lines: Vec<_> = parts.map(|part| Message::new("ACCOUNT", ["PASSKEY", "DATA", &*part])).collect();
    let name = Some(name.trim()).filter(|name| !name.is_empty());
    lines.push(Message::new("ACCOUNT", ["PASSKEY", "ADD"].into_iter().chain(name)));
    lines
}

pub(crate) fn read_list(answer: &[Message]) -> Vec<Passkey> {
    let notes = answer.iter().filter(|m| m.command == "NOTE" && m.param(1) == "PASSKEY");
    let time = |text: &str| text.parse().unwrap_or(0);
    notes
        .map(|m| {
            // "<id> (<algorithm>): <name>"
            let name = m.last().split_once("): ").map_or("", |(_, name)| name);
            Passkey {
                id: m.param(3).to_owned(),
                name: if name == "-" { String::new() } else { ferrix_irc::format::clean(name) },
                created: time(m.param(5)),
                last_used: time(m.param(6)),
                synced: m.param(7) == "synced",
                here: false,
            }
        })
        .collect()
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

/// What a browser would sign on the page of this domain.
fn client_data(kind: &str, challenge: &str, rp: &str) -> Option<Vec<u8>> {
    // Without that, the origin could name another page.
    let domain = !rp.is_empty() && rp.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    let plain = decode(challenge).is_some();
    (domain && plain).then(|| {
        let rp = rp.to_ascii_lowercase();
        format!(
            r#"{{"type":"{kind}","challenge":"{challenge}","origin":"https://{rp}","crossOrigin":false}}"#
        )
        .into_bytes()
    })
}

/// Whether this is no password, but a login token that the server made.
pub(crate) fn is_token(password: &Secret) -> bool {
    password.expose().starts_with(TOKEN)
}

/// The login token in an answer.
pub(crate) fn token(answer: &[Message]) -> Option<Secret> {
    let note = answer.iter().find(|m| m.command == "NOTE" && m.param(1) == "LOGINTOKEN")?;
    Some(Secret::new(note.param(3))).filter(is_token)
}

/// A password that nobody has to think of: for an account that logs in with a
/// passkey, in case all of them are lost. In groups, for writing it down.
///
/// # Errors
///
/// The system gives no random numbers.
pub fn recovery_code() -> Result<Secret, KeyProblem> {
    // None of them looks like another one. 32 of them take 5 bits each.
    const SIGNS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = zeroize::Zeroizing::new([0; 24]);
    aws_lc_rs::rand::fill(bytes.as_mut()).map_err(|_| KeyProblem::new("KEY_BROKEN"))?;
    let mut code = String::with_capacity(29);
    for (at, byte) in bytes.iter().enumerate() {
        if at > 0 && at % 4 == 0 {
            code.push('-');
        }
        code.push(char::from(SIGNS[usize::from(byte % 32)]));
    }
    Ok(Secret::new(code))
}

/// Whether the server takes passkeys, from the value of its `sasl`.
pub(crate) fn offered(sasl: &str) -> bool {
    sasl.split(',').any(|name| name.eq_ignore_ascii_case("WEBAUTHN"))
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::digest::{SHA256, digest};

    use super::*;

    #[test]
    fn a_challenge_comes_in_pieces() {
        let id = URL_SAFE_NO_PAD.encode([7; 300]);
        let json = format!(
            r#"{{"challenge":"YWJj","rpId":"Chat.example","allowCredentials":["{id}"],"timeout":1}}"#
        );
        let text = STANDARD.encode(json);
        let mut login = Login::default();
        assert!(login.read(&text[..CHUNK], &Secret::default()).unwrap().is_none());
        let sign = login.read(&text[CHUNK..], &Secret::default()).unwrap().unwrap();
        assert_eq!(sign.allow, [[7; 300]]);
        let data = String::from_utf8(sign.client_data).unwrap();
        assert_eq!(
            data,
            r#"{"type":"webauthn.get","challenge":"YWJj","origin":"https://chat.example","crossOrigin":false}"#
        );
    }

    #[test]
    fn a_domain_is_only_that() {
        assert!(client_data("webauthn.get", "YWJj", "evil.example/#").is_none());
        assert!(client_data("webauthn.get", r#"a","origin":"#, "a.example").is_none());
        assert!(Login::default().read("AAAA", &Secret::default()).is_err());
    }

    #[test]
    fn ferrix_keeps_its_own() {
        use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
        let keys = OwnKeys(ferrix_storage::Store::in_memory().unwrap().passkeys());
        let make = |exclude| Make {
            rp: "chat.example".into(),
            user_id: b"dora".to_vec(),
            user: "dora".into(),
            client_data: b"{}".to_vec(),
            exclude,
            pin: Secret::default(),
            own: true,
        };
        let sign = |rp: &str, allow| {
            let client_data = b"{1}".to_vec();
            keys.sign(&Sign { rp: rp.into(), client_data, allow, pin: Secret::default() })
        };
        assert_eq!(sign("chat.example", vec![]).unwrap_err().code, "NONE_HERE");
        let data = keys.make(&make(vec![])).unwrap().auth_data;
        assert_eq!(data.len(), 37 + 18 + 32 + 77);
        let (id, public) = (data[55..87].to_vec(), &data[87..]);
        assert_eq!(made_id(&Made { auth_data: data.clone() }), Some(&id[..]));
        assert_eq!(made_id(&Made { auth_data: data[..60].to_vec() }), None);
        assert_eq!(keys.make(&make(vec![id.clone()])).unwrap_err().code, "ALREADY");
        assert_eq!(sign("evil.example", vec![]).unwrap_err().code, "NONE_HERE");
        assert_eq!(sign("chat.example", vec![vec![1]]).unwrap_err().code, "NONE_HERE");

        let signed = sign("chat.example", vec![id.clone()]).unwrap();
        assert_eq!((signed.id, signed.user_id.unwrap()), (id.clone(), b"dora".to_vec()));
        let point = [&[4], &public[10..42], &public[45..77]].concat();
        let what = [&signed.auth_data, digest(&SHA256, b"{1}").as_ref()].concat();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point).verify(&what, &signed.signature).unwrap();
        keys.forget(&id);
        assert_eq!(sign("chat.example", vec![]).unwrap_err().code, "NONE_HERE");
    }

    #[test]
    fn a_recovery_code_is_long_and_new() {
        let (one, other) = (recovery_code().unwrap(), recovery_code().unwrap());
        assert_eq!(one.expose().len(), 29);
        assert_ne!(one.expose(), other.expose());
    }

    #[test]
    fn the_list_is_read() {
        let lines = [
            ":s NOTE ACCOUNT PASSKEY al aWQ ES256 1700000000000 0 device :aWQ (ES256): Mein Schlüssel",
            ":s NOTE ACCOUNT PASSKEY_END al chat.example :End",
        ];
        let answer: Vec<Message> =
            lines.iter().map(|line| Message::parse(line.as_bytes()).unwrap()).collect();
        let list = read_list(&answer);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].id.as_str(), list[0].name.as_str()), ("aWQ", "Mein Schlüssel"));
        assert_eq!((list[0].created, list[0].synced), (1_700_000_000_000, false));
    }
}
