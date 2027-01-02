//! Running the server as its operator.

use ferrix_core::{AccountChange, AccountFacts, BanKind, Online, ServerBan, StaffAnswer, StaffQuestion};

use super::{Answer, Client, Command, Enroll, FAST, Outcome, Question, Secret, Server};

const STAFF: &str = r#"
[account_registration]
verification = "none"
[[operator_classes]]
name = "helper"
privileges = ["kill", "kline", "inspect"]
[[operators]]
name = "sam"
password = "a long secret"
[[operators]]
name = "helper"
password = "a long secret"
class = "helper"
"#;

impl Client {
    fn staff<T>(&mut self, question: StaffQuestion, fits: impl Fn(&StaffAnswer) -> Option<T>) -> T {
        let found = |a: &Answer| matches!(a, Answer::Staff(answer) if fits(answer).is_some());
        match self.ask(Question::Staff(question), found) {
            Answer::Staff(answer) => fits(&answer).unwrap(),
            _ => unreachable!(),
        }
    }

    fn order(&mut self, question: StaffQuestion, what: &str) -> Outcome {
        let fits = |a: &Answer| matches!(a, Answer::Done { what: w, .. } if *w == what);
        match self.ask(Question::Staff(question), fits) {
            Answer::Done { outcome, .. } => outcome,
            _ => unreachable!(),
        }
    }

    fn done(&mut self, question: StaffQuestion, what: &str) {
        let outcome = self.order(question, what);
        assert!(matches!(outcome, Outcome::Done { .. }), "{what}: {outcome:?}");
    }

    fn refused(&mut self, question: StaffQuestion, what: &str) -> String {
        match self.order(question, what) {
            Outcome::Refused { code, .. } => code,
            done @ Outcome::Done { .. } => panic!("{what}: {done:?}"),
        }
    }

    fn enter(&mut self, name: &str) {
        let password = Secret::new("a long secret");
        self.done(StaffQuestion::Enter { name: name.into(), password }, "staff-entered");
        self.until("the rights", |c| c.networks[0].staff && c.may("kill"));
    }

    fn may(&self, command: &str) -> bool {
        self.networks[0].commands.iter().any(|c| c == command)
    }

    fn users(&mut self, text: &str) -> Vec<Online> {
        self.staff(StaffQuestion::Users { text: text.into() }, |a| match a {
            StaffAnswer::Users { users, .. } => Some(users.clone()),
            _ => None,
        })
    }

    fn bans(&mut self, wanted: BanKind) -> Option<Vec<ServerBan>> {
        self.staff(StaffQuestion::Bans, |a| match a {
            StaffAnswer::Bans { kind, bans } if *kind == wanted => Some(bans.clone()),
            _ => None,
        })
    }

    fn facts(&mut self, name: &str) -> AccountFacts {
        self.staff(StaffQuestion::Account { name: name.into() }, |a| match a {
            StaffAnswer::Account(facts) => Some(facts.clone()),
            _ => None,
        })
    }
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn an_operator_runs_the_server() {
    let server = Server::start(&format!("{FAST}\n{STAFF}"));
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test", "#closed"]);

    // Somebody without the rights gets nothing done, and sees no address.
    assert!(!alice.networks[0].staff && !alice.may("kill"));
    let kill = || StaffQuestion::Kill { nick: "bob".into(), reason: "Test".into() };
    assert_eq!(alice.refused(kill(), "staff-killed"), "481");
    assert!(alice.users("bob")[0].address.is_none());
    assert_eq!(alice.bans(BanKind::Kline), None);
    let wrong = StaffQuestion::Enter { name: "sam".into(), password: Secret::new("no") };
    assert_eq!(alice.refused(wrong, "staff-entered"), "464");

    alice.enter("sam");
    let counts = alice.staff(StaffQuestion::Overview { all: true }, |a| match a {
        StaffAnswer::Counts(counts) => Some(*counts),
        _ => None,
    });
    assert_eq!((counts.users, counts.operators, counts.channels), (Some(2), Some(1), Some(2)));
    alice.until("the version", |c| {
        c.answers.iter().any(|a| matches!(a, Answer::Staff(StaffAnswer::Version { version }) if version.starts_with("ferrixd")))
    });
    alice.until("the servers", |c| {
        c.answers.iter().any(|a| {
            matches!(a, Answer::Staff(StaffAnswer::Servers { servers }) if servers[0].name == "irc.test.local")
        })
    });
    assert!(alice.answers.iter().any(|a| matches!(a, Answer::Staff(StaffAnswer::Uptime { .. }))));
    let users = alice.users("BOB");
    assert_eq!(users[0].address.as_deref(), Some("127.0.0.1"));
    assert_eq!((users.len(), users[0].account.as_deref(), users[0].operator), (1, Some("bob"), false));

    // Events come apart from the conversations.
    alice.done(StaffQuestion::Watch { topics: vec!["ban".into(), "kill".into()] }, "staff-watched");
    let ban = |mask: &str, kind| StaffQuestion::Ban {
        kind,
        mask: mask.into(),
        reason: "No spam here".into(),
        minutes: Some(90),
        force: false,
    };
    assert_eq!(alice.refused(ban("*!*@*", BanKind::Kline), "staff-banned"), "TOO_WIDE");
    alice.done(ban("eve!*@*", BanKind::Kline), "staff-banned");
    alice.until("the event", |c| {
        c.answers.iter().any(|a| {
            matches!(a, Answer::Staff(StaffAnswer::Event { topic, text, .. }) if topic == "ban" && text.contains("eve!*@*"))
        })
    });
    let bans = alice.bans(BanKind::Kline).unwrap();
    assert_eq!((bans[0].mask.as_str(), bans[0].reason.as_str()), ("eve!*@*", "No spam here"));
    assert!(bans[0].ends.is_some_and(|ends| (5000..=5400).contains(&ends)), "{bans:?}");
    alice.done(ban("192.0.2.0/24", BanKind::Dline), "staff-banned");
    assert_eq!(alice.bans(BanKind::Dline).unwrap()[0].mask, "192.0.2.0/24");
    alice.done(ban("*!*@bad.example", BanKind::Gline), "staff-banned");
    assert_eq!(alice.bans(BanKind::Gline).unwrap()[0].mask, "*!*@bad.example");
    let lift = || StaffQuestion::Lift { kind: BanKind::Kline, mask: "eve!*@*".into() };
    alice.done(lift(), "staff-lifted");
    assert_eq!(alice.refused(lift(), "staff-lifted"), "NOT_FOUND");
    let preview = StaffQuestion::Preview { kind: BanKind::Kline, mask: "bob!*@*".into() };
    let hits = alice.staff(preview, |a| match a {
        StaffAnswer::Preview { hits, .. } => hits.clone(),
        _ => None,
    });
    assert_eq!(hits, ["bob"]);

    // Channels, hosts and announcements.
    bob.write("#closed", "/mode +i");
    alice.engine.send(Command::Ask {
        network: alice.networks[0].id,
        question: Question::Staff(StaffQuestion::TakeChannel { channel: "#closed".into() }),
    });
    alice.until("the channel", |c| c.buffers.iter().any(|b| b.name == "#closed" && b.joined));
    alice.done(StaffQuestion::Host { nick: "bob".into(), host: "friend.example".into() }, "staff-host");
    assert_eq!(alice.users("bob")[0].host, "friend.example");
    let bad = StaffQuestion::Host { nick: "bob".into(), host: "no good".into() };
    alice.refused(bad, "staff-host");
    alice.done(StaffQuestion::Announce { text: "Back\nsoon".into() }, "staff-announced");
    bob.until("the announcement", |c| {
        c.notices.iter().any(|n| matches!(n, super::Notice::Wallops { text, .. } if text == "Back soon"))
    });
    alice.done(StaffQuestion::Rehash, "staff-rehashed");
    let nowhere = StaffQuestion::Connect { server: "no.example".into() };
    assert!(matches!(alice.refused(nowhere, "staff-connected").as_str(), "402" | "NOT_FOUND"));
    let nowhere = StaffQuestion::Disconnect { server: "no.example".into() };
    assert_eq!(alice.refused(nowhere, "staff-disconnected"), "402");

    // Accounts: those of the configuration can only be looked at.
    let facts = alice.facts("bob");
    assert!(facts.found && !facts.kind.is_empty(), "{facts:?}");
    assert!(!alice.facts("nobody").found);
    let change = StaffQuestion::ChangeAccount { name: "bob".into(), change: AccountChange::Delete };
    assert_eq!(alice.refused(change, "staff-deleted"), "ACCOUNT_READONLY");

    alice.done(kill(), "staff-killed");
    bob.until("the end", |c| c.phase() != super::Phase::Online);

    alice.engine.send(Command::Ask {
        network: alice.networks[0].id,
        question: Question::Staff(StaffQuestion::Leave),
    });
    alice.until("no rights", |c| !c.networks[0].staff && !c.may("kill"));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_helper_may_do_less_and_the_end_needs_the_password() {
    let server = Server::start(&format!("{FAST}\n{STAFF}"));
    let mut alice = Client::online(&server, "alice", &[]);
    alice.enter("helper");
    assert!(alice.may("kline") && !alice.may("gline") && !alice.may("rehash") && !alice.may("die"));
    assert_eq!(alice.refused(StaffQuestion::Rehash, "staff-rehashed"), "NO_PRIVILEGE");
    assert!(alice.facts("bob").refused);

    let mut bob = Client::online(&server, "bob", &[]);
    bob.enter("sam");
    let stop = |password: &str| StaffQuestion::Stop { restart: false, password: Secret::new(password) };
    assert_eq!(bob.refused(stop("wrong"), "staff-stopped"), "464");
    bob.done(stop("a long secret"), "staff-stopped");
    alice.until("the end", |c| c.phase() != super::Phase::Online);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn an_operator_looks_after_accounts() {
    let server = Server::start(&format!("{FAST}\n{STAFF}"));
    let mut alice = Client::online(&server, "alice", &[]);
    let config = super::NetworkConfig { account: "dora".into(), ..alice.networks[0].config.clone() };
    let password = Secret::new("correct horse");
    let step = Enroll::Register { account: "dora".into(), email: String::new(), password };
    alice.engine.send(Command::Enroll { config: config.clone(), step });
    alice.until("the account", |c| !c.enrolled.is_empty());

    alice.enter("sam");
    let change = |change| StaffQuestion::ChangeAccount { name: "dora".into(), change };
    let new = Secret::new("another battery staple");
    alice.done(change(AccountChange::Password { new }), "staff-password");
    alice.done(change(AccountChange::Email { address: "dora@example.org".into() }), "staff-email");
    alice.done(change(AccountChange::Confirm), "staff-confirmed");
    let facts = alice.facts("dora");
    assert_eq!((facts.kind.as_str(), facts.email.as_str()), ("self-registered", "dora@example.org"));
    alice.done(change(AccountChange::Email { address: String::new() }), "staff-email");
    assert_eq!(alice.facts("dora").email, "");
    let fingerprint = "00".repeat(32);
    alice.refused(change(AccountChange::RemoveCertificate { fingerprint }), "staff-certificate");

    // The new password counts.
    let mut dora = Client::new(super::Settings::default());
    dora.add_config(super::NetworkConfig { nick: "dora".into(), ..config }, "another battery staple", &[]);
    dora.until("online", |c| c.phase() == super::Phase::Online);
    assert_eq!(dora.networks[0].account.as_deref(), Some("dora"));

    alice.done(change(AccountChange::Delete), "staff-deleted");
    assert!(!alice.facts("dora").found);
}
