//! Passkeys as Windows has them: Windows Hello, phones, and security keys. The
//! system shows its own windows for it. It does not let others talk to security
//! keys at all.

// The functions of the system take pointers.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::null_mut;

use ferrix_core::passkey::{KeyProblem, Made, Make, SecurityKey, Sign, Signed};
use windows_sys::Win32::Networking::WindowsWebServices::{
    WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE, WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS,
    WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_1, WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS,
    WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_1, WEBAUTHN_CLIENT_DATA,
    WEBAUTHN_CLIENT_DATA_CURRENT_VERSION, WEBAUTHN_COSE_CREDENTIAL_PARAMETER,
    WEBAUTHN_COSE_CREDENTIAL_PARAMETER_CURRENT_VERSION, WEBAUTHN_COSE_CREDENTIAL_PARAMETERS,
    WEBAUTHN_CREDENTIAL, WEBAUTHN_CREDENTIAL_CURRENT_VERSION, WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
    WEBAUTHN_CREDENTIALS, WEBAUTHN_HASH_ALGORITHM_SHA_256, WEBAUTHN_RP_ENTITY_INFORMATION,
    WEBAUTHN_RP_ENTITY_INFORMATION_CURRENT_VERSION, WEBAUTHN_USER_ENTITY_INFORMATION,
    WEBAUTHN_USER_ENTITY_INFORMATION_CURRENT_VERSION, WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
    WebAuthNAuthenticatorGetAssertion, WebAuthNAuthenticatorMakeCredential, WebAuthNFreeAssertion,
    WebAuthNFreeCredentialAttestation,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

/// How long the person may take, in milliseconds.
const TIMEOUT: u32 = 80_000;

/// ES256, `EdDSA` and RS256: what ferrixd takes, the best first.
const ALGORITHMS: [i32; 3] = [-7, -8, -257];

/// What the system offers.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemKeys;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

/// # Safety
///
/// `at` is null, or there are `length` bytes.
unsafe fn copy(at: *const u8, length: u32) -> Vec<u8> {
    if at.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller promises it.
    unsafe { std::slice::from_raw_parts(at, length as usize) }.to_vec()
}

fn problem(result: i32) -> KeyProblem {
    let code = match result.cast_unsigned() {
        // NTE_USER_CANCELLED, ERROR_CANCELLED, and that the time is over.
        0x8009_0036 | 0x8007_04C7 | 0x8007_05B4 => "NOT_TOUCHED",
        // NTE_EXISTS
        0x8009_000F => "ALREADY",
        // NTE_NOT_FOUND
        0x8009_0011 => "UNKNOWN_HERE",
        // NTE_TOKEN_KEYSET_STORAGE_FULL
        0x8009_0023 => "KEY_FULL",
        _ => "KEY_FAILED",
    };
    let text = if code == "KEY_FAILED" { format!("0x{result:08X}") } else { String::new() };
    KeyProblem { code, text }
}

fn client_data(json: &[u8]) -> WEBAUTHN_CLIENT_DATA {
    WEBAUTHN_CLIENT_DATA {
        dwVersion: WEBAUTHN_CLIENT_DATA_CURRENT_VERSION,
        cbClientDataJSON: length(json),
        pbClientDataJSON: json.as_ptr().cast_mut(),
        pwszHashAlgId: WEBAUTHN_HASH_ALGORITHM_SHA_256,
    }
}

fn credentials(ids: &[Vec<u8>]) -> Vec<WEBAUTHN_CREDENTIAL> {
    ids.iter()
        .map(|id| WEBAUTHN_CREDENTIAL {
            dwVersion: WEBAUTHN_CREDENTIAL_CURRENT_VERSION,
            cbId: length(id),
            pbId: id.as_ptr().cast_mut(),
            pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
        })
        .collect()
}

fn list(credentials: &mut [WEBAUTHN_CREDENTIAL]) -> WEBAUTHN_CREDENTIALS {
    WEBAUTHN_CREDENTIALS {
        cCredentials: u32::try_from(credentials.len()).unwrap_or(0),
        pCredentials: if credentials.is_empty() { null_mut() } else { credentials.as_mut_ptr() },
    }
}

/// The window that those of the system belong to.
fn window() -> *mut c_void {
    // SAFETY: it takes nothing, and null is an answer as well.
    unsafe { GetForegroundWindow() }
}

impl SecurityKey for SystemKeys {
    fn make(&self, make: &Make) -> Result<Made, KeyProblem> {
        let (domain, name, user) = (wide(&make.rp), wide("Ferrix"), wide(&make.user));
        let rp = WEBAUTHN_RP_ENTITY_INFORMATION {
            dwVersion: WEBAUTHN_RP_ENTITY_INFORMATION_CURRENT_VERSION,
            pwszId: domain.as_ptr(),
            pwszName: name.as_ptr(),
            pwszIcon: std::ptr::null(),
        };
        let person = WEBAUTHN_USER_ENTITY_INFORMATION {
            dwVersion: WEBAUTHN_USER_ENTITY_INFORMATION_CURRENT_VERSION,
            cbId: length(&make.user_id),
            pbId: make.user_id.as_ptr().cast_mut(),
            pwszName: user.as_ptr(),
            pwszIcon: std::ptr::null(),
            pwszDisplayName: user.as_ptr(),
        };
        let mut algorithms = ALGORITHMS.map(|algorithm| WEBAUTHN_COSE_CREDENTIAL_PARAMETER {
            dwVersion: WEBAUTHN_COSE_CREDENTIAL_PARAMETER_CURRENT_VERSION,
            pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
            lAlg: algorithm,
        });
        let parameters = WEBAUTHN_COSE_CREDENTIAL_PARAMETERS {
            cCredentialParameters: 3,
            pCredentialParameters: algorithms.as_mut_ptr(),
        };
        let data = client_data(&make.client_data);
        let mut exclude = credentials(&make.exclude);
        let options = WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS {
            dwVersion: WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_1,
            dwTimeoutMilliseconds: TIMEOUT,
            CredentialList: list(&mut exclude),
            bRequireResidentKey: 1,
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            dwAttestationConveyancePreference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
            ..WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS::default()
        };
        let mut result_at = null_mut();
        // SAFETY: everything that is pointed to lives until the end of this
        // function, and the lengths are those of the slices.
        let result = unsafe {
            WebAuthNAuthenticatorMakeCredential(
                window(),
                &raw const rp,
                &raw const person,
                &raw const parameters,
                &raw const data,
                &raw const options,
                &raw mut result_at,
            )
        };
        if result < 0 || result_at.is_null() {
            return Err(problem(result));
        }
        // SAFETY: after a success this is what the system has made, and it is
        // given back only once it was copied.
        let auth_data = unsafe {
            let data = copy((*result_at).pbAuthenticatorData, (*result_at).cbAuthenticatorData);
            WebAuthNFreeCredentialAttestation(result_at);
            data
        };
        Ok(Made { auth_data })
    }

    fn sign(&self, sign: &Sign) -> Result<Signed, KeyProblem> {
        let domain = wide(&sign.rp);
        let data = client_data(&sign.client_data);
        let mut allow = credentials(&sign.allow);
        let options = WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
            dwVersion: WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_1,
            dwTimeoutMilliseconds: TIMEOUT,
            CredentialList: list(&mut allow),
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            ..WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS::default()
        };
        let mut found = null_mut();
        // SAFETY: as above.
        let result = unsafe {
            WebAuthNAuthenticatorGetAssertion(
                window(),
                domain.as_ptr(),
                &raw const data,
                &raw const options,
                &raw mut found,
            )
        };
        if result < 0 || found.is_null() {
            return Err(problem(result));
        }
        // SAFETY: as above.
        let signed = unsafe {
            let it = &*found;
            let signed = Signed {
                id: copy(it.Credential.pbId, it.Credential.cbId),
                auth_data: copy(it.pbAuthenticatorData, it.cbAuthenticatorData),
                signature: copy(it.pbSignature, it.cbSignature),
                user_id: Some(copy(it.pbUserId, it.cbUserId)).filter(|id| !id.is_empty()),
            };
            WebAuthNFreeAssertion(found);
            signed
        };
        Ok(signed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_have_codes() {
        assert_eq!(problem(0x8009_0036_u32.cast_signed()), KeyProblem::new("NOT_TOUCHED"));
        let other = problem(0x8000_4005_u32.cast_signed());
        assert_eq!((other.code, other.text.as_str()), ("KEY_FAILED", "0x80004005"));
    }
}
