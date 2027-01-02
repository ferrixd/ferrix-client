//! Goes the way to a server step by step, to find out where it ends.

use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::{ConnectError, Endpoint, LineReader, addresses, bare, connect, is_onion};

/// A part of the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// The name of the server, or of the proxy.
    Name,
    /// One address of it.
    Address,
    /// Everything that Ferrix does before the chat begins: proxy, TLS and
    /// WebSocket.
    Connection,
    /// Whether the server speaks IRC.
    Irc,
}

/// How a step went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub step: Step,
    /// What it was about, such as an address.
    pub what: String,
    pub milliseconds: u64,
    /// What went wrong.
    pub problem: Option<String>,
}

impl Check {
    fn new(step: Step, what: String, began: Instant, problem: Option<String>) -> Self {
        let milliseconds = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        Self { step, what, milliseconds, problem }
    }
}

/// Checks a connection. Nobody logs in, and nothing about the person is sent.
pub async fn diagnose(endpoint: &Endpoint, limit: Duration) -> Vec<Check> {
    let mut checks = Vec::new();
    // Behind a proxy, only the proxy is looked up: the other name would leak.
    let (host, port) = match &endpoint.proxy {
        Some(proxy) => (bare(&proxy.host), proxy.port),
        None => (bare(&endpoint.host), endpoint.port),
    };
    if endpoint.proxy.is_some() || !is_onion(host) {
        let began = Instant::now();
        let found = timeout(limit, addresses(host, port)).await.unwrap_or(Err(ConnectError::Timeout));
        let problem = found.as_ref().err().map(ToString::to_string);
        checks.push(Check::new(Step::Name, host.to_owned(), began, problem));
        for address in found.into_iter().flatten().take(6) {
            let began = Instant::now();
            let problem = match timeout(limit.min(Duration::from_secs(5)), TcpStream::connect(address)).await
            {
                Ok(Ok(_)) => None,
                Ok(Err(error)) => Some(error.to_string()),
                Err(_) => Some(ConnectError::Timeout.to_string()),
            };
            checks.push(Check::new(Step::Address, address.to_string(), began, problem));
        }
    }
    let began = Instant::now();
    match connect(endpoint, limit).await {
        Err(error) => {
            checks.push(Check::new(Step::Connection, String::new(), began, Some(error.to_string())));
        }
        Ok(connection) => {
            let what = connection.tls.map(|tls| format!("TLS {}, {}", tls.version, tls.group));
            checks.push(Check::new(Step::Connection, what.unwrap_or_default(), began, None));
            let began = Instant::now();
            let problem = greet(connection.stream, limit).await.err();
            checks.push(Check::new(Step::Irc, String::new(), began, problem));
        }
    }
    checks
}

/// Asks what the server can do, and leaves.
async fn greet(stream: Box<dyn crate::Stream>, limit: Duration) -> Result<(), String> {
    use tokio::io::AsyncWriteExt as _;
    let (reader, mut writer) = tokio::io::split(stream);
    let ask = async {
        writer.write_all(b"CAP LS 302\r\n").await.map_err(|error| error.to_string())?;
        writer.flush().await.map_err(|error| error.to_string())?;
        let mut lines = LineReader::new(reader);
        while let Some(line) = lines.next().await.map_err(|error| error.to_string())? {
            let line = String::from_utf8_lossy(&line).into_owned();
            let mut words = line.split(' ').skip_while(|word| word.starts_with([':', '@']));
            match words.next() {
                Some("CAP" | "421" | "451") => return Ok(()),
                Some("ERROR") => return Err(line),
                _ => {}
            }
        }
        Err("the server ended the connection".to_owned())
    };
    let answer = timeout(limit, ask).await.unwrap_or_else(|_| Err(ConnectError::Timeout.to_string()));
    let _ = timeout(Duration::from_secs(1), writer.write_all(b"QUIT\r\n")).await;
    answer
}
