use ferrix_core::calls::View;
use ferrix_core::{Arrangement, BufferKind, Delivery, EventKind, Phase, Seal};

use super::*;
use crate::rows::apply;

/// A screen that remembers what it shows.
#[derive(Default)]
struct Fake {
    lists: HashMap<List, Vec<Row>>,
    parts: HashMap<Part, String>,
    events: Vec<String>,
    steps: Vec<Step>,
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
    let paths = Paths { settings: PathBuf::new(), data: PathBuf::new() };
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
        keys: ferrix_core::Standing::default(),
        commands: Vec::new(),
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
    p.settings.interface.show_join_part = true;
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
