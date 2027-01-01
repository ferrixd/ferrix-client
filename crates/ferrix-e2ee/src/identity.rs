//! Who a device belongs to.
//!
//! Every account has one long-term key (Ed25519). The devices its owner
//! approved have it and sign new ones with it. Each device has a key of its
//! own, which signs its messages. Both are named in the MLS credential, so
//! that whoever reads a message can check it without the server.

use aws_lc_rs::{constant_time, digest, hmac, rand};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::suite::{self, SuiteError};

const LABEL: &str = "ferrix-e2ee device 1";
/// Before the identity key of a device that nobody approved yet.
const PENDING: &str = "pending_";
/// Stands for the certificate of such a device.
const NONE: &str = "none";

pub(crate) fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// The long-term key of an account, as base64url.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub(crate) struct AccountKey {
    #[serde(rename = "pub")]
    #[zeroize(skip)]
    pub public: String,
    pub(crate) secret: String,
}

impl std::fmt::Debug for AccountKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountKey").field("public", &self.public).finish_non_exhaustive()
    }
}

impl AccountKey {
    pub(crate) fn generate() -> Result<Self, SuiteError> {
        let (secret, public) = suite::signing_key()?;
        Ok(Self { public: encode(&public), secret: encode(&secret) })
    }

    /// The key with this secret, if it is one.
    #[must_use]
    pub(crate) fn from_secret(secret: &str) -> Option<Self> {
        let seed = zeroize::Zeroizing::new(decode(secret)?);
        let public = suite::public_of(&seed).ok()?;
        Some(Self { public: encode(&public), secret: secret.to_owned() })
    }

    /// Signs the key of a device.
    pub(crate) fn certify(
        &self,
        account: &str,
        device: &str,
        device_key: &[u8],
    ) -> Result<String, SuiteError> {
        let seed = zeroize::Zeroizing::new(decode(&self.secret).ok_or(SuiteError::Failed)?);
        let statement = statement(&[LABEL.as_bytes(), account.as_bytes(), device.as_bytes(), device_key]);
        Ok(encode(&suite::sign(&seed, &statement)?))
    }
}

/// The identity in an MLS credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Credential {
    pub account: String,
    pub device: String,
    /// The public key of the account, or of the device while it is pending.
    pub key: String,
    /// The signature of that key over the account, the device and its key.
    pub cert: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
}

impl Credential {
    pub(crate) fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Reads an identity, if it is genuine for this key of a device: signed
    /// by the account key it names, or by the device itself while pending.
    #[must_use]
    pub(crate) fn read(identity: &[u8], device_key: &[u8]) -> Option<Self> {
        let it: Self = serde_json::from_slice(identity).ok()?;
        if [&it.account, &it.device, &it.key, &it.cert].iter().any(|part| part.is_empty()) {
            return None;
        }
        if it.pending {
            return (it.key == encode(device_key) && it.cert == NONE).then_some(it);
        }
        let statement =
            statement(&[LABEL.as_bytes(), it.account.as_bytes(), it.device.as_bytes(), device_key]);
        suite::verify(&decode(&it.key)?, &decode(&it.cert)?, &statement).ok()?;
        Some(it)
    }

    pub(crate) fn pending(account: &str, device: &str, device_key: &str) -> Self {
        Self {
            account: account.to_owned(),
            device: device.to_owned(),
            key: device_key.to_owned(),
            cert: NONE.to_owned(),
            pending: true,
        }
    }

    /// What the device publishes as its identity key. From it, the other
    /// devices of the account see that it waits for approval.
    pub(crate) fn published(&self) -> String {
        if self.pending { format!("{PENDING}{}", self.key) } else { self.key.clone() }
    }
}

/// An identity key from the directory: the key, and whether it is pending.
pub(crate) fn read_published(text: &str) -> (&str, bool) {
    text.strip_prefix(PENDING).map_or((text, false), |key| (key, true))
}

/// Each part has its length before it, so that no two inputs read the same.
fn statement(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        // Names and keys are far shorter.
        out.extend_from_slice(&u16::try_from(part.len()).unwrap_or(u16::MAX).to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// The number that both sides see alike when both have the right keys: twelve
/// groups of five digits.
#[must_use]
pub(crate) fn safety_number(a: (&str, &str), b: (&str, &str)) -> Option<String> {
    let (first, second) = if a.0 < b.0 { (a, b) } else { (b, a) };
    let input = statement(&[
        b"ferrix-e2ee safety 1",
        first.0.as_bytes(),
        &decode(first.1)?,
        second.0.as_bytes(),
        &decode(second.1)?,
    ]);
    let digest = digest::digest(&digest::SHA512, &input);
    let groups: Vec<String> = digest
        .as_ref()
        .as_chunks::<5>()
        .0
        .iter()
        .take(12)
        .map(|five| five.iter().fold(0_u64, |n, &byte| n * 256 + u64::from(byte)) % 100_000)
        .map(|n| format!("{n:05}"))
        .collect();
    Some(groups.join(" "))
}

// --- approving a device ---

/// Without the letters that look like others.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKMNPQRSTVWXYZ0123456789";
const FINGERPRINT: usize = 10;
pub(crate) const SECRET: usize = 5;

fn base32(bytes: &[u8]) -> String {
    let (mut out, mut bits, mut count) = (String::new(), 0_u32, 0);
    for &byte in bytes {
        bits = bits << 8 | u32::from(byte);
        count += 8;
        while count >= 5 {
            count -= 5;
            out.push(char::from(ALPHABET[(bits >> count & 31) as usize]));
        }
    }
    out
}

fn in_fours(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars.chunks(4).map(|four| four.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// The code a new device shows: a fingerprint of its key, so that the server
/// cannot put another in its place, and a secret, so that the device knows
/// that who approves it has seen the code.
#[must_use]
pub(crate) fn approval_code(device_key: &str, secret: &[u8]) -> String {
    let print =
        digest::digest(&digest::SHA256, &statement(&[b"ferrix-e2ee device code 1", device_key.as_bytes()]));
    in_fours(&base32(&[&print.as_ref()[..FINGERPRINT], secret].concat()))
}

pub(crate) fn new_secret() -> Result<[u8; SECRET], SuiteError> {
    let mut secret = [0; SECRET];
    rand::fill(&mut secret)?;
    Ok(secret)
}

/// The code as somebody typed it: in any case and spacing, and with letters
/// that look alike.
#[must_use]
pub(crate) fn read_code(typed: &str) -> String {
    let text: String = typed
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            'U' => 'V',
            other => other,
        })
        .collect();
    in_fours(&text)
}

/// Whether a code belongs to the key of a device in the directory.
#[must_use]
pub(crate) fn code_matches(code: &str, device_key: &str) -> bool {
    let plain = |text: &str| text.replace(' ', "");
    let (code, shown) = (plain(code), plain(&approval_code(device_key, &[0; SECRET])));
    let head = FINGERPRINT * 8 / 5;
    code.len() == shown.len() && code.get(..head) == shown.get(..head)
}

/// Proof that the sender of an account key has seen the code.
#[must_use]
pub(crate) fn approval_mac(code: &str, account_key: &str, device_key: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes());
    let what = statement(&[b"ferrix-e2ee approve 1", account_key.as_bytes(), device_key.as_bytes()]);
    encode(hmac::sign(&key, &what).as_ref())
}

pub(crate) fn same(a: &str, b: &str) -> bool {
    constant_time::verify_slices_are_equal(a.as_bytes(), b.as_bytes()).is_ok()
}
