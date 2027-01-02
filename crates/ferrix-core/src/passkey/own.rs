//! Passkeys that Ferrix keeps itself, in its encrypted database.
//!
//! The server wants to know that the person was checked, and not only there.
//! The key store of the system or the passphrase did that: without one of
//! them, nobody gets at the database, nor at the key in it.

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand::{SystemRandom, fill};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use ferrix_storage::{Passkeys, SavedPasskey, StorageError};
use zeroize::Zeroizing;

use super::{KeyProblem, Made, Make, SecurityKey, Sign, Signed};

/// The person is there, was checked, and may take the passkey along in a
/// backup.
const FLAGS: u8 = 0x01 | 0x04 | 0x08;

/// There is a public key behind the head.
const WITH_KEY: u8 = 0x40;

#[derive(Debug, Clone)]
pub(crate) struct OwnKeys(pub(crate) Passkeys);

/// What is signed first: for which domain, and how the person was checked. A
/// counter of zero says that there is none.
fn head(rp: &str, flags: u8) -> Vec<u8> {
    [digest(&SHA256, rp.as_bytes()).as_ref(), &[flags], &[0; 4]].concat()
}

fn not_saved(error: &StorageError) -> KeyProblem {
    KeyProblem { code: "NOT_SAVED", text: error.to_string() }
}

fn broken<E>(_: E) -> KeyProblem {
    KeyProblem::new("KEY_BROKEN")
}

impl SecurityKey for OwnKeys {
    fn make(&self, make: &Make) -> Result<Made, KeyProblem> {
        for id in &make.exclude {
            if self.0.has(id).map_err(|error| not_saved(&error))? {
                return Err(KeyProblem::new("ALREADY"));
            }
        }
        let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).map_err(broken)?;
        let key = pair.to_pkcs8v1().map_err(broken)?;
        let mut id = vec![0; 32];
        fill(&mut id).map_err(broken)?;
        // 4, x and y.
        let point = pair.public_key().as_ref();
        let (Some(x), Some(y)) = (point.get(1..33), point.get(33..65)) else {
            return Err(KeyProblem::new("KEY_BROKEN"));
        };
        // A map of CBOR: a key on the curve P-256, for ES256.
        let public = [b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20", x, b"\x22\x58\x20", y].concat();
        // Zeros in place of a maker, and the length of the id.
        let auth_data = [&head(&make.rp, FLAGS | WITH_KEY)[..], &[0; 16], &[0, 32], &id, &public].concat();
        let key = Zeroizing::new(key.as_ref().to_vec());
        let saved = SavedPasskey { id, rp: make.rp.clone(), user_id: make.user_id.clone(), key };
        self.0.add(&saved).map_err(|error| not_saved(&error))?;
        Ok(Made { auth_data })
    }

    fn sign(&self, sign: &Sign) -> Result<Signed, KeyProblem> {
        let all = self.0.of(&sign.rp).map_err(|error| not_saved(&error))?;
        let fits = |key: &SavedPasskey| sign.allow.is_empty() || sign.allow.contains(&key.id);
        let found = all.into_iter().find(fits).ok_or(KeyProblem::new("NONE_HERE"))?;
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &found.key).map_err(broken)?;
        let auth_data = head(&sign.rp, FLAGS);
        let what = [&auth_data, digest(&SHA256, &sign.client_data).as_ref()].concat();
        let signature = pair.sign(&SystemRandom::new(), &what).map_err(broken)?.as_ref().to_vec();
        Ok(Signed { id: found.id, auth_data, signature, user_id: Some(found.user_id) })
    }

    fn forget(&self, id: &[u8]) {
        if let Err(error) = self.0.remove(id) {
            tracing::warn!("a passkey that is not used stays: {error}");
        }
    }
}
