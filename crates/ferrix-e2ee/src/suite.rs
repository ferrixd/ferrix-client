//! The ciphersuite of the web client: X-Wing (ML-KEM-768 and X25519),
//! AES-256-GCM, SHA-512 and Ed25519.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::signature::{self, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use aws_lc_rs::{digest, hmac, rand};
use mls_rs::crypto::{
    HpkeCiphertext, HpkePsk, HpkePublicKey, HpkeSecretKey, SignaturePublicKey, SignatureSecretKey,
};
use mls_rs::error::IntoAnyError;
use mls_rs::{CipherSuite, CipherSuiteProvider, CryptoProvider};
use mls_rs_crypto_hpke::context::{ContextR, ContextS};
use mls_rs_crypto_hpke::hpke::{Hpke, HpkeError};
use mls_rs_crypto_traits::{AeadId, AeadType, KdfId, KdfType, KemResult, KemType};
use shake::{ExtendableOutput as _, Shake256, Update as _, XofReader as _};
use x_wing::{
    Decapsulate as _, DecapsulationKey, Decapsulator as _, Encapsulate as _, EncapsulationKey, KeyExport as _,
};
use zeroize::Zeroizing;

/// The number ts-mls gives to `MLS_256_XWING_AES256GCM_SHA512_Ed25519`.
pub(crate) const SUITE: CipherSuite = CipherSuite::new(0xf00d);

const KEM_X_WING: u16 = 0x647a;
const HASH: usize = 64;
const SEED: usize = 32;

/// Something did not work with a key. Why is nobody's business.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SuiteError {
    #[error("a cryptographic operation failed")]
    Failed,
    #[error(transparent)]
    Hpke(#[from] HpkeError),
}

impl IntoAnyError for SuiteError {
    fn into_dyn_error(self) -> std::result::Result<Box<dyn std::error::Error + Send + Sync>, Self> {
        Ok(self.into())
    }
}

impl From<aws_lc_rs::error::Unspecified> for SuiteError {
    fn from(_: aws_lc_rs::error::Unspecified) -> Self {
        Self::Failed
    }
}

type Result<T> = std::result::Result<T, SuiteError>;

fn mac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut context = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA512, key));
    for part in parts {
        context.update(part);
    }
    context.sign().as_ref().to_vec()
}

/// HKDF with SHA-512 (RFC 5869).
#[derive(Debug, Clone)]
pub(crate) struct Kdf;

impl KdfType for Kdf {
    type Error = SuiteError;

    fn kdf_id(&self) -> u16 {
        KdfId::HkdfSha512 as u16
    }

    fn expand(&self, prk: &[u8], info: &[u8], len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len + HASH);
        let mut last = Zeroizing::new(Vec::new());
        let mut count = 0_u8;
        while out.len() < len {
            count = count.checked_add(1).ok_or(SuiteError::Failed)?;
            last = Zeroizing::new(mac(prk, &[&last, info, &[count]]));
            out.extend_from_slice(&last);
        }
        out.truncate(len);
        Ok(out)
    }

    fn extract(&self, salt: &[u8], ikm: &[u8]) -> Result<Vec<u8>> {
        // (HMAC fills a short key with zeros, so an empty salt is right.)
        Ok(mac(salt, &[ikm]))
    }

    fn extract_size(&self) -> usize {
        HASH
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Aead;

impl Aead {
    fn key(key: &[u8]) -> Result<LessSafeKey> {
        Ok(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key)?))
    }
}

impl AeadType for Aead {
    type Error = SuiteError;

    fn aead_id(&self) -> u16 {
        AeadId::Aes256Gcm as u16
    }

    #[allow(clippy::needless_lifetimes)] // As the trait has it.
    fn seal<'a>(&self, key: &[u8], data: &[u8], aad: Option<&'a [u8]>, nonce: &[u8]) -> Result<Vec<u8>> {
        let mut out = data.to_vec();
        let nonce = Nonce::try_assume_unique_for_key(nonce)?;
        Self::key(key)?.seal_in_place_append_tag(nonce, Aad::from(aad.unwrap_or_default()), &mut out)?;
        Ok(out)
    }

    #[allow(clippy::needless_lifetimes)]
    fn open<'a>(
        &self,
        key: &[u8],
        ciphertext: &[u8],
        aad: Option<&'a [u8]>,
        nonce: &[u8],
    ) -> Result<Vec<u8>> {
        let mut out = ciphertext.to_vec();
        let nonce = Nonce::try_assume_unique_for_key(nonce)?;
        let len = Self::key(key)?.open_in_place(nonce, Aad::from(aad.unwrap_or_default()), &mut out)?.len();
        out.truncate(len);
        Ok(out)
    }

    fn key_size(&self) -> usize {
        32
    }

    fn nonce_size(&self) -> usize {
        12
    }
}

/// X-Wing as a KEM for HPKE. A secret key is the seed it is made from.
#[derive(Debug, Clone)]
pub(crate) struct XWing;

impl XWing {
    fn pair(seed: [u8; SEED]) -> (HpkeSecretKey, HpkePublicKey) {
        let key = DecapsulationKey::from(seed);
        let public = key.encapsulation_key().to_bytes().to_vec();
        (seed.to_vec().into(), public.into())
    }
}

impl KemType for XWing {
    type Error = SuiteError;

    fn kem_id(&self) -> u16 {
        KEM_X_WING
    }

    fn generate_deterministic(&self, ikm: &[u8]) -> Result<(HpkeSecretKey, HpkePublicKey)> {
        let mut seed = Zeroizing::new([0; SEED]);
        let mut shake = Shake256::default();
        shake.update(ikm);
        shake.finalize_xof().read(&mut *seed);
        Ok(Self::pair(*seed))
    }

    fn generate(&self) -> Result<(HpkeSecretKey, HpkePublicKey)> {
        let mut seed = Zeroizing::new([0; SEED]);
        rand::fill(&mut *seed)?;
        Ok(Self::pair(*seed))
    }

    fn public_key_validate(&self, key: &HpkePublicKey) -> Result<()> {
        EncapsulationKey::try_from(key.as_ref()).map(|_| ()).map_err(|_| SuiteError::Failed)
    }

    fn encap(&self, remote: &HpkePublicKey) -> Result<KemResult> {
        let key = EncapsulationKey::try_from(remote.as_ref()).map_err(|_| SuiteError::Failed)?;
        let (sealed, shared) = key.encapsulate();
        Ok(KemResult::new(shared.to_vec(), sealed.to_vec()))
    }

    fn decap(&self, enc: &[u8], secret: &HpkeSecretKey, _public: &HpkePublicKey) -> Result<Vec<u8>> {
        let seed: [u8; SEED] = secret.as_ref().try_into().map_err(|_| SuiteError::Failed)?;
        let sealed = enc.try_into().map_err(|_| SuiteError::Failed)?;
        Ok(DecapsulationKey::from(seed).decapsulate(&sealed).to_vec())
    }

    fn seed_length_for_derive(&self) -> usize {
        SEED
    }

    fn derive_key_pair_uses_dkp_prk(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Crypto;

impl CryptoProvider for Crypto {
    type CipherSuiteProvider = Suite;

    fn supported_cipher_suites(&self) -> Vec<CipherSuite> {
        vec![SUITE]
    }

    fn cipher_suite_provider(&self, suite: CipherSuite) -> Option<Suite> {
        (suite == SUITE).then(Suite::new)
    }
}

#[derive(Clone)]
pub(crate) struct Suite {
    hpke: Hpke<XWing, Kdf, Aead>,
}

impl Suite {
    fn new() -> Self {
        Self { hpke: Hpke::new(XWing, Kdf, Some(Aead)) }
    }
}

/// A new key to sign with: the secret (a seed) and the public one.
pub(crate) fn signing_key() -> Result<(Zeroizing<Vec<u8>>, Vec<u8>)> {
    let mut seed = Zeroizing::new(vec![0; SEED]);
    rand::fill(&mut seed)?;
    let public = public_of(&seed)?;
    Ok((seed, public))
}

pub(crate) fn public_of(seed: &[u8]) -> Result<Vec<u8>> {
    let pair = Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| SuiteError::Failed)?;
    Ok(pair.public_key().as_ref().to_vec())
}

pub(crate) fn sign(seed: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let pair = Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| SuiteError::Failed)?;
    Ok(pair.sign(data).as_ref().to_vec())
}

pub(crate) fn verify(public: &[u8], signature: &[u8], data: &[u8]) -> Result<()> {
    Ok(UnparsedPublicKey::new(&signature::ED25519, public).verify(data, signature)?)
}

impl CipherSuiteProvider for Suite {
    type Error = SuiteError;
    type HpkeContextS = ContextS<Kdf, Aead>;
    type HpkeContextR = ContextR<Kdf, Aead>;

    fn cipher_suite(&self) -> CipherSuite {
        SUITE
    }

    fn hash(&self, data: &[u8]) -> Result<Vec<u8>> {
        Ok(digest::digest(&digest::SHA512, data).as_ref().to_vec())
    }

    fn mac(&self, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        Ok(mac(key, &[data]))
    }

    fn aead_seal(&self, key: &[u8], data: &[u8], aad: Option<&[u8]>, nonce: &[u8]) -> Result<Vec<u8>> {
        Aead.seal(key, data, aad, nonce)
    }

    fn aead_open(
        &self,
        key: &[u8],
        ciphertext: &[u8],
        aad: Option<&[u8]>,
        nonce: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        Aead.open(key, ciphertext, aad, nonce).map(Zeroizing::new)
    }

    fn aead_key_size(&self) -> usize {
        Aead.key_size()
    }

    fn aead_nonce_size(&self) -> usize {
        Aead.nonce_size()
    }

    fn kdf_extract(&self, salt: &[u8], ikm: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        Kdf.extract(salt, ikm).map(Zeroizing::new)
    }

    fn kdf_expand(&self, prk: &[u8], info: &[u8], len: usize) -> Result<Zeroizing<Vec<u8>>> {
        Kdf.expand(prk, info, len).map(Zeroizing::new)
    }

    fn kdf_extract_size(&self) -> usize {
        HASH
    }

    fn hpke_seal(
        &self,
        remote: &HpkePublicKey,
        info: &[u8],
        aad: Option<&[u8]>,
        pt: &[u8],
    ) -> Result<HpkeCiphertext> {
        Ok(self.hpke.seal(remote, info, None, aad, pt)?)
    }

    fn hpke_seal_psk(
        &self,
        remote: &HpkePublicKey,
        info: &[u8],
        aad: Option<&[u8]>,
        pt: &[u8],
        psk: HpkePsk<'_>,
    ) -> Result<HpkeCiphertext> {
        Ok(self.hpke.seal(remote, info, Some(psk), aad, pt)?)
    }

    fn hpke_open(
        &self,
        ciphertext: &HpkeCiphertext,
        secret: &HpkeSecretKey,
        public: &HpkePublicKey,
        info: &[u8],
        aad: Option<&[u8]>,
    ) -> Result<Zeroizing<Vec<u8>>> {
        Ok(self.hpke.open(ciphertext, secret, public, info, None, aad)?)
    }

    fn hpke_open_psk(
        &self,
        ciphertext: &HpkeCiphertext,
        secret: &HpkeSecretKey,
        public: &HpkePublicKey,
        info: &[u8],
        aad: Option<&[u8]>,
        psk: HpkePsk<'_>,
    ) -> Result<Zeroizing<Vec<u8>>> {
        Ok(self.hpke.open(ciphertext, secret, public, info, Some(psk), aad)?)
    }

    fn hpke_setup_s(&self, remote: &HpkePublicKey, info: &[u8]) -> Result<(Vec<u8>, Self::HpkeContextS)> {
        Ok(self.hpke.setup_sender(remote, info, None)?)
    }

    fn hpke_setup_r(
        &self,
        enc: &[u8],
        secret: &HpkeSecretKey,
        public: &HpkePublicKey,
        info: &[u8],
    ) -> Result<Self::HpkeContextR> {
        Ok(self.hpke.setup_receiver(enc, secret, public, info, None)?)
    }

    fn kem_derive(&self, ikm: &[u8]) -> Result<(HpkeSecretKey, HpkePublicKey)> {
        Ok(self.hpke.derive(ikm)?)
    }

    fn kem_generate(&self) -> Result<(HpkeSecretKey, HpkePublicKey)> {
        Ok(self.hpke.generate()?)
    }

    fn kem_public_key_validate(&self, key: &HpkePublicKey) -> Result<()> {
        Ok(self.hpke.public_key_validate(key)?)
    }

    fn random_bytes(&self, out: &mut [u8]) -> Result<()> {
        Ok(rand::fill(out)?)
    }

    fn signature_key_generate(&self) -> Result<(SignatureSecretKey, SignaturePublicKey)> {
        let (secret, public) = signing_key()?;
        Ok((secret.to_vec().into(), public.into()))
    }

    fn signature_key_derive_public(&self, secret: &SignatureSecretKey) -> Result<SignaturePublicKey> {
        public_of(secret.as_ref()).map(Into::into)
    }

    fn sign(&self, secret: &SignatureSecretKey, data: &[u8]) -> Result<Vec<u8>> {
        sign(secret.as_ref(), data)
    }

    fn verify(&self, public: &SignaturePublicKey, signature: &[u8], data: &[u8]) -> Result<()> {
        verify(public.as_ref(), signature, data)
    }
}
