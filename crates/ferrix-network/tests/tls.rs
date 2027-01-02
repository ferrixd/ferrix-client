//! Handshakes with a real TLS server on the loopback interface.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use ferrix_network::{
    ClientCertificate, ConnectError, Distrust, Endpoint, MinimumTls, PostQuantum, TlsPolicy, connect,
};
use rustls::crypto::aws_lc_rs::{default_provider, kx_group};
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::pki_types::PrivatePkcs8KeyDer;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// A server with a self-signed certificate; returns its port and certificate.
async fn serve(groups: &[&'static dyn SupportedKxGroup], tls12_only: bool) -> (u16, String) {
    let signed = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let provider = CryptoProvider { kx_groups: groups.to_vec(), ..default_provider() };
    let version = if tls12_only { &rustls::version::TLS12 } else { &rustls::version::TLS13 };
    let key = PrivatePkcs8KeyDer::from(signed.signing_key.serialize_der());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![signed.cert.der().clone()], key.into())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = acceptor.accept(stream).await;
        }
    });
    (port, signed.cert.pem())
}

async fn attempt(port: u16, tls: TlsPolicy) -> Result<ferrix_network::TlsInfo, ConnectError> {
    let endpoint = Endpoint { host: "localhost".into(), port, tls: Some(tls), proxy: None, web: None };
    connect(&endpoint, Duration::from_secs(5)).await.map(|c| c.tls.unwrap())
}

#[tokio::test]
async fn an_unknown_certificate_is_refused_and_can_be_pinned() {
    let (port, _) = serve(&[kx_group::X25519], false).await;
    let error = attempt(port, TlsPolicy::default()).await.unwrap_err();
    assert!(matches!(error, ConnectError::Certificate { reason: Distrust::UnknownIssuer, .. }), "{error:?}");
    let ConnectError::Certificate { fingerprint: Some(shown), .. } = error else {
        panic!("{error:?}");
    };
    let info = attempt(port, TlsPolicy { pin: Some(shown), ..TlsPolicy::default() }).await.unwrap();
    assert_eq!(info.fingerprint, Some(shown));
    assert!(!info.hybrid);

    let (other, _) = serve(&[kx_group::X25519], false).await;
    let error = attempt(other, TlsPolicy { pin: Some(shown), ..TlsPolicy::default() }).await.unwrap_err();
    assert!(matches!(error, ConnectError::Certificate { .. }), "{error:?}");
}

#[tokio::test]
async fn an_own_authority_still_checks_the_name() {
    let (port, pem) = serve(&[kx_group::X25519], false).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ca.pem");
    std::fs::write(&path, pem).unwrap();
    let tls = TlsPolicy { ca_file: Some(path), ..TlsPolicy::default() };
    attempt(port, tls.clone()).await.unwrap();
    let endpoint = Endpoint { host: "127.0.0.1".into(), port, tls: Some(tls), proxy: None, web: None };
    let error = connect(&endpoint, Duration::from_secs(5)).await.err().unwrap();
    assert!(matches!(error, ConnectError::Certificate { .. }), "{error:?}");
}

#[tokio::test]
async fn hybrid_groups_are_used_and_can_be_required() {
    let require = |pin| TlsPolicy { pin, post_quantum: PostQuantum::Require, ..TlsPolicy::default() };
    for group in [kx_group::X25519MLKEM768, kx_group::SECP256R1MLKEM768, kx_group::SECP384R1MLKEM1024] {
        let (port, _) = serve(&[group], false).await;
        let Err(ConnectError::Certificate { fingerprint, .. }) = attempt(port, require(None)).await else {
            panic!("the certificate must be refused first");
        };
        assert!(attempt(port, require(fingerprint)).await.unwrap().hybrid);
    }
    let (port, _) = serve(&[kx_group::X25519], false).await;
    let error = attempt(port, require(None)).await.unwrap_err();
    assert!(matches!(error, ConnectError::Tls(_)), "{error:?}");
}

#[tokio::test]
async fn tls_1_2_needs_to_be_allowed() {
    let (port, _) = serve(&[kx_group::X25519], true).await;
    let error = attempt(port, TlsPolicy::default()).await.unwrap_err();
    assert!(matches!(error, ConnectError::Tls(_)), "{error:?}");
    let tls = TlsPolicy { minimum: MinimumTls::Tls12, ..TlsPolicy::default() };
    let error = attempt(port, tls).await.unwrap_err();
    assert!(matches!(error, ConnectError::Certificate { .. }), "{error:?}");
}

#[test]
fn makes_and_reads_client_certificates() {
    let made = ClientCertificate::make().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("me.pem");
    std::fs::write(&path, made.expose()).unwrap();
    let read = ClientCertificate::read(&path).unwrap();
    assert_eq!((&read, read.fingerprint()), (&made, made.fingerprint()));
    assert_ne!(made.fingerprint(), ClientCertificate::make().unwrap().fingerprint());
    assert!(!format!("{made:?}").contains("PRIVATE"));
    let only = |from: &str| {
        let at = made.expose().find(from).unwrap();
        let text = if at == 0 {
            &made.expose()[..made.expose().find("-----BEGIN PRIVATE").unwrap()]
        } else {
            &made.expose()[at..]
        };
        ClientCertificate::from_pem(zeroize::Zeroizing::new(text.to_owned())).unwrap_err()
    };
    assert_eq!(only("-----BEGIN CERT"), ferrix_network::CertificateError::NoKey);
    assert_eq!(only("-----BEGIN PRIVATE"), ferrix_network::CertificateError::NoCertificate);
}
