//! Connections through a proxy that the test plays itself.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrix_network::{ConnectError, Connection, Endpoint, Proxy, ProxyLogin, connect};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use zeroize::Zeroizing;

/// What the proxy was asked: the login, and where to.
type Asked = Arc<Mutex<Vec<(Option<(String, String)>, String)>>>;

async fn text(stream: &mut TcpStream) -> String {
    let length = stream.read_u8().await.unwrap();
    let mut text = vec![0; length.into()];
    stream.read_exact(&mut text).await.unwrap();
    String::from_utf8(text).unwrap()
}

/// A proxy that wants the password `right` if it gets one, and answers with
/// this code. After a 0 it says hello.
async fn proxy(code: u8) -> (u16, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let seen = Arc::clone(&asked);
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut hello = [0; 3];
            stream.read_exact(&mut hello).await.unwrap();
            assert_eq!(hello[..2], [5, 1]);
            stream.write_all(&[5, hello[2]]).await.unwrap();
            let mut login = None;
            if hello[2] == 2 {
                assert_eq!(stream.read_u8().await.unwrap(), 1);
                let (user, password) = (text(&mut stream).await, text(&mut stream).await);
                stream.write_all(&[1, u8::from(password == "wrong")]).await.unwrap();
                login = Some((user, password));
            }
            let mut head = [0; 4];
            if stream.read_exact(&mut head).await.is_err() {
                continue;
            }
            let host = match head[3] {
                1 => stream.read_u32().await.map(|ip| std::net::Ipv4Addr::from(ip).to_string()).unwrap(),
                3 => text(&mut stream).await,
                other => panic!("address type {other}"),
            };
            let port = stream.read_u16().await.unwrap();
            seen.lock().unwrap().push((login, format!("{host}:{port}")));
            stream.write_all(&[5, code, 0, 3, 2, b'a', b'b', 0, 0]).await.unwrap();
            if code == 0 {
                stream.write_all(b"hello").await.unwrap();
            }
        }
    });
    (port, asked)
}

async fn attempt(host: &str, port: u16, login: ProxyLogin) -> Result<Connection, ConnectError> {
    let proxy = Proxy { host: "127.0.0.1".into(), port, login };
    let endpoint = Endpoint { host: host.into(), port: 6667, tls: None, proxy: Some(proxy), web: None };
    connect(&endpoint, Duration::from_secs(5)).await
}

#[tokio::test]
async fn the_proxy_looks_up_the_name() {
    let (port, asked) = proxy(0).await;
    // No DNS knows this one.
    let mut connection = attempt("irc.ferrix.invalid.", port, ProxyLogin::None).await.unwrap();
    let mut hello = [0; 5];
    connection.stream.read_exact(&mut hello).await.unwrap();
    assert_eq!(&hello, b"hello");
    attempt("192.0.2.1", port, ProxyLogin::None).await.unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0], (None, "irc.ferrix.invalid:6667".into()));
    assert_eq!(asked[1].1, "192.0.2.1:6667");
}

#[tokio::test]
async fn hosts_are_kept_apart_and_passwords_work() {
    let (port, asked) = proxy(0).await;
    let isolated = ProxyLogin::Isolated("one".into());
    attempt("A.example", port, isolated.clone()).await.unwrap();
    attempt("b.example", port, isolated).await.unwrap();
    let with = |password: &str| ProxyLogin::Password {
        user: "me".into(),
        password: Zeroizing::new(password.to_owned()),
    };
    attempt("c.example", port, with("right")).await.unwrap();
    let login = |user: &str, password: &str| Some((user.to_owned(), password.to_owned()));
    let logins: Vec<_> = asked.lock().unwrap().iter().map(|(login, _)| login.clone()).collect();
    assert_eq!(logins, [login("one", "a.example"), login("one", "b.example"), login("me", "right")]);
    let error = attempt("c.example", port, with("wrong")).await.err().unwrap();
    assert!(matches!(error, ConnectError::Proxy(_)), "{error:?}");
    assert!(!format!("{:?}", Proxy { host: "h".into(), port: 1, login: with("geheim") }).contains("geheim"));
}

#[tokio::test]
async fn says_what_went_wrong() {
    let fails = async |code| {
        let (port, _) = proxy(code).await;
        attempt("x.onion", port, ProxyLogin::None).await.err().unwrap()
    };
    assert!(matches!(fails(5).await, ConnectError::Connect(_)));
    assert!(matches!(fails(2).await, ConnectError::Proxy(_)));
    assert!(matches!(fails(0xf0).await, ConnectError::Resolve { .. }));
    // Nobody listens there.
    let error = attempt("x.example", 1, ProxyLogin::None).await.err().unwrap();
    assert!(matches!(error, ConnectError::Proxy(_)), "{error:?}");
}

#[tokio::test]
async fn addresses_of_tor_are_never_looked_up() {
    for host in ["abc.onion", "ABC.Onion."] {
        let endpoint = Endpoint { host: host.into(), port: 6697, tls: None, proxy: None, web: None };
        let error = connect(&endpoint, Duration::from_secs(5)).await.err().unwrap();
        assert!(matches!(error, ConnectError::Onion), "{error:?}");
    }
}
