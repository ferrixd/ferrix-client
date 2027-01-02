use super::*;
use crate::keys::MediaKey;
use crate::model::Mode;

/// People on a server that passes their frames on.
struct Table {
    people: Vec<(String, Calls)>,
    orders: Vec<(String, Order)>,
    ended: Vec<(String, String)>,
    problems: Vec<(String, String)>,
    /// What went to the server itself.
    asked: Vec<(String, String)>,
}

impl Table {
    fn new(names: &[&str], info: &str) -> Self {
        let mut table =
            Self { people: vec![], orders: vec![], ended: vec![], problems: vec![], asked: vec![] };
        for name in names {
            let mut calls = Calls::default();
            calls.set_names(name, CaseMapping::default());
            calls.connected(true);
            table.people.push(((*name).to_owned(), calls));
            table.say(name, &format!(":irc.test CALL INFO :{info}"));
        }
        table.run();
        table.asked.clear();
        table
    }

    fn who(&mut self, name: &str) -> &mut Calls {
        &mut self.people.iter_mut().find(|(nick, _)| nick == name).unwrap().1
    }

    fn say(&mut self, to: &str, line: &str) {
        let message = Message::parse(line.as_bytes()).unwrap();
        let about_call = message.command == "FAIL";
        let calls = self.who(to);
        if about_call {
            calls.refused(&message);
        } else {
            calls.line(&message, |nick| nick == "pest");
        }
    }

    /// Passes everything on until nothing is left.
    fn run(&mut self) {
        loop {
            let mut frames = vec![];
            for (name, calls) in &mut self.people {
                for output in calls.take_output() {
                    match output {
                        Output::Send(message) if message.command == "TAGMSG" => {
                            frames.push((name.clone(), message));
                        }
                        Output::Send(message) => {
                            self.asked.push((name.clone(), message.to_line().unwrap().trim_end().to_owned()));
                        }
                        Output::Order(order) => self.orders.push((name.clone(), order)),
                        Output::Ended { reason, .. } => self.ended.push((name.clone(), reason)),
                        Output::Problem(code) => self.problems.push((name.clone(), code)),
                    }
                }
            }
            if frames.is_empty() {
                return;
            }
            for (from, message) in frames {
                let line = message.to_line().unwrap();
                let line = line.trim_end().replacen(" TAGMSG", &format!(" :{from}!u@h TAGMSG"), 1);
                let to = message.param(0).to_owned();
                for name in self.people.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>() {
                    if name == to || (to.starts_with('#') && name != from) {
                        self.say(&name, &line);
                    }
                }
            }
        }
    }

    fn answer_ice(&mut self, name: &str) {
        assert!(self.asked.contains(&(name.to_owned(), "CALL ICE".into())), "{:?}", self.asked);
        let ice = r#"{"ttl":600,"iceTransportPolicy":"relay","iceServers":[{"urls":["turn:t"],"username":"u","credential":"c"}]}"#;
        self.say(name, &format!(":irc.test CALL ICE :{ice}"));
        self.run();
    }

    fn event(&mut self, name: &str, event: Event) {
        self.who(name).event(event);
        self.run();
    }

    fn signal(&mut self, name: &str, link: &str, kind: SignalKind, what: &str) {
        let payload = json!({ "type": what, "sdp": "v=0" });
        self.event(name, Event::Signal { link: link.into(), kind, payload });
    }

    fn keys(&self, name: &str, link: &str) -> Option<(MediaKey, MediaKey)> {
        self.orders.iter().rev().find_map(|(who, order)| match order {
            Order::Keys { link: to, send, receive } if who == name && to == link => {
                Some((send.clone(), receive.clone()))
            }
            _ => None,
        })
    }

    fn ordered(&self, name: &str, wanted: impl Fn(&Order) -> bool) -> bool {
        self.orders.iter().any(|(who, order)| who == name && wanted(order))
    }

    /// Alice calls Bob, and he takes it.
    fn call(&mut self) {
        self.who("alice").place("bob", true);
        self.run();
        self.answer_ice("alice");
        self.signal("alice", OTHER, SignalKind::Offer, "offer");
        let id = self.who("bob").view().ringing[0].id.clone();
        self.who("bob").accept(&id, false);
        self.run();
        self.answer_ice("bob");
        self.signal("bob", OTHER, SignalKind::Answer, "answer");
        for name in ["alice", "bob"] {
            self.event(name, Event::Link { link: OTHER.into(), state: LinkState::Connected });
        }
    }
}

const INFO: &str = r#"{"group":true,"ringTimeout":30,"e2ee":"optional","moderateLevel":"op"}"#;

#[test]
fn two_people_have_an_encrypted_call() {
    let mut table = Table::new(&["alice", "bob"], INFO);
    table.who("alice").place("bob", true);
    table.run();
    table.answer_ice("alice");
    assert!(
        table.ordered("alice", |o| matches!(o, Order::Begin { ice, encrypted: true } if ice.relay_only()))
    );
    assert!(table.ordered("alice", |o| *o == Order::Connect { link: OTHER.into(), polite: false }));
    table.signal("alice", OTHER, SignalKind::Offer, "offer");
    table.event(
        "alice",
        Event::Signal { link: OTHER.into(), kind: SignalKind::Candidate, payload: json!({"candidate": "x"}) },
    );
    assert!(table.who("alice").view().active.unwrap().rings);
    let ringing = table.who("bob").view().ringing[0].clone();
    assert_eq!((ringing.from.as_str(), ringing.video), ("alice", true));

    table.who("bob").accept(&ringing.id, false);
    table.run();
    table.answer_ice("bob");
    // What the transport gets has none of our additions.
    let offer = json!({ "type": "offer", "sdp": "v=0" });
    assert!(table.ordered("bob", |o| *o == Order::Answer { link: OTHER.into(), offer: offer.clone() }));
    assert!(
        table.ordered("bob", |o| matches!(o, Order::Signal { payload, .. } if payload["candidate"] == "x"))
    );
    table.signal("bob", OTHER, SignalKind::Answer, "answer");

    let (send, receive) = table.keys("alice", OTHER).unwrap();
    assert_eq!(table.keys("bob", OTHER).unwrap(), (receive, send));
    for name in ["alice", "bob"] {
        table.event(name, Event::Link { link: OTHER.into(), state: LinkState::Connected });
    }
    let (alice, bob) = (table.who("alice").view(), table.who("bob").view());
    let (a, b) = (alice.active.unwrap(), bob.active.unwrap());
    assert_eq!((a.status, a.encrypted, b.encrypted), (Status::Connected, true, true));
    assert_eq!(a.code, b.code);
    assert!(a.code.is_some() && a.since > 0);
    assert!(!alice.participants[0].video && bob.participants[0].video);

    table.who("bob").set_screen(true);
    table.run();
    assert!(table.who("alice").view().participants[0].screen);

    table.who("bob").hang_up("hangup");
    table.run();
    assert_eq!(table.ended, [("bob".into(), "hangup".into()), ("alice".into(), "hangup".into())]);
    assert!(table.problems.is_empty(), "{:?}", table.problems);
    assert!(table.ordered("alice", |o| *o == Order::End));
}

#[test]
fn nobody_takes_the_encryption_away() {
    let mut table = Table::new(&["alice", "bob"], INFO);
    table.call();
    let id = table.who("alice").view().active.unwrap().id;
    // The server makes a description with another key.
    let mut other = CallKeys::new(&id).unwrap();
    other.sent_key("x");
    let payload = json!({ "type": "offer", "sdp": "v=0", "key": other.public, "kem": { "ek": other.ek() } });
    for message in frames::messages("alice", Kind::Offer, &id, Some(&payload), &[]).unwrap() {
        let line = message.to_line().unwrap().trim_end().replacen(" TAGMSG", " :bob!u@h TAGMSG", 1);
        table.say("alice", &line);
    }
    table.run();
    assert_eq!(table.problems, [("alice".into(), "encryption-failed".into())]);
    assert_eq!(table.ended, [("alice".into(), "e2ee".into()), ("bob".into(), "e2ee".into())]);

    // A server that requires encryption gets no call without.
    let mut table = Table::new(&["alice"], &INFO.replace("optional", "required"));
    table.say("alice", "@+ferrix.chat/call=offer;+ferrix.chat/call-id=c9;+ferrix.chat/call-seq=1/1;+ferrix.chat/call-data=eyJ0eXBlIjoib2ZmZXIiLCJzZHAiOiJ2PTAifQ :bob!u@h TAGMSG alice");
    table.who("alice").accept("c9", false);
    table.run();
    assert_eq!(table.problems, [("alice".into(), "peer-cannot-encrypt".into())]);
    assert!(table.orders.iter().all(|(_, order)| *order == Order::End));
}

#[test]
fn calls_that_do_not_happen() {
    let mut table = Table::new(&["alice", "bob", "carol", "pest"], INFO);
    table.call();
    // Whoever talks is busy, and hears nothing of it.
    table.who("carol").place("bob", false);
    table.run();
    table.answer_ice("carol");
    table.signal("carol", OTHER, SignalKind::Offer, "offer");
    assert_eq!(table.ended, [("carol".into(), "busy".into())]);
    assert!(table.who("bob").view().ringing.is_empty());
    table.who("bob").hang_up("hangup");
    table.run();
    table.ended.clear();

    // Ignored people do not learn that they are.
    table.who("pest").place("bob", false);
    table.run();
    table.answer_ice("pest");
    table.signal("pest", OTHER, SignalKind::Offer, "offer");
    assert!(table.who("bob").view().ringing.is_empty());
    assert!(!table.who("pest").view().active.unwrap().rings);
    let late = Instant::now() + Duration::from_secs(36);
    table.who("pest").tick(late);
    table.run();
    assert_eq!(table.ended, [("pest".into(), "unanswered".into())]);

    // Rejected, and ended by the server.
    table.ended.clear();
    table.who("alice").place("bob", false);
    table.run();
    table.signal("alice", OTHER, SignalKind::Offer, "offer");
    let id = table.who("bob").view().ringing[0].id.clone();
    table.say(
        "bob",
        &format!("@+ferrix.chat/call=hangup;+ferrix.chat/call-id={id};+ferrix.chat/call-reason=answered-elsewhere :irc.test TAGMSG bob"),
    );
    assert!(table.who("bob").view().ringing.is_empty());
    table.say("alice", &format!(":irc.test FAIL TAGMSG CALL_UNAVAILABLE {id} bob :No"));
    table.run();
    assert_eq!(table.ended, [("alice".into(), "unavailable".into())]);
}

impl Table {
    /// Lets somebody into the call `g1` in `#c`, and tells the others.
    fn let_in(&mut self, name: &str, mode: &str, encrypted: bool) {
        let key = |table: &mut Self, name: &str| table.who(name).keys.as_ref().unwrap().public.clone();
        let (sid, ours) = (format!("{name}~1"), key(self, name));
        let names: Vec<String> = self.people.iter().map(|(name, _)| name.clone()).collect();
        let there: Vec<String> =
            names.into_iter().filter(|other| other != name && self.who(other).is_call("g1", true)).collect();
        let participants: Vec<Value> = there
            .iter()
            .map(|nick| json!({ "nick": nick, "sid": format!("{nick}~1"), "audio": true, "key": key(self, nick) }))
            .collect();
        let info = json!({
            "mode": mode, "media": "audio", "e2ee": encrypted, "self": { "sid": sid, "muted": false },
            "participants": participants, "sfu": { "url": "wss://sfu", "token": "t" },
        });
        self.say(name, &format!(":irc.test CALL JOINED g1 #c :{info}"));
        for other in there {
            self.say(
                &other,
                &format!(":irc.test CALL PARTICIPANT g1 {name} JOIN audio=on,video=off,screen=off,sid={sid},key={ours}"),
            );
        }
        self.run();
    }
}

#[test]
fn a_channel_has_a_call() {
    let mut table = Table::new(&["alice", "bob", "carol"], INFO);
    table.who("alice").prefer_encrypted = true;
    table.who("alice").start("#c", false);
    table.run();
    assert!(table.asked[0].1.starts_with("CALL START #c audio e2ee key="), "{:?}", table.asked);
    table.let_in("alice", "mesh", true);
    assert_eq!(table.who("alice").view().active.unwrap().status, Status::Connected);

    table.say("bob", ":irc.test CALL STARTED #c g1 audio alice");
    assert_eq!(table.who("bob").view().channels[0].by, "alice");
    for name in ["bob", "carol"] {
        table.who(name).join("#c", false);
        table.run();
        table.let_in(name, "mesh", true);
    }
    // Whoever came later makes the offers.
    for link in ["alice~1", "bob~1"] {
        assert!(table.ordered("carol", |o| *o == Order::Connect { link: link.into(), polite: false }));
    }
    for (one, two) in [("alice", "bob"), ("alice", "carol"), ("bob", "carol")] {
        let (send, receive) = table.keys(one, &format!("{two}~1")).unwrap();
        assert_eq!(table.keys(two, &format!("{one}~1")).unwrap(), (receive, send), "{one} {two}");
    }
    let code = table.who("alice").view().active.unwrap().code;
    assert_eq!(table.who("carol").view().active.unwrap().code, code);

    table.signal("carol", "alice~1", SignalKind::Offer, "offer");
    assert!(table.ordered("alice", |o| matches!(o, Order::Answer { link, .. } if link == "carol~1")));

    table.who("bob").set_hand(true);
    table.run();
    assert!(table.who("alice").view().participants.iter().find(|p| p.nick == "bob").unwrap().hand);

    table.say("alice", ":irc.test CALL MUTED g1 bob");
    table.who("alice").set_audio(true);
    assert!(!table.who("alice").view().local.audio && table.who("alice").view().local.muted);

    table.say("alice", ":irc.test CALL PARTICIPANT g1 bob LEAVE sid=bob~1");
    assert_eq!(table.who("alice").view().participants.len(), 1);
    table.say("alice", ":irc.test CALL ENDED #c g1 ended");
    table.run();
    assert_eq!(table.ended, [("alice".into(), "ended".into())]);
}

#[test]
fn a_media_server_gets_no_keys() {
    let mut table = Table::new(&["alice", "bob", "carol"], INFO);
    for name in ["alice", "bob", "carol"] {
        table.who(name).join("g1", false);
        table.run();
        table.let_in(name, "sfu", true);
    }
    let last = |table: &Table, name: &str| {
        let of = |order: &(String, Order)| match &order.1 {
            Order::OurKey { key, index } if order.0 == name => Some((key.clone(), *index)),
            _ => None,
        };
        table.orders.iter().rev().find_map(of).unwrap()
    };
    let has = |table: &Table, name: &str, from: &str, (key, index): (MediaKey, u8)| {
        let wanted = Order::TheirKey { who: format!("{from}~1"), key, index };
        table.ordered(name, |order| *order == wanted)
    };
    for (one, two) in [("alice", "bob"), ("bob", "alice"), ("alice", "carol"), ("carol", "bob")] {
        assert!(has(&table, one, two, last(&table, two)), "{one} has the key of {two}");
    }
    assert_eq!(table.who("alice").view().active.unwrap().mode, Mode::Server);

    // Who leaves does not get the next key, and everybody else has it before
    // it is used.
    let before = table.orders.len();
    table.who("carol").hang_up("hangup");
    table.run();
    for name in ["alice", "bob"] {
        table.say(name, ":irc.test CALL PARTICIPANT g1 carol LEAVE sid=carol~1");
    }
    table.run();
    assert!(
        table.orders[before..]
            .iter()
            .any(|(who, o)| who == "bob" && matches!(o, Order::TheirKey { index: 1, .. }))
    );
    assert!(!table.orders[before..].iter().any(|(_, o)| matches!(o, Order::OurKey { .. })));
    for name in ["alice", "bob"] {
        table.who(name).tick(Instant::now() + Duration::from_secs(2));
    }
    table.run();
    assert_eq!(last(&table, "alice").1, 1);
    assert!(has(&table, "bob", "alice", last(&table, "alice")));
    assert!(table.problems.is_empty(), "{:?}", table.problems);
}

#[test]
fn answers_that_come_too_late() {
    let mut table = Table::new(&["alice"], INFO);
    table.who("alice").start("#c", false);
    table.who("alice").hang_up("hangup");
    table.who("alice").join("#d", false);
    table.run();
    table.asked.clear();
    let joined = r##"{"mode":"mesh","self":{"sid":"a~1"},"participants":[]}"##;
    table.say("alice", &format!(":irc.test CALL JOINED g1 #c :{joined}"));
    table.run();
    assert_eq!(table.asked, [("alice".into(), "CALL LEAVE g1".into())]);
    assert_eq!(table.who("alice").view().active.unwrap().id, "");
    table.say("alice", &format!(":irc.test CALL JOINED g2 #d :{joined}"));
    assert_eq!(table.who("alice").view().active.unwrap().id, "g2");

    // The server kept the seat while the connection was gone.
    table.who("alice").disconnected();
    table.who("alice").connected(true);
    table.run();
    assert!(table.asked.iter().any(|(_, line)| line.starts_with("CALL JOIN g2 audio key=")));
    table.say("alice", &format!(":irc.test CALL JOINED g2 #d :{joined}"));
    table.run();
    assert_eq!(table.orders.last().unwrap().1, Order::Restart);

    // Somebody else was faster.
    table.who("alice").hang_up("hangup");
    table.who("alice").start("#e", false);
    table.say("alice", ":irc.test FAIL CALL ALREADY_ACTIVE START #e g3 :There is one");
    table.run();
    assert!(table.asked.last().unwrap().1.starts_with("CALL JOIN g3"), "{:?}", table.asked);
}

#[test]
fn nobody_of_this_name_is_there() {
    let mut table = Table::new(&["alice"], INFO);
    table.who("alice").place("bob", false);
    table.run();
    assert!(!table.who("alice").nobody("carol"));
    assert!(table.who("alice").nobody("BOB"));
    table.run();
    assert_eq!(table.ended, [("alice".to_owned(), "unavailable".to_owned())]);
    // The server says it for each message that was under way.
    assert!(table.who("alice").nobody("bob"));
    assert!(table.who("alice").view().active.is_none());
}

#[test]
fn guests_are_only_told_when_they_call() {
    let mut table = Table::new(&["guest"], "{}");
    for asked in ["INFO", "LIST #c", "PRIVACY"] {
        table.say("guest", &format!(":irc.test FAIL CALL ACCOUNT_REQUIRED {asked} :Log in first"));
    }
    table.run();
    assert!(table.problems.is_empty(), "{:?}", table.problems);

    // A choice that the server does not take is not kept quiet.
    table.who("guest").set_privacy(Privacy::Nobody);
    table.say("guest", ":irc.test FAIL CALL ACCOUNT_REQUIRED PRIVACY :Log in first");
    table.say("guest", ":irc.test FAIL CALL RATE_LIMITED PRIVACY :Too fast");
    table.run();
    let told: Vec<&str> = table.problems.iter().map(|(_, problem)| problem.as_str()).collect();
    assert_eq!(told, ["account-required", "rate-limited"]);
    table.problems.clear();

    table.who("guest").start("#c", false);
    table.say("guest", ":irc.test FAIL CALL ACCOUNT_REQUIRED START #c :Log in first");
    table.run();
    assert!(format!("{:?}{:?}", table.problems, table.ended).contains("account-required"));
}
