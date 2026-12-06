// The HTTPS client's offer (docs/roadmap/active/replaceable-cryptography.md,
// row 6): ONE table of what a TLS handshake proposes -- protocol versions,
// cipher suites and key exchange groups -- read by both TLS clients in the
// tree: the stdlib `http` client (`http_tls_config` in http_route_core.rs)
// and the dependency fetch (src/fetch/http.rs). Nothing in the table is left
// to the TLS library's defaults, so upgrading the library cannot change what
// a program offers; tests/https_key_exchange.rs pins every row.
//
// The first group is X25519MLKEM768 (draft-ietf-tls-ecdhe-mlkem): ML-KEM-768
// (FIPS 203) and X25519 together, so a handshake recorded today stays private
// unless BOTH are broken. A peer that does not know the group answers the
// plain X25519 share sent beside it, with no extra round trip.
//
// ML-KEM is libcrux-ml-kem's PORTABLE implementation, named explicitly: that
// is the code path its authors verify with hax and F*, it is pure Rust, and it
// behaves the same on every CPU. The classical half is the TLS library's own
// X25519, so the two shares a hybrid offer carries use one X25519 key.
//
// Splice discipline (see http_client_core.rs): no `use` lines, every type
// written fully qualified.

/// The ML-KEM-768 encapsulation key the client sends (FIPS 203).
#[cfg(not(target_arch = "wasm32"))]
const HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN: usize = 1184;
/// The ML-KEM-768 ciphertext the server answers with.
#[cfg(not(target_arch = "wasm32"))]
const HTTPS_MLKEM768_CIPHERTEXT_LEN: usize = 1088;
/// An X25519 public key.
#[cfg(not(target_arch = "wasm32"))]
const HTTPS_X25519_SHARE_LEN: usize = 32;

/// The protocol versions the HTTPS client offers, newest first.
#[cfg(not(target_arch = "wasm32"))]
pub static HTTPS_PROTOCOL_VERSIONS: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS13, &rustls::version::TLS12];

/// The key exchange groups the HTTPS client offers, most preferred first.
/// The hybrid group leads and the classical X25519 follows it directly: that
/// order is what lets one ClientHello carry both shares.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_kx_groups() -> Vec<&'static dyn rustls::crypto::SupportedKxGroup> {
    vec![
        &HTTPS_X25519MLKEM768 as &'static dyn rustls::crypto::SupportedKxGroup,
        rustls::crypto::ring::kx_group::X25519,
        rustls::crypto::ring::kx_group::SECP256R1,
        rustls::crypto::ring::kx_group::SECP384R1,
    ]
}

/// The cipher suites the HTTPS client offers, most preferred first.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_cipher_suites() -> Vec<rustls::SupportedCipherSuite> {
    vec![
        rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384,
        rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256,
        rustls::crypto::ring::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
        rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
        rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
        rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
        rustls::crypto::ring::cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        rustls::crypto::ring::cipher_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        rustls::crypto::ring::cipher_suite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
    ]
}

/// The crypto provider behind every HTTPS client in the tree: the table's
/// suites and groups, with signature checking, key loading and randomness
/// from the TLS library's ring provider.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::CryptoProvider {
        cipher_suites: https_cipher_suites(),
        kx_groups: https_kx_groups(),
        ..rustls::crypto::ring::default_provider()
    }
}

/// A client configuration that trusts `roots` and offers exactly the table.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_client_config(roots: rustls::RootCertStore) -> Result<rustls::ClientConfig, rustls::Error> {
    Ok(rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(https_crypto_provider()))
        .with_protocol_versions(HTTPS_PROTOCOL_VERSIONS)?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// X25519MLKEM768, the hybrid key exchange group (code point 0x11ec).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct HttpsX25519MlKem768;

/// The one instance the table offers.
#[cfg(not(target_arch = "wasm32"))]
pub static HTTPS_X25519MLKEM768: HttpsX25519MlKem768 = HttpsX25519MlKem768;

/// A key share of the wrong length, or one ML-KEM refuses.
#[cfg(not(target_arch = "wasm32"))]
fn https_invalid_key_share() -> rustls::Error {
    rustls::Error::PeerMisbehaved(rustls::PeerMisbehaved::InvalidKeyShare)
}

/// `N` bytes from the TLS library's system random source.
#[cfg(not(target_arch = "wasm32"))]
fn https_random_bytes<const N: usize>() -> Result<[u8; N], rustls::Error> {
    let mut out = [0u8; N];
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut out)
        .map_err(|_| rustls::Error::FailedToGetRandomBytes)?;
    Ok(out)
}

/// The shared secret of the hybrid group: ML-KEM's first, then X25519's.
#[cfg(not(target_arch = "wasm32"))]
fn https_hybrid_secret(post_quantum: &[u8], classical: &[u8]) -> rustls::crypto::SharedSecret {
    let mut secret = Vec::with_capacity(post_quantum.len() + classical.len());
    secret.extend_from_slice(post_quantum);
    secret.extend_from_slice(classical);
    rustls::crypto::SharedSecret::from(secret)
}

#[cfg(not(target_arch = "wasm32"))]
impl rustls::crypto::SupportedKxGroup for HttpsX25519MlKem768 {
    /// The client side: a fresh ML-KEM-768 key pair and a fresh X25519 key.
    /// The share is the encapsulation key followed by the X25519 public key.
    fn start(&self) -> Result<Box<dyn rustls::crypto::ActiveKeyExchange>, rustls::Error> {
        let classical = rustls::crypto::ring::kx_group::X25519.start()?;
        let key_pair = libcrux_ml_kem::mlkem768::portable::generate_key_pair(https_random_bytes::<64>()?);
        let mut share = Vec::with_capacity(HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN + HTTPS_X25519_SHARE_LEN);
        share.extend_from_slice(key_pair.pk());
        share.extend_from_slice(classical.pub_key());
        Ok(Box::new(HttpsActiveX25519MlKem768 { classical, key_pair, share }))
    }

    /// The server side: encapsulate to the client's key and answer its X25519
    /// share. The answer is the ciphertext followed by the X25519 public key.
    fn start_and_complete(&self, client_share: &[u8]) -> Result<rustls::crypto::CompletedKeyExchange, rustls::Error> {
        if client_share.len() != HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN + HTTPS_X25519_SHARE_LEN {
            return Err(https_invalid_key_share());
        }
        let (encapsulation_key, classical_share) = client_share.split_at(HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN);
        let encapsulation_key = libcrux_ml_kem::mlkem768::MlKem768PublicKey::try_from(encapsulation_key)
            .map_err(|_| https_invalid_key_share())?;
        if !libcrux_ml_kem::mlkem768::portable::validate_public_key(&encapsulation_key) {
            return Err(https_invalid_key_share());
        }
        let classical = rustls::crypto::ring::kx_group::X25519.start_and_complete(classical_share)?;
        let (ciphertext, post_quantum_secret) =
            libcrux_ml_kem::mlkem768::portable::encapsulate(&encapsulation_key, https_random_bytes::<32>()?);
        let mut share = Vec::with_capacity(HTTPS_MLKEM768_CIPHERTEXT_LEN + HTTPS_X25519_SHARE_LEN);
        share.extend_from_slice(ciphertext.as_slice());
        share.extend_from_slice(&classical.pub_key);
        Ok(rustls::crypto::CompletedKeyExchange {
            group: rustls::NamedGroup::X25519MLKEM768,
            pub_key: share,
            secret: https_hybrid_secret(&post_quantum_secret, classical.secret.secret_bytes()),
        })
    }

    fn name(&self) -> rustls::NamedGroup {
        rustls::NamedGroup::X25519MLKEM768
    }

    /// TLS 1.3 only: the group has no TLS 1.2 form.
    fn usable_for_version(&self, version: rustls::ProtocolVersion) -> bool {
        version == rustls::ProtocolVersion::TLSv1_3
    }
}

/// A started hybrid exchange on the client side.
#[cfg(not(target_arch = "wasm32"))]
struct HttpsActiveX25519MlKem768 {
    classical: Box<dyn rustls::crypto::ActiveKeyExchange>,
    key_pair: libcrux_ml_kem::mlkem768::MlKem768KeyPair,
    share: Vec<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
impl rustls::crypto::ActiveKeyExchange for HttpsActiveX25519MlKem768 {
    /// The server chose the hybrid group: decapsulate its ciphertext and
    /// finish X25519 with the public key that follows it.
    fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<rustls::crypto::SharedSecret, rustls::Error> {
        if peer_pub_key.len() != HTTPS_MLKEM768_CIPHERTEXT_LEN + HTTPS_X25519_SHARE_LEN {
            return Err(https_invalid_key_share());
        }
        let (ciphertext, classical_share) = peer_pub_key.split_at(HTTPS_MLKEM768_CIPHERTEXT_LEN);
        let ciphertext = libcrux_ml_kem::mlkem768::MlKem768Ciphertext::try_from(ciphertext)
            .map_err(|_| https_invalid_key_share())?;
        let post_quantum_secret =
            libcrux_ml_kem::mlkem768::portable::decapsulate(self.key_pair.private_key(), &ciphertext);
        let classical_secret = self.classical.complete(classical_share)?;
        Ok(https_hybrid_secret(&post_quantum_secret, classical_secret.secret_bytes()))
    }

    /// The X25519 share, offered beside the hybrid one in the same ClientHello.
    fn hybrid_component(&self) -> Option<(rustls::NamedGroup, &[u8])> {
        Some((self.classical.group(), self.classical.pub_key()))
    }

    /// The server chose plain X25519: finish with the classical key alone.
    fn complete_hybrid_component(self: Box<Self>, peer_pub_key: &[u8]) -> Result<rustls::crypto::SharedSecret, rustls::Error> {
        self.classical.complete(peer_pub_key)
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn group(&self) -> rustls::NamedGroup {
        rustls::NamedGroup::X25519MLKEM768
    }
}
