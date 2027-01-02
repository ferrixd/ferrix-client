//! Connections through a SOCKS5 proxy (RFC 1928, RFC 1929), such as Tor.
//!
//! The proxy gets the name of the host and looks it up itself. Nothing here
//! asks the DNS of this device for it.

use std::{fmt, io};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use zeroize::Zeroizing;

use crate::ConnectError;

/// A SOCKS5 proxy.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    pub login: ProxyLogin,
}

/// What a proxy is told about who connects.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum ProxyLogin {
    #[default]
    None,
    Password {
        user: String,
        password: Zeroizing<String>,
    },
    /// Tor gives connections with other names other ways through its network.
    /// This is the name for one purpose; the host is added to it.
    Isolated(String),
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Proxy({}:{})", self.host, self.port)
    }
}

fn no_proxy(text: impl Into<String>) -> ConnectError {
    ConnectError::Proxy(text.into())
}

fn lost(error: io::Error) -> ConnectError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        no_proxy("it is no SOCKS5 proxy, or it ended the connection")
    } else {
        no_proxy(error.to_string())
    }
}

/// A text with its length before it.
fn put(out: &mut Vec<u8>, text: &str) -> Result<(), ConnectError> {
    let length = u8::try_from(text.len()).map_err(|_| no_proxy("the name or the password is too long"))?;
    out.push(length);
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

impl Proxy {
    fn login(&self, host: &str) -> Option<(&str, Zeroizing<String>)> {
        match &self.login {
            ProxyLogin::None => None,
            ProxyLogin::Password { user, password } => Some((user, password.clone())),
            ProxyLogin::Isolated(name) => Some((name, Zeroizing::new(host.to_ascii_lowercase()))),
        }
    }

    /// Asks the proxy behind `stream` for a connection to a host.
    pub(crate) async fn open(
        &self,
        mut stream: TcpStream,
        host: &str,
        port: u16,
    ) -> Result<TcpStream, ConnectError> {
        let login = self.login(host);
        // Without a name, a proxy that wants one is of no use.
        let method = if login.is_some() { 2 } else { 0 };
        stream.write_all(&[5, 1, method]).await.map_err(lost)?;
        let mut answer = [0; 2];
        stream.read_exact(&mut answer).await.map_err(lost)?;
        match answer {
            [5, chosen] if chosen == method => {}
            [5, _] if method == 0 => return Err(no_proxy("it wants a name and a password")),
            [5, _] => return Err(no_proxy("it does not take a name and a password")),
            _ => return Err(no_proxy("it is no SOCKS5 proxy")),
        }
        if let Some((user, password)) = login {
            let mut request = Zeroizing::new(vec![1]);
            put(&mut request, user)?;
            put(&mut request, &password)?;
            stream.write_all(&request).await.map_err(lost)?;
            stream.read_exact(&mut answer).await.map_err(lost)?;
            if answer[1] != 0 {
                return Err(no_proxy("it refuses the name and the password"));
            }
        }
        let mut request = vec![5, 1, 0];
        match host.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Ok(std::net::IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            Err(_) => {
                request.push(3);
                put(&mut request, host)?;
            }
        }
        request.extend_from_slice(&port.to_be_bytes());
        stream.write_all(&request).await.map_err(lost)?;
        let mut head = [0; 4];
        stream.read_exact(&mut head).await.map_err(lost)?;
        refusal(head[1], host).map_or(Ok(()), Err)?;
        // The address that the proxy uses says nothing of interest.
        let rest = match head[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(stream.read_u8().await.map_err(lost)?),
            _ => return Err(no_proxy("its answer makes no sense")),
        };
        let mut address = vec![0; rest + 2];
        stream.read_exact(&mut address).await.map_err(lost)?;
        Ok(stream)
    }
}

/// Why the proxy did not connect, if it did not.
fn refusal(code: u8, host: &str) -> Option<ConnectError> {
    let unreachable = |text: &str| ConnectError::Connect(io::Error::other(text.to_owned()));
    Some(match code {
        0 => return None,
        2 => no_proxy("its rules do not allow this connection"),
        3 => unreachable("the proxy has no way to its network"),
        4 => unreachable("the proxy does not find or reach the host"),
        5 => ConnectError::Connect(io::ErrorKind::ConnectionRefused.into()),
        6 => ConnectError::Timeout,
        // Tor, about onion services that do not exist or do not let in.
        0xf0..=0xf7 => ConnectError::Resolve { host: host.to_owned() },
        _ => unreachable("the proxy could not connect"),
    })
}
