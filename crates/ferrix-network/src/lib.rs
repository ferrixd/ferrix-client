//! Connections to IRC servers.
//!
//! TLS is the default, certificates are always checked, and nothing here falls
//! back to a weaker connection on its own.

mod backoff;
mod certificate;
mod lines;
mod proxy;
mod tls;

pub use backoff::Backoff;
pub use certificate::{CertificateError, ClientCertificate};
pub use lines::{LineError, LineReader};
pub use proxy::{Proxy, ProxyLogin};
pub use tls::{Distrust, Fingerprint, MinimumTls, PostQuantum, TlsInfo, TlsPolicy};

use std::io;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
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
    let Some(config) = config else {
        return Ok(Connection { stream: Box::new(stream), tls: None });
    };
    let (stream, info) =
        timeout(limit, config.handshake(host, stream)).await.map_err(|_| ConnectError::Timeout)??;
    Ok(Connection { stream: Box::new(stream), tls: Some(info) })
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

/// Tries every address of a host, in the order the system gives.
async fn dial(host: &str, port: u16) -> Result<TcpStream, ConnectError> {
    let unknown = || ConnectError::Resolve { host: host.to_owned() };
    let mut last = None;
    for address in tokio::net::lookup_host((host, port)).await.map_err(|_| unknown())? {
        // One address that swallows packets must not use up all the time.
        match timeout(Duration::from_secs(5), TcpStream::connect(address)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => last = Some(error),
            Err(_) => last = Some(io::ErrorKind::TimedOut.into()),
        }
    }
    Err(last.map_or_else(unknown, ConnectError::Connect))
}
