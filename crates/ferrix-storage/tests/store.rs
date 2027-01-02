#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use ferrix_storage::{
    Arrangement, Bookmark, ChatMessage, Delivery, Hit, Ignored, Key, Query, Seal, Sealed, Searched, Shelved,
    StorageError, Store,
};
use zeroize::Zeroizing;

fn message(id: i64, time: i64, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        msgid: Some(format!("m{id}")),
        time,
        nick: "Anna".into(),
        text: text.into(),
        ..Default::default()
    }
}

fn store() -> (Store, i64) {
    let store = Store::in_memory().unwrap();
    let network = store.add_network(&"config", "pw").unwrap();
    store.save_buffer(network, "#a", "#A").unwrap();
    (store, network)
}

fn search(store: &Store, query: &str) -> Vec<Hit> {
    let networks: Vec<Searched> = store
        .networks::<String>()
        .unwrap()
        .into_iter()
        .map(|(id, name, _)| Searched { id, name, nick: "me_".into() })
        .collect();
    store.search(&Query::parse(query), &networks, |_| true, 50).unwrap()
}

fn texts(store: &Store, query: &str) -> Vec<String> {
    search(store, query).into_iter().map(|hit| hit.message.text).collect()
}

#[test]
fn the_file_is_encrypted_and_needs_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ferrix.db");
    let key = Key::Raw(Zeroizing::new([7; 32]));
    {
        let mut store = Store::open(&path, &key).unwrap();
        let network = store.add_network(&"cfg", "correct horse").unwrap();
        store.save_messages(network, [("#a", &message(1, 1, "findmeplease"))]).unwrap();
    }
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for needle in [&b"SQLite format"[..], b"findmeplease", b"correct horse", b"networks"] {
            assert!(!bytes.windows(needle.len()).any(|w| w == needle));
        }
    }
    let wrong = Key::Raw(Zeroizing::new([8; 32]));
    assert!(matches!(Store::open(&path, &wrong), Err(StorageError::WrongKey)));
    let store = Store::open(&path, &key).unwrap();
    assert_eq!(store.networks::<String>().unwrap()[0].2.as_str(), "correct horse");
    assert_eq!(store.next_id().unwrap(), 2);
}

#[test]
fn a_passphrase_works_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ferrix.db");
    let key = |text: &str| Key::Passphrase(Zeroizing::new(text.into()));
    drop(Store::open(&path, &key("it's \"quoted\"")).unwrap());
    assert!(matches!(Store::open(&path, &key("other")), Err(StorageError::WrongKey)));
    Store::open(&path, &key("it's \"quoted\"")).unwrap();
}

#[test]
fn pages_have_no_gaps_and_no_doubles() {
    let (mut store, n) = store();
    // Several messages share a time, also across the border of a page.
    let all: Vec<_> = (1..=10).map(|i| message(i, i / 4, &format!("t{i}"))).collect();
    store.save_messages(n, all.iter().map(|m| ("#a", m))).unwrap();
    store.save_messages(n, [("#a", &ChatMessage { id: 99, ..all[0].clone() })]).unwrap();
    let mut seen = Vec::new();
    let mut before = None;
    loop {
        let page = store.messages(n, "#a", before, 3).unwrap();
        let Some(first) = page.first() else { break };
        before = Some((first.time, first.id));
        seen.splice(0..0, page.iter().map(|m| m.id));
    }
    assert_eq!(seen, (1..=10).collect::<Vec<_>>());
}

#[test]
fn search_understands_operators() {
    let (mut store, n) = store();
    let day = 86_400_000;
    let jonas = ChatMessage { nick: "Jonas".into(), ..message(2, 3 * day, "Der Build: https://x.y/build") };
    let bold = message(3, 5 * day, "ganz \x0304\x02Größe\x0f!");
    store
        .save_messages(n, [("#a", &message(1, day, "neuer Build")), ("#dev", &jonas), ("#a", &bold)])
        .unwrap();
    assert_eq!(texts(&store, "buil").len(), 2);
    assert_eq!(texts(&store, "build from:jonas"), [jonas.text.as_str()]);
    assert_eq!(texts(&store, "in:#DEV").len(), 1);
    assert_eq!(texts(&store, "has:link").len(), 1);
    assert_eq!(texts(&store, "after:1970-01-03 before:1970-01-06").len(), 1);
    // Color codes do not hide a word, and accents do not matter.
    assert_eq!(texts(&store, "grosse grösse große").len(), 0);
    assert_eq!(texts(&store, "große"), [bold.text.as_str()]);
    for odd in ["\"", "*", "a\" OR \"b", "NEAR(", "q:y", ""] {
        assert!(texts(&store, odd).is_empty(), "{odd}");
    }
}

#[test]
fn deleted_messages_are_not_found() {
    let (mut store, n) = store();
    store
        .save_messages(n, [("#a", &message(1, 1, "secret one")), ("#a", &message(2, 9, "secret two"))])
        .unwrap();
    store.react(n, "#a", "m1", "👍", "Max", true).unwrap();
    store.redact(n, "#a", "m1").unwrap();
    assert_eq!(texts(&store, "secret"), ["secret two"]);
    assert_eq!(store.prune(10).unwrap(), 1);
    assert!(texts(&store, "secret").is_empty());
    store.save_messages(n, [("#a", &message(3, 1, "secret"))]).unwrap();
    store.remove_network(n).unwrap();
    assert!(texts(&store, "secret").is_empty());
    assert!(store.buffers(n).unwrap().is_empty());
}

#[test]
fn reactions_drafts_and_read_positions() {
    let (mut store, n) = store();
    store.save_messages(n, [("#a", &message(1, 10, "x")), ("#a", &message(2, 20, "y"))]).unwrap();
    store.react(n, "#a", "m1", "👍", "Max", true).unwrap();
    store.react(n, "#a", "m1", "👍", "Eva", true).unwrap();
    store.react(n, "#a", "m1", "👍", "Max", false).unwrap();
    assert_eq!(store.messages(n, "#a", None, 9).unwrap()[0].reactions[0].nicks, ["Eva"]);
    store.set_read(n, "#a", 10).unwrap();
    store.set_read(n, "#a", 5).unwrap();
    store.set_draft(n, "#a", "halb fert").unwrap();
    let (_, saved) = &store.buffers(n).unwrap()[0];
    assert_eq!((saved.read, saved.draft.as_str()), (10, "halb fert"));
}

#[test]
fn renaming_joins_what_both_names_have() {
    let (mut store, n) = store();
    let one = message(1, 1, "one");
    store
        .save_messages(
            n,
            [("#a", &one), ("#b", &ChatMessage { id: 5, ..one.clone() }), ("#a", &message(2, 2, "two"))],
        )
        .unwrap();
    store.rename_buffer(n, "#a", "#b", "#B").unwrap();
    assert_eq!(store.messages(n, "#b", None, 9).unwrap().len(), 2);
    assert!(store.messages(n, "#a", None, 9).unwrap().is_empty());
    assert_eq!(store.buffers(n).unwrap()[0].1.name, "#B");
}

#[test]
fn sts_ends() {
    let (store, _) = store();
    store.set_sts("IRC.example", 6697, 100).unwrap();
    assert_eq!(store.sts("irc.EXAMPLE", 99).unwrap(), Some(6697));
    assert_eq!(store.sts("irc.example", 100).unwrap(), None);
}

#[test]
fn a_database_of_version_1_is_brought_up_to_date() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let key = Key::Raw(Zeroizing::new([7; 32]));
    let mut store = Store::open(&path, &key).unwrap();
    let network = store.add_network(&"x", "").unwrap();
    store.save_buffer(network, "#a", "#a").unwrap();
    drop(store);
    // Back to what version 1 had.
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "key", format!("x'{}'", "07".repeat(32))).unwrap();
    db.execute_batch(
        "ALTER TABLE buffers DROP COLUMN every; DROP TABLE media; DROP TABLE passkeys; DROP INDEX messages_newest; DROP TABLE secrets; ALTER TABLE networks DROP COLUMN certificate;
         DROP TABLE outbox; DROP TABLE bookmarks; ALTER TABLE buffers DROP COLUMN favorite;
         ALTER TABLE buffers DROP COLUMN folder; ALTER TABLE buffers DROP COLUMN archived;
         ALTER TABLE buffers DROP COLUMN muted; DROP TRIGGER messages_changed; DROP TABLE keys; ALTER TABLE messages DROP COLUMN sealed;
         ALTER TABLE messages DROP COLUMN seal; ALTER TABLE buffers DROP COLUMN channel_key; ALTER TABLE messages DROP COLUMN voice; DROP TABLE ignored; PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(db);
    store = Store::open(&path, &key).unwrap();
    store.set_channel_key(network, "#a", Some("k")).unwrap();
    assert_eq!(store.buffers(network).unwrap()[0].1.channel_key.as_deref(), Some("k"));
    let people = vec![Ignored { nick: "eve".into(), account: Some("eve".into()) }];
    store.set_ignored(network, &people).unwrap();
    assert_eq!(store.ignored(network).unwrap(), people);
}

#[test]
fn encrypted_messages_are_read_later() {
    let mut store = Store::in_memory().unwrap();
    let id = store.add_network(&"n", "").unwrap();
    let locked = ChatMessage {
        id: 1,
        msgid: Some("a".into()),
        sealed: Some(Arc::new(Sealed { seal: Seal::Unknown, value: "1:xx".into() })),
        ..ChatMessage::default()
    };
    store.save_messages(id, [("#c", &locked)]).unwrap();
    assert_eq!(store.messages(id, "#c", None, 9).unwrap(), std::slice::from_ref(&locked));
    let open = ChatMessage {
        text: "secret".into(),
        sealed: Some(Arc::new(Sealed { seal: Seal::Known, value: String::new() })),
        ..locked
    };
    store.unseal(id, "#c", &open).unwrap();
    assert_eq!(store.messages(id, "#c", None, 9).unwrap(), [open]);
    assert_eq!(search(&store, "secr").len(), 1);
    store.redact(id, "#c", "a").unwrap();
    assert!(search(&store, "secr").is_empty());
}

#[test]
fn keys_belong_to_an_account() {
    let mut store = Store::in_memory().unwrap();
    let id = store.add_network(&"n", "").unwrap();
    let (anna, bob) = (store.keys(id, "anna"), store.keys(id, "bob"));
    anna.write([("g/1".into(), Some(vec![1])), ("g/2".into(), Some(vec![2])), ("h".into(), Some(vec![3]))])
        .unwrap();
    anna.write([("g/1".into(), None)]).unwrap();
    assert_eq!(anna.list("g/").unwrap(), [("g/2".to_owned(), vec![2])]);
    assert_eq!((anna.get("h").unwrap(), bob.get("h").unwrap()), (Some(vec![3]), None));
    assert_eq!(store.key_of_all(id, "h").unwrap(), [("anna".to_owned(), vec![3])]);
    store.remove_network(id).unwrap();
    assert_eq!(anna.get("h").unwrap(), None);
}

#[test]
fn all_operators_find_what_they_say() {
    let (mut store, n) = store();
    let other = store.add_network(&"Other net", "").unwrap();
    let plain = message(1, 1, "hallo me_, schau");
    let inside = message(2, 2, "some_ und me_too");
    let file = message(3, 3, "https://x.y/a.png");
    store.save_messages(n, [("#a", &plain), ("#a", &inside), ("#a", &file)]).unwrap();
    store.save_messages(other, [("#a", &message(4, 4, "hallo dort"))]).unwrap();
    store.react(n, "#a", "m2", "x", "Max", true).unwrap();
    assert!(store.bookmark(3, None).unwrap());
    assert_eq!(texts(&store, "is:mention"), [plain.text.as_str()]);
    assert_eq!(texts(&store, "is:mention nichts"), [""; 0]);
    assert_eq!(texts(&store, "has:reaction"), [inside.text.as_str()]);
    assert_eq!(texts(&store, "is:bookmarked has:image"), [file.text.as_str()]);
    assert_eq!(texts(&store, "hallo server:\"other net\""), ["hallo dort"]);
    assert_eq!(texts(&store, "hallo server:CONF"), [plain.text.as_str()]);
    assert!(texts(&store, "hallo server:nowhere").is_empty());
    assert_eq!(texts(&store, "hallo").len(), 2);
    let none = store.search(&Query::parse("has:image"), &[], |_| false, 50).unwrap();
    assert!(none.is_empty());
}

#[test]
fn bookmarks_outlast_other_messages_but_not_a_deletion() {
    let (mut store, n) = store();
    store
        .save_messages(
            n,
            [("#a", &message(1, 1, "a")), ("#a", &message(2, 2, "b")), ("#a", &message(3, 3, "c"))],
        )
        .unwrap();
    assert!(store.bookmark(1, Some(50)).unwrap());
    assert!(store.bookmark(2, Some(40)).unwrap());
    assert!(!store.bookmark(77, None).unwrap(), "there is no such message");
    assert_eq!(store.prune(10).unwrap(), 1);
    assert_eq!(store.next_reminder().unwrap(), Some(40));
    assert!(store.due_reminders(39).unwrap().is_empty());
    let due = store.due_reminders(60).unwrap();
    assert_eq!(due.iter().map(|hit| hit.message.id).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(store.next_reminder().unwrap(), None);
    assert_eq!(store.messages(n, "#a", None, 9).unwrap()[0].bookmark, Some(Bookmark { remind: None }));
    store.redact(n, "#a", "m1").unwrap();
    store.remove_bookmark(2).unwrap();
    assert!(texts(&store, "is:bookmarked").is_empty());
}

#[test]
fn what_was_not_sent_is_still_there_later() {
    let (mut store, n) = store();
    let own = |id, delivery| ChatMessage { own: true, msgid: None, delivery, ..message(id, id, "x") };
    let all = [
        own(5, Delivery::Queued),
        own(6, Delivery::Sending),
        own(7, Delivery::Failed("no".into())),
        own(8, Delivery::Unsealed { code: "changed", who: "bob".into() }),
        own(9, Delivery::Confirmed),
    ];
    store.set_outbox(n, "#a", &all).unwrap();
    assert_eq!(store.next_id().unwrap(), 9, "no message may get an id that is taken");
    store.rename_buffer(n, "#a", "#b", "#b").unwrap();
    let states: Vec<Delivery> = store.outbox(n, "#b").unwrap().into_iter().map(|m| m.delivery).collect();
    assert_eq!(states[..2], [Delivery::Queued, Delivery::Unknown], "it may have arrived");
    assert_eq!(states[2..], [all[2].delivery.clone(), all[3].delivery.clone()]);
    store.set_outbox(n, "#b", []).unwrap();
    assert!(store.outbox(n, "#b").unwrap().is_empty());
}

#[test]
fn the_arrangement_moves_with_the_name() {
    let (mut store, n) = store();
    let place = Arrangement {
        favorite: true,
        folder: "Arbeit".into(),
        archived: false,
        muted: i64::MAX,
        every: true,
    };
    store.arrange(n, "#a", &place).unwrap();
    store.rename_buffer(n, "#a", "#b", "#B").unwrap();
    assert_eq!(store.buffers(n).unwrap()[0].1.place, place);
}

#[test]
fn a_frequent_word_finds_the_newest_first() {
    let (mut store, network) = store();
    // More than what is looked through first. The ids run against the times,
    // like when older messages are loaded later.
    let many: Vec<ChatMessage> = (1..=5000).map(|id| message(id, 10_000 - id, "coffee again")).collect();
    store.save_messages(network, many.iter().map(|message| ("#a", message))).unwrap();
    let old: Vec<ChatMessage> = (5001..=5010).map(|id| message(id, id - 5000, "coffee beans")).collect();
    store.save_messages(network, old.iter().map(|message| ("#a", message))).unwrap();
    let found = search(&store, "coffee");
    assert_eq!(found.len(), 50);
    assert!(found.iter().map(|hit| hit.message.time).eq((9950..10_000).rev()));
    // What is further back is found as well.
    assert_eq!(search(&store, "coffee from:anna before:1970-01-02").len(), 50);
    let (networks, query) = ([], Query::parse("coffee"));
    let beans = store.search(&query, &networks, |message| message.text.contains("beans"), 50).unwrap();
    assert!(beans.iter().map(|hit| hit.message.time).eq((1..=10).rev()));
}

#[test]
fn the_shelf_has_an_end() {
    let store = Store::in_memory().unwrap();
    let file = |name: &str| Shelved { file: name.into(), sealed: "k".into(), size: 10 };
    for (link, time) in [("a", 1), ("b", 2), ("c", 3)] {
        assert_eq!(store.shelve(link, &file(link), time).unwrap(), None);
    }
    // What is used stays.
    assert_eq!(store.shelved("a", 4).unwrap(), Some(file("a")));
    assert_eq!(store.shelved("x", 4).unwrap(), None);
    assert_eq!(store.clear_shelf(20).unwrap(), ["b"]);
    assert_eq!(store.shelve("a", &file("a2"), 5).unwrap().as_deref(), Some("a"));
    assert_eq!(store.shelf().unwrap(), (vec!["a2".into(), "c".into()], 20));
    assert_eq!(store.clear_shelf(-1).unwrap().len(), 2);
    assert!(store.path().is_none());
}
