//! The database as a whole: other keys, backups, and what gets out of it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use ferrix_storage::{ChatMessage, Form, Key, MessageKind, Query, Searched, StorageError, Store};
use zeroize::Zeroizing;

fn phrase(text: &str) -> Key {
    Key::Passphrase(Zeroizing::new(text.to_owned()))
}

fn message(id: i64, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        msgid: Some(format!("m{id}")),
        time: id * 1000,
        nick: "bob".into(),
        text: text.into(),
        ..ChatMessage::default()
    }
}

/// A database with one network, two conversations and keys.
fn filled(path: &Path, key: &Key) -> (Store, i64) {
    let mut store = Store::open(path, key).unwrap();
    let n = store.add_network(&serde_json::json!({ "host": "irc.example" }), "geheim").unwrap();
    store.save_buffer(n, "#a", "#A").unwrap();
    store.save_buffer(n, "bob", "Bob").unwrap();
    store.save_messages(n, [("#a", &message(1, "pineapple")), ("bob", &message(2, "a\nb"))]).unwrap();
    store.bookmark(1, None).unwrap();
    store.set_certificate(n, Some("PEM")).unwrap();
    store.set_secret("proxy", "pw").unwrap();
    let keys = store.keys(n, "alice");
    keys.write([("memory".to_owned(), Some(vec![1])), ("device".to_owned(), Some(vec![2]))]).unwrap();
    (store, n)
}

fn finds(store: &Store, network: i64, text: &str) -> usize {
    let networks = [Searched { id: network, name: "n".into(), nick: "me".into() }];
    store.search(&Query::parse(text), &networks, |_| true, 10).unwrap().len()
}

#[test]
fn the_key_can_be_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let raw = Key::Raw(Zeroizing::new([7; 32]));
    let (store, n) = filled(&path, &raw);
    store.safe().change_key(&phrase("a long passphrase")).unwrap();
    store.set_draft(n, "#a", "still works").unwrap();
    drop(store);
    assert!(matches!(Store::open(&path, &raw), Err(StorageError::WrongKey)));
    let store = Store::open(&path, &phrase("a long passphrase")).unwrap();
    assert_eq!(finds(&store, n, "pineapple"), 1);
    store.safe().change_key(&raw).unwrap();
    drop(store);
    assert_eq!(finds(&Store::open(&path, &raw).unwrap(), n, "pineapple"), 1);
}

#[test]
fn a_backup_has_everything_but_the_keys_of_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let (store, n) = filled(&dir.path().join("db"), &Key::Raw(Zeroizing::new([7; 32])));
    let path = dir.path().join("backup");
    // A second one replaces the first.
    for _ in 0..2 {
        store.safe().back_up(&path, "it's a \"phrase\"").unwrap();
    }
    assert!(!std::fs::read(&path).unwrap().starts_with(b"SQLite format"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(matches!(Store::open(&path, &phrase("wrong")), Err(StorageError::WrongKey)));
    assert!(matches!(Store::open(&path, &phrase("")), Err(StorageError::WrongKey)));
    let mut copy = Store::open(&path, &phrase("it's a \"phrase\"")).unwrap();
    let (_, _, password) = copy.networks::<serde_json::Value>().unwrap().remove(0);
    assert_eq!(password.as_str(), "geheim");
    assert_eq!(copy.certificate(n).unwrap().unwrap().as_str(), "PEM");
    assert_eq!(copy.secret("proxy").unwrap().unwrap().as_str(), "pw");
    assert!(copy.messages(n, "#a", None, 9).unwrap()[0].bookmark.is_some());
    let keys = copy.keys(n, "alice");
    assert!(keys.get("memory").unwrap().is_some() && keys.get("device").unwrap().is_none());
    assert!(store.keys(n, "alice").get("device").unwrap().is_some());
    // The index goes on working.
    copy.save_messages(n, [("#a", &message(3, "banana"))]).unwrap();
    assert_eq!((finds(&copy, n, "pineapple"), finds(&copy, n, "banana")), (1, 1));
    // The original is as before.
    store.set_draft(n, "#a", "still works").unwrap();
    assert_eq!(finds(&store, n, "banana"), 0);
}

#[test]
fn messages_are_written_for_others() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, n) = filled(&dir.path().join("db"), &phrase("x"));
    let action = ChatMessage { kind: MessageKind::Action, ..message(3, "waves") };
    store.save_messages(n, [("#a", &action)]).unwrap();
    let path = dir.path().join("out");
    let write = |form, only| {
        let count = store.safe().write_messages(&path, form, only).unwrap();
        (count, std::fs::read_to_string(&path).unwrap())
    };
    let (count, text) = write(Form::Text, None);
    assert_eq!(count, 3);
    assert_eq!(
        text,
        "#A (irc.example)\n\n1970-01-01T00:00:01.000Z <bob> pineapple\n1970-01-01T00:00:03.000Z * bob waves\n\
         \nBob (irc.example)\n\n1970-01-01T00:00:02.000Z <bob> a\n    b\n"
    );
    let (count, text) = write(Form::Json, Some((n, "bob")));
    assert_eq!(count, 1);
    let line: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!((&line["text"], &line["conversation"]), (&"a\nb".into(), &"Bob".into()));
    assert!(!text.contains("geheim"));
}

#[test]
fn forgotten_messages_leave_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, n) = filled(&dir.path().join("db"), &phrase("x"));
    store.forget_messages(Some((n, "bob"))).unwrap();
    assert_eq!(finds(&store, n, "pineapple"), 1);
    assert!(store.messages(n, "bob", None, 9).unwrap().is_empty());
    store.forget_messages(None).unwrap();
    assert_eq!(finds(&store, n, "pineapple"), 0);
    assert_eq!(store.buffers(n).unwrap().len(), 2);
    store.save_messages(n, [("#a", &message(9, "pineapple again"))]).unwrap();
    assert_eq!(finds(&store, n, "pineapple"), 1);
}
