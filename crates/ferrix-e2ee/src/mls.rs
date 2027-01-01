//! The few MLS (RFC 9420) operations that are needed.
//!
//! A group here has one sender, the device that created it, and never changes:
//! the first commit adds everybody, and a new set of members is a new group.
//! So there is no order of commits to agree on, whatever happens between
//! servers.
//!
//! A state goes in and the next one comes out. Who calls this saves it before
//! anything else happens, because a key must never be used twice.

use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use mls_rs::client_builder::MlsConfig;
use mls_rs::client_builder::PaddingMode;
use mls_rs::crypto::{HpkeSecretKey, SignatureSecretKey};
use mls_rs::error::IntoAnyError;
use mls_rs::group::GroupContext;
use mls_rs::group::{ReceivedMessage, Roster};
use mls_rs::identity::basic::BasicCredential;
use mls_rs::identity::{CredentialType, SigningIdentity};
use mls_rs::mls_rs_codec::{MlsDecode as _, MlsEncode as _};
use mls_rs::mls_rules::{CommitDirection, CommitOptions, CommitSource, EncryptionOptions, ProposalBundle};
use mls_rs::storage_provider::KeyPackageData;
use mls_rs::time::MlsTime;
use mls_rs::{
    Client, ExtensionList, GroupStateStorage, IdentityProvider, KeyPackageStorage, MlsMessage, MlsRules,
    WireFormat,
};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::identity::{Credential, decode, encode};
use crate::suite::{Crypto, SUITE, signing_key};

/// A group is replaced after this many messages.
pub(crate) const MAX_MESSAGES: u32 = 100;
/// The epoch every group stays in: after its one commit.
const EPOCH: u64 = 1;
const DAY: u64 = 86_400;
/// How long a key package may be used.
const LIFETIME: Duration = Duration::from_secs(41 * DAY);
/// Before a key package, as an `MLSMessage`: version and wire format.
const KEY_PACKAGE: [u8; 4] = [0, 1, 0, 5];

#[derive(Debug, thiserror::Error)]
pub(crate) enum MlsError {
    #[error("encryption failed: {0}")]
    Mls(#[from] mls_rs::error::MlsError),
    #[error("encryption failed: {0}")]
    Codec(#[from] mls_rs::mls_rs_codec::Error),
    #[error("encryption failed")]
    Suite(#[from] crate::suite::SuiteError),
    #[error("this is not a message of this kind")]
    Unfit,
}

type Result<T> = std::result::Result<T, MlsError>;

/// The key a device signs with, as base64url.
#[derive(Clone, serde::Serialize, serde::Deserialize, Zeroize, ZeroizeOnDrop)]
pub(crate) struct DeviceKey {
    #[zeroize(skip)]
    pub(crate) public: String,
    secret: String,
}

impl DeviceKey {
    pub(crate) fn generate() -> Result<Self> {
        let (secret, public) = signing_key()?;
        Ok(Self { public: encode(&public), secret: encode(&secret) })
    }

    pub(crate) fn public(&self) -> Vec<u8> {
        decode(&self.public).unwrap_or_default()
    }

    fn signer(&self) -> SignatureSecretKey {
        decode(&self.secret).unwrap_or_default().into()
    }
}

/// A key package, and the private keys that belong to it.
pub(crate) struct Package {
    pub(crate) public: Vec<u8>,
    pub(crate) secret: Zeroizing<Vec<u8>>,
    /// What a Welcome calls it.
    pub(crate) reference: String,
}

/// The key package of another device, checked.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub(crate) credential: Credential,
    package: MlsMessage,
    /// Every key in a group must be there only once.
    keys: [Vec<u8>; 2],
}

/// A group that was made.
pub(crate) struct Created {
    pub(crate) group: String,
    pub(crate) state: Zeroizing<Vec<u8>>,
    pub(crate) welcome: Option<Vec<u8>>,
    /// Who is in it.
    pub(crate) admitted: Vec<Member>,
}

/// A group that was joined.
pub(crate) struct Joined {
    pub(crate) group: String,
    pub(crate) state: Zeroizing<Vec<u8>>,
    /// The device that made it.
    pub(crate) sender: Credential,
}

/// Lets only devices in that their account has certified.
#[derive(Debug, Clone, Copy)]
struct Certified;

#[derive(Debug, thiserror::Error)]
#[error("a device is not certified by its account")]
struct NotCertified;

impl IntoAnyError for NotCertified {
    fn into_dyn_error(self) -> std::result::Result<Box<dyn std::error::Error + Send + Sync>, Self> {
        Ok(self.into())
    }
}

fn credential_of(identity: &SigningIdentity) -> Option<Credential> {
    Credential::read(&identity.credential.as_basic()?.identifier, identity.signature_key.as_ref())
}

impl IdentityProvider for Certified {
    type Error = NotCertified;

    fn validate_member(
        &self,
        identity: &SigningIdentity,
        _: Option<MlsTime>,
        _: mls_rs_core::identity::MemberValidationContext<'_>,
    ) -> std::result::Result<(), NotCertified> {
        credential_of(identity).map(|_| ()).ok_or(NotCertified)
    }

    fn validate_external_sender(
        &self,
        _: &SigningIdentity,
        _: Option<MlsTime>,
        _: Option<&ExtensionList>,
    ) -> std::result::Result<(), NotCertified> {
        Err(NotCertified)
    }

    fn identity(
        &self,
        identity: &SigningIdentity,
        _: &ExtensionList,
    ) -> std::result::Result<Vec<u8>, NotCertified> {
        Ok(identity.signature_key.as_ref().to_vec())
    }

    fn valid_successor(
        &self,
        _: &SigningIdentity,
        _: &SigningIdentity,
        _: &ExtensionList,
    ) -> std::result::Result<bool, NotCertified> {
        Ok(false)
    }

    fn supported_types(&self) -> Vec<CredentialType> {
        vec![CredentialType::BASIC]
    }
}

#[derive(Debug, Clone, Copy)]
struct Rules;

impl MlsRules for Rules {
    type Error = Infallible;

    fn filter_proposals(
        &self,
        _: CommitDirection,
        _: CommitSource,
        _: &Roster<'_>,
        _: &GroupContext,
        proposals: ProposalBundle,
    ) -> std::result::Result<ProposalBundle, Infallible> {
        Ok(proposals)
    }

    fn commit_options(
        &self,
        _: &Roster<'_>,
        _: &GroupContext,
        _: &ProposalBundle,
    ) -> std::result::Result<CommitOptions, Infallible> {
        Ok(CommitOptions::new().with_ratchet_tree_extension(true).with_single_welcome_message(true))
    }

    fn encryption_options(
        &self,
        _: &Roster<'_>,
        _: &GroupContext,
    ) -> std::result::Result<EncryptionOptions, Infallible> {
        // The text is filled up already, and a tag has little room.
        Ok(EncryptionOptions::new(false, PaddingMode::None))
    }

    fn max_ratchet_back_history(&self) -> u32 {
        MAX_MESSAGES * 2
    }
}

/// Holds what one operation reads and writes.
#[derive(Debug, Clone, Default)]
struct Desk {
    packages: Arc<Mutex<BTreeMap<Vec<u8>, KeyPackageData>>>,
    state: Arc<Mutex<Option<Zeroizing<Vec<u8>>>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl KeyPackageStorage for Desk {
    type Error = Infallible;

    fn delete(&mut self, id: &[u8]) -> std::result::Result<(), Infallible> {
        locked(&self.packages).remove(id);
        Ok(())
    }

    fn insert(&mut self, id: Vec<u8>, package: KeyPackageData) -> std::result::Result<(), Infallible> {
        locked(&self.packages).insert(id, package);
        Ok(())
    }

    fn get(&self, id: &[u8]) -> std::result::Result<Option<KeyPackageData>, Infallible> {
        Ok(locked(&self.packages).get(id).cloned())
    }
}

impl GroupStateStorage for Desk {
    type Error = Infallible;

    fn state(&self, _: &[u8]) -> std::result::Result<Option<Zeroizing<Vec<u8>>>, Infallible> {
        Ok(locked(&self.state).clone())
    }

    fn epoch(&self, _: &[u8], _: u64) -> std::result::Result<Option<Zeroizing<Vec<u8>>>, Infallible> {
        Ok(None)
    }

    fn write(
        &mut self,
        state: mls_rs_core::group::GroupState,
        _: Vec<mls_rs_core::group::EpochRecord>,
        _: Vec<mls_rs_core::group::EpochRecord>,
    ) -> std::result::Result<(), Infallible> {
        *locked(&self.state) = Some(state.data);
        Ok(())
    }

    fn max_epoch_id(&self, _: &[u8]) -> std::result::Result<Option<u64>, Infallible> {
        Ok(None)
    }
}

impl Desk {
    fn with_state(state: &[u8]) -> Self {
        let desk = Self::default();
        *locked(&desk.state) = Some(Zeroizing::new(state.to_vec()));
        desk
    }

    fn client(&self, device: Option<(&Credential, &DeviceKey)>) -> Client<impl MlsConfig + use<>> {
        let builder = Client::builder()
            .crypto_provider(Crypto)
            .identity_provider(Certified)
            .mls_rules(Rules)
            .key_package_repo(self.clone())
            .group_state_storage(self.clone())
            .key_package_lifetime(LIFETIME);
        match device {
            Some((credential, key)) => {
                let credential = BasicCredential::new(credential.encode()).into_credential();
                let identity = SigningIdentity::new(credential, key.public().into());
                builder.signing_identity(identity, key.signer(), SUITE).build()
            }
            None => builder.build(),
        }
    }

    fn take_state(&self) -> Result<Zeroizing<Vec<u8>>> {
        locked(&self.state).take().ok_or(MlsError::Unfit)
    }
}

/// A day ago, for clocks that are behind.
fn yesterday() -> MlsTime {
    MlsTime::from(MlsTime::now().seconds_since_epoch().saturating_sub(DAY))
}

pub(crate) fn key_package(credential: &Credential, key: &DeviceKey) -> Result<Package> {
    let desk = Desk::default();
    let message = desk.client(Some((credential, key))).generate_key_package_message(
        ExtensionList::new(),
        ExtensionList::new(),
        Some(yesterday()),
    )?;
    let (reference, data) = locked(&desk.packages).pop_first().ok_or(MlsError::Unfit)?;
    Ok(Package {
        public: message.to_bytes()?.split_off(KEY_PACKAGE.len()),
        secret: Zeroizing::new(data.mls_encode_to_vec()?),
        reference: encode(&reference),
    })
}

/// The device a key package belongs to. Nothing if it is not genuine, for
/// another ciphersuite or out of date.
pub(crate) fn read_package(bytes: &[u8]) -> Option<Member> {
    let package = MlsMessage::from_bytes(&[&KEY_PACKAGE, bytes].concat()).ok()?;
    let inner = package.as_key_package()?;
    if inner.cipher_suite != SUITE
        || inner.expiration().ok()?.seconds_since_epoch() < MlsTime::now().seconds_since_epoch()
    {
        return None;
    }
    let identity = inner.signing_identity();
    let credential = credential_of(identity)?;
    let keys = [identity.signature_key.as_ref().to_vec(), inner.hpke_init_key.as_ref().to_vec()];
    Some(Member { credential, package, keys })
}

/// A new group of this device and `members`, and the Welcome that lets them
/// in. A package that is not valid keeps only its own device out: nobody can
/// stop others from being written to.
pub(crate) fn create_group(
    credential: &Credential,
    key: &DeviceKey,
    members: Vec<Member>,
) -> Result<Created> {
    let mut seen = HashSet::from([key.public()]);
    let mut admitted: Vec<Member> = Vec::new();
    for member in members {
        if !member.keys.iter().any(|key| seen.contains(key)) {
            seen.extend(member.keys.iter().cloned());
            admitted.push(member);
        }
    }
    match commit(credential, key, &admitted) {
        Ok((group, state, welcome)) => Ok(Created { group, state, welcome, admitted }),
        // One of them spoils it. Alone with each, it shows which.
        Err(_) if !admitted.is_empty() => {
            admitted.retain(|member| commit(credential, key, std::slice::from_ref(member)).is_ok());
            let (group, state, welcome) = commit(credential, key, &admitted)?;
            Ok(Created { group, state, welcome, admitted })
        }
        Err(error) => Err(error),
    }
}

type Committed = (String, Zeroizing<Vec<u8>>, Option<Vec<u8>>);

fn commit(credential: &Credential, key: &DeviceKey, members: &[Member]) -> Result<Committed> {
    let desk = Desk::default();
    let mut id = vec![0; 16];
    aws_lc_rs::rand::fill(&mut id).map_err(crate::suite::SuiteError::from)?;
    let name = encode(&id);
    let mut group = desk.client(Some((credential, key))).create_group_with_id(
        id,
        ExtensionList::new(),
        ExtensionList::new(),
        Some(yesterday()),
    )?;
    let mut builder = group.commit_builder().commit_time(MlsTime::now());
    for member in members {
        builder = builder.add_member(member.package.clone())?;
    }
    let output = builder.build()?;
    group.apply_pending_commit()?;
    group.write_to_storage()?;
    let welcome = output.welcome_messages.first().map(MlsMessage::to_bytes).transpose()?;
    Ok((name, desk.take_state()?, welcome))
}

/// The key packages a Welcome is for.
pub(crate) fn addressees(welcome: &[u8]) -> Vec<String> {
    let Ok(message) = MlsMessage::from_bytes(welcome) else { return Vec::new() };
    message.welcome_key_package_references().into_iter().map(|reference| encode(reference)).collect()
}

/// Joins a group with the private keys of a key package.
pub(crate) fn join(welcome: &[u8], secret: &[u8], reference: &str, key: &DeviceKey) -> Result<Joined> {
    let welcome = MlsMessage::from_bytes(welcome)?;
    let data = KeyPackageData::mls_decode(&mut &*secret)?;
    let desk = Desk::default();
    locked(&desk.packages).insert(decode(reference).ok_or(MlsError::Unfit)?, data);
    // Only the signer counts; whose package it is, the package says.
    let nobody = Credential::pending("-", "-", &key.public);
    let (mut group, _) = desk.client(Some((&nobody, key))).join_group(None, &welcome, None)?;
    let sender = group.member_at_index(0).and_then(|member| credential_of(&member.signing_identity));
    let sender = sender.filter(|_| group.current_epoch() == EPOCH).ok_or(MlsError::Unfit)?;
    group.write_to_storage()?;
    Ok(Joined { group: encode(group.group_id()), state: desk.take_state()?, sender })
}

/// Encrypts in a group that this device made.
pub(crate) fn seal(state: &[u8], group: &str, plaintext: &[u8]) -> Result<(Zeroizing<Vec<u8>>, Vec<u8>)> {
    let desk = Desk::with_state(state);
    let mut group = desk.client(None).load_group(&decode(group).ok_or(MlsError::Unfit)?)?;
    let message = group.encrypt_application_message(plaintext, Vec::new())?.to_bytes()?;
    group.write_to_storage()?;
    Ok((desk.take_state()?, message))
}

/// The group a message belongs to. Nothing if it is none of ours.
pub(crate) fn group_of(message: &[u8]) -> Option<String> {
    let message = MlsMessage::from_bytes(message).ok()?;
    let fits = message.wire_format() == WireFormat::PrivateMessage && message.epoch() == Some(EPOCH);
    message.group_id().filter(|_| fits).map(encode)
}

/// The next state of a group, and a text.
type Read = (Zeroizing<Vec<u8>>, Zeroizing<Vec<u8>>);

/// Decrypts a message. The key that opens it is gone from the new state.
pub(crate) fn open(state: &[u8], message: &[u8]) -> Result<Read> {
    let message = MlsMessage::from_bytes(message)?;
    let desk = Desk::with_state(state);
    let mut group = desk.client(None).load_group(message.group_id().ok_or(MlsError::Unfit)?)?;
    // Only who made the group speaks in it.
    let ReceivedMessage::ApplicationMessage(text) = group.process_incoming_message(message)? else {
        return Err(MlsError::Unfit);
    };
    if text.sender_index != 0 {
        return Err(MlsError::Unfit);
    }
    group.write_to_storage()?;
    Ok((desk.take_state()?, Zeroizing::new(text.data().to_vec())))
}

/// The private keys as the web client writes them, for the test vectors.
#[cfg(test)]
pub(crate) fn foreign_secret(bytes: &[u8]) -> (Zeroizing<Vec<u8>>, DeviceKey) {
    fn part(bytes: &mut &[u8]) -> Vec<u8> {
        mls_rs::mls_rs_codec::byte_vec::mls_decode(bytes).unwrap()
    }
    let rest = &mut &*bytes;
    let (init, leaf, signer) = (part(rest), part(rest), part(rest));
    let seed = &signer[signer.len() - 32..];
    let public = crate::suite::public_of(seed).unwrap();
    let data =
        KeyPackageData::new(rest.to_vec(), HpkeSecretKey::from(init), HpkeSecretKey::from(leaf), u64::MAX);
    let key = DeviceKey { public: encode(&public), secret: encode(seed) };
    (Zeroizing::new(data.mls_encode_to_vec().unwrap()), key)
}

#[cfg(not(test))]
const _: fn(HpkeSecretKey) = drop;
