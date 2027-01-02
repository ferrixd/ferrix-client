use ferrix_auth::Secret;

use super::tests::{online, receive, sent};
use super::*;
use crate::answer::{Outcome, Question};
use crate::staff::{BanKind, StaffAnswer, StaffQuestion};

fn ask(session: &mut Session, question: StaffQuestion) -> Vec<String> {
    session.question(Question::Staff(question));
    sent(session)
}

/// Answers a request with these lines.
fn reply(session: &mut Session, request: &str, lines: &[&str]) {
    let label = request.split(' ').next().unwrap();
    receive(session, &[&format!("{label} :s BATCH +b labeled-response")]);
    for line in lines {
        receive(session, &[&format!("@batch=b :s {line}")]);
    }
    receive(session, &[":s BATCH -b"]);
}

fn answers(session: &mut Session) -> Vec<Answer> {
    session.take_changes().answers
}

fn outcome(session: &mut Session) -> (&'static str, Outcome) {
    match answers(session).pop() {
        Some(Answer::Done { what, outcome }) => (what, outcome),
        other => panic!("{other:?}"),
    }
}

fn code(session: &mut Session) -> String {
    match outcome(session).1 {
        Outcome::Done { .. } => "done".into(),
        Outcome::Refused { code, .. } => code,
    }
}

fn enter() -> StaffQuestion {
    StaffQuestion::Enter { name: "sam".into(), password: Secret::new("long secret") }
}

fn staff() -> Session {
    let mut session = online();
    let lines = ask(&mut session, enter());
    assert!(lines[0].ends_with(" OPER sam :long secret"), "{lines:?}");
    reply(
        &mut session,
        &lines[0],
        &["MODE me +o", "381 me :You are now an IRC operator", "CMDSLIST +KILL +KLINE"],
    );
    assert!(matches!(outcome(&mut session), ("staff-entered", Outcome::Done { .. })));
    assert!(session.is_staff());
    session
}

#[test]
fn becomes_an_operator_and_stops_being_one() {
    let mut session = online();
    let lines = ask(&mut session, enter());
    reply(&mut session, &lines[0], &["464 me :Password incorrect"]);
    assert_eq!(code(&mut session), "464");
    assert!(!session.is_staff());

    let mut session = staff();
    assert!(session.server_commands().any(|command| command == "kill"));
    assert_eq!(ask(&mut session, StaffQuestion::Leave), ["MODE me -o"]);
    receive(&mut session, &[":me!u@h MODE me -o"]);
    assert!(!session.is_staff() && session.take_changes().network);

    // The same with names instead of letters.
    let mut session = staff();
    receive(&mut session, &[":me!u@h PROP me -oper"]);
    assert!(!session.is_staff());

    let mut session = staff();
    session.disconnected(Phase::Offline);
    assert!(!session.is_staff());
}

#[test]
fn the_password_needs_a_protected_connection() {
    let mut session = online();
    session.link.protected = false;
    assert!(ask(&mut session, enter()).is_empty());
    assert_eq!(code(&mut session), "UNPROTECTED");
}

#[test]
fn rights_nobody_uses_are_given_back() {
    let mut session = staff();
    let now = ferrix_irc::time::now();
    session.tick(now + 10 * 60_000);
    assert!(sent(&mut session).is_empty());
    session.tick(now + 16 * 60_000);
    assert_eq!(sent(&mut session), ["MODE me -o"]);
    assert!(answers(&mut session).contains(&Answer::Staff(StaffAnswer::Idle)));
    session.tick(now + 17 * 60_000);
    assert!(sent(&mut session).is_empty(), "once is enough");

    // Looking at the overview, which renews itself, is no use of them.
    let mut session = staff();
    session.link.staff.used -= 16 * 60_000;
    ask(&mut session, StaffQuestion::Overview { all: false });
    session.tick(now);
    assert_eq!(sent(&mut session), ["MODE me -o"]);
}

#[test]
fn bans_say_what_came_of_them() {
    let mut session = staff();
    let ban = |force| StaffQuestion::Ban {
        kind: BanKind::Kline,
        mask: " *!*@bad ".into(),
        reason: "No spam".into(),
        minutes: Some(90),
        force,
    };
    let lines = ask(&mut session, ban(false));
    assert!(lines[0].ends_with(" KLINE 90 *!*@bad :No spam"), "{lines:?}");
    let text = "NOTICE me :KLINE refused: *!*@* matches everybody; add -force before the mask if you mean it";
    reply(&mut session, &lines[0], &[text]);
    assert_eq!(code(&mut session), "TOO_WIDE");
    let lines = ask(&mut session, ban(true));
    assert!(lines[0].contains(" KLINE -force 90 "), "{lines:?}");
    reply(&mut session, &lines[0], &["NOTICE me :Added K-Line for *!*@bad for 1h 30m (0 users affected)"]);
    assert_eq!(code(&mut session), "done");

    let lift = StaffQuestion::Lift { kind: BanKind::Dline, mask: "192.0.2.1".into() };
    let lines = ask(&mut session, lift);
    assert!(lines[0].ends_with(" UNDLINE 192.0.2.1"), "{lines:?}");
    reply(&mut session, &lines[0], &["NOTICE me :No such D-Line: 192.0.2.1"]);
    assert_eq!(code(&mut session), "NOT_FOUND");
    let lines = ask(&mut session, StaffQuestion::Rehash);
    reply(&mut session, &lines[0], &["723 me rehash :Insufficient oper privileges"]);
    assert_eq!(code(&mut session), "NO_PRIVILEGE");
}

#[test]
fn the_end_of_the_server_needs_the_password() {
    let stop = || StaffQuestion::Stop { restart: false, password: Secret::new("x") };
    let mut session = staff();
    let lines = ask(&mut session, stop());
    assert!(lines[0].ends_with(" OPER sam x"), "{lines:?}");
    reply(&mut session, &lines[0], &["464 me :Password incorrect"]);
    assert_eq!(code(&mut session), "464");
    assert!(sent(&mut session).is_empty());

    let lines = ask(&mut session, stop());
    reply(&mut session, &lines[0], &["381 me :You are now an IRC operator"]);
    assert!(sent(&mut session)[0].ends_with(" DIE"));
    session.disconnected(Phase::Offline);
    assert!(matches!(outcome(&mut session), ("staff-stopped", Outcome::Done { .. })));

    let mut session = online();
    assert!(ask(&mut session, stop()).is_empty(), "nobody who is no operator");
    assert_eq!(code(&mut session), "ENTER_FIRST");
}

#[test]
fn events_stay_out_of_the_conversations() {
    let mut session = staff();
    let event = ":s NOTICE me :*** connect: bob!b@h [192.0.2.1] connected";
    receive(&mut session, &[event]);
    assert!(answers(&mut session).is_empty(), "nobody asked for them");
    let topics = vec!["connect".to_owned(), "x +o bob".to_owned()];
    let lines = ask(&mut session, StaffQuestion::Watch { topics });
    assert!(lines[0].ends_with(" MODE me +s connect"), "{lines:?}");
    session.take_changes();
    receive(&mut session, &[event]);
    let changes = session.take_changes();
    assert!(changes.messages.is_empty() && changes.store.is_empty());
    let Some(Answer::Staff(StaffAnswer::Event { topic, text, .. })) = changes.answers.last() else {
        panic!("{:?}", changes.answers)
    };
    assert_eq!((topic.as_str(), text.as_str()), ("connect", "bob!b@h [192.0.2.1] connected"));
    // Another person cannot pretend to be the server.
    receive(&mut session, &[":eve!e@h NOTICE me :*** ban: nothing"]);
    assert!(answers(&mut session).is_empty());
}

#[test]
fn a_large_network_is_searched_by_the_server() {
    let mut session = staff();
    let lines = ask(&mut session, StaffQuestion::Overview { all: false });
    reply(&mut session, &lines[0], &["266 me 5000 6000 :Current global users"]);
    session.take_changes();
    assert!(ask(&mut session, StaffQuestion::Users { text: String::new() }).is_empty());
    let list = answers(&mut session);
    assert!(
        matches!(&list[..], [Answer::Staff(StaffAnswer::Users { large: true, total: 5000, .. })]),
        "{list:?}"
    );
    let lines = ask(&mut session, StaffQuestion::Users { text: "bob".into() });
    assert!(lines[0].contains(" WHO *bob* %"), "{lines:?}");
}
