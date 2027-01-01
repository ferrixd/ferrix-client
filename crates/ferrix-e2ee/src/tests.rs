#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use crate::*;

static LATER: AtomicI64 = AtomicI64::new(0);

fn now() -> i64 {
    1_800_000_000_000 + LATER.load(Ordering::Relaxed)
}

#[derive(Default)]
struct Memory(BTreeMap<String, Vec<u8>>);

impl Store for Memory {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.0.get(key).cloned())
    }

    fn list(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
        Ok(self
            .0
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }

    fn write(&mut self, changes: Vec<Change>) -> Result<(), StoreError> {
        for (key, value) in changes {
            match value {
                Some(value) => self.0.insert(key, value),
                None => self.0.remove(&key),
            };
        }
        Ok(())
    }
}

#[derive(Default)]
struct Server {
    devices: BTreeMap<String, BTreeMap<String, Bundle>>,
    mail: BTreeMap<String, Vec<Letter>>,
    letters: usize,
}

/// The directory as one account sees it.
#[derive(Clone)]
struct Login(String, Arc<Mutex<Server>>);

impl Directory for Login {
    async fn devices(&self, accounts: &[String]) -> Result<HashMap<String, Vec<Listed>>, DirectoryError> {
        let server = self.1.lock().unwrap();
        let list = |account: &String| {
            let devices = server.devices.get(account).into_iter().flatten();
            devices
                .map(|(device, b)| Listed { device: device.clone(), key: b.identity_key.clone() })
                .collect()
        };
        Ok(accounts.iter().map(|account| (account.clone(), list(account))).collect())
    }

    async fn fetch(&self, account: &str, device: &str) -> Result<Option<Bundle>, DirectoryError> {
        let mut server = self.1.lock().unwrap();
        let Some(all) = server.devices.get_mut(account).and_then(|d| d.get_mut(device)) else {
            return Ok(None);
        };
        let once = (!all.prekeys.is_empty()).then(|| all.prekeys.remove(0));
        Ok(Some(Bundle { prekeys: once.into_iter().collect(), ..all.clone() }))
    }

    async fn publish(&self, device: &str, bundle: &Bundle) -> Result<(), DirectoryError> {
        let mut server = self.1.lock().unwrap();
        server.devices.entry(self.0.clone()).or_default().insert(device.to_owned(), bundle.clone());
        Ok(())
    }

    async fn add_prekeys(&self, device: &str, keys: &[String]) -> Result<(), DirectoryError> {
        let mut server = self.1.lock().unwrap();
        let bundle = server.devices.get_mut(&self.0).and_then(|d| d.get_mut(device)).unwrap();
        bundle.prekeys.extend_from_slice(keys);
        Ok(())
    }

    async fn remove(&self, device: &str) -> Result<(), DirectoryError> {
        self.1.lock().unwrap().devices.get_mut(&self.0).unwrap().remove(device);
        Ok(())
    }

    async fn send(&self, to: &[String], letter: &str) -> Result<(), DirectoryError> {
        let mut server = self.1.lock().unwrap();
        for name in to {
            server.letters += 1;
            let id = server.letters.to_string();
            let letter = Letter { id, sender: self.0.clone(), data: letter.to_owned() };
            server.mail.entry(name.clone()).or_default().push(letter);
        }
        Ok(())
    }

    async fn mail(&self, device: &str) -> Result<Mail, DirectoryError> {
        let server = self.1.lock().unwrap();
        let letters = server.mail.get(&format!("{}/{device}", self.0)).cloned().unwrap_or_default();
        let prekeys = server.devices[&self.0].get(device).map_or(0, |b| b.prekeys.len());
        Ok(Mail { letters, more: false, prekeys })
    }

    async fn acknowledge(&self, device: &str, ids: &[String]) -> Result<(), DirectoryError> {
        let mut server = self.1.lock().unwrap();
        server.mail.get_mut(&format!("{}/{device}", self.0)).unwrap().retain(|l| !ids.contains(&l.id));
        Ok(())
    }
}

type Device = Engine<Memory, Login>;

async fn device(account: &str, server: &Arc<Mutex<Server>>) -> Device {
    let login = Login(account.to_owned(), Arc::clone(server));
    let mut device = Engine::new(account.to_owned(), "test", Memory::default(), login, now);
    device.start().await.unwrap();
    device
}

fn said(text: &str) -> Content {
    Content { text: Some(text.to_owned()), ..Content::new(Place::direct("bob", "alice")) }
}

fn came(value: &str, from: &str, msgid: &str) -> Sealed {
    Sealed {
        value: value.to_owned(),
        account: Some(from.to_owned()),
        msgid: Some(msgid.to_owned()),
        time: now(),
        fits: Fits::Places(vec![Place::direct("alice", "bob")]),
    }
}

fn why(opened: Opened) -> Locked {
    match opened {
        Opened::Locked { why, .. } => why,
        Opened::Content { content, .. } => panic!("could be read: {content:?}"),
    }
}

fn read(opened: Opened) -> (String, Trust) {
    match opened {
        Opened::Content { content, trust } => (content.text.unwrap(), trust),
        Opened::Locked { why, .. } => panic!("locked: {why:?}"),
    }
}

const BOB: &[String] = &[];

fn to(account: &str) -> Vec<String> {
    vec![account.to_owned()]
}

#[tokio::test]
async fn two_people_write_to_each_other() {
    let server = Arc::default();
    let (mut alice, mut bob) = (device("alice", &server).await, device("bob", &server).await);
    assert_eq!((alice.status(), bob.status()), (Status::Ready, Status::Ready));
    let value = alice.seal(said("Hello"), &to("bob"), true).await.unwrap();
    let sealed = came(&value, "alice", "1");
    // The handshake is in the mailbox.
    assert_eq!(why(bob.open(&sealed).unwrap()), Locked::Unknown);
    bob.receive().await.unwrap();
    assert_eq!(bob.take_news().joined.len(), 1);
    assert_eq!(read(bob.open(&sealed).unwrap()), ("Hello".into(), Trust::Known));
    // Again from the history, as another message, and in another place.
    assert_eq!(read(bob.open(&sealed).unwrap()).0, "Hello");
    assert_eq!(why(bob.open(&came(&value, "alice", "2")).unwrap()), Locked::Replay);
    let elsewhere = Sealed { fits: Fits::Places(vec![Place::Channel("#c".into())]), ..sealed.clone() };
    assert_eq!(why(bob.open(&elsewhere).unwrap()), Locked::Foreign);
    assert_eq!(why(bob.open(&came(&value, "mallory", "1")).unwrap()), Locked::Foreign);
    // The echo of an own message.
    assert_eq!(read(alice.open(&sealed).unwrap()), ("Hello".into(), Trust::Verified));
    // Out of order, in the same group.
    let mut values = Vec::new();
    for n in 0..5 {
        values.push(alice.seal(said(&n.to_string()), &to("bob"), true).await.unwrap());
    }
    for n in [4, 0, 3, 1, 2] {
        let opened = bob.open(&came(&values[n], "alice", &format!("m{n}"))).unwrap();
        assert_eq!(read(opened).0, n.to_string());
    }
    assert_eq!(server.lock().unwrap().letters, 1);
    // A deleted message is gone for good.
    bob.forget("1").unwrap();
    assert_eq!(why(bob.open(&sealed).unwrap()), Locked::Broken);
}

#[tokio::test]
async fn a_new_device_is_approved_with_its_code() {
    let server = Arc::default();
    let (mut first, mut bob) = (device("alice", &server).await, device("bob", &server).await);
    let mut second = device("alice", &server).await;
    assert_eq!(second.status(), Status::Pending);
    assert!(matches!(second.seal(said("x"), &to("bob"), true).await, Err(Error::NotReady)));
    bob.seal(said("x"), &to("alice"), true).await.unwrap();
    bob.trust("alice", &bob.pinned("alice").unwrap().unwrap().key, true).await.unwrap();

    let (name, code) = (second.device().unwrap(), second.code().unwrap().unwrap());
    assert!(!first.approve(&name, "ABCD").await.unwrap());
    // The right fingerprint with another secret gives no key away that counts.
    let wrong = format!("{}AAAA AAAA", &code[..20]);
    assert!(first.approve(&name, &wrong).await.unwrap());
    second.receive().await.unwrap();
    assert_eq!(second.status(), Status::Pending);
    first.rename(&name, "Laptop").await.unwrap();
    assert!(first.approve(&name, &code.to_lowercase()).await.unwrap());
    second.receive().await.unwrap();
    assert_eq!(second.status(), Status::Ready);
    let devices = second.own_devices().await.unwrap();
    assert!(devices.iter().any(|d| d.state == DeviceState::This && d.name == "Laptop"));
    assert!(devices.iter().any(|d| d.state == DeviceState::Approved));

    // Bob writes to both, without a word about the new device.
    let value = bob.seal(said("Hi"), &to("alice"), true).await.unwrap();
    for device in [&mut first, &mut second] {
        device.receive().await.unwrap();
        assert_eq!(read(device.open(&came(&value, "bob", "1")).unwrap()).0, "Hi");
    }
    // And Alice sees on one what she wrote on the other.
    let value = second.seal(said("Yo"), &to("bob"), true).await.unwrap();
    first.receive().await.unwrap();
    assert_eq!(read(first.open(&came(&value, "alice", "2")).unwrap()), ("Yo".into(), Trust::Verified));

    first.remove_device(&name).await.unwrap();
    second.start().await.unwrap();
    assert_eq!(second.status(), Status::Removed);
    second.rejoin().await.unwrap();
    assert_eq!(second.status(), Status::Pending);
}

#[tokio::test]
async fn a_changed_key_stops_a_direct_message() {
    let server = Arc::default();
    let (mut alice, mut bob) = (device("alice", &server).await, device("bob", &server).await);
    alice.seal(said("1"), &to("bob"), true).await.unwrap();
    let number = alice.safety("bob").await.unwrap().unwrap();
    assert!(!number.changed && !number.verified);
    assert_eq!(number.number, bob.safety("alice").await.unwrap().unwrap().number);
    bob.reset().await.unwrap();
    assert!(
        matches!(alice.seal(said("2"), &to("bob"), true).await, Err(Error::Changed(who)) if who == "bob")
    );
    // In a channel the others still get it.
    let value = alice.seal(said("3"), &to("bob"), false).await.unwrap();
    bob.receive().await.unwrap();
    assert_eq!(why(bob.open(&came(&value, "alice", "3")).unwrap()), Locked::Unknown);
    let now = alice.safety("bob").await.unwrap().unwrap();
    assert!(now.changed);
    alice.trust("bob", &now.key, true).await.unwrap();
    assert_eq!(alice.readers(&to("bob")).await.unwrap()[0].trust, Standing::Verified);
    alice.seal(said("4"), &to("bob"), true).await.unwrap();
    assert!(matches!(alice.seal(said("5"), &to("carol"), true).await, Err(Error::Nobody(_))));
    assert!(alice.readers(BOB).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_lost_handshake_is_asked_for_again() {
    let server: Arc<Mutex<Server>> = Arc::default();
    let (mut alice, mut bob) = (device("alice", &server).await, device("bob", &server).await);
    alice.seal(said("1"), &to("bob"), true).await.unwrap();
    server.lock().unwrap().mail.clear();
    server.lock().unwrap().mail.insert(format!("bob/{}", bob.device().unwrap()), Vec::new());
    let value = alice.seal(said("2"), &to("bob"), true).await.unwrap();
    bob.receive().await.unwrap();
    let Opened::Locked { why: Locked::Unknown, group: Some(group) } =
        bob.open(&came(&value, "alice", "2")).unwrap()
    else {
        panic!("the group is known")
    };
    bob.ask_again("alice", &group).await.unwrap();
    alice.receive().await.unwrap();
    let value = alice.seal(said("3"), &to("bob"), true).await.unwrap();
    bob.receive().await.unwrap();
    assert_eq!(read(bob.open(&came(&value, "alice", "3")).unwrap()).0, "3");
}

#[tokio::test]
async fn a_bad_key_package_keeps_only_its_device_out() {
    let server: Arc<Mutex<Server>> = Arc::default();
    let (mut alice, mut bob) = (device("alice", &server).await, device("bob", &server).await);
    let _carol = device("carol", &server).await;
    for bundle in server.lock().unwrap().devices.get_mut("carol").unwrap().values_mut() {
        bundle.prekeys.clear();
        // A byte of its signature.
        let end = bundle.signed_prekey.len() - 10;
        let other = if bundle.signed_prekey.as_bytes()[end] == b'A' { "B" } else { "A" };
        bundle.signed_prekey.replace_range(end..=end, other);
    }
    let content = Content { text: Some("All".into()), ..Content::new(Place::Channel("#c".into())) };
    let value = alice.seal(content, &["bob".into(), "carol".into()], false).await.unwrap();
    bob.receive().await.unwrap();
    let sealed =
        Sealed { fits: Fits::Places(vec![Place::Channel("#c".into())]), ..came(&value, "alice", "1") };
    assert_eq!(read(bob.open(&sealed).unwrap()).0, "All");
}

#[test]
fn long_texts_are_cut_where_words_end() {
    let text = "word ".repeat(1000);
    let pieces = cut_text(&text);
    assert!(pieces.len() == 3 && pieces.concat() == text && pieces[0].ends_with(' '));
    assert_eq!(cut_text(&"\"".repeat(2300)).len(), 2);
    assert_eq!(cut_text(""), [""]);
}
