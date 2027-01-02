//! Passkeys through a real server, with a device that is only a program.

use std::sync::{Arc, Mutex};

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use ferrix_core::passkey::{KeyHolder, KeyProblem, Made, Make, SecurityKey, Sign, Signed};

use super::{
    Answer, Client, Command, Enroll, Enrolled, NetworkConfig, Outcome, Phase, Purpose, Question, Secret,
    Server, Settings, Source, free_port,
};

const PASSKEYS: &str = r#"
    [account_registration]
    [passkeys]
    enabled = true
    rp_id = "localhost"
    origins = ["https://localhost"]
"#;

struct Entry {
    rp: String,
    id: Vec<u8>,
    user: Vec<u8>,
    pair: EcdsaKeyPair,
    used: u32,
}

/// Keeps its passkeys as long as it is there, and wants the PIN 1234.
#[derive(Default)]
struct Device(Mutex<Vec<Entry>>);

impl Device {
    /// The domain, that the person is there and known, and how often it signed.
    fn head(rp: &str, flags: u8, count: u32) -> Vec<u8> {
        [digest(&SHA256, rp.as_bytes()).as_ref(), &[flags], &count.to_be_bytes()].concat()
    }

    fn check(pin: &Secret) -> Result<(), KeyProblem> {
        if pin.expose() == "1234" { Ok(()) } else { Err(KeyProblem::new("PIN_WRONG")) }
    }
}

impl SecurityKey for Device {
    fn make(&self, make: &Make) -> Result<Made, KeyProblem> {
        Self::check(&make.pin)?;
        let mut entries = self.0.lock().unwrap();
        if entries.iter().any(|entry| make.exclude.contains(&entry.id)) {
            return Err(KeyProblem::new("ALREADY"));
        }
        let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
        let id = digest(&SHA256, pair.public_key().as_ref()).as_ref().to_vec();
        let (x, y) = pair.public_key().as_ref()[1..].split_at(32);
        let cose = [b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20", x, b"\x22\x58\x20", y].concat();
        let length = u16::try_from(id.len()).unwrap().to_be_bytes();
        let auth_data = [&Self::head(&make.rp, 0x45, 0)[..], &[0; 16], &length, &id, &cose].concat();
        entries.push(Entry { rp: make.rp.clone(), id, user: make.user_id.clone(), pair, used: 0 });
        Ok(Made { auth_data })
    }

    fn sign(&self, sign: &Sign) -> Result<Signed, KeyProblem> {
        Self::check(&sign.pin)?;
        let mut entries = self.0.lock().unwrap();
        let fits = |entry: &&mut Entry| {
            entry.rp == sign.rp && (sign.allow.is_empty() || sign.allow.contains(&entry.id))
        };
        let entry = entries.iter_mut().find(fits).ok_or(KeyProblem::new("UNKNOWN_HERE"))?;
        entry.used += 1;
        let auth_data = Self::head(&sign.rp, 0x05, entry.used);
        let signed = [&auth_data, digest(&SHA256, &sign.client_data).as_ref()].concat();
        let signature = entry.pair.sign(&SystemRandom::new(), &signed).unwrap().as_ref().to_vec();
        Ok(Signed { id: entry.id.clone(), auth_data, signature, user_id: Some(entry.user.clone()) })
    }
}

fn enroll(client: &mut Client, config: &NetworkConfig, step: Enroll) -> Enrolled {
    client.enrolled.clear();
    client.engine.send(Command::Enroll { config: config.clone(), step });
    client.until("the end", |c| !c.enrolled.is_empty());
    client.enrolled.remove(0)
}

fn login(client: &mut Client, config: &NetworkConfig, account: &str, pin: &str) -> Enrolled {
    enroll(client, config, Enroll::Passkey { account: account.into(), pin: Secret::new(pin), own: false })
}

#[track_caller]
fn refused(result: &Enrolled, wanted: &str) {
    assert!(
        matches!(result, Enrolled::Answer(Outcome::Refused { code, .. }) if code == wanted),
        "{result:?}"
    );
}

fn code(answer: &Answer) -> &str {
    match answer {
        Answer::Done { outcome: Outcome::Done { code } | Outcome::Refused { code, .. }, .. } => code,
        _ => panic!("{answer:?}"),
    }
}

fn list(client: &mut Client) -> Vec<ferrix_core::passkey::Passkey> {
    let answer = client.ask(Question::Passkeys, |a| matches!(a, Answer::Passkeys { .. }));
    let Answer::Passkeys { passkeys: Some(passkeys) } = answer else { panic!("{answer:?}") };
    passkeys
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_passkey_logs_in() {
    let port = free_port();
    let server = Server::start(&format!(
        r#"{PASSKEYS}
        [web]
        bind = "127.0.0.1:{port}"
        public_url = "https://localhost:{port}"
        [filehost]
        enabled = true
        [filehost.storage]
        kind = "local"
        path = "uploads"
        "#
    ));
    let pin = Client::online(&server, "bob", &[]).networks[0].config.pin;
    let config = NetworkConfig {
        host: "localhost".into(),
        port: server.tls,
        nick: "dora".into(),
        account: "dora".into(),
        pin,
        ..NetworkConfig::default()
    };
    let device = Arc::new(Device::default());
    let mut dora = Client::new(Settings::default());
    refused(&login(&mut dora, &config, "dora", ""), "NO_KEY");
    dora.engine.send(Command::UseKey(KeyHolder(device.clone())));
    let Enrolled::Terms(terms) = enroll(&mut dora, &config, Enroll::Ask) else { panic!() };
    assert!(terms.passkeys);
    let register = Enroll::Register {
        account: "dora".into(),
        email: String::new(),
        password: Secret::new("ganz-geheim-1"),
    };
    assert!(matches!(enroll(&mut dora, &config, register), Enrolled::Answer(Outcome::Done { .. })));
    dora.add_config(config.clone(), "ganz-geheim-1", &["#test"]);
    dora.until("logged in", |c| c.networks.first().is_some_and(|n| n.phase == Phase::Online));

    assert_eq!(list(&mut dora), []);
    let done = |a: &Answer| matches!(a, Answer::Done { .. });
    let add =
        |pin: &str| Question::AddPasskey {
            name: "Mein Schlüssel".into(), pin: Secret::new(pin), own: false
        };
    assert_eq!(code(&dora.ask(add("0000"), done)), "PIN_WRONG");
    assert_eq!(code(&dora.ask(add("1234"), done)), "PASSKEY_ADDED");
    let passkeys = list(&mut dora);
    assert_eq!(passkeys[0].name, "Mein Schlüssel");
    // In milliseconds: after 2020 and before 2100.
    assert!((1_577_836_800_000..4_102_444_800_000).contains(&passkeys[0].created));
    assert!(passkeys[0].last_used == 0 && !passkeys[0].synced, "{passkeys:?}");
    assert_eq!(code(&dora.ask(add("1234"), done)), "ALREADY");
    let id = passkeys[0].id.clone();
    let rename = Question::RenamePasskey { id: id.clone(), name: "Blauer Schlüssel".into() };
    assert_eq!(code(&dora.ask(rename, done)), "PASSKEY_RENAMED");
    assert_eq!(list(&mut dora)[0].name, "Blauer Schlüssel");

    // Another computer, which never saw the password.
    let mut other = Client::new(Settings::default());
    other.engine.send(Command::UseKey(KeyHolder(device.clone())));
    refused(&login(&mut other, &config, "dora", "0000"), "PIN_WRONG");
    for name in ["", "dora"] {
        let result = login(&mut other, &config, name, "1234");
        assert!(matches!(&result, Enrolled::Login { account, .. } if account == "dora"), "{result:?}");
    }
    let Enrolled::Login { token, .. } = login(&mut other, &config, "", "1234") else { panic!() };
    other.add_config(config.clone(), token.expose(), &["#test"]);
    other.until("logged in", |c| {
        c.networks.first().is_some_and(|n| n.phase == Phase::Online && n.account.as_deref() == Some("dora"))
    });
    assert!(list(&mut other)[0].last_used > 0);
    // Files go up with the token as well.
    other.until("the channel", |c| c.buffer("#test").is_some_and(|b| b.joined));
    other.open("#test");
    let source =
        Source::Data { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"a".to_vec()) };
    let purpose = Purpose::Message { buffer: other.id("#test"), voice: None };
    other.engine.send(Command::Upload { source, purpose });
    other.until("the link", |c| c.messages.iter().any(|m| m.text.contains("#fxe1.f.")));
    other.reconnect();
    other.until("again", |c| c.phase() == Phase::Online);
    // This ends all tokens, but this device gets another one.
    assert_eq!(code(&other.ask(Question::EndLogins, done)), "LOGINTOKEN_REVOKED");
    list(&mut other);
    other.reconnect();
    other.until("still", |c| c.phase() == Phase::Online);
    // The first token is worth nothing now.
    let mut thief = Client::new(Settings::default());
    thief.add_config(config.clone(), token.expose(), &[]);
    thief.until("the refusal", |c| matches!(c.problem(), Some(super::Problem::LoginRefused(_))));

    assert_eq!(code(&other.ask(Question::RemovePasskey { id }, done)), "PASSKEY_REMOVED");
    assert_eq!(list(&mut other), []);
    refused(&login(&mut other, &config, "", "1234"), "LOGIN_REFUSED");
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn an_account_needs_no_password_and_no_other_device() {
    let server = Server::start(PASSKEYS);
    let pin = Client::online(&server, "bob", &[]).networks[0].config.pin;
    let config = NetworkConfig {
        host: "localhost".into(),
        port: server.tls,
        nick: "dora".into(),
        account: "dora".into(),
        pin,
        ..NetworkConfig::default()
    };
    let mut dora = Client::new(Settings::default());
    let code_for_later = ferrix_core::passkey::recovery_code().unwrap();
    let password = code_for_later.clone();
    let register = Enroll::Register { account: "dora".into(), email: String::new(), password };
    assert!(matches!(enroll(&mut dora, &config, register), Enrolled::Answer(Outcome::Done { .. })));
    let add = |password: &str| Enroll::AddPasskey {
        account: "dora".into(),
        password: Secret::new(password),
        name: "Laptop".into(),
        pin: Secret::default(),
        own: true,
    };
    refused(&enroll(&mut dora, &config, add("falsch-falsch")), "LOGIN_REFUSED");
    let Enrolled::Login { account, token } = enroll(&mut dora, &config, add(code_for_later.expose())) else {
        panic!("no login")
    };
    assert_eq!(account, "dora");
    dora.add_config(config.clone(), token.expose(), &[]);
    dora.until("online", |c| c.networks.first().is_some_and(|n| n.phase == Phase::Online && n.passwordless));
    let keys = list(&mut dora);
    assert_eq!((keys[0].name.as_str(), keys[0].here, keys.len()), ("Laptop", true, 1));

    // Later, for as long as the passkey is there.
    let own = |account: &str| Enroll::Passkey { account: account.into(), pin: Secret::default(), own: true };
    for name in ["", "dora"] {
        let result = enroll(&mut dora, &config, own(name));
        assert!(matches!(&result, Enrolled::Login { account, .. } if account == "dora"), "{result:?}");
    }
    let done = |a: &Answer| matches!(a, Answer::Done { .. });
    let again = Question::AddPasskey { name: String::new(), pin: Secret::default(), own: true };
    assert_eq!(code(&dora.ask(again, done)), "ALREADY");
    let remove = Question::RemovePasskey { id: keys[0].id.clone() };
    assert_eq!(code(&dora.ask(remove, done)), "PASSKEY_REMOVED");
    assert_eq!(list(&mut dora), []);
    refused(&enroll(&mut dora, &config, own("")), "NONE_HERE");
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_passkey_that_the_server_refuses_does_not_stay() {
    // As on a server whose web page is somewhere else.
    let server = Server::start(&PASSKEYS.replace("[\"https://localhost\"]", "[\"https://localhost:8443\"]"));
    let guest = Client::online(&server, "bob", &[]).networks[0].config.clone();
    let config = NetworkConfig { nick: "dora".into(), account: "dora".into(), ..guest };
    let mut dora = Client::new(Settings::default());
    let password = ferrix_core::passkey::recovery_code().unwrap();
    let register =
        Enroll::Register { account: "dora".into(), email: String::new(), password: password.clone() };
    assert!(matches!(enroll(&mut dora, &config, register), Enrolled::Answer(Outcome::Done { .. })));
    let own = || Enroll::Passkey { account: String::new(), pin: Secret::default(), own: true };
    let add = Enroll::AddPasskey {
        account: "dora".into(),
        password: password.clone(),
        name: String::new(),
        pin: Secret::default(),
        own: true,
    };
    let result = enroll(&mut dora, &config, add);
    let text = match &result {
        Enrolled::Answer(Outcome::Refused { text, .. }) => text.as_str(),
        _ => "",
    };
    assert!(text.contains("origin not allowed"), "{result:?}");
    refused(&enroll(&mut dora, &config, own()), "NONE_HERE");

    // The same on a connection that is there already.
    dora.add_config(config.clone(), password.expose(), &[]);
    dora.until("online", |c| c.networks.first().is_some_and(|n| n.phase == Phase::Online));
    let add = Question::AddPasskey { name: String::new(), pin: Secret::default(), own: true };
    let done = dora.ask(add, |a| matches!(a, Answer::Done { what: "passkey-added", .. }));
    assert_ne!(code(&done), "PASSKEY_ADDED");
    refused(&enroll(&mut dora, &config, own()), "NONE_HERE");
}
