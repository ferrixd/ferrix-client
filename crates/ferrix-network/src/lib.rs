//! Connections to IRC servers.
//!
//! TLS is the default, certificates are always checked, and nothing here falls
//! back to a weaker connection on its own.

mod backoff;
mod certificate;
mod diagnose;
mod lines;
mod proxy;
mod tls;
mod web;

pub use backoff::Backoff;
pub use certificate::{CertificateError, ClientCertificate};
pub use diagnose::{Check, Step, diagnose};
pub use lines::{LineError, LineReader};
pub use proxy::{Proxy, ProxyLogin};
pub use tls::{Distrust, Fingerprint, MinimumTls, PostQuantum, TlsInfo, TlsPolicy};

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;

/// Where to connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    /// How TLS is used, or `None` for a plaintext connection.
    pub tls: Option<TlsPolicy>,
    /// The way there, or `None` for the direct one.
    pub proxy: Option<Proxy>,
    /// The path of IRC over WebSocket, such as `/irc`, or `None` for plain
    /// IRC.
    pub web: Option<String>,
}

/// Why there is no connection.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{host} was not found")]
    Resolve { host: String },
    #[error("the server does not answer: {0}")]
    Connect(#[source] io::Error),
    #[error("the server did not answer in time")]
    Timeout,
    /// The server is not the one it says it is, or nobody vouches for it.
    #[error("the certificate of the server could not be confirmed: {reason}")]
    Certificate {
        reason: Distrust,
        /// The certificate that was shown, for somebody who can compare it.
        fingerprint: Option<Fingerprint>,
    },
    #[error("no secure connection: {0}")]
    Tls(String),
    /// The proxy is the problem, and not the server behind it.
    #[error("the proxy cannot be used: {0}")]
    Proxy(String),
    /// An address within Tor, without a proxy. Looking it up would tell the
    /// DNS of it.
    #[error("this address can only be reached through Tor")]
    Onion,
    /// There is something, but no IRC over WebSocket.
    #[error("there is no IRC over WebSocket: {0}")]
    Web(String),
    #[error("the TLS settings are invalid: {0}")]
    Policy(String),
}

/// Something lines can be read from and written to.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// An open connection.
pub struct Connection {
    pub stream: Box<dyn Stream>,
    /// What TLS settled on, or `None` for plaintext.
    pub tls: Option<TlsInfo>,
}

/// Connects to an endpoint. `limit` covers each step: the name and the TCP
/// connection, then the TLS handshake.
///
/// # Errors
///
/// See [`ConnectError`].
pub async fn connect(endpoint: &Endpoint, limit: Duration) -> Result<Connection, ConnectError> {
    // A wrong setting is reported before anything goes over the network.
    let config = endpoint.tls.as_ref().map(tls::Config::new).transpose()?;
    let host = bare(&endpoint.host);
    let way = async {
        let Some(proxy) = &endpoint.proxy else {
            return if is_onion(host) { Err(ConnectError::Onion) } else { dial(host, endpoint.port).await };
        };
        let stream = dial(bare(&proxy.host), proxy.port).await.map_err(|error| match error {
            ConnectError::Resolve { .. } => ConnectError::Proxy("it was not found".to_owned()),
            ConnectError::Connect(error) => ConnectError::Proxy(error.to_string()),
            other => other,
        })?;
        proxy.open(stream, host, endpoint.port).await
    };
    let stream = timeout(limit, way).await.map_err(|_| ConnectError::Timeout)??;
    // Chat lines are short and should not wait for more.
    stream.set_nodelay(true).map_err(ConnectError::Connect)?;
    let (stream, tls): (Box<dyn Stream>, _) = match config {
        None => (Box::new(stream), None),
        Some(config) => {
            let handshake = timeout(limit, config.handshake(host, stream));
            let (stream, info) = handshake.await.map_err(|_| ConnectError::Timeout)??;
            (Box::new(stream), Some(info))
        }
    };
    let Some(path) = &endpoint.web else { return Ok(Connection { stream, tls }) };
    let open = timeout(limit, web::open(stream, endpoint, path));
    Ok(Connection { stream: open.await.map_err(|_| ConnectError::Timeout)??, tls })
}

/// An address without the brackets of IPv6 and the dot at the end.
fn bare(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.')
}

/// Whether an address exists only within Tor.
#[must_use]
pub fn is_onion(host: &str) -> bool {
    bare(host).to_ascii_lowercase().ends_with(".onion")
}

/// Whether a host is this very device.
#[must_use]
pub fn is_here(host: &str) -> bool {
    let host = bare(host);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback())
}

/// The addresses of this device for version 4 and 6 of IP.
pub type Whereabouts = (Option<IpAddr>, Option<IpAddr>);

/// Which addresses this device would use now. Nothing is sent for it: the
/// targets are addresses for documents, which belong to nobody.
#[must_use]
pub fn whereabouts() -> Whereabouts {
    let own = |from: &str, to: &str| {
        let socket = std::net::UdpSocket::bind(from).ok()?;
        socket.connect(to).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    (own("0.0.0.0:0", "192.0.2.1:9"), own("[::]:0", "[2001:db8::1]:9"))
}

/// How long an address has for itself before the next one is tried as well.
const HEAD_START: Duration = Duration::from_millis(250);

/// The addresses of a host, those of both versions of IP in turn. The first
/// is the one that the system prefers.
async fn addresses(host: &str, port: u16) -> Result<Vec<SocketAddr>, ConnectError> {
    let unknown = || ConnectError::Resolve { host: host.to_owned() };
    let all: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await.map_err(|_| unknown())?.collect();
    let first = all.first().ok_or_else(unknown)?.is_ipv6();
    let (mut same, mut other) = (Vec::new(), Vec::new());
    for address in all {
        if address.is_ipv6() == first { &mut same } else { &mut other }.push(address);
    }
    let mut turns = Vec::new();
    let mut other = other.into_iter();
    for address in same {
        turns.push(address);
        turns.extend(other.next());
    }
    turns.extend(other);
    turns.dedup();
    Ok(turns)
}

/// Tries the addresses of a host, each a little after the one before, so that
/// a broken IPv6 does not hold anybody up. The first that answers wins.
async fn dial(host: &str, port: u16) -> Result<TcpStream, ConnectError> {
    let mut waiting = addresses(host, port).await?.into_iter();
    let mut tries = JoinSet::new();
    let mut last = None;
    loop {
        match waiting.next() {
            Some(address) => {
                tries.spawn(TcpStream::connect(address));
            }
            None if tries.is_empty() => {
                let error = last.unwrap_or_else(|| io::ErrorKind::HostUnreachable.into());
                return Err(ConnectError::Connect(error));
            }
            None => {}
        }
        // One that fails at once makes way at once.
        let pause = if waiting.len() == 0 { Duration::from_secs(300) } else { HEAD_START };
        match timeout(pause, tries.join_next()).await {
            Ok(Some(Ok(Ok(stream)))) => return Ok(stream),
            Ok(Some(Ok(Err(error)))) => last = Some(error),
            Ok(Some(Err(_)) | None) | Err(_) => {}
        }
    }
}
