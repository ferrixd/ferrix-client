//! IRC over WebSocket, and the check of a connection, against small servers.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use ferrix_network::{ConnectError, Endpoint, LineReader, Step, connect, diagnose};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

const LIMIT: Duration = Duration::from_secs(5);

fn endpoint(port: u16, web: Option<&str>) -> Endpoint {
    Endpoint { host: "localhost".into(), port, tls: None, proxy: None, web: web.map(str::to_owned) }
}

#[allow(clippy::result_large_err, clippy::unnecessary_wraps)] // The library wants it so.
fn agree(asked: &Request, mut answer: Response) -> Result<Response, ErrorResponse> {
    assert_eq!(asked.headers()["Sec-WebSocket-Protocol"], "text.ircv3.net");
    answer.headers_mut().insert("Sec-WebSocket-Protocol", "text.ircv3.net".parse().unwrap());
    Ok(answer)
}

/// Says back what it gets, in capitals, and ends after `QUIT`.
async fn serve(listener: TcpListener) {
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        // The check also connects without saying anything.
        let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, agree).await else { continue };
        while let Some(Ok(message)) = socket.next().await {
            let Message::Text(text) = message else { break };
            assert!(!text.contains(['\r', '\n']), "a message is one line: {text:?}");
            if text == "QUIT" {
                break;
            }
            let answer = format!("{}\nEVIL :line", text.to_uppercase());
            if socket.send(Message::text(answer)).await.is_err() {
                break;
            }
        }
    }
}

#[tokio::test]
async fn lines_are_messages() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(serve(listener));
    let connection = connect(&endpoint(port, Some("/irc")), LIMIT).await.unwrap();
    let (reader, mut writer) = tokio::io::split(connection.stream);
    writer.write_all(b"nick a\r\nuser b\r\n").await.unwrap();
    let mut lines = LineReader::new(reader);
    assert_eq!(lines.next().await.unwrap().unwrap(), b"NICK A");
    assert_eq!(lines.next().await.unwrap().unwrap(), b"USER B");
    writer.write_all(b"QUIT\r\n").await.unwrap();
    assert!(lines.next().await.unwrap().is_none());
}

#[tokio::test]
async fn a_check_says_where_it_ends() {
    let steps = |checks: &[ferrix_network::Check]| -> Vec<(Step, bool)> {
        checks.iter().filter(|c| c.step != Step::Address).map(|c| (c.step, c.problem.is_none())).collect()
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(serve(listener));
    // The answer to `CAP LS` is a `CAP LS` here.
    let checks = diagnose(&endpoint(port, Some("irc")), LIMIT).await;
    assert_eq!(steps(&checks), [(Step::Name, true), (Step::Connection, true), (Step::Irc, true)]);
    // Something that is no web server.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        }
    });
    let result = connect(&endpoint(port, Some("irc")), LIMIT).await;
    assert!(matches!(result, Err(ConnectError::Web(_))));
    let checks = diagnose(&endpoint(port, None), LIMIT).await;
    assert_eq!(steps(&checks), [(Step::Name, true), (Step::Connection, true), (Step::Irc, false)]);
    let mut nowhere = endpoint(port, None);
    nowhere.host = "nowhere.invalid".into();
    let checks = diagnose(&nowhere, LIMIT).await;
    assert_eq!(steps(&checks), [(Step::Name, false), (Step::Connection, false)]);
}
