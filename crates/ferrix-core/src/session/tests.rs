use ferrix_auth::{Method, Secret};

use ferrix_e2ee::{Content, MESSAGE_TAG, Opened, Place, Trust};
use ferrix_storage::Seal;

use super::*;
use crate::answer::{Act, ModeChange, Outcome, Question};
use crate::input::{self, Input};
use crate::secrets::{KeyStatus, Reply, Request, Secrecy, Standing, Unsealed};

const LS: &str = ":s CAP * LS :sasl=PLAIN,SCRAM-SHA-256 message-tags server-time echo-message batch \
    labeled-response draft/chathistory draft/multiline=max-bytes=4096,max-lines=100 draft/read-marker \
    draft/message-redaction multi-prefix userhost-in-names extended-join";

fn session(credentials: Option<Credentials>) -> Session {
    let identity = Identity { nick: "me".into(), realname: String::new(), credentials };
    Session::new(
        identity,
        Options {
            typing: true,
            sync_read: true,
            keys: true,
            calls: true,
            callers: Default::default(),
            encrypt_calls: true,
        },
        Arc::new(AtomicI64::new(1)),
    )
}

fn login(method: Method) -> Option<Credentials> {
    Some(Credentials { account: "me".into(), password: Secret::new("pw"), method })
}

pub(super) fn sent(session: &mut Session) -> Vec<String> {
    session.take_output().into_iter().map(|o| o.line.trim_end().to_owned()).collect()
}

pub(super) fn receive(session: &mut Session, lines: &[&str]) {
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

pub(super) fn online() -> Session {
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
    session.restore("#old", saved, Vec::new(), Vec::new());
    session.connected(true);
    assert_eq!(sent(&mut session)[..2], ["CAP LS 302", "NICK me"]);
    receive(&mut session, &[":s CAP * LS * :batch", ":s CAP * LS :server-time sasl"]);
    let lines = sent(&mut session);
    assert_eq!(lines, ["CAP REQ :server-time batch"], "no login, no sasl");
    receive(&mut session, &[":s CAP * ACK :server-time batch"]);
    assert_eq!(sent(&mut session), ["CAP END"]);
    receive(&mut session, &[":s 001 me :Hi", ":s 376 me :End"]);
    assert_eq!(session.phase, Phase::Online);
    assert_eq!(sent(&mut session), ["JOIN #Old", "MODE me +w"]);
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
    let saved = session.take_changes().store;
    assert!(
        saved.iter().all(|op| matches!(op, StoreOp::Outbox { messages, .. } if messages.len() == 2)),
        "it is not among the messages before the server has it"
    );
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
fn operators_are_known_by_the_ranks_of_the_server() {
    let mut session = online();
    assert!(session.is_operator("#c"));
    receive(&mut session, &[":anna!a@h MODE #c -o+v me me"]);
    assert!(!session.is_operator("#c"));
    receive(&mut session, &[":s 005 me PREFIX=(yov)!@+ :are supported", ":anna!a@h MODE #c +y me"]);
    assert!(session.is_operator("#c"), "with a sign that other servers do not have");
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

/// Somebody who is an operator in #c, with everything a newer server has.
fn operator() -> Session {
    let mut session = session(None);
    session.connected(true);
    let more = "draft/metadata-3 soju.im/search draft/bot-cmds draft/bot-tools draft/named-modes \
        obby.world/channel-bots account-tag extended-monitor";
    receive(&mut session, &[&format!("{LS} {more}")]);
    acknowledge(&mut session);
    receive(
        &mut session,
        &[
            ":s 001 me :Welcome",
            ":s 005 me CHANTYPES=# PREFIX=(ov)@+ CHANMODES=beI,k,l,CMcimnpst CASEMAPPING=ascii MODES=2 SILENCE=2 MONITOR=100 WHOX EXTBAN=~,amt :are",
            ":s 422 me :no MOTD",
            ":me!u@h JOIN #c * :me",
            ":s 353 me = #c :@me!u@h +anna!a@h bob!b@h",
            ":s 366 me #c :End",
            "@account=eva :eva!e@h JOIN #c eva :Eva",
        ],
    );
    sent(&mut session);
    session.take_changes();
    session
}

/// The label of the newest request.
fn label(session: &mut Session) -> (String, String) {
    let line = sent(session).pop().unwrap();
    let (tag, line) = line.split_once(' ').unwrap();
    (tag.strip_prefix("@label=").unwrap().to_owned(), line.to_owned())
}

#[test]
fn bans_hit_what_stays_the_same() {
    let mut session = operator();
    say(&mut session, "/mute eva 2h");
    let (q, line) = label(&mut session);
    assert_eq!(line, "USERHOST eva");
    receive(&mut session, &[&format!("@label={q} :s 302 me :eva=+e@host")]);
    assert_eq!(sent(&mut session), ["MODE #c +b ~t:120:~m:~a:eva"], "the account");

    say(&mut session, "/ban bob");
    let (q, _) = label(&mut session);
    receive(&mut session, &[&format!("@label={q} :s 302 me :bob*=-b@host")]);
    assert_eq!(sent(&mut session), ["MODE #c +b *!*@host"], "no account: the address");
    say(&mut session, "/ban *!*@evil");
    assert_eq!(sent(&mut session), ["MODE #c +b *!*@evil"]);

    say(&mut session, "/unban bob");
    let (q, _) = label(&mut session);
    receive(&mut session, &[&format!("@label={q} :s 302 me :bob=-b@host")]);
    let (q, line) = label(&mut session);
    assert_eq!(line, "MODE #c b");
    receive(
        &mut session,
        &[
            &format!("@label={q} :s BATCH +1 labeled-response"),
            "@batch=1 :s 367 me #c *!*@host me 5",
            "@batch=1 :s 367 me #c ~m:*!*@host me 5",
            "@batch=1 :s 368 me #c :End",
            ":s BATCH -1",
        ],
    );
    assert_eq!(sent(&mut session), ["MODE #c -b *!*@host"], "the mute stays");
}

#[test]
fn nobody_is_kicked_by_mistake() {
    let mut session = operator();
    let id = session.members("#c").iter().find(|m| m.nick == "bob").unwrap().id;
    receive(&mut session, &[":bob!b@h PART #c", ":anna!a@h NICK bob"]);
    sent(&mut session);
    session.act("#c", Act::Kick { nick: "bob".into(), reason: String::new(), member: Some(id) });
    assert!(sent(&mut session).is_empty());
    assert!(matches!(&session.take_changes().notices[..], [Notice::SomebodyElse { .. }]));
}

#[test]
fn settings_of_a_channel_are_read_and_changed() {
    let mut session = operator();
    receive(
        &mut session,
        &[":s 964 me * 1:ban=b 2:key=k 3:limit=l 4:inviteonly=i 4:secret=s 4:new.example/quiet 5:op=@o"],
    );
    session.act("#c", Act::Look);
    let asked = sent(&mut session);
    assert!(asked[0].ends_with(" MODE #c") && asked[1].ends_with(" PROP #c"), "{asked:?}");
    let label = |line: &str| line.split(' ').next().unwrap().to_owned();
    receive(&mut session, &[&format!("{} :s 324 me #c +ikl alt 5", label(&asked[0]))]);
    receive(&mut session, &[&format!("{} :s 961 me #c :inviteonly new.example/quiet", label(&asked[1]))]);
    let answers = session.take_changes().answers;
    let Some(Answer::Channel(info)) = answers.last() else { panic!("{answers:?}") };
    assert!(info.operator && info.can_end && info.has_bots);
    assert_eq!((info.key.as_str(), info.limit.as_str()), ("alt", "5"));
    let on: Vec<_> = info.switches.iter().map(|s| (s.mode.as_str(), s.on)).collect();
    assert_eq!(on, [("i", true), ("s", false), ("new.example/quiet", true)]);

    let change = |mode: &str, on, value: Option<&str>| ModeChange {
        mode: mode.into(),
        on,
        value: value.map(str::to_owned),
    };
    let modes = vec![
        change("i", false, None),
        change("k", true, Some("neu")),
        change("s", true, None),
        change("new.example/quiet", false, None),
    ];
    session.act("#c", Act::Change { topic: Some("a\nb".into()), modes });
    assert_eq!(
        sent(&mut session),
        ["TOPIC #c :a b", "MODE #c -k alt", "PROP #c -new.example/quiet", "MODE #c +ks neu", "MODE #c -i",]
    );
    // And as the server reports it.
    receive(&mut session, &[":me!u@h PROP #c +key=neu -inviteonly +op=anna"]);
    assert_eq!(session.buffer("#c").unwrap().channel_key.as_deref(), Some("neu"));
    assert_eq!(session.members("#c").iter().find(|m| m.nick == "anna").unwrap().prefixes, "@+");
}

#[test]
fn ignored_people_are_not_seen() {
    let mut session = operator();
    receive(&mut session, &["@msgid=1 :bob!b@h PRIVMSG #c :me: hallo"]);
    assert_eq!(session.buffer("#c").unwrap().mentions, 1);
    assert_eq!(session.last("#c").unwrap().text, "me: hallo");
    say(&mut session, "/ignore bob");
    assert!(session.last("#c").is_none());
    assert_eq!(sent(&mut session), ["SILENCE +bob!*@*"]);
    assert_eq!(session.buffer("#c").unwrap().mentions, 0);
    receive(
        &mut session,
        &[
            "@msgid=2 :bob!b@h PRIVMSG #c :nochmal me",
            ":bob!b@h PRIVMSG me :geheim",
            "@+typing=active :bob!b@h TAGMSG #c",
            ":bob!b@h INVITE me #x",
        ],
    );
    assert_eq!(session.buffer("#c").unwrap().unread, 0);
    assert!(session.visible("#c").iter().all(|m| m.nick != "bob" || matches!(m.kind, MessageKind::Event(_))));
    assert!(session.buffer("bob").is_none() && session.typing("#c").is_empty());
    assert!(!session.take_changes().notices.iter().any(|n| matches!(n, Notice::Invited { .. })));
    // With another name, they are still the same person.
    receive(&mut session, &[":bob!b@h NICK bobby"]);
    assert_eq!(sent(&mut session), ["SILENCE -bob!*@*", "SILENCE +bobby!*@*"]);
    say(&mut session, "/unignore bobby");
    assert_eq!(
        session.visible("#c").iter().filter(|m| m.nick == "bob" && m.kind == MessageKind::Text).count(),
        2
    );
}

#[test]
fn profiles_arrive_and_are_saved() {
    let mut session = operator();
    receive(
        &mut session,
        &[
            ":s 761 me Anna display-name * :Anna A.",
            ":s 761 me #c url * :x",
            ":s METADATA anna status * :im Zug",
            ":s 774 me #c 1",
            ":s 774 me #d 2",
        ],
    );
    assert_eq!(session.profiles()["anna"]["status"], "im Zug");
    session.tick(time::now() + 1000);
    assert!(sent(&mut session).is_empty());
    session.tick(time::now() + 2100);
    assert_eq!(sent(&mut session), ["METADATA *ALL SYNC"]);
    receive(&mut session, &[":anna!a@h NICK ann", ":s 766 me ann display-name"]);
    assert_eq!(session.profiles()["ann"].len(), 1);

    let fields = vec![("status".to_owned(), "da".to_owned()), ("bio".to_owned(), String::new())];
    session.question(Question::Profile { fields });
    let asked = sent(&mut session);
    assert!(asked[0].ends_with("METADATA * SET status da") && asked[1].ends_with("METADATA * SET bio"));
    let label = |at: usize| asked[at].split(' ').next().unwrap().to_owned();
    session.take_changes();
    receive(&mut session, &[&format!("{} :s 761 me * status * :da", label(0))]);
    assert!(session.take_changes().answers.is_empty(), "one is missing");
    receive(&mut session, &[&format!("{} :s FAIL METADATA KEY_NOT_SET * bio :no", label(1))]);
    let answers = session.take_changes().answers;
    assert!(matches!(&answers[..], [Answer::Done { what: "profile", outcome: Outcome::Done { .. } }]));
    assert_eq!(session.profiles()["me"]["status"], "da");
}

#[test]
fn a_lost_connection_answers_open_questions() {
    let mut session = operator();
    let secret = |text: &str| Secret::new(text);
    session.question(Question::ChangePassword { old: secret("mit Leerzeichen"), new: secret("neu") });
    session.question(Question::ChangePassword { old: secret("alt"), new: secret("neu") });
    session.disconnected(Phase::Waiting);
    let changes = session.take_changes();
    let codes: Vec<_> = changes
        .answers
        .iter()
        .filter_map(|answer| match answer {
            Answer::Done { what: "password", outcome: Outcome::Refused { code, .. } } => Some(code.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(codes, ["UNSENDABLE", "NO_ANSWER"]);
    assert!(changes.password.is_none());
}

#[test]
fn bots_are_called_and_show_their_work() {
    use crate::bots::{self, encode};
    use serde_json::json;
    let mut session = operator();
    session.want_commands("#c", 1);
    session.want_commands("#c", 2);
    assert_eq!(sent(&mut session), ["@+draft/bot-cmds-query TAGMSG #c"]);
    let list = encode(&json!({ "commands": [
        { "name": "weather", "contexts": ["private"], "options": [{ "name": "city", "type": "string" }] },
    ] }));
    receive(&mut session, &[&format!("@+draft/bot-cmds={list} :bob!b@h TAGMSG #c")]);
    let call = bots::read_call(&session.offers("#c"), "weather Berlin").unwrap();
    session.call_bot("#c", call);
    let line = sent(&mut session).pop().unwrap();
    let tag = line.strip_prefix("@+draft/bot-cmd=").unwrap().split(' ').next().unwrap();
    assert!(line.ends_with(" TAGMSG bob"), "private: {line}");

    // The call and the answer stand in the channel, for this person alone.
    receive(&mut session, &[&format!("@msgid=call;+draft/bot-cmd={tag} :me!u@h TAGMSG bob")]);
    let work = |value| encode(&value);
    let start = work(json!({ "msg": "workflow", "id": "w", "state": "start", "trigger": "call" }));
    let step = work(
        json!({ "msg": "step", "wid": "w", "sid": "1", "type": "text", "state": "running", "content": "Ich su" }),
    );
    let more = work(
        json!({ "msg": "step", "wid": "w", "sid": "1", "type": "text", "state": "complete", "content": "che" }),
    );
    for news in [start, step, more] {
        receive(&mut session, &[&format!("@+draft/bot-tools={news} :bob!b@h TAGMSG me")]);
    }
    receive(&mut session, &["@msgid=a;+draft/reply=call :bob!b@h PRIVMSG me :Sonne"]);
    assert_eq!(texts(&session, "#c"), ["/weather city:Berlin", "Sonne"]);
    assert!(session.buffer("bob").is_none());
    let workflows = session.workflows("#c");
    assert_eq!(
        (workflows[0].trigger.as_str(), workflows[0].steps[0].content.as_str()),
        ("call", "Ich suche")
    );
    session.tell_bot(workflows[0].key, "cancel", None, None);
    assert!(sent(&mut session)[0].ends_with(" TAGMSG bob"));
    session.tick(time::now() + 11 * 60 * 1000);
    assert_eq!(session.workflows("#c")[0].state, "silent");
}

#[test]
fn events_in_the_history_are_shown_once() {
    let mut session = operator();
    receive(&mut session, &["@msgid=t;time=2027-01-01T00:00:01.000Z :bob!b@h TOPIC #c :neu"]);
    sent(&mut session);
    session.adopt("#c", Vec::new());
    let before = session.buffer("#c").unwrap().messages.len();
    receive(
        &mut session,
        &[
            ":s BATCH +h chathistory #c",
            "@batch=h;msgid=j;time=2027-01-01T00:00:00.000Z :bob!b@h JOIN #c",
            "@batch=h;msgid=t;time=2027-01-01T00:00:01.000Z :bob!b@h TOPIC #c :neu",
            ":s BATCH -h",
        ],
    );
    assert_eq!(session.buffer("#c").unwrap().messages.len(), before + 1);
}

/// Logged in, on a server with encrypted messages and with keys that are
/// ready. `#c` has the members me and anna.
fn with_keys() -> Session {
    let mut session = session(None);
    session.connected(true);
    receive(&mut session, &[&format!("{LS} ferrix.chat/e2ee account-tag")]);
    acknowledge(&mut session);
    receive(
        &mut session,
        &[
            ":s 900 me me!u@h me :You are logged in",
            ":s 001 me :Welcome",
            ":s 005 me CHANTYPES=# PREFIX=(ov)@+ CHANMODES=beI,k,l,Eimnst CASEMAPPING=ascii ferrix.chat/E2EE=optional :are supported",
            ":s 422 me :no MOTD",
            ":me!u@h JOIN #c me :me",
            ":anna!a@h JOIN #c anna :Anna",
            ":s 353 me = #c :@me!u@h anna!a@h",
            ":s 366 me #c :End",
        ],
    );
    let started = session.take_changes().secrets;
    assert!(
        started.iter().any(|r| matches!(r, Request::Start { account } if account == "me")),
        "{started:?}"
    );
    session.on_reply(Reply::Standing(Standing { status: KeyStatus::Ready, ..Standing::default() }));
    sent(&mut session);
    session
}

fn sealed_line(msgid: &str, value: &str) -> String {
    format!("@{MESSAGE_TAG}={value};msgid={msgid};account=anna :anna!a@h PRIVMSG #c :[encrypted]")
}

/// The request to decrypt, with its number.
fn to_open(changes: &Changes) -> i64 {
    let found = changes.secrets.iter().find_map(|r| match r {
        Request::Open { id, .. } => Some(*id),
        _ => None,
    });
    found.expect("something to decrypt")
}

#[test]
fn encrypted_messages_wait_until_they_can_be_read() {
    let mut session = with_keys();
    receive(&mut session, &[&sealed_line("s1", "abc")]);
    let changes = session.take_changes();
    let id = to_open(&changes);
    assert!(changes.notices.is_empty() && !changes.store.iter().any(|op| matches!(op, StoreOp::Save { .. })));
    let message =
        Arc::clone(&session.buffer("#c").unwrap().messages[session.buffer("#c").unwrap().messages.len() - 1]);
    assert_eq!((message.text.as_str(), message.sealed.as_ref().unwrap().seal), ("", Seal::Waiting));

    let content = Content { text: Some("hi me".into()), ..Content::new(Place::Channel("#c".into())) };
    let opened = Opened::Content { content, trust: Trust::Known };
    session.on_reply(Reply::Opened { id, opened });
    let changes = session.take_changes();
    assert_eq!(texts(&session, "#c"), ["hi me"]);
    assert!(changes.store.iter().any(|op| matches!(op, StoreOp::Save { .. })));
    assert!(matches!(&changes.notices[..], [Notice::Mentioned { message, .. }] if message.text == "hi me"));
    // Somebody writes encrypted: so does this client from now on.
    assert!(session.secrecy("#c").on);
}

#[test]
fn nothing_is_sent_readable_where_messages_are_encrypted() {
    let mut session = with_keys();
    session.question(Question::Encrypt { conversation: "#c".into(), on: true });
    say(&mut session, "secret");
    let lines = sent(&mut session);
    assert!(!lines.iter().any(|l| l.contains("secret")), "{lines:?}");
    let seal = |changes: Changes| {
        let mut all = changes.secrets.into_iter();
        all.find_map(|r| match r {
            Request::Seal { id, accounts, content, .. } => Some((id, accounts, content)),
            _ => None,
        })
    };
    // The server says whether the channel wants it, if it has not yet.
    receive(&mut session, &["@label=q1 :s 324 me #c +nt", "@label=q2 :s 324 me #c +nt"]);
    let (id, accounts, content) = seal(session.take_changes()).expect("something to encrypt");
    assert_eq!((accounts, content.text.as_deref()), (vec!["anna".to_owned()], Some("secret")));
    session.on_reply(Reply::Sealed { id, value: Ok("XYZ".into()) });
    let lines = sent(&mut session);
    assert!(
        lines.iter().any(|l| l.contains(&format!("{MESSAGE_TAG}=XYZ")) && !l.contains("secret")),
        "{lines:?}"
    );

    assert!(!session.input("#c", input::parse("/raw PRIVMSG #c :secret").unwrap(), None));
    assert!(sent(&mut session).is_empty());

    // Without keys the text stays here.
    say(&mut session, "again");
    let (id, ..) = seal(session.take_changes()).expect("something to encrypt");
    session.on_reply(Reply::Sealed { id, value: Err(Unsealed { code: "changed", who: "anna".into() }) });
    assert!(sent(&mut session).is_empty());
    let last = session.buffer("#c").unwrap().messages.last().cloned().unwrap();
    assert_eq!(last.delivery, Delivery::Unsealed { code: "changed", who: "anna".into() });
}

#[test]
fn what_is_written_right_after_turning_it_on_waits() {
    for account in [Some("dora"), None] {
        let mut session = with_keys();
        receive(&mut session, &[":dora!d@h PRIVMSG me :hi"]);
        sent(&mut session);
        session.question(Question::Encrypt { conversation: "dora".into(), on: true });
        assert!(session.input("dora", input::parse("secret").unwrap(), None));
        let asked = sent(&mut session);
        assert!(!asked.iter().any(|l| l.contains("secret")), "{asked:?}");
        let label = asked.iter().find(|l| l.contains("WHOIS")).unwrap().split(' ').next().unwrap();
        let batch = [
            Some(format!("{label} :s BATCH +w labeled-response")),
            Some("@batch=w :s 311 me dora d h * :Dora".to_owned()),
            account.map(|a| format!("@batch=w :s 330 me dora {a} :is logged in as")),
            Some("@batch=w :s 318 me dora :End".to_owned()),
            Some(":s BATCH -w".to_owned()),
        ];
        for line in batch.into_iter().flatten() {
            receive(&mut session, &[&line]);
        }
        let lines = sent(&mut session);
        assert!(!lines.iter().any(|l| l.contains("secret")), "{lines:?}");
        let changes = session.take_changes();
        let seals = changes.secrets.iter().any(|r| matches!(r, Request::Seal { .. }));
        let refused = changes.notices.iter().any(|n| matches!(n, Notice::NoAccount { .. }));
        assert_eq!((seals, refused), (account.is_some(), account.is_none()));
        if account.is_none() {
            let last = session.buffer("dora").unwrap().messages.last().cloned().unwrap();
            assert!(matches!(last.delivery, Delivery::Unsealed { code: "no-account", .. }));
        }
    }
}

#[test]
fn a_server_without_encryption_changes_nothing() {
    let mut session = online();
    receive(&mut session, &[":anna!a@h PRIVMSG #c :hello"]);
    say(&mut session, "open");
    assert!(sent(&mut session).iter().any(|l| l.ends_with("PRIVMSG #c open")));
    assert!(session.take_changes().secrets.is_empty());
    assert_eq!(session.secrecy("#c"), Secrecy::default());
}

/// What is saved of the messages that were not confirmed.
fn unsent(session: &mut Session) -> Vec<(String, Vec<(String, Delivery)>)> {
    let ops = session.take_changes().store.into_iter();
    ops.filter_map(|op| match op {
        StoreOp::Outbox { key, messages } => {
            Some((key, messages.iter().map(|m| (m.text.clone(), m.delivery.clone())).collect()))
        }
        _ => None,
    })
    .collect()
}

#[test]
fn what_is_written_offline_is_sent_later() {
    let mut session = online();
    session.disconnected(Phase::Waiting);
    say(&mut session, "one");
    say(&mut session, "/me two");
    assert!(!session.input("#c", input::parse("/topic x").unwrap(), None), "commands do not wait");
    assert!(!session.input("", input::parse("x").unwrap(), None));
    assert!(sent(&mut session).is_empty());
    let queued = |text: &str| (text.to_owned(), Delivery::Queued);
    assert_eq!(unsent(&mut session), [("#c".to_owned(), vec![queued("one"), queued("two")])]);

    register(&mut session);
    let before = sent(&mut session);
    assert!(!before.iter().any(|l| l.contains("one")), "not before the channel is joined: {before:?}");
    receive(&mut session, &[":me!u@h JOIN #c * :me"]);
    receive(&mut session, &[":s 324 me #c +nt", ":s 353 me = #c :me!u@h", ":s 366 me #c :End"]);
    let lines: Vec<_> = sent(&mut session).into_iter().filter(|l| l.contains("PRIVMSG")).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].ends_with("PRIVMSG #c one") && lines[1].contains("ACTION two"));
    for line in &lines {
        let (label, rest) = line.strip_prefix('@').unwrap().split_once(' ').unwrap();
        receive(&mut session, &[&format!("@{label};msgid={label} :me!u@h {rest}")]);
    }
    assert_eq!(unsent(&mut session).last().unwrap().1, [], "nothing waits any more");
}

#[test]
fn what_waited_too_long_is_not_sent_by_itself() {
    let mut session = session(None);
    let own = |id, time, delivery| ChatMessage {
        id,
        time,
        text: format!("t{id}"),
        own: true,
        delivery,
        ..ChatMessage::default()
    };
    let now = time::now();
    let saved = SavedBuffer { name: "bob".into(), ..SavedBuffer::default() };
    let waiting = vec![
        own(1, now - 2 * 86_400_000, Delivery::Queued),
        own(2, now - 1000, Delivery::Queued),
        own(3, now - 1000, Delivery::Unknown),
    ];
    session.restore("bob", saved, Vec::new(), waiting);
    register(&mut session);
    let lines: Vec<_> = sent(&mut session).into_iter().filter(|l| l.contains("PRIVMSG")).collect();
    assert!(matches!(&lines[..], [line] if line.ends_with("PRIVMSG bob t2")), "{lines:?}");
    let state = |id| {
        let messages = &session.buffer("bob").unwrap().messages;
        messages.iter().find(|m| m.id == id).unwrap().delivery.clone()
    };
    assert!(matches!(state(1), Delivery::Unsealed { code: "late", .. }));
    assert_eq!(state(3), Delivery::Unknown);
}

#[test]
fn what_waits_here_does_not_hide_what_was_missed() {
    let mut session = online();
    receive(&mut session, &["@msgid=1;time=2030-01-01T00:00:00.000Z :anna!a@h PRIVMSG #c :before"]);
    session.disconnected(Phase::Waiting);
    say(&mut session, "waits");
    session.mark_read("#c");
    register(&mut session);
    receive(
        &mut session,
        &[
            ":me!u@h JOIN #c * :me",
            "BATCH +h chathistory #c",
            "@batch=h;msgid=2;time=2030-01-01T00:00:01.000Z :anna!a@h PRIVMSG #c :missed",
            "BATCH -h",
        ],
    );
    assert_eq!(session.buffer("#c").unwrap().unread, 1);
}

#[test]
fn older_messages_go_before_all_but_what_was_never_sent() {
    let message = |id: i64, delivery| ChatMessage {
        id,
        time: id * 10,
        own: true,
        msgid: Some(id.to_string()),
        delivery,
        ..ChatMessage::default()
    };
    let mut session = session(None);
    let saved = SavedBuffer { name: "#c".into(), ..SavedBuffer::default() };
    let known = vec![message(5, Delivery::Confirmed), message(6, Delivery::Confirmed)];
    session.restore("#c", saved, known, vec![message(3, Delivery::Unknown)]);
    assert_eq!(session.oldest("#c"), Some((50, 5)), "the lost one says nothing about the database");
    session.add_older("#c", vec![message(2, Delivery::Confirmed), message(4, Delivery::Confirmed)]);
    let ids: Vec<i64> = session.buffer("#c").unwrap().messages.iter().map(|m| m.id).collect();
    assert_eq!(ids, [2, 3, 4, 5, 6]);
}

#[test]
fn operators_are_marked() {
    let mut session = online();
    let marked = |session: &Session| session.members("#c").iter().filter(|m| m.oper).count();
    assert_eq!(marked(&session), 0);
    receive(&mut session, &["@draft/oper :anna!a@h PRIVMSG #c :hi"]);
    assert_eq!(marked(&session), 1);
    receive(
        &mut session,
        &["@draft/oper :eve!a@h JOIN #c * :Eve", ":s 353 me = #c :@me +anna eve", ":s 366 me #c :End"],
    );
    assert_eq!(marked(&session), 2, "the names say nothing about it");
}

#[test]
fn silence_and_the_archive() {
    let mut session = online();
    let place = |session: &Session| session.buffer("#c").unwrap().place.clone();
    let mentions = |session: &mut Session| session.take_changes().notices.len();
    session
        .arrange("#c", Arrange { folder: Some(" Work ".into()), archived: Some(true), ..Default::default() });
    session.arrange("#c", Arrange { mute: Some(60), ..Default::default() });
    let saved = session.take_changes().store;
    assert!(matches!(saved.last(), Some(StoreOp::Arrange { place, .. }) if place.folder == "Work"));
    receive(&mut session, &["@msgid=1 :anna!a@h PRIVMSG #c :hi me"]);
    assert_eq!(mentions(&mut session), 0);
    assert!(place(&session).archived, "what is silent stays where it is");
    // After an hour.
    session.tick(time::now() + 61 * 60_000);
    assert_eq!(place(&session).muted, 0);
    receive(&mut session, &["@msgid=2 :anna!a@h PRIVMSG #c :hi me"]);
    assert_eq!(mentions(&mut session), 1);
    assert!(!place(&session).archived);
    receive(&mut session, &["@msgid=3 :anna!a@h PRIVMSG #c :hi all"]);
    assert_eq!(mentions(&mut session), 0);
    session.arrange("#c", Arrange { every: Some(true), ..Default::default() });
    receive(&mut session, &["@msgid=4 :anna!a@h PRIVMSG #c :hi all"]);
    assert_eq!(mentions(&mut session), 1);
    session.arrange("", Arrange { favorite: Some(true), ..Default::default() });
    assert!(!session.buffer("").unwrap().place.favorite);
}
