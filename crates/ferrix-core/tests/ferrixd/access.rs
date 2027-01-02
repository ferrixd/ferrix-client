//! Other ways in: through a proxy, with a certificate, with a token.

use std::sync::{Arc, Mutex};

use ferrix_core::settings::{Proxy, ProxyKind};
use ferrix_core::{ClientCertificate, Route};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::{
    Answer, Certify, Client, Command, Enroll, Enrolled, Method, NetworkConfig, Outcome, Phase, Problem,
    Question, Secret, Server, Settings, free_port,
};

/// No DNS knows it, only the proxy.
const HOST: &str = "irc.ferrix.test";

/// Runs something in the background until the test ends.
fn background(task: impl Future<Output = ()> + Send + 'static) {
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(task);
    });
}

async fn text(stream: &mut TcpStream) -> String {
    let mut text = vec![0; stream.read_u8().await.unwrap().into()];
    stream.read_exact(&mut text).await.unwrap();
    String::from_utf8(text).unwrap()
}

/// The names of those who came, and where they wanted to go.
type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// A proxy that leads everybody to `port` here.
fn proxy(port: u16) -> (u16, Seen) {
    let here = free_port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let notes = Arc::clone(&seen);
    let listener = std::net::TcpListener::bind(("127.0.0.1", here)).unwrap();
    listener.set_nonblocking(true).unwrap();
    background(async move {
        let listener = TcpListener::from_std(listener).unwrap();
        while let Ok((mut stream, _)) = listener.accept().await {
            let notes = Arc::clone(&notes);
            tokio::spawn(async move {
                let mut hello = [0; 3];
                stream.read_exact(&mut hello).await.unwrap();
                assert_eq!(hello, [5, 1, 2], "every connection has a name");
                stream.write_all(&[5, 2]).await.unwrap();
                stream.read_u8().await.unwrap();
                let (name, _) = (text(&mut stream).await, text(&mut stream).await);
                stream.write_all(&[1, 0]).await.unwrap();
                let mut head = [0; 4];
                stream.read_exact(&mut head).await.unwrap();
                assert_eq!(head[3], 3, "the proxy gets the name, and no address");
                let host = text(&mut stream).await;
                stream.read_u16().await.unwrap();
                notes.lock().unwrap().push((name, host));
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
                let mut server = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut server).await;
            });
        }
    });
    (here, seen)
}

fn tor(port: u16, all: bool) -> Settings {
    let mut settings = Settings::default();
    settings.network.proxy =
        Proxy { kind: ProxyKind::Tor, address: format!("127.0.0.1:{port}"), all, ..Proxy::default() };
    settings
}

fn alice(server: &Server, host: &str) -> NetworkConfig {
    NetworkConfig {
        host: host.into(),
        port: server.tls,
        nick: "alice".into(),
        account: "alice".into(),
        ..NetworkConfig::default()
    }
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn everything_goes_through_the_proxy() {
    let server = Server::start("[calls]\nenabled = true\n[account_registration]");
    let (port, seen) = proxy(server.tls);
    let mut client = Client::new(tor(port, true));
    client.add_config(alice(&server, HOST), "correct horse", &["#a"]);
    client.confirm_certificate();
    client.until("online", |c| c.phase() == Phase::Online);
    assert!(client.networks[0].proxied);
    // A call would show the address of this device to others.
    assert!(!client.networks[0].caps.iter().any(|cap| cap == "ferrix.chat/calls"));
    assert!(!client.calls.available);

    let config = client.networks[0].config.clone();
    client.engine.send(Command::Enroll { config: config.clone(), step: Enroll::Ask });
    client.until("the terms", |c| matches!(c.enrolled.first(), Some(Enrolled::Terms(terms)) if terms.open));
    client.add_config(config, "correct horse", &[]);
    client.until("both", |c| c.networks.len() == 2 && c.networks.iter().all(|n| n.phase == Phase::Online));
    let seen = || seen.lock().unwrap().clone();
    assert!(seen().iter().all(|(_, host)| host == HOST));
    let mut names: Vec<String> = seen().into_iter().map(|(name, _)| name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 3, "one way for each network, and one for the question");

    // Without the proxy, the name would be looked up: it is not found.
    client.engine.send(Command::Settings(Box::default()));
    client.until("no way", |c| c.networks.iter().all(|n| n.problem == Some(Problem::HostNotFound)));
    assert!(!client.networks[0].proxied);
    client.engine.send(Command::Settings(Box::new(tor(port, true))));
    client.until("back", |c| c.networks.iter().all(|n| n.phase == Phase::Online));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn nothing_goes_around_the_proxy() {
    let server = Server::start("");
    let (port, seen) = proxy(server.tls);
    let mut client = Client::new(Settings::default());
    let config = NetworkConfig { route: Route::Proxy, ..alice(&server, HOST) };
    client.add_config(config.clone(), "correct horse", &[]);
    client.until("the problem", |c| c.problem() == Some(Problem::NeedsProxy));
    // Only this network wants it.
    client.engine.send(Command::Settings(Box::new(tor(port, false))));
    client.confirm_certificate();
    client.until("online", |c| c.phase() == Phase::Online);
    assert!(!seen.lock().unwrap().is_empty());

    let mut other = Client::new(Settings::default());
    other.add_config(NetworkConfig { host: "abc.onion".into(), ..config.clone() }, "x", &[]);
    other.until("the problem", |c| c.problem() == Some(Problem::NeedsProxy));
    let direct = NetworkConfig { host: "abc.onion".into(), route: Route::Direct, ..config };
    let mut other = Client::new(tor(port, true));
    other.add_config(direct, "x", &[]);
    other.until("the problem", |c| c.problem() == Some(Problem::NeedsProxy));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_certificate_takes_the_place_of_the_password() {
    let server = Server::start("[account_registration]");
    let mut client = Client::new(Settings::default());
    // Accounts in the configuration of the server cannot be changed.
    let config = NetworkConfig { nick: "dora".into(), account: "dora".into(), ..alice(&server, "localhost") };
    client.add_config(config, "correct horse", &[]);
    client.confirm_certificate();
    client.until("the refusal", |c| matches!(c.problem(), Some(Problem::LoginRefused(_))));
    let config = client.networks[0].config.clone();
    let password = Secret::new("correct horse");
    let step = Enroll::Register { account: "dora".into(), email: String::new(), password };
    client.engine.send(Command::Enroll { config: config.clone(), step });
    client.until("the account", |c| !c.enrolled.is_empty());
    client.reconnect();
    client.until("online", |c| c.phase() == Phase::Online);

    let done = |what: &'static str| move |answer: &Answer| matches!(answer, Answer::Done { what: it, .. } if *it == what);
    let add = Question::AddCertificate { fingerprint: String::new() };
    let answer = client.ask(add, done("certificate-added"));
    assert!(matches!(answer, Answer::Done { outcome: Outcome::Done { .. }, .. }), "{answer:?}");
    client.until("the method", |c| c.networks[0].config.method == Method::External);
    let own = client.networks[0].certificate.unwrap().to_string();

    // The password does not matter any more.
    let (id, config) = (client.networks[0].id, client.networks[0].config.clone());
    let password = Some(Secret::new("wrong"));
    // First away: a new connection can be there before anybody sees the gap.
    client.engine.send(Command::Disconnect(id));
    client.until("gone", |c| c.phase() == Phase::Offline);
    client.engine.send(Command::UpdateNetwork { id, config, password, certificate: Certify::Keep });
    client.until("online again", |c| c.phase() == Phase::Online);
    assert_eq!(client.networks[0].account.as_deref(), Some("dora"));

    let list = |answer: &Answer| matches!(answer, Answer::Certificates { .. });
    let plain = |text: &str| text.replace(':', "").to_lowercase();
    let Answer::Certificates { certificates: Some(all) } = client.ask(Question::Certificates, list) else {
        panic!("no list")
    };
    assert_eq!(all.iter().map(|it| plain(it)).collect::<Vec<_>>(), [plain(&own)]);

    let remove = Question::RemoveCertificate { fingerprint: all[0].clone() };
    client.ask(remove, done("certificate-removed"));
    client.until("the method", |c| {
        c.networks[0].config.method == Method::Auto && c.networks[0].certificate.is_none()
    });

    // One that the server does not know does not let in.
    let config = NetworkConfig { method: Method::External, ..client.networks[0].config.clone() };
    let update =
        |certificate| Command::UpdateNetwork { id, config: config.clone(), password: None, certificate };
    client.engine.send(update(Certify::Keep));
    client.until("the problem", |c| c.problem() == Some(Problem::CertificateMissing));
    client.engine.send(update(Certify::Use(ClientCertificate::make().unwrap())));
    client.until("the refusal", |c| matches!(c.problem(), Some(Problem::LoginRefused(_))));
}

/// A service that knows the token `good-<name>`, with the certificate of the
/// server.
fn provider(port: u16, server: &Server) {
    let read = |name: &str| std::fs::read(server.dir.path().join(name)).unwrap();
    let certificate = CertificateDer::from_pem_slice(&read("cert.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_slice(&read("key.pem")).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    background(async move {
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::from_std(listener).unwrap();
        while let Ok((stream, _)) = listener.accept().await {
            let Ok(mut stream) = acceptor.accept(stream).await else { continue };
            let (mut request, mut part) = (String::new(), [0; 4096]);
            while !request.contains("token=") {
                let size = stream.read(&mut part).await.unwrap();
                request += std::str::from_utf8(&part[..size]).unwrap();
            }
            let token = request.split("token=").nth(1).unwrap().split('&').next().unwrap();
            let answer = token.strip_prefix("good-").map_or(r#"{"active":false}"#.to_owned(), |name| {
                format!(r#"{{"active":true,"aud":"irc","preferred_username":"{name}","exp":99999999999}}"#)
            });
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
            stream.write_all(answer.as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
        }
    });
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_token_of_a_central_login_lets_in() {
    let port = free_port();
    let server = Server::start(&format!(
        r#"
        [external_auth]
        create_accounts = true
        [external_auth.oauth]
        introspection_url = "https://localhost:{port}/introspect"
        client_id = "ferrixd"
        client_secret_env = "FERRIX_TEST_SFU"
        audience = "irc"
        ca_file = "cert.pem"
        "#
    ));
    provider(port, &server);
    let mut client = Client::new(Settings::default());
    let config = NetworkConfig {
        nick: "erin".into(),
        account: String::new(),
        method: Method::Token,
        ..alice(&server, "localhost")
    };
    client.add_config(config, "", &[]);
    client.until("the problem", |c| c.problem() == Some(Problem::PasswordMissing));
    let id = client.networks[0].id;
    let with = |client: &mut Client, token: &str| {
        let (config, password) = (client.networks[0].config.clone(), Some(Secret::new(token)));
        client.engine.send(Command::UpdateNetwork { id, config, password, certificate: Certify::Keep });
    };
    with(&mut client, "bad");
    client.confirm_certificate();
    client.until("the refusal", |c| matches!(c.problem(), Some(Problem::LoginRefused(_))));
    // Long enough for several lines.
    with(&mut client, &format!("good-erin{}", "=".repeat(900)));
    client.until("the refusal", |c| matches!(c.problem(), Some(Problem::LoginRefused(_))));
    with(&mut client, "good-erin");
    client.until("online", |c| c.phase() == Phase::Online);
    assert_eq!(client.networks[0].account.as_deref(), Some("erin"));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn messages_are_forgotten_here() {
    let server = Server::start("");
    let mut client = Client::online(&server, "alice", &["#a", "#b"]);
    for (key, text) in [("#a", "one"), ("#b", "two")] {
        client.open(key);
        client.write(key, text);
        client.until("the text", |c| c.texts() == [text]);
        client.until("the confirmation", |c| {
            c.find(text).is_some_and(|m| m.delivery == ferrix_core::Delivery::Confirmed)
        });
    }
    client.engine.send(Command::ForgetMessages(Some(client.id("#b"))));
    client.until("nothing", |c| c.messages.is_empty());
    client.engine.send(Command::Search("one".into()));
    client.until("the other", |c| c.hits.len() == 1);
    client.engine.send(Command::ForgetMessages(None));
    client.open("#a");
    client.until("nothing", |c| c.messages.is_empty());
}
