//! Passkeys on security keys that are plugged in over USB (CTAP 2).
//!
//! Everything here waits for the person, so it belongs into a thread of its
//! own.

use std::thread::sleep;
use std::time::{Duration, Instant};

use ctap_hid_fido2::fidokey::get_info::InfoOption;
use ctap_hid_fido2::fidokey::make_credential::CredentialSupportedKeyType;
use ctap_hid_fido2::fidokey::{FidoKeyHid, GetAssertionArgsBuilder, MakeCredentialArgsBuilder};
use ctap_hid_fido2::public_key_credential_user_entity::PublicKeyCredentialUserEntity;
use ctap_hid_fido2::{FidoKeyHidFactory, LibCfg, get_fidokey_devices};
use ferrix_core::passkey::{KeyProblem, Made, Make, SecurityKey, Sign, Signed};

/// How long somebody may look for the key before it is plugged in.
const SEARCH: Duration = Duration::from_secs(30);

/// The key that is plugged in.
#[derive(Debug, Default, Clone, Copy)]
pub struct UsbKey;

/// How the key makes sure who uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    Pin,
    /// Its own way, such as a fingerprint.
    Own,
}

/// Picks how the key makes sure who uses it; the server insists on it. Each
/// option is none if the key lacks it, and false if it is not set up.
fn check(pin: bool, client_pin: Option<bool>, uv: Option<bool>) -> Result<Check, KeyProblem> {
    match (client_pin, uv) {
        (Some(true), _) if pin => Ok(Check::Pin),
        (_, Some(true)) => Ok(Check::Own),
        (Some(true), _) => Err(KeyProblem::new("PIN_NEEDED")),
        _ => Err(KeyProblem::new("PIN_NOT_SET")),
    }
}

/// The codes of CTAP that say something to a person.
fn problem(error: &impl std::fmt::Display) -> KeyProblem {
    let text = error.to_string();
    let codes = [
        ("CTAP2_ERR_CREDENTIAL_EXCLUDED", "ALREADY"),
        ("CTAP2_ERR_NO_CREDENTIALS", "UNKNOWN_HERE"),
        ("CTAP2_ERR_PIN_INVALID", "PIN_WRONG"),
        ("CTAP2_ERR_PIN_BLOCKED", "PIN_BLOCKED"),
        ("CTAP2_ERR_PIN_AUTH_BLOCKED", "PIN_PAUSED"),
        ("CTAP2_ERR_PIN_NOT_SET", "PIN_NOT_SET"),
        ("CTAP2_ERR_PIN_REQUIRED", "PIN_NEEDED"),
        ("CTAP2_ERR_KEY_STORE_FULL", "KEY_FULL"),
        ("CTAP2_ERR_USER_ACTION_TIMEOUT", "NOT_TOUCHED"),
        ("CTAP2_ERR_ACTION_TIMEOUT", "NOT_TOUCHED"),
        ("CTAP2_ERR_OPERATION_DENIED", "NOT_TOUCHED"),
        ("CTAP2_ERR_UV_BLOCKED", "PIN_NEEDED"),
        ("CTAP2_ERR_UV_INVALID", "NOT_TOUCHED"),
    ];
    let code = codes.iter().find(|(name, _)| text.contains(name)).map_or("KEY_FAILED", |(_, code)| code);
    KeyProblem { code, text: if code == "KEY_FAILED" { text } else { String::new() } }
}

/// Waits for a key, and opens it.
fn open() -> Result<FidoKeyHid, KeyProblem> {
    let start = Instant::now();
    loop {
        match get_fidokey_devices().len() {
            0 if start.elapsed() > SEARCH => return Err(KeyProblem::new("NO_KEY")),
            0 => sleep(Duration::from_millis(500)),
            1 => break,
            _ => return Err(KeyProblem::new("SEVERAL_KEYS")),
        }
    }
    let quiet = LibCfg::init().with_enable_log(false).with_keep_alive_msg_to_stderr(false);
    FidoKeyHidFactory::create(&quiet).map_err(|error| {
        tracing::warn!("the security key cannot be opened: {error}");
        KeyProblem { code: "KEY_CLOSED", text: error.to_string() }
    })
}

fn check_of(key: &FidoKeyHid, pin: bool) -> Result<Check, KeyProblem> {
    let option = |option| key.enable_info_option(&option).map_err(|error| problem(&error));
    check(pin, option(InfoOption::ClientPin)?, option(InfoOption::Uv)?)
}

impl SecurityKey for UsbKey {
    fn make(&self, make: &Make) -> Result<Made, KeyProblem> {
        let key = open()?;
        let check = check_of(&key, !make.pin.is_empty())?;
        let user =
            PublicKeyCredentialUserEntity::new(Some(&make.user_id), Some(&make.user), Some(&make.user));
        // It takes the SHA-256 of what it calls the challenge.
        let mut args = MakeCredentialArgsBuilder::new(&make.rp, &make.client_data)
            .key_type(CredentialSupportedKeyType::Ecdsa256)
            .user_entity(&user)
            .resident_key();
        for id in &make.exclude {
            args = args.exclude_authenticator(id);
        }
        if check == Check::Pin {
            args = args.pin(make.pin.expose());
        }
        let made = key.make_credential_with_args(&args.build()).map_err(|error| problem(&error))?;
        Ok(Made { auth_data: made.auth_data })
    }

    fn sign(&self, sign: &Sign) -> Result<Signed, KeyProblem> {
        let key = open()?;
        let check = check_of(&key, !sign.pin.is_empty())?;
        let mut args = GetAssertionArgsBuilder::new(&sign.rp, &sign.client_data);
        for id in &sign.allow {
            args = args.add_credential_id(id);
        }
        if check == Check::Pin {
            args = args.pin(sign.pin.expose());
        }
        let signed = key.get_assertion_with_args(&args.build()).map_err(|error| problem(&error))?;
        // With several accounts, the newest passkey comes first.
        let signed = signed.into_iter().next().ok_or(KeyProblem::new("UNKNOWN_HERE"))?;
        let id = match &sign.allow[..] {
            // A key may leave out the id if there was only one to choose from.
            [only] if signed.credential_id.is_empty() => only.clone(),
            _ => signed.credential_id,
        };
        let user_id = Some(signed.user.id).filter(|id| !id.is_empty());
        Ok(Signed { id, auth_data: signed.auth_data, signature: signed.signature, user_id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somebody_is_always_checked() {
        assert_eq!(check(true, Some(true), Some(true)), Ok(Check::Pin));
        assert_eq!(check(false, Some(true), Some(true)), Ok(Check::Own));
        assert_eq!(check(false, Some(true), None), Err(KeyProblem::new("PIN_NEEDED")));
        assert_eq!(check(true, Some(false), None), Err(KeyProblem::new("PIN_NOT_SET")));
        assert_eq!(check(true, None, Some(false)), Err(KeyProblem::new("PIN_NOT_SET")));
    }

    #[test]
    fn problems_have_codes() {
        let wrong = problem(&"0x31 CTAP2_ERR_PIN_INVALID   PIN Invalid.");
        assert_eq!(wrong, KeyProblem::new("PIN_WRONG"));
        let other = problem(&"Nonce verification failed");
        assert_eq!((other.code, other.text.as_str()), ("KEY_FAILED", "Nonce verification failed"));
    }
}
