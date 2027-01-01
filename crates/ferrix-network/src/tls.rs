//! Which TLS connections are good enough.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, NamedGroup, RootCertStore, SignatureScheme,
};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::ConnectError;

/// The oldest TLS version that is accepted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MinimumTls {
    #[serde(rename = "1.2")]
    Tls12,
    #[default]
    #[serde(rename = "1.3")]
    Tls13,
}

/// How hybrid post-quantum key exchange is used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PostQuantum {
    /// Hybrid groups first, classical ones for servers without them.
    #[default]
    Prefer,
    /// No connection without a hybrid group.
    Require,
}

/// The SHA-256 hash of a certificate.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    fn of(certificate: &CertificateDer<'_>) -> Self {
        let digest = ::aws_lc_rs::digest::digest(&::aws_lc_rs::digest::SHA256, certificate);
        let mut out = [0; 32];
        out.copy_from_slice(digest.as_ref());
        Self(out)
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            write!(f, "{}{byte:02X}", if index == 0 { "" } else { ":" })?;
        }
        Ok(())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Fingerprint {
    type Err = String;

    /// Reads 64 hex digits, with or without colons.
    fn from_str(text: &str) -> Result<Self, String> {
        let digits: String = text.chars().filter(|c| !matches!(c, ':' | ' ')).collect();
        let invalid = || "a SHA-256 fingerprint has 64 hex digits".to_owned();
        if digits.len() != 64 || !digits.is_ascii() {
            return Err(invalid());
        }
        let mut out = [0; 32];
        for (byte, at) in out.iter_mut().zip((0..64).step_by(2)) {
            *byte = u8::from_str_radix(&digits[at..at + 2], 16).map_err(|_| invalid())?;
        }
        Ok(Self(out))
    }
}

impl TryFrom<String> for Fingerprint {
    type Error = String;
    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Fingerprint> for String {
    fn from(fingerprint: Fingerprint) -> Self {
        fingerprint.to_string()
    }
}

/// Why a certificate is not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Distrust {
    /// It is not the one that was confirmed before.
    Changed,
    /// No authority that is trusted here has issued it.
    UnknownIssuer,
    Expired,
    NotYetValid,
    /// It belongs to another host.
    WrongHost,
    Other(String),
}

impl From<&rustls::CertificateError> for Distrust {
    fn from(error: &rustls::CertificateError) -> Self {
        use rustls::CertificateError as E;
        match error {
            E::UnknownIssuer => Self::UnknownIssuer,
            E::Expired | E::ExpiredContext { .. } => Self::Expired,
            E::NotValidYet | E::NotValidYetContext { .. } => Self::NotYetValid,
            E::NotValidForName | E::NotValidForNameContext { .. } => Self::WrongHost,
            // What openssl makes as a self-signed certificate is an authority.
            E::Other(other) if format!("{other:?}").contains("CaUsedAsEndEntity") => Self::UnknownIssuer,
            other => Self::Other(other.to_string()),
        }
    }
}

impl fmt::Display for Distrust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Changed => "it is not the one that was confirmed before",
            Self::UnknownIssuer => "no trusted authority has issued it",
            Self::Expired => "it has expired",
            Self::NotYetValid => "it is not valid yet",
            Self::WrongHost => "it belongs to another host",
            Self::Other(text) => text,
        })
    }
}

/// What a TLS connection must fulfil.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TlsPolicy {
    pub minimum: MinimumTls,
    pub post_quantum: PostQuantum,
    /// Accept exactly this certificate, whoever issued it, and no other.
    pub pin: Option<Fingerprint>,
    /// A PEM file with further certification authorities.
    pub ca_file: Option<PathBuf>,
    /// A PEM file with a client certificate and its key.
    pub client_certificate: Option<PathBuf>,
}

/// What a TLS connection settled on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsInfo {
    /// Such as `1.3`.
    pub version: &'static str,
    pub cipher: String,
    pub group: String,
    /// Whether the key exchange is a post-quantum hybrid.
    pub hybrid: bool,
    pub fingerprint: Option<Fingerprint>,
}

const fn is_hybrid(group: NamedGroup) -> bool {
    matches!(
        group,
        NamedGroup::X25519MLKEM768 | NamedGroup::secp256r1MLKEM768 | NamedGroup::secp384r1MLKEM1024
    )
}

/// The crypto of aws-lc with the groups of a policy. `X25519MLKEM768` comes
/// first because nearly every server with a hybrid group has it.
fn provider(policy: PostQuantum) -> CryptoProvider {
    use aws_lc_rs::kx_group::{
        SECP256R1, SECP256R1MLKEM768, SECP384R1, SECP384R1MLKEM1024, X25519, X25519MLKEM768,
    };
    let mut groups = vec![X25519MLKEM768, SECP384R1MLKEM1024, SECP256R1MLKEM768];
    if policy == PostQuantum::Prefer {
        groups.extend([X25519, SECP384R1, SECP256R1]);
    }
    CryptoProvider { kx_groups: groups, ..aws_lc_rs::default_provider() }
}

/// Checks the certificate of a server and remembers which one was shown.
#[derive(Debug)]
struct Verifier {
    provider: Arc<CryptoProvider>,
    authorities: Arc<WebPkiServerVerifier>,
    pin: Option<Fingerprint>,
    seen: Arc<Mutex<Option<Fingerprint>>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let shown = Fingerprint::of(end_entity);
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(shown);
        match self.pin {
            // The person compared this very certificate. Its key is still
            // proven by the signature checks below.
            Some(pin) if pin == shown => Ok(ServerCertVerified::assertion()),
            Some(_) => Err(CertificateError::ApplicationVerificationFailure.into()),
            None => self.authorities.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// A policy made ready for a handshake.
pub(crate) struct Config {
    config: Arc<ClientConfig>,
    pinned: bool,
    seen: Arc<Mutex<Option<Fingerprint>>>,
}

impl Config {
    pub(crate) fn new(policy: &TlsPolicy) -> Result<Self, ConnectError> {
        let invalid = |error: &dyn fmt::Display| ConnectError::Policy(error.to_string());
        let provider = Arc::new(provider(policy.post_quantum));
        // TLS 1.2 has no hybrid key exchange.
        let versions: &[_] =
            if policy.minimum == MinimumTls::Tls13 || policy.post_quantum == PostQuantum::Require {
                &[&rustls::version::TLS13]
            } else {
                &[&rustls::version::TLS13, &rustls::version::TLS12]
            };
        let mut roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(path) = &policy.ca_file {
            let mut added = 0;
            for certificate in CertificateDer::pem_file_iter(path).map_err(|e| invalid(&e))? {
                roots.add(certificate.map_err(|e| invalid(&e))?).map_err(|e| invalid(&e))?;
                added += 1;
            }
            if added == 0 {
                return Err(invalid(&"the file with certification authorities has no certificate"));
            }
        }
        let authorities = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
            .build()
            .map_err(|e| invalid(&e))?;
        let seen = Arc::default();
        let verifier = Verifier {
            provider: Arc::clone(&provider),
            authorities,
            pin: policy.pin,
            seen: Arc::clone(&seen),
        };
        let builder = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(versions)
            .map_err(|e| invalid(&e))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier));
        let config = if let Some(path) = &policy.client_certificate {
            let chain =
                CertificateDer::pem_file_iter(path).and_then(Iterator::collect).map_err(|e| invalid(&e))?;
            let key = PrivateKeyDer::from_pem_file(path).map_err(|e| invalid(&e))?;
            builder.with_client_auth_cert(chain, key).map_err(|e| invalid(&e))?
        } else {
            builder.with_no_client_auth()
        };
        Ok(Self { config: Arc::new(config), pinned: policy.pin.is_some(), seen })
    }

    pub(crate) async fn handshake(
        self,
        host: &str,
        stream: TcpStream,
    ) -> Result<(TlsStream<TcpStream>, TlsInfo), ConnectError> {
        let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
        let name = ServerName::try_from(host.to_owned())
            .map_err(|_| ConnectError::Policy(format!("{host} is no valid server name")))?;
        let result = TlsConnector::from(self.config).connect(name, stream).await;
        let fingerprint = *self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let stream = result.map_err(|error| {
            let tls = error.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
            match tls {
                Some(rustls::Error::InvalidCertificate(_)) if self.pinned => {
                    ConnectError::Certificate { reason: Distrust::Changed, fingerprint }
                }
                Some(rustls::Error::InvalidCertificate(reason)) => {
                    ConnectError::Certificate { reason: Distrust::from(reason), fingerprint }
                }
                Some(other) => ConnectError::Tls(other.to_string()),
                None => ConnectError::Tls(error.to_string()),
            }
        })?;
        let (_, session) = stream.get_ref();
        let group = session.negotiated_key_exchange_group().map(|group| group.name());
        let info = TlsInfo {
            version: match session.protocol_version() {
                Some(rustls::ProtocolVersion::TLSv1_3) => "1.3",
                _ => "1.2",
            },
            cipher: session
                .negotiated_cipher_suite()
                .and_then(|suite| suite.suite().as_str())
                .unwrap_or_default()
                .to_owned(),
            group: group.map(|group| format!("{group:?}")).unwrap_or_default(),
            hybrid: group.is_some_and(is_hybrid),
            fingerprint,
        };
        Ok((stream, info))
    }
}
