use ferrix_auth::{Method, Secret};

use super::*;
use crate::input::{self, Input};

const LS: &str = ":s CAP * LS :sasl=PLAIN,SCRAM-SHA-256 message-tags server-time echo-message batch \
    labeled-response draft/chathistory draft/multiline=max-bytes=4096,max-lines=100 draft/read-marker \
    draft/message-redaction multi-prefix userhost-in-names extended-join";

fn session(credentials: Option<Credentials>) -> Session {
    let identity = Identity { nick: "me".into(), realname: String::new(), credentials };
    Session::new(identity, Options { typing: true, sync_read: true }, Arc::new(AtomicI64::new(1)))
}

fn login(method: Method) -> Option<Credentials> {
    Some(Credentials { account: "me".into(), password: Secret::new("pw"), method })
}

fn sent(session: &mut Session) -> Vec<String> {
    session.take_output().into_iter().map(|o| o.line.trim_end().to_owned()).collect()
}

fn receive(session: &mut Session, lines: &[&str]) {
    for line in lines {
        session.receive(line.as_bytes());
    }
}

/// Answers the requests for capabilities, and returns what else was sent.
fn acknowledge(session: &mut Session) -> Vec<String> {
    let lines = sent(session);
    for line in &lines {
        if let Some(caps) = line.strip_prefix("CAP REQ ") {
            receive(session, &[&format!(":s CAP * ACK :{}", caps.trim_start_matches(':'))]);
        }
    }
    sent(session)
}

fn register(session: &mut Session) {
    session.connected(true);
    receive(session, &[LS]);
    acknowledge(session);
    receive(
        session,
        &[
            ":s 001 me :Welcome",
            ":s 005 me CHANTYPES=# PREFIX=(ov)@+ CHANMODES=beI,k,l,imnst CASEMAPPING=ascii CHATHISTORY=100 NETWORK=Test :are supported",
            ":s 422 me :no MOTD",
        ],
    );
}

fn online() -> Session {
    let mut session = session(None);
    register(&mut session);
    receive(
        &mut session,
        &[":me!u@h JOIN #c * :me", ":s 353 me = #c :@me!u@h +anna!a@h bob!b@h", ":s 366 me #c :End"],
    );
    sent(&mut session);
    session.take_changes();
    session
}

fn texts(session: &Session, key: &str) -> Vec<String> {
    let messages = &session.buffer(key).unwrap().messages;
    messages.iter().filter(|m| !matches!(m.kind, MessageKind::Event(_))).map(|m| m.text.clone()).collect()
}

fn say(session: &mut Session, text: &str) {
    assert!(session.input("#c", input::parse(text).unwrap(), None));
}

#[test]
fn a_guest_gets_online_and_joins_again() {
    let mut session = session(None);
    let saved = SavedBuffer { name: "#Old".into(), ..SavedBuffer::default() };
    session.restore("#old", saved, Vec::new());
    session.connected(true);
    assert_eq!(sent(&mut session)[..2], ["CAP LS 302", "NICK me"]);
    receive(&mut session, &[":s CAP * LS * :batch", ":s CAP * LS :server-time sasl"]);
    let lines = sent(&mut session);
    assert_eq!(lines, ["CAP REQ :server-time batch"], "no login, no sasl");
    receive(&mut session, &[":s CAP * ACK :server-time batch"]);
    assert_eq!(sent(&mut session), ["CAP END"]);
    receive(&mut session, &[":s 001 me :Hi", ":s 376 me :End"]);
    assert_eq!(session.phase, Phase::Online);
    assert_eq!(sent(&mut session), ["JOIN #Old"]);
}

#[test]
fn a_refused_list_is_asked_for_one_by_one() {
    let mut session = session(None);
    session.connected(true);
    receive(&mut session, &[":s CAP * LS :batch server-time"]);
    sent(&mut session);
    receive(&mut session, &[":s CAP * NAK :server-time batch"]);
    assert_eq!(sent(&mut session), ["CAP REQ server-time", "CAP REQ batch"]);
    receive(&mut session, &[":s CAP * NAK :server-time", ":s CAP * ACK :batch"]);
    assert_eq!(sent(&mut session), ["CAP END"]);
    assert!(session.caps().has("batch") && !session.caps().has("server-time"));
}

#[test]
fn nobody_gets_in_without_the_login_they_set_up() {
    // The server has no SASL.
    let mut one = session(login(Method::Auto));
    one.connected(true);
    receive(&mut one, &[":s CAP * LS :batch"]);
    acknowledge(&mut one);
    assert!(matches!(one.take_changes().fatal, Some(Problem::LoginImpossible(_))));

    // The server does not know CAP and lets everybody in.
    let mut two = session(login(Method::Auto));
    two.connected(true);
    receive(&mut two, &[":s 421 me CAP :Unknown command", ":s 001 me :Hi"]);
    assert!(matches!(two.take_changes().fatal, Some(Problem::LoginImpossible(_))));

    // The server refuses the password.
    let mut three = session(login(Method::Plain));
    three.connected(true);
    receive(&mut three, &[":s CAP * LS :sasl=PLAIN"]);
    assert_eq!(acknowledge(&mut three), ["AUTHENTICATE PLAIN"]);
    receive(&mut three, &["AUTHENTICATE +", ":s 904 me :No"]);
    assert_eq!(sent(&mut three), ["AUTHENTICATE AG1lAHB3"]);
    let problem = three.take_changes().fatal.unwrap();
    assert!(problem.is_permanent() && matches!(problem, Problem::LoginRefused(_)));
}

#[test]
fn a_password_never_goes_over_plaintext() {
    let mut session = session(login(Method::Plain));
    session.connected(false);
    receive(&mut session, &[":s CAP * LS :sasl=PLAIN"]);
    assert!(acknowledge(&mut session).iter().all(|line| !line.starts_with("AUTHENTICATE")));
    assert!(matches!(session.take_changes().fatal, Some(Problem::LoginImpossible(_))));
}

#[test]
fn a_success_without_the_proof_of_the_server_is_refused() {
    let mut session = session(login(Method::Scram));
    session.connected(true);
    receive(&mut session, &[LS]);
    assert_eq!(acknowledge(&mut session), ["AUTHENTICATE SCRAM-SHA-256"]);
    receive(&mut session, &["AUTHENTICATE +", ":s 903 me :ok"]);
    assert!(matches!(session.take_changes().fatal, Some(Problem::LoginRefused(_))));
}

#[test]
fn sts_moves_to_tls_before_anything_is_negotiated() {
    let mut session = session(None);
    session.connected(false);
    sent(&mut session);
    receive(&mut session, &[":s CAP * LS :batch sts=port=6697,duration=5"]);
    assert_eq!(session.take_changes().upgrade, Some(6697));
    assert!(sent(&mut session).is_empty());
    session.connected(true);
    receive(&mut session, &[":s CAP * LS :batch sts=duration=300,preload"]);
    let changes = session.take_changes();
    assert_eq!((changes.upgrade, changes.sts_duration), (None, Some(300)));
}

#[test]
fn a_taken_nickname_gets_a_replacement() {
    let mut session = session(None);
    session.connected(true);
    sent(&mut session);
    receive(&mut session, &[":s 433 * me :in use"]);
    assert_eq!(sent(&mut session), ["NICK me_"]);
    for _ in 0..5 {
        receive(&mut session, &[":s 433 * x :in use"]);
    }
    assert!(session.take_changes().fatal.is_some());
}

#[test]
fn an_echo_confirms_the_message() {
    let mut session = online();
    say(&mut session, "hello");
    assert_eq!(sent(&mut session), ["@label=f1 PRIVMSG #c hello"]);
    say(&mut session, "second");
    assert_eq!(session.buffer("#c").unwrap().messages.last().unwrap().delivery, Delivery::Sending);
    assert!(session.take_changes().store.is_empty(), "nothing is saved before the server has it");
    receive(
        &mut session,
        &[
            "@time=2030-01-01T00:00:00.000Z;msgid=1 :anna!a@h PRIVMSG #c :first",
            "@label=f1;time=2030-01-01T00:00:01.000Z;msgid=2 :me!u@h PRIVMSG #c hello",
        ],
    );
    assert_eq!(texts(&session, "#c"), ["first", "hello", "second"], "what is on its way stays last");
    let own = session.buffer("#c").unwrap().messages.iter().find(|m| m.text == "hello").unwrap().clone();
    assert_eq!((own.delivery.clone(), own.msgid.as_deref()), (Delivery::Confirmed, Some("2")));
    // From another device, without a label.
    receive(&mut session, &["@msgid=3;time=2030-01-01T00:00:02.000Z :me!u@h PRIVMSG #c :phone"]);
    assert_eq!(texts(&session, "#c").len(), 4);
    assert_eq!(session.buffer("#c").unwrap().unread, 1);
}

#[test]
fn a_refused_message_says_why() {
    let mut session = online();
    say(&mut session, "one");
    say(&mut session, "two");
    receive(&mut session, &["@label=f1 :s 404 me #c :Cannot send", "@label=f2 FAIL PRIVMSG X #c :Too fast"]);
    let states: Vec<_> =
        session.buffer("#c").unwrap().messages.iter().rev().take(2).map(|m| m.delivery.clone()).collect();
    assert_eq!(states, [Delivery::Failed("Too fast".into()), Delivery::Failed("Cannot send".into())]);
}

#[test]
fn a_lost_connection_leaves_the_message_unclear_and_history_settles_it() {
    let mut session = online();
    receive(&mut session, &["@msgid=1;time=2026-01-01T00:00:00.000Z :anna!a@h PRIVMSG #c :before"]);
    say(&mut session, "arrived");
    say(&mut session, "lost");
    session.disconnected(Phase::Waiting);
    let unclear = |s: &Session| {
        s.buffer("#c").unwrap().messages.iter().filter(|m| m.delivery == Delivery::Unknown).count()
    };
    assert_eq!(unclear(&session), 2);
    register(&mut session);
    receive(&mut session, &[":me!u@h JOIN #c * :me"]);
    let lines = sent(&mut session);
    assert!(lines.iter().any(|l| l == "CHATHISTORY LATEST #c * 100"), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("lost")), "never sent again by itself");
    let now = time::render(time::now());
    receive(
        &mut session,
        &[
            "BATCH +h chathistory #c",
            "@batch=h;msgid=1;time=2026-01-01T00:00:00.000Z :anna!a@h PRIVMSG #c :before",
            &format!("@batch=h;msgid=2;time={now} :me!u@h PRIVMSG #c :arrived"),
            "BATCH -h",
        ],
    );
    assert_eq!(unclear(&session), 1);
    assert_eq!(texts(&session, "#c").iter().filter(|t| *t == "arrived").count(), 1);
    let lost = session.buffer("#c").unwrap().messages.iter().find(|m| m.text == "lost").unwrap().id;
    sent(&mut session);
    session.retry("#c", lost);
    assert!(sent(&mut session)[0].ends_with("PRIVMSG #c lost"));
    assert_eq!(unclear(&session), 0);
}

#[test]
fn missed_messages_are_loaded_until_they_meet_the_known_ones() {
    let mut session = online();
    receive(&mut session, &["@msgid=1;time=2030-01-01T00:00:01.000Z :anna!a@h PRIVMSG #c :m1"]);
    session.disconnected(Phase::Waiting);
    register(&mut session);
    receive(&mut session, &[":me!u@h JOIN #c * :me"]);
    sent(&mut session);
    let page = |session: &mut Session, ids: &[i32]| {
        receive(session, &["BATCH +h chathistory #c"]);
        for id in ids {
            receive(
                session,
                &[&format!(
                    "@batch=h;msgid={id};time=2030-01-01T00:00:0{id}.000Z :anna!a@h PRIVMSG #c :m{id}"
                )],
            );
        }
        receive(session, &["BATCH -h"]);
    };
    page(&mut session, &[5, 6]);
    assert_eq!(sent(&mut session), ["CHATHISTORY BEFORE #c msgid=5 100"]);
    page(&mut session, &[3, 4]);
    assert_eq!(sent(&mut session), ["CHATHISTORY BEFORE #c msgid=3 100"]);
    page(&mut session, &[1, 2]);
    assert!(sent(&mut session).is_empty());
    assert_eq!(texts(&session, "#c"), ["m1", "m2", "m3", "m4", "m5", "m6"]);
    assert_eq!(session.buffer("#c").unwrap().unread, 6);
}

#[test]
fn several_lines_go_out_as_one_message() {
    let mut session = online();
    assert!(session.input("#c", Input::Say(format!("a\n\n{}", "x".repeat(500))), Some("9")));
    let lines = sent(&mut session);
    assert!(lines[0].starts_with("@+reply=9;+draft/reply=9;label=f1 BATCH +"), "{}", lines[0]);
    assert!(lines[1].ends_with("PRIVMSG #c a") && lines[2].ends_with("PRIVMSG #c :"));
    assert!(lines[4].contains("draft/multiline-concat"));
    assert!(lines.iter().all(|line| line.split_once(' ').unwrap().1.len() <= 440));
    receive(
        &mut session,
        &[
            "@label=f1;msgid=7 :me!u@h BATCH +e draft/multiline #c",
            "@batch=e :me!u@h PRIVMSG #c a",
            "@batch=e :me!u@h PRIVMSG #c b",
            "BATCH -e",
        ],
    );
    assert_eq!(texts(&session, "#c"), ["a\nb"]);
}

#[test]
fn actions_replies_and_reactions() {
    let mut session = online();
    receive(
        &mut session,
        &[
            "@msgid=1 :anna!a@h PRIVMSG #c :\x01ACTION waves\x01",
            "@msgid=2;+draft/reply=1 :bob!b@h PRIVMSG #c :hi me!",
            "@msgid=3;+draft/react=👍;+reply=1 :bob!b@h TAGMSG #c",
            "@msgid=3;+draft/react=👍;+reply=1 :bob!b@h TAGMSG #c",
            ":bob!b@h PRIVMSG #c :\x01VERSION\x01",
        ],
    );
    let buffer = session.buffer("#c").unwrap();
    let action = buffer.messages.iter().find(|m| m.msgid.as_deref() == Some("1")).unwrap();
    assert_eq!((action.kind, action.text.as_str()), (MessageKind::Action, "waves"));
    assert_eq!(
        action.reactions,
        [ferrix_storage::Reaction { emoji: "👍".into(), nicks: vec!["bob".into()] }]
    );
    assert_eq!((buffer.unread, buffer.mentions), (2, 1));
    assert!(sent(&mut session).is_empty(), "no answer to CTCP");
    receive(&mut session, &["@+draft/unreact=👍;+reply=1 :bob!b@h TAGMSG #c", "REDACT #c 2"]);
    assert_eq!(texts(&session, "#c"), ["waves"]);
    assert!(session.buffer("#c").unwrap().messages.iter().all(|m| m.reactions.is_empty()));
}

#[test]
fn direct_messages_find_their_conversation() {
    let mut session = online();
    receive(
        &mut session,
        &[":Anna!a@h PRIVMSG me :psst", ":me!u@h PRIVMSG Bob :from my phone", ":s NOTICE me :server notice"],
    );
    assert_eq!(texts(&session, "anna"), ["psst"]);
    assert_eq!(texts(&session, "bob"), ["from my phone"]);
    assert_eq!(session.buffer("anna").unwrap().mentions, 1);
    assert_eq!(session.buffer("bob").unwrap().unread, 0);
    assert!(session.buffer("s").is_none());
    session.mark_read("anna");
    assert_eq!(session.buffer("anna").unwrap().unread, 0);
    assert!(sent(&mut session)[0].starts_with("MARKREAD Anna timestamp="));
    session.mark_read("anna");
    assert!(sent(&mut session).is_empty(), "said once");
}

#[test]
fn members_follow_what_happens() {
    let mut session = online();
    let nicks =
        |s: &Session| s.members("#c").iter().map(|m| format!("{}{}", m.prefixes, m.nick)).collect::<Vec<_>>();
    assert_eq!(nicks(&session), ["@me", "+anna", "bob"]);
    receive(
        &mut session,
        &[
            ":me!u@h MODE #c +ol-v+b anna 50 anna *!*@x",
            ":bob!b@h NICK :Robert",
            ":eve!e@h JOIN #c evel :Eve",
            ":eve!e@h AWAY :gone",
        ],
    );
    assert_eq!(nicks(&session), ["@anna", "@me", "eve", "Robert"]);
    let eve = session.members("#c").into_iter().find(|m| m.nick == "eve").unwrap();
    assert!(eve.away && eve.account.as_deref() == Some("evel"));
    receive(
        &mut session,
        &[":anna!a@h KICK #c robert :bye", ":eve!e@h QUIT :gone", ":anna!a@h KICK #c me :you too"],
    );
    assert!(nicks(&session).is_empty() && !session.buffer("#c").unwrap().joined);
    assert!(!session.input("#c", Input::Say("x".into()), None), "cannot talk after a kick");
}

#[test]
fn a_renamed_channel_keeps_its_messages() {
    let mut session = online();
    session.open(Some("#c"));
    receive(&mut session, &["@msgid=1 :anna!a@h PRIVMSG #c :x", ":anna!a@h RENAME #c #New :better"]);
    assert_eq!(texts(&session, "#new"), ["x"]);
    assert!(session.buffer("#c").is_none());
    assert_eq!(session.take_changes().show.as_deref(), Some("#new"));
}

#[test]
fn typing_ends_with_a_message_or_by_itself() {
    let mut session = online();
    receive(&mut session, &["@+typing=active :anna!a@h TAGMSG #c", "@+typing=active :bob!b@h TAGMSG #c"]);
    assert_eq!(session.typing("#c"), ["anna", "bob"]);
    receive(&mut session, &[":anna!a@h PRIVMSG #c :done"]);
    assert_eq!(session.typing("#c"), ["bob"]);
    session.tick(time::now() + 7000);
    assert!(session.typing("#c").is_empty());
    session.set_typing("#c", true);
    session.set_typing("#c", true);
    session.set_typing("#c", false);
    assert_eq!(sent(&mut session), ["@+typing=active TAGMSG #c", "@+typing=done TAGMSG #c"]);
}

#[test]
fn a_read_position_from_another_device_counts() {
    let mut session = session(None);
    register(&mut session);
    receive(
        &mut session,
        &[
            ":me!u@h JOIN #c * :me",
            "MARKREAD #c timestamp=2026-01-01T00:00:01.000Z",
            "BATCH +h chathistory #c",
            "@batch=h;msgid=1;time=2026-01-01T00:00:01.000Z :anna!a@h PRIVMSG #c :old",
            "@batch=h;msgid=2;time=2026-01-01T00:00:02.000Z :anna!a@h PRIVMSG #c :new",
            "BATCH -h",
        ],
    );
    assert_eq!(session.buffer("#c").unwrap().unread, 1);
}

#[test]
fn memory_stays_bounded() {
    let mut session = online();
    for i in 0..2000 {
        receive(&mut session, &[&format!("@msgid={i} :anna!a@h PRIVMSG #c :{i}")]);
    }
    assert!(session.buffer("#c").unwrap().messages.len() <= IDLE_WINDOW + IDLE_WINDOW / 4);
}

#[test]
fn hostile_lines_do_no_harm() {
    let mut session = online();
    for command in [
        "PRIVMSG",
        "NOTICE",
        "TAGMSG",
        "JOIN",
        "PART",
        "KICK",
        "QUIT",
        "NICK",
        "TOPIC",
        "MODE",
        "AWAY",
        "ACCOUNT",
        "INVITE",
        "REDACT",
        "RENAME",
        "MARKREAD",
        "FAIL",
        "BATCH",
        "CAP",
        "AUTHENTICATE",
        "353",
        "366",
        "332",
        "005",
        "001",
        "433",
        "900",
        "903",
        "904",
        "999",
    ] {
        for params in
            ["", " #c", " me", " #c me", " #c +ovbklZ", " :", " + chathistory", " #c @ #c :@ + !", " * ACK :"]
        {
            for prefix in ["", ":anna!a@h ", ":me!u@h ", ":s "] {
                session.receive(
                    format!("@batch=q;time=x;+draft/react=;msgid= {prefix}{command}{params}").as_bytes(),
                );
                session.receive(format!("{prefix}{command}{params}").as_bytes());
            }
        }
    }
    session.receive(&[0xff; 600]);
}
