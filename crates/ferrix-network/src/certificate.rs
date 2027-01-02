//! The certificate that this device shows to a server.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use zeroize::Zeroizing;

use crate::Fingerprint;

/// No file with a certificate and its key is larger.
const LARGEST: u64 = 256 * 1024;

/// Why a certificate cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CertificateError {
    #[error("the file cannot be read: {0}")]
    File(String),
    #[error("there is no certificate in it")]
    NoCertificate,
    #[error("there is no key without a password in it")]
    NoKey,
    #[error("no certificate could be made: {0}")]
    NotMade(String),
}

/// A certificate with its private key. It is not printed by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientCertificate {
    pem: Arc<Zeroizing<String>>,
    fingerprint: Fingerprint,
}

impl fmt::Debug for ClientCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ClientCertificate({})", self.fingerprint)
    }
}

impl ClientCertificate {
    /// Makes a new one. It says nothing about the person, this device or the
    /// time: every server it is shown to can read it.
    ///
    /// # Errors
    ///
    /// The system has no random numbers.
    pub fn make() -> Result<Self, CertificateError> {
        let failed = |error: rcgen::Error| CertificateError::NotMade(error.to_string());
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(failed)?;
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params.distinguished_name.push(rcgen::DnType::CommonName, "client");
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        let certificate = params.self_signed(&key).map_err(failed)?;
        Self::from_pem(Zeroizing::new(certificate.pem() + &Zeroizing::new(key.serialize_pem())))
    }

    /// Reads a certificate and its key from the text of a PEM file.
    ///
    /// # Errors
    ///
    /// One of them is missing, or the key has a password.
    pub fn from_pem(pem: Zeroizing<String>) -> Result<Self, CertificateError> {
        let first = CertificateDer::from_pem_slice(pem.as_bytes());
        let fingerprint = first.map(|first| Fingerprint::of(&first));
        PrivateKeyDer::from_pem_slice(pem.as_bytes()).map_err(|_| CertificateError::NoKey)?;
        let fingerprint = fingerprint.map_err(|_| CertificateError::NoCertificate)?;
        Ok(Self { pem: Arc::new(pem), fingerprint })
    }

    /// Reads a PEM file.
    ///
    /// # Errors
    ///
    /// The file cannot be read, or see [`Self::from_pem`].
    pub fn read(path: &Path) -> Result<Self, CertificateError> {
        let failed = |error: std::io::Error| CertificateError::File(error.to_string());
        if std::fs::metadata(path).map_err(failed)?.len() > LARGEST {
            return Err(CertificateError::NoCertificate);
        }
        Self::from_pem(Zeroizing::new(std::fs::read_to_string(path).map_err(failed)?))
    }

    /// Both as a PEM file. Each use of this is a place to look at in a review.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.pem
    }

    /// What an account on a server knows it by.
    #[must_use]
    pub const fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    pub(crate) fn parts(
        &self,
    ) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), rustls::pki_types::pem::Error> {
        let chain = CertificateDer::pem_slice_iter(self.pem.as_bytes()).collect::<Result<_, _>>()?;
        Ok((chain, PrivateKeyDer::from_pem_slice(self.pem.as_bytes())?))
    }
}
