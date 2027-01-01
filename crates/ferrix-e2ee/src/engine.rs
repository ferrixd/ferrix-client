//! The device of this person: its keys, its groups, and whom it trusts.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;

use aws_lc_rs::{digest, rand};
use futures_util::future::join_all;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::identity::{
    AccountKey, Credential, approval_code, approval_mac, code_matches, decode, encode, new_secret, read_code,
    read_published, safety_number, same,
};
use crate::mls::{self, DeviceKey, MlsError};
use crate::suite::SuiteError;
use crate::wire::{self, Content, Note, Pin, Place, Shared};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// A group to send in is replaced after this long.
const GROUP_AGE: i64 = DAY;
/// So are published keys.
const KEY_AGE: i64 = DAY;
/// How long the private part of a replaced key is kept, for handshakes that
/// are still on their way.
const KEY_GRACE: i64 = 2 * DAY;
/// Groups are kept this long for messages that are read late: the mailbox
/// of the server keeps handshakes for 30 days.
const READ_AGE: i64 = 45 * DAY;
const ONE_TIME_KEYS: usize = 20;
const FEW_KEYS: usize = 8;
/// The devices one message can be encrypted to.
const MAX_DEVICES: usize = 80;
/// Decrypted messages that are kept to recognise them.
const MAX_KEPT: usize = 20_000;
/// Wrong approvals before a new device shows another code.
const MAX_WRONG: u32 = 3;
/// A handshake that could not be asked for again is not tried sooner.
const ASK_AGAIN: i64 = 60_000;
/// Devices whose keys were of no use are not asked for theirs sooner.
const LEFT: i64 = 10 * 60_000;
/// Bundles that are fetched at the same time.
const PARALLEL: usize = 8;
const MAX_NAME: usize = 60;

/// A change of the store: the new value of a key, or none.
pub type Change = (String, Option<Vec<u8>>);

/// The store does not work right now. It may later.
#[derive(Debug, Clone, thiserror::Error)]
#[error("the keys cannot be stored: {0}")]
pub struct StoreError(pub String);

/// Keeps what belongs to one account on one server.
pub trait Store: Send {
    /// # Errors
    ///
    /// The store fails; so for the others.
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError>;
    /// Everything whose key starts with `prefix`.
    #[allow(clippy::missing_errors_doc)]
    fn list(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError>;
    /// Does all of this, or nothing.
    #[allow(clippy::missing_errors_doc)]
    fn write(&mut self, changes: Vec<Change>) -> Result<(), StoreError>;
}

/// What a device publishes for others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    pub identity_key: String,
    pub signed_prekey: String,
    pub signature: String,
    #[serde(default)]
    pub prekeys: Vec<String>,
}

/// A device in the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub device: String,
    pub key: String,
}

/// Something in the mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    pub id: String,
    /// The account that the server says sent it.
    pub sender: String,
    pub data: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mail {
    pub letters: Vec<Letter>,
    pub more: bool,
    /// How many keys for one use are left.
    pub prekeys: usize,
}

/// The server said no, or nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{text}")]
pub struct DirectoryError {
    pub code: String,
    pub text: String,
}

type Answer<T> = Result<T, DirectoryError>;

/// The key directory and the mailboxes of the server. Accounts are folded.
pub trait Directory: Send + Sync {
    fn devices(
        &self,
        accounts: &[String],
    ) -> impl Future<Output = Answer<HashMap<String, Vec<Listed>>>> + Send;
    fn fetch(&self, account: &str, device: &str) -> impl Future<Output = Answer<Option<Bundle>>> + Send;
    fn publish(&self, device: &str, bundle: &Bundle) -> impl Future<Output = Answer<()>> + Send;
    fn add_prekeys(&self, device: &str, keys: &[String]) -> impl Future<Output = Answer<()>> + Send;
    fn remove(&self, device: &str) -> impl Future<Output = Answer<()>> + Send;
    /// Puts a letter into the mailboxes `to` (`account/device`).
    fn send(&self, to: &[String], letter: &str) -> impl Future<Output = Answer<()>> + Send;
    fn mail(&self, device: &str) -> impl Future<Output = Answer<Mail>> + Send;
    fn acknowledge(&self, device: &str, ids: &[String]) -> impl Future<Output = Answer<()>> + Send;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Starting,
    /// Approved: it can read and write.
    Ready,
    /// Another device of the account has to approve it.
    Pending,
    /// Taken off the account on another device.
    Removed,
}

/// Why something cannot be encrypted.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this device cannot encrypt yet")]
    NotReady,
    #[error("the keys of {0} have changed")]
    Changed(String),
    #[error("{0} has no device that can read")]
    Nobody(String),
    #[error("there are too many devices")]
    TooMany,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    #[error("{0}")]
    Crypto(String),
}

impl From<MlsError> for Error {
    fn from(error: MlsError) -> Self {
        Self::Crypto(error.to_string())
    }
}

impl From<SuiteError> for Error {
    fn from(error: SuiteError) -> Self {
        Self::Crypto(error.to_string())
    }
}

type Result<T, E = Error> = std::result::Result<T, E>;

/// Whether the key of a sender is the one that is known for the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trust {
    /// The person compared it.
    Verified,
    /// It is the one from the first time.
    Known,
    Changed,
}

/// Why a message cannot be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locked {
    /// There is no key for it, or not yet.
    Unknown,
    /// Not from who sent it, or not for this conversation.
    Foreign,
    /// Seen before as another message.
    Replay,
    Broken,
}

/// A message that was decrypted, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    Content { content: Content, trust: Trust },
    Locked { why: Locked, group: Option<String> },
}

/// An encrypted message as it came.
#[derive(Debug, Clone)]
pub struct Sealed {
    pub value: String,
    /// The account that the server says sent it.
    pub account: Option<String>,
    pub msgid: Option<String>,
    pub time: i64,
    pub fits: Fits,
}

/// Where a message may have been written for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fits {
    Places(Vec<Place>),
    /// A direct conversation with this account, whoever it is with.
    DirectWith(String),
}

impl Fits {
    fn has(&self, to: &Place) -> bool {
        match self {
            Self::Places(places) => places.contains(to),
            Self::DirectWith(me) => matches!(to, Place::Direct(two) if two.contains(me)),
        }
    }
}

/// How an account stands to this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Verified,
    Known,
    /// Seen for the first time.
    New,
    /// Another key than before.
    Changed,
    /// It has no device that can read.
    None,
}

/// Somebody who can read a conversation, or cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reader {
    pub account: String,
    pub trust: Standing,
    pub devices: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceState {
    This,
    Approved,
    Pending,
    /// It has another key than the account.
    Foreign,
}

/// A device of this account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OwnDevice {
    pub device: String,
    pub name: String,
    pub state: DeviceState,
}

/// The number to compare with somebody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Safety {
    pub number: String,
    pub key: String,
    pub verified: bool,
    pub changed: bool,
}

/// What happened while something else was asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct News {
    /// Messages in these groups can be read now.
    pub joined: Vec<String>,
    /// Devices, keys or trust changed.
    pub changed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Me {
    device: String,
    sign: DeviceKey,
    key: Option<AccountKey>,
    cert: String,
    /// A part of the approval code, while pending.
    #[serde(default)]
    secret: Option<[u8; 5]>,
    #[serde(default)]
    wrong_codes: u32,
    #[serde(default)]
    published: bool,
    #[serde(default)]
    rotated: i64,
}

#[derive(Serialize, Deserialize)]
struct Sending {
    group: String,
    members: Vec<String>,
    count: u32,
    made: i64,
    /// Members that are not in it: their published keys could not be used
    /// when they were last asked for.
    #[serde(default)]
    left: Vec<String>,
    #[serde(default)]
    tried: i64,
}

#[derive(Serialize, Deserialize)]
struct GroupMeta {
    account: String,
    /// The account key that certified the device.
    key: String,
    made: i64,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct PackageMeta {
    made: i64,
    once: bool,
    retired: Option<i64>,
}

/// A message as it was decrypted, or sent, here.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// Nothing if it is not something this client understands.
    content: Option<Content>,
    account: String,
    key: String,
    id: Option<String>,
    time: i64,
}

/// A device that is to read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    account: String,
    device: String,
    key: String,
}

impl Wanted {
    fn name(&self) -> String {
        format!("{}/{}", self.account, self.device)
    }
}

struct Roster {
    members: Vec<Wanted>,
    readers: Vec<Reader>,
    pins: Vec<Change>,
}

enum Read {
    Nothing,
    Changed,
    Joined(String),
}

fn put<T: Serialize>(key: impl Into<String>, value: &T) -> Change {
    (key.into(), Some(serde_json::to_vec(value).unwrap_or_default()))
}

fn gone(key: impl Into<String>) -> Change {
    (key.into(), None)
}

fn hash(value: &str) -> String {
    encode(digest::digest(&digest::SHA256, value.as_bytes()).as_ref())
}

fn name_of(member: &mls::Member) -> String {
    format!("{}/{}", member.credential.account, member.credential.device)
}

fn short(name: &str) -> String {
    name.trim().chars().take(MAX_NAME).collect()
}

/// The encryption of one account on one server.
pub struct Engine<S, D> {
    account: String,
    label: String,
    store: S,
    directory: D,
    clock: fn() -> i64,
    status: Status,
    news: News,
    /// Until when these groups are not asked for again.
    renewed: HashMap<String, i64>,
    /// Accounts that published keys which were not looked at yet.
    fresh: HashSet<String>,
}

impl<S: Store, D: Directory> Engine<S, D> {
    /// `account` is folded, `label` is the first part of the name of a new
    /// device, and `clock` tells the milliseconds since 1970.
    pub fn new(account: String, label: &str, store: S, directory: D, clock: fn() -> i64) -> Self {
        Self {
            account,
            label: label.to_owned(),
            store,
            directory,
            clock,
            status: Status::Starting,
            news: News::default(),
            renewed: HashMap::new(),
            fresh: HashSet::new(),
        }
    }

    pub const fn status(&self) -> Status {
        self.status
    }

    pub fn take_news(&mut self) -> News {
        std::mem::take(&mut self.news)
    }

    fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, StoreError> {
        let Some(bytes) = self.store.get(key)? else { return Ok(None) };
        serde_json::from_slice(&bytes).map(Some).map_err(|error| StoreError(error.to_string()))
    }

    /// Everything under `prefix`, without that in the keys.
    fn list<T: DeserializeOwned>(&self, prefix: &str) -> Result<Vec<(String, T)>, StoreError> {
        let read = |(key, bytes): (String, Vec<u8>)| {
            let value = serde_json::from_slice(&bytes).ok()?;
            Some((key.get(prefix.len()..)?.to_owned(), value))
        };
        Ok(self.store.list(prefix)?.into_iter().filter_map(read).collect())
    }

    fn write(&mut self, changes: Vec<Change>) -> Result<(), StoreError> {
        if changes.is_empty() { Ok(()) } else { self.store.write(changes) }
    }

    fn me(&self) -> Result<Me> {
        self.get("me")?.ok_or(Error::NotReady)
    }

    // --- this device ---

    /// Finds out where this device stands, and publishes its keys.
    ///
    /// # Errors
    ///
    /// The server or the store fails; so for the methods below.
    pub async fn start(&mut self) -> Result<()> {
        let listed = self.listed_own().await?;
        let approved: Vec<&str> = listed
            .iter()
            .map(|d| read_published(&d.key))
            .filter(|(_, pending)| !pending)
            .map(|d| d.0)
            .collect();
        let mut me: Option<Me> = self.get("me")?;
        if let Some(key) = me.as_ref().and_then(|me| me.key.as_ref())
            && !approved.is_empty()
            && !approved.contains(&key.public.as_str())
        {
            // The account started over elsewhere.
            me = None;
        }
        let mut me = match me {
            Some(me) => me,
            None => {
                let key = if approved.is_empty() { Some(AccountKey::generate()?) } else { None };
                let me = self.new_device(key)?;
                let mut changes = vec![put("me", &me)];
                changes.extend(self.forget_groups()?);
                self.write(changes)?;
                me
            }
        };
        self.news.changed = true;
        let here = listed.iter().any(|d| d.device == me.device);
        // A server that lost everything is no reason to give up.
        if !here && me.published && !approved.is_empty() {
            self.status = Status::Removed;
            return Ok(());
        }
        if !here || !me.published {
            self.publish(&mut me).await?;
        }
        self.status = if me.key.is_some() { Status::Ready } else { Status::Pending };
        self.prune()?;
        self.receive().await
    }

    async fn listed_own(&mut self) -> Result<Vec<Listed>> {
        let mut lists = self.directory.devices(std::slice::from_ref(&self.account)).await?;
        Ok(lists.remove(&self.account).unwrap_or_default())
    }

    fn new_device(&self, key: Option<AccountKey>) -> Result<Me> {
        let sign = DeviceKey::generate()?;
        let mut id = [0; 6];
        rand::fill(&mut id).map_err(SuiteError::from)?;
        let device = format!("{}-{}", self.label, encode(&id));
        let cert = match &key {
            Some(key) => key.certify(&self.account, &device, &sign.public())?,
            None => "none".to_owned(),
        };
        let secret = if key.is_some() { None } else { Some(new_secret()?) };
        Ok(Me { device, sign, key, cert, secret, wrong_codes: 0, published: false, rotated: 0 })
    }

    fn credential(&self, me: &Me) -> Credential {
        match &me.key {
            Some(key) => Credential {
                account: self.account.clone(),
                device: me.device.clone(),
                key: key.public.clone(),
                cert: me.cert.clone(),
                pending: false,
            },
            None => Credential::pending(&self.account, &me.device, &me.sign.public),
        }
    }

    /// Publishes fresh keys in place of all there were.
    async fn publish(&mut self, me: &mut Me) -> Result<()> {
        let now = (self.clock)();
        let mut changes = Vec::new();
        for (key, meta) in self.list::<PackageMeta>("kpm/")? {
            if meta.retired.is_none() {
                changes.push(put(format!("kpm/{key}"), &PackageMeta { retired: Some(now), ..meta }));
            }
        }
        let (mut keys, fresh) = self.new_packages(me, ONE_TIME_KEYS + 1, false)?;
        changes.extend(fresh);
        self.write(changes)?;
        let bundle = Bundle {
            identity_key: self.credential(me).published(),
            signed_prekey: keys.remove(0),
            signature: if me.key.is_some() { me.cert.clone() } else { me.sign.public.clone() },
            prekeys: keys,
        };
        self.directory.publish(&me.device, &bundle).await?;
        me.published = true;
        me.rotated = now;
        Ok(self.write(vec![put("me", me)])?)
    }

    /// Key packages. The first one is for repeated use, unless `once`.
    fn new_packages(&self, me: &Me, count: usize, once: bool) -> Result<(Vec<String>, Vec<Change>)> {
        let (mut keys, mut changes) = (Vec::new(), Vec::new());
        let credential = self.credential(me);
        for index in 0..count {
            let package = mls::key_package(&credential, &me.sign)?;
            let meta = PackageMeta { made: (self.clock)(), once: once || index > 0, retired: None };
            changes.push((format!("kp/{}", package.reference), Some(package.secret.to_vec())));
            changes.push(put(format!("kpm/{}", package.reference), &meta));
            keys.push(encode(&package.public));
        }
        Ok((keys, changes))
    }

    /// Replaces old keys, and adds some for one use when few are left.
    async fn maintain(&mut self, left: usize) -> Result<()> {
        let mut me = self.me()?;
        if !me.published || (self.clock)() - me.rotated >= KEY_AGE {
            self.publish(&mut me).await?;
            if me.key.is_some() && self.status != Status::Ready {
                self.status = Status::Ready;
                self.news.changed = true;
            }
            self.prune()?;
        } else if left < FEW_KEYS {
            let (keys, changes) = self.new_packages(&me, ONE_TIME_KEYS - left, true)?;
            self.write(changes)?;
            self.directory.add_prekeys(&me.device, &keys).await?;
        }
        Ok(())
    }

    /// Looks after the keys of a device that stays connected.
    #[allow(clippy::missing_errors_doc)]
    pub async fn tend(&mut self) -> Result<()> {
        if matches!(self.status, Status::Ready | Status::Pending) { self.receive().await } else { Ok(()) }
    }

    fn prune(&mut self) -> Result<()> {
        let now = (self.clock)();
        if now - self.get::<i64>("pruned")?.unwrap_or(0) < DAY {
            return Ok(());
        }
        let mut changes = vec![put("pruned", &now)];
        for (key, meta) in self.list::<PackageMeta>("kpm/")? {
            if meta.retired.is_some_and(|at| now - at > KEY_GRACE) {
                changes.extend([gone(format!("kpm/{key}")), gone(format!("kp/{key}"))]);
            }
        }
        for (key, meta) in self.list::<GroupMeta>("g/")? {
            if now - meta.made > READ_AGE {
                changes.extend([gone(format!("g/{key}")), gone(format!("s/{key}"))]);
            }
        }
        let mut kept = self.list::<Kept>("m/")?;
        kept.sort_by_key(|(_, kept)| std::cmp::Reverse(kept.time));
        for (key, kept) in kept.into_iter().skip(MAX_KEPT) {
            changes.push(gone(format!("m/{key}")));
            changes.extend(kept.id.map(|id| gone(format!("i/{id}"))));
        }
        Ok(self.write(changes)?)
    }

    /// The groups that this device sends in end.
    fn forget_groups(&self) -> Result<Vec<Change>> {
        let groups = self.list::<Sending>("send/")?;
        Ok(groups
            .into_iter()
            .flat_map(|(key, sending)| [gone(format!("send/{key}")), gone(format!("s/{}", sending.group))])
            .collect())
    }

    /// The code that a pending device shows.
    #[allow(clippy::missing_errors_doc)]
    pub fn code(&self) -> Result<Option<String>> {
        let me: Option<Me> = self.get("me")?;
        Ok(me.and_then(|me| Some(approval_code(&me.sign.public, &me.secret?))))
    }

    /// The name of this device in the directory.
    pub fn device(&self) -> Option<String> {
        self.get::<Me>("me").ok().flatten().map(|me| me.device)
    }

    /// Starts over: a new key for the account, with this as its only device.
    /// Who knows the old key is warned.
    #[allow(clippy::missing_errors_doc)]
    pub async fn reset(&mut self) -> Result<()> {
        let mut me = self.new_device(Some(AccountKey::generate()?))?;
        let mut changes = vec![put("me", &me)];
        changes.extend(self.forget_groups()?);
        self.write(changes)?;
        self.publish(&mut me).await?;
        for listed in self.listed_own().await? {
            if listed.device != me.device {
                self.directory.remove(&listed.device).await?;
            }
        }
        self.status = Status::Ready;
        self.news.changed = true;
        Ok(())
    }

    /// Sets this device up again after it was removed elsewhere.
    #[allow(clippy::missing_errors_doc)]
    pub async fn rejoin(&mut self) -> Result<()> {
        let mut changes = vec![gone("me")];
        changes.extend(self.forget_groups()?);
        self.write(changes)?;
        self.start().await
    }

    // --- the devices of the account ---

    #[allow(clippy::missing_errors_doc)]
    pub async fn own_devices(&mut self) -> Result<Vec<OwnDevice>> {
        let me = self.me()?;
        let mut devices = Vec::new();
        for listed in self.listed_own().await? {
            let (key, pending) = read_published(&listed.key);
            let state = if listed.device == me.device {
                DeviceState::This
            } else if pending {
                DeviceState::Pending
            } else if me.key.as_ref().is_some_and(|own| own.public == key) {
                DeviceState::Approved
            } else {
                DeviceState::Foreign
            };
            let name = self.get(&format!("name/{}", listed.device))?.unwrap_or_else(|| listed.device.clone());
            devices.push(OwnDevice { device: listed.device, name, state });
        }
        Ok(devices)
    }

    /// Gives a new device the key of the account. False if `typed` is not its
    /// code.
    #[allow(clippy::missing_errors_doc)]
    pub async fn approve(&mut self, device: &str, typed: &str) -> Result<bool> {
        let me = self.me()?;
        let Some(key) = &me.key else { return Err(Error::NotReady) };
        let code = read_code(typed);
        let member = fetch_member(&self.directory, &self.account, device, None).await?;
        let Some(member) = member.filter(|m| m.credential.pending && code_matches(&code, &m.credential.key))
        else {
            return Ok(false);
        };
        let note = Note::Approve {
            key: key.secret.clone(),
            mac: approval_mac(&code, &key.public, &member.credential.key),
            sync: self.shared()?,
        };
        if self.direct(&me, vec![member], &note).await? {
            Ok(true)
        } else {
            Err(Error::Nobody(self.account.clone()))
        }
    }

    #[allow(clippy::missing_errors_doc)]
    pub async fn remove_device(&mut self, device: &str) -> Result<()> {
        self.directory.remove(device).await?;
        self.news.changed = true;
        Ok(())
    }

    /// Names a device. The other devices of the account learn it, the server
    /// does not.
    #[allow(clippy::missing_errors_doc)]
    pub async fn rename(&mut self, device: &str, name: &str) -> Result<()> {
        let (key, name) = (format!("name/{device}"), short(name));
        self.write(vec![if name.is_empty() { gone(key) } else { put(key, &name) }])?;
        self.news.changed = true;
        self.share().await
    }

    fn shared(&self) -> Result<Shared> {
        Ok(Shared {
            pins: self.list("pin/")?.into_iter().collect(),
            names: self.list("name/")?.into_iter().collect(),
            places: self.list("place/")?.into_iter().collect(),
        })
    }

    /// Tells the other devices of the account what this one knows.
    async fn share(&mut self) -> Result<()> {
        let me = self.me()?;
        if me.key.is_none() {
            return Ok(());
        }
        let members = self.roster(&me, &[]).await?.members;
        let found = self.packages(&members).await?;
        if !found.is_empty() {
            let note = Note::Sync { sync: self.shared()? };
            self.direct(&me, found, &note).await?;
        }
        Ok(())
    }

    fn merge(&self, sync: Shared) -> Result<Vec<Change>> {
        let mut changes = Vec::new();
        for (account, pin) in sync.pins {
            // What the person decided last counts. A key that was only seen
            // does not replace another one.
            let mine: Option<Pin> = self.get(&format!("pin/{account}"))?;
            if mine.is_none_or(|mine| pin.at > mine.at && (pin.verified || pin.key == mine.key)) {
                let at = pin.at.min((self.clock)());
                changes.push(put(format!("pin/{account}"), &Pin { at, ..pin }));
            }
        }
        for (device, name) in sync.names {
            changes.push(put(format!("name/{device}"), &short(&name)));
        }
        // Encryption is only ever turned on this way.
        for place in sync.places.into_iter().filter_map(|(place, on)| on.then_some(place)) {
            let key = format!("place/{place}");
            if self.get::<bool>(&key)?.is_none() {
                changes.push(put(key, &true));
            }
        }
        Ok(changes)
    }

    // --- letters between devices ---

    /// Sends a note to these devices, in a group that is used once. False if
    /// none of them can get it.
    async fn direct(&mut self, me: &Me, members: Vec<mls::Member>, note: &Note) -> Result<bool> {
        let made = mls::create_group(&self.credential(me), &me.sign, members)?;
        let Some(welcome) = made.welcome else { return Ok(false) };
        let (_, message) = mls::seal(&made.state, &made.group, &note.encode())?;
        let to: Vec<String> = made.admitted.iter().map(name_of).collect();
        self.directory.send(&to, &wire::encode_letter(&welcome, Some(&message))).await?;
        Ok(true)
    }

    /// Fetches what waits for this device.
    #[allow(clippy::missing_errors_doc)]
    pub async fn receive(&mut self) -> Result<()> {
        loop {
            let device = self.me()?.device;
            let mail = self.directory.mail(&device).await?;
            let (mut done, mut broken) = (Vec::new(), None);
            for letter in &mail.letters {
                match self.letter(letter) {
                    Ok(Read::Joined(group)) => self.news.joined.push(group),
                    Ok(Read::Changed) => self.news.changed = true,
                    Ok(Read::Nothing) => {}
                    // The server keeps it: the store may work again later.
                    Err(Error::Store(error)) => {
                        broken = Some(error);
                        break;
                    }
                    // One that cannot be read now cannot be later.
                    Err(error) => tracing::warn!("a handshake was not usable: {error}"),
                }
                done.push(letter.id.clone());
            }
            if !done.is_empty() {
                self.directory.acknowledge(&device, &done).await?;
            }
            if let Some(error) = broken {
                return Err(error.into());
            }
            if !mail.more || mail.letters.is_empty() {
                return self.maintain(mail.prekeys).await;
            }
        }
    }

    fn letter(&mut self, letter: &Letter) -> Result<Read> {
        let Some(read) = wire::decode_letter(&letter.data) else { return Ok(Read::Nothing) };
        let me = self.me()?;
        let mut found = None;
        for reference in mls::addressees(&read.welcome) {
            if let Some(secret) = self.store.get(&format!("kp/{reference}"))? {
                found = Some((reference, zeroize::Zeroizing::new(secret)));
                break;
            }
        }
        let Some((reference, secret)) = found else { return Ok(Read::Nothing) };
        let once = self.get::<PackageMeta>(&format!("kpm/{reference}"))?.is_some_and(|meta| meta.once);
        let used = if once {
            vec![gone(format!("kp/{reference}")), gone(format!("kpm/{reference}"))]
        } else {
            Vec::new()
        };
        let joined = match mls::join(&read.welcome, &secret, &reference, &me.sign) {
            Ok(joined) => joined,
            Err(error) => {
                self.write(used)?;
                return Err(error.into());
            }
        };
        let sender = &joined.sender;
        let known = format!("g/{}", joined.group);
        if sender.pending || sender.account != letter.sender || self.store.get(&known)?.is_some() {
            self.write(used)?;
            return Ok(Read::Nothing);
        }
        let meta =
            GroupMeta { account: sender.account.clone(), key: sender.key.clone(), made: (self.clock)() };
        let Some(message) = read.message else {
            let mut changes = used;
            changes.push((format!("s/{}", joined.group), Some(joined.state.to_vec())));
            changes.push(put(known, &meta));
            self.write(changes)?;
            return Ok(Read::Joined(joined.group));
        };
        // A key that is used once keeps the note from being read twice; with
        // the other one its group does.
        let finished = if once { used } else { vec![put(known, &meta)] };
        let changed = match mls::open(&joined.state, &message) {
            Ok((_, plain)) => match serde_json::from_slice::<Note>(&plain) {
                Ok(note) => self.note(me, sender, note)?,
                Err(_) => false,
            },
            Err(error) => {
                self.write(finished)?;
                return Err(error.into());
            }
        };
        self.write(finished)?;
        Ok(if changed { Read::Changed } else { Read::Nothing })
    }

    fn note(&mut self, me: Me, sender: &Credential, note: Note) -> Result<bool> {
        let own = sender.account == self.account;
        match note {
            Note::Approve { key, mac, sync } if own && me.key.is_none() => {
                self.approved(me, sender, &key, &mac, sync)
            }
            Note::Sync { sync } if own && me.key.as_ref().is_some_and(|key| key.public == sender.key) => {
                let changes = self.merge(sync)?;
                self.write(changes)?;
                Ok(true)
            }
            Note::Renew { group } => {
                let who = format!("{}/{}", sender.account, sender.device);
                let mut changes = Vec::new();
                for (key, sending) in self.list::<Sending>("send/")? {
                    if sending.group == group && sending.members.contains(&who) {
                        changes.extend([gone(format!("send/{key}")), gone(format!("s/{group}"))]);
                    }
                }
                self.write(changes)?;
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    /// Another device gave this one the key of the account. `maintain`, which
    /// comes next, publishes it, or else the next connection does.
    fn approved(
        &mut self,
        me: Me,
        sender: &Credential,
        secret: &str,
        mac: &str,
        sync: Shared,
    ) -> Result<bool> {
        let code = approval_code(&me.sign.public, &me.secret.unwrap_or_default());
        let key = AccountKey::from_secret(secret).filter(|key| {
            key.public == sender.key && same(mac, &approval_mac(&code, &key.public, &me.sign.public))
        });
        let Some(key) = key else {
            let wrong_codes = me.wrong_codes + 1;
            let me = if wrong_codes < MAX_WRONG {
                Me { wrong_codes, ..me }
            } else {
                Me { wrong_codes: 0, secret: Some(new_secret()?), ..me }
            };
            self.write(vec![put("me", &me)])?;
            return Ok(true);
        };
        let cert = key.certify(&self.account, &me.device, &me.sign.public())?;
        let me = Me { key: Some(key), cert, secret: None, wrong_codes: 0, published: false, ..me };
        // Together: a letter that is read again finds all of it done, or
        // nothing.
        let mut changes = self.merge(sync)?;
        changes.push(put("me", &me));
        self.write(changes)?;
        Ok(true)
    }

    // --- whom to encrypt to ---

    /// The devices of `accounts` and the others of this one that may read,
    /// and the accounts whose devices may not.
    async fn roster(&mut self, me: &Me, accounts: &[String]) -> Result<Roster> {
        let others: BTreeSet<&String> = accounts.iter().filter(|a| **a != self.account).collect();
        let mut wanted: Vec<String> = others.iter().map(|a| (*a).clone()).collect();
        wanted.push(self.account.clone());
        let lists = self.directory.devices(&wanted).await?;
        let empty = Vec::new();
        let mut roster = Roster { members: Vec::new(), readers: Vec::new(), pins: Vec::new() };
        for account in others {
            let approved: Vec<Wanted> = lists
                .get(account)
                .unwrap_or(&empty)
                .iter()
                .filter_map(|d| {
                    let (key, pending) = read_published(&d.key);
                    (!pending).then(|| Wanted {
                        account: account.clone(),
                        device: d.device.clone(),
                        key: key.to_owned(),
                    })
                })
                .collect();
            let pin_key = format!("pin/{account}");
            let pin: Option<Pin> = self.get(&pin_key)?;
            let trust = match (approved.first(), &pin) {
                (None, _) => Standing::None,
                // Any device with another key counts: a server that adds one
                // must not go unnoticed because the right ones are there, too.
                (Some(first), pin)
                    if {
                        let known = pin.as_ref().map_or(&first.key, |pin| &pin.key);
                        approved.iter().any(|d| d.key != *known)
                    } =>
                {
                    Standing::Changed
                }
                (Some(first), None) => {
                    let pin = Pin { key: first.key.clone(), verified: false, at: (self.clock)() };
                    roster.pins.push(put(pin_key, &pin));
                    Standing::New
                }
                (Some(_), Some(pin)) if pin.verified => Standing::Verified,
                (Some(_), Some(_)) => Standing::Known,
            };
            roster.readers.push(Reader { account: account.clone(), trust, devices: approved.len() });
            if !matches!(trust, Standing::None | Standing::Changed) {
                roster.members.extend(approved);
            }
        }
        let own_key = me.key.as_ref().map(|key| &key.public);
        for d in lists.get(&self.account).unwrap_or(&empty) {
            if d.device != me.device && Some(&d.key) == own_key {
                roster.members.push(Wanted {
                    account: self.account.clone(),
                    device: d.device.clone(),
                    key: d.key.clone(),
                });
            }
        }
        Ok(roster)
    }

    /// Who of `accounts` can read.
    #[allow(clippy::missing_errors_doc)]
    pub async fn readers(&mut self, accounts: &[String]) -> Result<Vec<Reader>> {
        let me = self.me()?;
        Ok(self.roster(&me, accounts).await?.readers)
    }

    /// Whether `account` has devices at all.
    #[allow(clippy::missing_errors_doc)]
    pub async fn has_devices(&mut self, account: &str) -> Result<bool> {
        let lists = self.directory.devices(&[account.to_owned()]).await?;
        Ok(lists.get(account).is_some_and(|devices| !devices.is_empty()))
    }

    /// The number to compare with `account`. Nothing if it has no key, or
    /// several.
    #[allow(clippy::missing_errors_doc)]
    pub async fn safety(&mut self, account: &str) -> Result<Option<Safety>> {
        let me = self.me()?;
        let lists = self.directory.devices(&[account.to_owned()]).await?;
        let keys: BTreeSet<&str> = lists
            .get(account)
            .into_iter()
            .flatten()
            .map(|d| read_published(&d.key))
            .filter_map(|(key, pending)| (!pending).then_some(key))
            .collect();
        let pin = self.pinned(account)?;
        let (Some(own), Some(key), 1) = (&me.key, keys.first(), keys.len()) else { return Ok(None) };
        let changed = pin.as_ref().is_some_and(|pin| pin.key != *key);
        Ok(safety_number((&self.account, &own.public), (account, key)).map(|number| Safety {
            number,
            key: (*key).to_owned(),
            verified: !changed && pin.is_some_and(|pin| pin.verified),
            changed,
        }))
    }

    /// The person accepts a key of `account`, compared (`verified`) or not.
    #[allow(clippy::missing_errors_doc)]
    pub async fn trust(&mut self, account: &str, key: &str, verified: bool) -> Result<()> {
        let pin = Pin { key: key.to_owned(), verified, at: (self.clock)() };
        self.write(vec![put(format!("pin/{account}"), &pin)])?;
        self.news.changed = true;
        self.share().await
    }

    /// The key that is known for `account`.
    #[allow(clippy::missing_errors_doc)]
    pub fn pinned(&self, account: &str) -> Result<Option<Pin>> {
        Ok(self.get(&format!("pin/{account}"))?)
    }

    /// The key packages of these devices, as far as they are genuine.
    async fn packages(&mut self, devices: &[Wanted]) -> Result<Vec<mls::Member>> {
        let mut found = Vec::new();
        for some in devices.chunks(PARALLEL) {
            let directory = &self.directory;
            let all = some.iter().map(|d| fetch_member(directory, &d.account, &d.device, Some(&d.key)));
            for member in join_all(all).await {
                found.extend(member?);
            }
        }
        Ok(found)
    }

    // --- conversations ---

    /// The encrypted conversations, as [`Place::key`] names them.
    #[allow(clippy::missing_errors_doc)]
    pub fn places(&self) -> Result<Vec<String>> {
        Ok(self.list::<bool>("place/")?.into_iter().filter_map(|(key, on)| on.then_some(key)).collect())
    }

    /// The person, or a message, turned the encryption of a place on or off.
    #[allow(clippy::missing_errors_doc)]
    pub async fn set_encrypts(&mut self, place: &Place, on: bool) -> Result<()> {
        let key = format!("place/{}", place.key());
        if self.get(&key)? == Some(on) {
            return Ok(());
        }
        self.write(vec![put(key, &on)])?;
        if on { self.share().await } else { Ok(()) }
    }

    /// Encrypts something for the devices of `accounts`. In a direct
    /// conversation (`strict`), somebody whose key changed or who has none is
    /// a reason not to send. In a channel they are left out.
    #[allow(clippy::missing_errors_doc)]
    pub async fn seal(&mut self, content: Content, accounts: &[String], strict: bool) -> Result<String> {
        let me = self.me()?;
        let Some(key) = me.key.as_ref().filter(|_| self.status == Status::Ready) else {
            return Err(Error::NotReady);
        };
        let roster = self.roster(&me, accounts).await?;
        if strict {
            for reader in roster.readers {
                match reader.trust {
                    Standing::Changed => return Err(Error::Changed(reader.account)),
                    Standing::None => return Err(Error::Nobody(reader.account)),
                    _ => {}
                }
            }
        }
        if roster.members.len() > MAX_DEVICES {
            return Err(Error::TooMany);
        }
        self.write(roster.pins)?;
        let mut sending = self.sending_group(&me, &content.to, &roster.members, strict).await?;
        let state_key = format!("s/{}", sending.group);
        let state = self.store.get(&state_key)?.ok_or_else(|| Error::Crypto("the group is gone".into()))?;
        let (state, message) = mls::seal(&zeroize::Zeroizing::new(state), &sending.group, &content.encode())?;
        let value =
            wire::tag_value(&message).ok_or_else(|| Error::Crypto("the message is too long".into()))?;
        sending.count += 1;
        let place = format!("send/{}", content.to.key());
        let kept = Kept {
            content: Some(content),
            account: self.account.clone(),
            key: key.public.clone(),
            id: None,
            time: (self.clock)(),
        };
        // Before anything is sent: a key must never be used twice.
        self.write(vec![
            (state_key, Some(state.to_vec())),
            put(place, &sending),
            put(format!("m/{}", hash(&value)), &kept),
        ])?;
        Ok(value)
    }

    /// The server says that `account` published keys.
    pub fn published(&mut self, account: &str) {
        self.fresh.insert(account.to_owned());
    }

    /// Whether one of those who were left out can be let in now.
    async fn late_member(&mut self, key: &str, current: &mut Sending, members: &[Wanted]) -> Result<bool> {
        let left: Vec<Wanted> =
            members.iter().filter(|m| current.left.contains(&m.name())).cloned().collect();
        let now = (self.clock)();
        let soon = now - current.tried < LEFT && !left.iter().any(|m| self.fresh.contains(&m.account));
        if left.is_empty() || soon {
            return Ok(false);
        }
        for member in &left {
            self.fresh.remove(&member.account);
        }
        // No answer is no reason to send nothing to the others.
        if self.packages(&left).await.is_ok_and(|found| !found.is_empty()) {
            return Ok(true);
        }
        current.tried = now;
        self.write(vec![put(key, current)])?;
        Ok(false)
    }

    /// The group to send in: the one there is, or a new one.
    async fn sending_group(
        &mut self,
        me: &Me,
        place: &Place,
        members: &[Wanted],
        strict: bool,
    ) -> Result<Sending> {
        let key = format!("send/{}", place.key());
        let mut wanted: Vec<String> = members.iter().map(Wanted::name).collect();
        wanted.sort();
        let now = (self.clock)();
        let mut current: Option<Sending> = self.get(&key)?;
        if let Some(sending) = &mut current
            && sending.members == wanted
            && sending.count < mls::MAX_MESSAGES
            && now - sending.made < GROUP_AGE
            && !self.late_member(&key, sending, members).await?
            && let Some(sending) = current.take()
        {
            return Ok(sending);
        }
        for member in members {
            self.fresh.remove(&member.account);
        }
        let packages = self.packages(members).await?;
        let made = mls::create_group(&self.credential(me), &me.sign, packages)?;
        let admitted: BTreeMap<String, &str> =
            made.admitted.iter().map(|m| (name_of(m), m.credential.account.as_str())).collect();
        let reached = |account: &str| admitted.values().any(|a| *a == account);
        if strict
            && let Some(lost) = members.iter().find(|m| m.account != self.account && !reached(&m.account))
        {
            return Err(Error::Nobody(lost.account.clone()));
        }
        let sending = Sending {
            group: made.group,
            left: wanted.iter().filter(|name| !admitted.contains_key(*name)).cloned().collect(),
            members: wanted,
            count: 0,
            made: now,
            tried: now,
        };
        // The handshake first: a message nobody has the keys for is lost.
        if let Some(welcome) = made.welcome {
            let to: Vec<String> = admitted.into_keys().collect();
            self.directory.send(&to, &wire::encode_letter(&welcome, None)).await?;
        }
        let mut changes =
            vec![put(key, &sending), (format!("s/{}", sending.group), Some(made.state.to_vec()))];
        changes.extend(current.map(|old| gone(format!("s/{}", old.group))));
        self.write(changes)?;
        Ok(sending)
    }

    /// Decrypts a message, or finds it among those that were decrypted before.
    #[allow(clippy::missing_errors_doc)]
    pub fn open(&mut self, sealed: &Sealed) -> Result<Opened> {
        let key = format!("m/{}", hash(&sealed.value));
        let locked = |why| Ok(Opened::Locked { why, group: None });
        let belongs = |kept: &Kept| {
            kept.content.as_ref().is_some_and(|content| sealed.fits.has(&content.to))
                && sealed.account.as_ref() == Some(&kept.account)
        };
        let kept = match self.get::<Kept>(&key)? {
            None => {
                let message = wire::from_tag_value(&sealed.value);
                let Some((message, group)) = message.and_then(|m| mls::group_of(&m).map(|g| (m, g))) else {
                    return locked(Locked::Broken);
                };
                let state_key = format!("s/{group}");
                let meta: Option<GroupMeta> = self.get(&format!("g/{group}"))?;
                let (Some(state), Some(meta)) = (self.store.get(&state_key)?, meta) else {
                    return Ok(Opened::Locked { why: Locked::Unknown, group: Some(group) });
                };
                let Ok((state, plain)) = mls::open(&zeroize::Zeroizing::new(state), &message) else {
                    return locked(Locked::Broken);
                };
                let mut kept = Kept {
                    content: Content::decode(&plain),
                    account: meta.account,
                    key: meta.key,
                    id: None,
                    time: sealed.time,
                };
                kept.id = sealed.msgid.clone().filter(|_| belongs(&kept));
                // Together: the key is gone once the text is kept.
                let mut changes = vec![put(&key, &kept), (state_key, Some(state.to_vec()))];
                changes.extend(kept.id.as_ref().map(|id| put(format!("i/{id}"), &key)));
                self.write(changes)?;
                kept
            }
            Some(kept) if kept.id.is_some() && sealed.msgid.is_some() && kept.id != sealed.msgid => {
                return locked(Locked::Replay);
            }
            // The id of a message is its own once it stands where it belongs:
            // shown elsewhere before, it can still be read there.
            Some(mut kept) if kept.id.is_none() && sealed.msgid.is_some() && belongs(&kept) => {
                kept.id.clone_from(&sealed.msgid);
                kept.time = sealed.time;
                let mut changes = vec![put(&key, &kept)];
                changes.extend(kept.id.as_ref().map(|id| put(format!("i/{id}"), &key)));
                self.write(changes)?;
                kept
            }
            Some(kept) => kept,
        };
        if kept.content.is_some() && !belongs(&kept) {
            return locked(Locked::Foreign);
        }
        let trust = self.trust_of(&kept)?;
        match kept.content {
            Some(content) => Ok(Opened::Content { content, trust }),
            None => locked(Locked::Broken),
        }
    }

    /// The first key that was seen for an account counts, until the person
    /// says otherwise.
    fn trust_of(&mut self, kept: &Kept) -> Result<Trust> {
        if kept.account == self.account {
            let own = self.me()?.key.is_some_and(|key| key.public == kept.key);
            return Ok(if own { Trust::Verified } else { Trust::Changed });
        }
        match self.pinned(&kept.account)? {
            None => {
                let pin = Pin { key: kept.key.clone(), verified: false, at: (self.clock)() };
                self.write(vec![put(format!("pin/{}", kept.account), &pin)])?;
                Ok(Trust::Known)
            }
            Some(pin) if pin.key != kept.key => Ok(Trust::Changed),
            Some(pin) => Ok(if pin.verified { Trust::Verified } else { Trust::Known }),
        }
    }

    /// Asks the devices of `account` to start a group anew, because this one
    /// has no keys for it. Once for each group, or again after a while if
    /// nobody was reached.
    #[allow(clippy::missing_errors_doc)]
    pub async fn ask_again(&mut self, account: &str, group: &str) -> Result<()> {
        let now = (self.clock)();
        if self.status != Status::Ready || self.renewed.get(group).is_some_and(|until| *until > now) {
            return Ok(());
        }
        self.renewed.insert(group.to_owned(), now + ASK_AGAIN);
        let me = self.me()?;
        let mut members = self.roster(&me, &[account.to_owned()]).await?.members;
        members.retain(|m| m.account == account);
        let theirs = self.packages(&members).await?;
        let note = Note::Renew { group: group.to_owned() };
        if !theirs.is_empty() && self.direct(&me, theirs, &note).await? {
            self.renewed.insert(group.to_owned(), i64::MAX);
        }
        Ok(())
    }

    /// A message was deleted: here, too.
    #[allow(clippy::missing_errors_doc)]
    pub fn forget(&mut self, msgid: &str) -> Result<()> {
        let index = format!("i/{msgid}");
        if let Some(key) = self.get::<String>(&index)? {
            self.write(vec![gone(key), gone(index)])?;
        }
        Ok(())
    }

    /// Forgets the messages from before this time.
    #[allow(clippy::missing_errors_doc)]
    pub fn forget_before(&mut self, time: i64) -> Result<()> {
        let mut changes = Vec::new();
        for (key, kept) in self.list::<Kept>("m/")? {
            if kept.time < time {
                changes.push(gone(format!("m/{key}")));
                changes.extend(kept.id.map(|id| gone(format!("i/{id}"))));
            }
        }
        Ok(self.write(changes)?)
    }
}

/// The first key package of a device that is genuine.
async fn fetch_member<D: Directory>(
    directory: &D,
    account: &str,
    device: &str,
    key: Option<&str>,
) -> Result<Option<mls::Member>> {
    let Some(bundle) = directory.fetch(account, device).await? else { return Ok(None) };
    Ok(bundle.prekeys.iter().chain([&bundle.signed_prekey]).find_map(|text| {
        mls::read_package(&decode(text)?).filter(|member| {
            let it = &member.credential;
            it.account == account && it.device == device && key.is_none_or(|key| !it.pending && it.key == key)
        })
    }))
}
