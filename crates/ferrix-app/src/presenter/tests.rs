use ferrix_core::calls::View;
use ferrix_core::{
    Answer, Arrangement, BanKind, BufferKind, Delivery, EventKind, Phase, Question, Seal, StaffAnswer,
};

use super::*;
use crate::rows::apply;

/// A screen that remembers what it shows.
#[derive(Default)]
struct Fake {
    lists: HashMap<List, Vec<Row>>,
    parts: HashMap<Part, String>,
    events: Vec<String>,
    steps: Vec<Step>,
    /// What the phone was asked for.
    asked: std::cell::RefCell<Vec<(String, Value)>>,
}

impl Screen for Fake {
    fn list(&mut self, list: List, steps: Vec<Step>) {
        let rows = self.lists.entry(list).or_default();
        for step in steps {
            apply(rows, step.clone());
            self.steps.push(step);
        }
    }
    fn part(&mut self, part: Part, json: String) {
        self.parts.insert(part, json);
    }
    fn pictures(&self) -> studio::Show {
        Box::new(|_, _| {})
    }
    fn system(&self, what: &str, with: &Value) -> Option<String> {
        self.asked.borrow_mut().push((what.to_owned(), with.clone()));
        Some("yes".to_owned())
    }
    fn camera(&self) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
    fn event(&mut self, json: String) {
        self.events.push(json);
    }
}

impl Presenter<Fake> {
    fn rows(&self, list: List) -> Vec<Value> {
        let rows = self.screen.lists.get(&list).map_or(&[][..], Vec::as_slice);
        rows.iter().map(|row| serde_json::from_str(&row.json).unwrap()).collect()
    }

    fn part(&self, part: Part) -> Value {
        serde_json::from_str(&self.screen.parts[&part]).unwrap()
    }

    fn show_texts(&mut self, messages: &[ChatMessage]) {
        self.update(Update::Messages {
            buffer: id("#a"),
            messages: messages.iter().cloned().map(Arc::new).collect(),
            complete: false,
        });
    }
}

fn id(key: &str) -> BufferId {
    BufferId { network: 1, key: key.into() }
}

fn view(key: &str, unread: usize) -> BufferView {
    let kind = match key {
        "" => BufferKind::Server,
        _ if key.starts_with('#') => BufferKind::Channel,
        _ => BufferKind::Direct,
    };
    BufferView {
        id: id(key),
        name: key.into(),
        kind,
        topic: String::new(),
        joined: true,
        unread,
        mentions: 0,
        online: None,
        away: false,
        secrecy: ferrix_core::Secrecy::default(),
        place: Arrangement::default(),
        muted: false,
        last: None,
    }
}

fn text(number: i64, nick: &str, text: &str) -> ChatMessage {
    ChatMessage {
        id: number,
        msgid: Some(format!("m{number}")),
        time: number * 1000,
        nick: nick.into(),
        text: text.into(),
        ..ChatMessage::default()
    }
}

/// An open channel `#a` with so many unread messages.
fn presenter(unread: usize) -> Presenter<Fake> {
    let paths = Paths { settings: PathBuf::new(), data: PathBuf::new(), downloads: PathBuf::new() };
    let mut presenter = Presenter::new(Fake::default(), paths);
    presenter.update(Update::Networks(vec![NetworkView {
        id: 1,
        name: "Test".into(),
        config: ferrix_core::NetworkConfig::default(),
        phase: Phase::Online,
        nick: "me".into(),
        account: None,
        tls: None,
        problem: None,
        caps: vec!["message-tags".into()],
        away: None,
        files: None,
        icon: None,
        keys: ferrix_core::Standing::default(),
        staff: false,
        passwordless: false,
        commands: Vec::new(),
        certificate: None,
        proxied: false,
        push_key: None,
        pushed: false,
    }]));
    presenter.update(Update::Buffers(vec![view("", 0), view("#a", unread), view("#b", 0), view("bob", 1)]));
    presenter.update(Update::Opened { buffer: id("#a"), draft: "half a".into() });
    presenter
}

#[test]
fn messages_of_one_person_are_grouped() {
    let mut p = presenter(0);
    let mut answer = text(5, "bob", "<b>no</b> html");
    answer.reply_to = Some("m1".into());
    p.show_texts(&[
        text(1, "bob", "a"),
        text(2, "bob", "b"),
        text(3, "me", "c"),
        text(400, "me", "d"),
        answer,
    ]);
    let rows = p.rows(List::Messages);
    let starts: Vec<bool> = rows.iter().map(|row| row["starts"].as_bool().unwrap()).collect();
    assert_eq!(starts, [true, false, true, true, true]);
    assert_eq!(rows[4]["reply"]["nick"], "bob");
    assert_eq!(rows[4]["reply"]["text"], "a");
    assert_eq!(rows[4]["html"], "&lt;b&gt;no&lt;/b&gt; html");
}

#[test]
fn a_new_message_is_one_step() {
    let mut p = presenter(0);
    let first = [text(1, "bob", "a"), text(2, "bob", "b")];
    p.show_texts(&first);
    p.screen.steps.clear();
    let mut more = first.to_vec();
    more.push(text(3, "eve", "hi me!"));
    p.show_texts(&more);
    assert!(matches!(&p.screen.steps[..], [Step::Insert { at: 2, rows }] if rows.len() == 1));
    assert_eq!(p.rows(List::Messages)[2]["mentions"], true);

    p.screen.steps.clear();
    more[1].delivery = Delivery::Failed("no".into());
    p.show_texts(&more);
    assert!(matches!(&p.screen.steps[..], [Step::Change { at: 1, .. }]));
}

#[test]
fn the_first_unread_message_keeps_its_mark() {
    let mut p = presenter(2);
    let mut messages = vec![text(1, "bob", "a"), text(2, "bob", "b"), text(3, "bob", "c")];
    p.show_texts(&messages);
    messages.push(text(4, "bob", "d"));
    p.show_texts(&messages);
    let marks: Vec<bool> =
        p.rows(List::Messages).iter().map(|row| row["firstUnread"].as_bool().unwrap()).collect();
    assert_eq!(marks, [false, true, false, false]);
}

#[test]
fn what_is_encrypted_is_marked() {
    let mut p = presenter(0);
    let mut closed = text(1, "bob", "");
    closed.sealed = Some(Arc::new(ferrix_core::Sealed { seal: Seal::Unknown, value: "x".into() }));
    let mut unsent = text(2, "me", "secret");
    unsent.delivery = Delivery::Unsealed { code: "changed", who: "bob".into() };
    p.show_texts(&[closed, unsent, text(3, "bob", "open")]);
    let rows = p.rows(List::Messages);
    assert_eq!((&rows[0]["seal"], &rows[2]["seal"]), (&json!("unknown"), &Value::Null));
    assert_eq!((&rows[1]["state"], &rows[1]["code"]), (&json!("unsealed"), &json!("changed")));
    assert_eq!((&rows[1]["reason"], &rows[1]["source"]), (&json!("bob"), &json!("secret")));
}

#[test]
fn joins_are_shown_only_when_wanted() {
    let mut p = presenter(0);
    let mut join = text(1, "bob", "");
    join.kind = MessageKind::Event(EventKind::Join);
    let mut topic = text(2, "bob", "new");
    topic.kind = MessageKind::Event(EventKind::Topic);
    p.show_texts(&[join, topic]);
    assert_eq!(p.rows(List::Messages).len(), 1);
    p.now.interface.show_join_part = true;
    p.show_messages();
    assert_eq!(p.rows(List::Messages).len(), 2);
}

#[test]
fn what_can_be_done_depends_on_the_server() {
    let p = presenter(0);
    let current = p.part(Part::Current);
    assert_eq!((&current["name"], &current["canReact"]), (&json!("#a"), &json!(true)));
    assert_eq!(current["canRedact"], false);
    assert_eq!(current["network"]["security"], "none");
    assert!(p.screen.events[0].contains("half a"));
    assert_eq!(list(&p), ["", "+channels", "#a", "#b", "+direct", "bob"]);
}

#[test]
fn answers_for_operators_say_what_they_are() {
    let event = StaffAnswer::Event { topic: "ban".into(), text: "x".into(), at: 5 };
    let value = render::answer(1, &Answer::Staff(event)).unwrap();
    let expected = json!({
        "what": "answer", "network": 1, "answer": "staff", "about": "event", "topic": "ban", "text": "x", "at": 5,
    });
    assert_eq!(value, expected);
    let bans = StaffAnswer::Bans { kind: BanKind::Kline, bans: None };
    let value = render::answer(1, &Answer::Staff(bans)).unwrap();
    assert_eq!((value["about"].as_str(), value["kind"].as_str()), (Some("bans"), Some("kline")));
    assert!(value["bans"].is_null());
    // What the interface asks for.
    let question = json!({
        "ask": "staff", "staff": "ban", "kind": "dline", "mask": "192.0.2.1", "reason": "", "minutes": null, "force": false,
    });
    assert!(serde_json::from_value::<Question>(question).is_ok());
    for change in [
        json!({ "change": "password", "new": "x" }),
        json!({ "change": "remove-certificate", "fingerprint": "x" }),
    ] {
        let question = json!({ "ask": "staff", "staff": "change-account", "name": "eva", "change": change });
        assert!(serde_json::from_value::<Question>(question).is_ok());
    }
}

#[test]
fn nothing_stays_when_the_last_network_is_removed() {
    let mut p = presenter(0);
    p.show_texts(&[text(1, "bob", "a")]);
    p.update(Update::Networks(vec![]));
    p.update(Update::Buffers(vec![]));
    assert!(p.rows(List::Messages).is_empty());
    assert_eq!(p.part(Part::Current)["id"], "");
}

fn calls() -> View {
    use ferrix_core::calls::{Active, ChannelCall, Mode, Participant, Ringing, Status};
    let active = Active {
        id: "c1".into(),
        peer: "#A".into(),
        group: true,
        mode: Mode::Mesh,
        status: Status::Connected,
        rings: false,
        video: true,
        since: 5,
        encrypted: true,
        code: Some("12345".into()),
    };
    let ringing = |id: &str, from: &str, channel: Option<&str>| Ringing {
        id: id.into(),
        from: from.into(),
        channel: channel.map(Into::into),
        video: false,
    };
    View {
        available: true,
        active: Some(active),
        ringing: vec![
            ringing("r1", "bob", None),
            ringing("r2", "eve", Some("#b")),
            ringing("r3", "eve", None),
        ],
        participants: vec![Participant { sid: "s1".into(), nick: "bob".into(), ..Participant::default() }],
        channels: vec![ChannelCall {
            id: "c2".into(),
            channel: "#B".into(),
            video: false,
            count: 2,
            by: "eve".into(),
        }],
        ..View::default()
    }
}

#[test]
fn calls_know_their_conversations() {
    let mut p = presenter(0);
    p.update(Update::Calls(vec![(1, calls())]));
    let shown = p.part(Part::Calls);
    assert_eq!(shown["active"]["buffer"], "1/#a");
    assert_eq!(shown["active"]["code"], "12345");
    assert_eq!(shown["active"]["participants"][0]["speaking"], false);
    // Nobody may moderate without a rank in the channel.
    assert_eq!(shown["active"]["moderator"], false);
    assert_eq!(shown["ringing"][0]["buffer"], "1/bob");
    assert_eq!(shown["ringing"][1]["buffer"], "1/#b");
    assert_eq!(shown["ringing"][2]["buffer"], Value::Null);
    assert_eq!(shown["networks"]["1"]["channels"][0]["buffer"], "1/#b");

    p.studio_event(studio::Event::Speaking(["s1".to_owned()].into()));
    assert_eq!(p.part(Part::Calls)["active"]["participants"][0]["speaking"], true);

    p.update(Update::Calls(vec![(1, View { available: true, ..View::default() })]));
    assert_eq!(p.part(Part::Calls)["active"], Value::Null);
    p.update(Update::Calls(vec![(1, View::default())]));
    assert_eq!(p.part(Part::Calls)["networks"], serde_json::json!({}));
}

#[test]
fn a_shared_screen_is_forgotten_with_its_call() {
    let mut p = presenter(0);
    let mut view = calls();
    p.update(Update::Calls(vec![(1, view.clone())]));
    p.call(1, crate::request::Call::Screen { surface: Some("x".into()), sound: true });
    p.call(1, crate::request::Call::Hush { sid: "s1".into(), on: true });
    assert!(p.calls.shares());
    view.active = None;
    p.update(Update::Calls(vec![(1, view)]));
    assert!(!p.calls.shares());
}

/// The names in the list of conversations, and the parts of it: those with a
/// `+` are open.
fn list(p: &Presenter<Fake>) -> Vec<String> {
    let rows = p.rows(List::Conversations).into_iter();
    rows.map(|row| match row["key"].as_str() {
        Some(key) => format!("{}{key}", if row["closed"] == true { '-' } else { '+' }),
        None => row["name"].as_str().unwrap().to_owned(),
    })
    .collect()
}

#[test]
fn the_list_shows_the_newest_message() {
    let mut p = presenter(0);
    let last = |p: &Presenter<Fake>| -> serde_json::Value {
        p.rows(List::Conversations).iter().find(|row| row["name"] == "#a").unwrap()["last"].clone()
    };
    assert_eq!(last(&p), json!(null));
    let show = |p: &mut Presenter<Fake>, words: &str| {
        let message = Some(Arc::new(text(7, "eve", words)));
        p.update(Update::Buffers(vec![BufferView { last: message, ..view("#a", 1) }]));
    };
    show(&mut p, "**hello**\nthere");
    assert_eq!((&last(&p)["nick"], &last(&p)["text"]), (&json!("eve"), &json!("hello there")));
    assert_eq!(last(&p)["time"], 7000);
    // The address of a picture says nothing, unless there are words with it.
    show(&mut p, "https://example.org/cat.png");
    assert_eq!((&last(&p)["text"], &last(&p)["file"]), (&json!(""), &json!("image")));
    show(&mut p, "look: https://example.org/cat.png");
    assert_eq!(last(&p)["file"], json!(null));
}

#[test]
fn the_list_is_as_the_person_wants_it() {
    let mut p = presenter(3);
    let place = |key: &str, unread, place: Arrangement| BufferView { place, ..view(key, unread) };
    let folder = |name: &str| Arrangement { folder: name.into(), ..Arrangement::default() };
    let muted = BufferView { muted: true, mentions: 4, ..view("bob", 7) };
    p.update(Update::Buffers(vec![
        view("", 0),
        view("#a", 3),
        place("#b", 0, folder("Work")),
        place("#c", 1, folder("games")),
        place("#d", 2, Arrangement { archived: true, favorite: true, ..Arrangement::default() }),
        muted,
        place("eve", 0, Arrangement { favorite: true, ..folder("Work") }),
    ]));
    let all = ["", "+favorites", "eve", "+folder:games", "#c", "+folder:Work", "#b"];
    assert_eq!(list(&p)[..7], all);
    assert_eq!(list(&p)[7..], ["+channels", "#a", "+direct", "bob", "-archive"]);
    // What is silent does not count.
    assert_eq!(
        (&p.part(Part::Overview)["unread"], &p.part(Part::Overview)["mentions"]),
        (&json!(6), &json!(0))
    );
    p.request(Request::Turn { group: "folder:Work".into() });
    p.request(Request::Turn { group: "archive".into() });
    // The open conversation stays in sight.
    p.request(Request::Turn { group: "channels".into() });
    assert_eq!(list(&p)[5..], ["-folder:Work", "-channels", "#a", "+direct", "bob", "+archive", "#d"]);
}

/// The address of a file, as the toolkit names it.
fn address(path: &std::path::Path) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

fn password(text: &str) -> crate::request::Password {
    crate::request::Password(text.into())
}

/// Ferrix with a passphrase, and a place for other files.
fn protected() -> (tempfile::TempDir, Presenter<Fake>) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths {
        settings: dir.path().join("config/settings.toml"),
        data: dir.path().join("data"),
        downloads: dir.path().join("downloads"),
    };
    let mut p = Presenter::new(Fake::default(), paths);
    p.stage = Stage::Locked { new: true };
    p.unlock("the first one".into());
    settle(&mut p, |p| p.stage == Stage::Ready);
    (dir, p)
}

fn settle(p: &mut Presenter<Fake>, done: impl Fn(&Presenter<Fake>) -> bool) {
    for _ in 0..2000 {
        while let Some(update) = p.updates.as_mut().and_then(|updates| updates.try_recv().ok()) {
            p.update(update);
        }
        if done(p) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("waited too long: {:?} {:?}", p.stage, p.screen.events);
}

fn add(p: &mut Presenter<Fake>, host: &str) {
    let config = json!({ "host": host, "nick": "me", "autoconnect": false });
    let request = json!({ "do": "add-network", "config": config, "password": "geheim", "channels": ["#a"] });
    p.request(serde_json::from_value(request).unwrap());
    let count = p.networks.len() + 1;
    settle(p, |p| p.networks.len() == count && p.open.is_some());
}

/// The last report on something with the data.
fn reported(p: &Presenter<Fake>) -> Value {
    serde_json::from_str(p.screen.events.last().unwrap()).unwrap()
}

#[test]
fn a_locked_ferrix_shows_nothing() {
    let (_dir, mut p) = protected();
    add(&mut p, "irc.example");
    assert!(!p.rows(List::Conversations).is_empty());
    p.request(Request::Lock);
    assert!(p.engine.is_none() && p.safe.is_none());
    for list in p.screen.lists.values() {
        assert!(list.is_empty());
    }
    let shown = p.screen.parts.iter().filter(|(part, _)| **part != Part::Settings);
    assert!(shown.into_iter().all(|(_, json)| !json.contains("irc.example") && !json.contains("#a")));
    assert_eq!(p.part(Part::Overview)["stage"], "locked");
    p.request(Request::Unlock { passphrase: password("something else") });
    assert_eq!(reported(&p)["why"], "wrong");
    p.request(Request::Unlock { passphrase: password("the first one") });
    settle(&mut p, |p| p.networks.len() == 1 && p.open.is_some());
}

#[test]
fn the_passphrase_changes_only_with_the_old_one() {
    let (_dir, mut p) = protected();
    let change =
        |old: &str| Request::Protect { old: Some(password(old)), new: Some(password("the second one")) };
    p.request(change("something else"));
    assert_eq!(reported(&p)["problem"]["why"], "wrong");
    p.request(change("the first one"));
    assert_eq!(reported(&p)["problem"], Value::Null);
    p.request(Request::Lock);
    p.request(Request::Unlock { passphrase: password("the second one") });
    settle(&mut p, |p| p.stage == Stage::Ready);
}

#[test]
fn data_goes_into_files_and_back() {
    let (_dir, mut p) = protected();
    add(&mut p, "irc.example");
    p.request(Request::BackUp { passphrase: password("for the backup") });
    p.finish_work();
    let event = p.take_found.as_mut().unwrap().try_recv().unwrap();
    assert_eq!(event["problem"], Value::Null);
    let backup = PathBuf::from(event["path"].as_str().unwrap());
    p.request(Request::WriteNetworks);
    assert_eq!(reported(&p)["count"], 1);
    let networks = PathBuf::from(reported(&p)["path"].as_str().unwrap());
    assert!(!std::fs::read_to_string(&networks).unwrap().contains("geheim"));
    // No file is replaced.
    p.request(Request::WriteNetworks);
    assert_ne!(Some(networks.to_str().unwrap()), reported(&p)["path"].as_str());
    // What is there is not replaced by a backup.
    p.request(Request::Restore { file: address(&backup), passphrase: password("for the backup") });
    assert_eq!(reported(&p)["problem"]["why"], "place");

    let (_other, mut p) = protected();
    p.request(Request::Restore { file: address(&backup), passphrase: password("for the backup") });
    assert_eq!(reported(&p)["problem"], Value::Null);
    settle(&mut p, |p| p.networks.len() == 1);
    assert_eq!(p.networks[0].config.host, "irc.example");
    let _ = vault::wipe(&p.paths.data);

    let (_third, mut p) = protected();
    p.request(Request::ReadNetworks { file: address(&networks) });
    assert_eq!(reported(&p)["networks"][0]["host"], "irc.example");
    p.request(Request::TakeNetworks { which: vec![0] });
    settle(&mut p, |p| p.networks.len() == 1);
}

#[test]
fn wiping_leaves_nothing() {
    let (_dir, mut p) = protected();
    add(&mut p, "irc.example");
    p.change_settings(Settings {
        privacy: ferrix_settings::Privacy { strict: true, ..Default::default() },
        ..Default::default()
    });
    assert!(!p.now.privacy.typing_indicators && p.settings.privacy.typing_indicators);
    let before = std::fs::metadata(p.paths.data.join("ferrix.db")).unwrap().modified().unwrap();
    p.request(Request::Wipe);
    assert!(!p.now.privacy.strict && !p.paths.settings.exists());
    // With a key store there is a new one already.
    let after = std::fs::metadata(p.paths.data.join("ferrix.db")).and_then(|data| data.modified());
    assert!(after.is_err() || after.unwrap() > before);
    settle(&mut p, |p| matches!(p.stage, Stage::Ready | Stage::Locked { new: true }));
    assert!(p.networks.is_empty());
    p.close();
    let _ = vault::wipe(&p.paths.data);
}

#[test]
fn knows_which_version_is_newer() {
    for (version, than) in [("1.10.0", "1.9.3"), ("0.2.0", "0.1.0"), ("1.0.0", "1.0.0-beta")] {
        assert!(is_newer(version, than) && !is_newer(than, version), "{version} {than}");
    }
    assert!(!is_newer("0.1.0", "0.1.0") && !is_newer("0.1.0+2", "0.1.0"));
}

#[test]
fn a_phone_gets_pushes_for_each_server_that_can() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = presenter(0);
    p.paths.data = dir.path().to_owned();
    let asked = |p: &Presenter<Fake>| std::mem::take(&mut *p.screen.asked.borrow_mut());
    asked(&p);
    p.now.mobile.push = true;
    p.set_phone();
    assert!(asked(&p).is_empty(), "the server has not said its key");
    p.networks[0].push_key = Some("key".into());
    p.set_phone();
    assert_eq!(asked(&p), [("push-register".into(), json!({ "network": 1, "key": "key" }))]);
    p.set_phone();
    assert!(asked(&p).is_empty());
    let shelf = ferrix_push::Shelf::load(dir.path());
    assert!(shelf.show && shelf.get(1).unwrap().name == "Test");
    p.networks[0].push_key = Some("another".into());
    p.set_phone();
    assert_eq!(asked(&p).len(), 1);
    p.now.mobile.push = false;
    p.set_phone();
    assert_eq!(asked(&p), [("push-unregister".into(), json!({ "network": 1 }))]);
    assert_eq!(ferrix_push::Shelf::load(dir.path()).networks().count(), 0);
}

#[test]
fn a_phone_opens_a_conversation_once_it_is_there() {
    let mut p = presenter(0);
    p.request(serde_json::from_value(json!({ "do": "open", "id": "1/carol" })).unwrap());
    assert!(p.phone.wants(&id("carol")));
    assert!(!p.open_wanted(), "it is not there, so something else is shown until then");
    p.update(Update::Buffers(vec![view("#a", 0), view("carol", 1)]));
    assert!(!p.phone.wants(&id("carol")));
    p.request(serde_json::from_value(json!({ "do": "open", "id": "1/dora" })).unwrap());
    p.buffers.push(view("dora", 1));
    assert!(p.open_wanted(), "the last one is not opened after it");
    assert!(p.open_wanted(), "nor while the core has not answered");
    p.update(Update::Opened { buffer: id("dora"), draft: String::new() });
    assert!(!p.open_wanted());
}

#[test]
fn a_saved_file_goes_to_the_other_apps() {
    let p = presenter(0);
    let event = p.give(json!({ "what": "fetched", "path": "/data/x/a.txt", "folder": "file:///data/x/" }));
    assert_eq!(event, json!({ "what": "fetched", "path": "Downloads/Ferrix/a.txt", "folder": "yes" }));
    let other = json!({ "what": "fetched", "problem": null });
    assert_eq!(p.give(other.clone()), other);
}
