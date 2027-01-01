use std::path::PathBuf;

use ferrix_auth::Method;
use ferrix_network::{ConnectError, Distrust, Fingerprint};
use serde::{Deserialize, Serialize};

/// A network as the person set it up. The password is kept apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    /// A name to show; without one, that of the network or the host.
    pub name: String,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    /// The only certificate to accept, for servers with a self-signed one.
    pub pin: Option<Fingerprint>,
    pub ca_file: Option<PathBuf>,
    pub client_certificate: Option<PathBuf>,
    pub nick: String,
    pub realname: String,
    /// Empty for a guest.
    pub account: String,
    pub method: Method,
    /// Connect when Ferrix starts.
    pub autoconnect: bool,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: 6697,
            tls: true,
            pin: None,
            ca_file: None,
            client_certificate: None,
            nick: String::new(),
            realname: String::new(),
            account: String::new(),
            method: Method::Auto,
            autoconnect: true,
        }
    }
}

/// Why a network is not connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    HostNotFound,
    /// The server cannot be reached; the text has the details.
    Unreachable(String),
    Timeout,
    /// The certificate could not be confirmed. Nothing was sent.
    Certificate {
        reason: Distrust,
        fingerprint: Option<Fingerprint>,
    },
    /// No TLS connection that is good enough.
    Tls(String),
    /// A connection without TLS, which the settings forbid.
    PlaintextForbidden,
    /// A file or a value in the settings of the network is no good.
    Settings(String),
    /// The server refused the login.
    LoginRefused(String),
    /// A login is set up, but is not possible with this server.
    LoginImpossible(String),
    /// The server wants an account.
    AccountRequired,
    /// The server does not let this person in.
    Refused(String),
    /// The connection ended.
    Lost(String),
}

impl Problem {
    /// Whether only the person can solve it. Trying again by itself would at
    /// best do nothing, and at worst lock the account.
    #[must_use]
    pub const fn is_permanent(&self) -> bool {
        !matches!(
            self,
            Self::HostNotFound | Self::Unreachable(_) | Self::Timeout | Self::Tls(_) | Self::Lost(_)
        )
    }
}

impl From<ConnectError> for Problem {
    fn from(error: ConnectError) -> Self {
        match error {
            ConnectError::Resolve { .. } => Self::HostNotFound,
            ConnectError::Connect(error) => Self::Unreachable(error.to_string()),
            ConnectError::Timeout => Self::Timeout,
            ConnectError::Certificate { reason, fingerprint } => Self::Certificate { reason, fingerprint },
            ConnectError::Tls(text) => Self::Tls(text),
            ConnectError::Policy(text) => Self::Settings(text),
        }
    }
}
