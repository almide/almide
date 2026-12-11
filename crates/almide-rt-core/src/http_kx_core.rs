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
//
// Shape discipline: every top-level item here is a function gated on
// `not(target_arch = "wasm32")` and nothing else, like `http_tls_config`. That
// is the one shape of TLS code the verified native render carries (almide-mir's
// native floor takes a function with that gate; it does not take a gated
// constant, static or type), so the hybrid group's types, impls and lengths
// live INSIDE `https_x25519_mlkem768`. A top-level `static` or `struct` here
// would wall every native program that uses `http`.

/// The protocol versions the HTTPS client offers, newest first.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_protocol_versions() -> [&'static rustls::SupportedProtocolVersion; 2] {
    [&rustls::version::TLS13, &rustls::version::TLS12]
}

/// The key exchange groups the HTTPS client offers, most preferred first.
/// The hybrid group leads and the classical X25519 follows it directly: that
/// order is what lets one ClientHello carry both shares.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_kx_groups() -> Vec<&'static dyn rustls::crypto::SupportedKxGroup> {
    vec![
        https_x25519_mlkem768(),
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

/// The crypto provider behind every TLS endpoint in the tree: the table's
/// suites and groups, with signature checking, key loading and randomness
/// from the TLS library's ring provider. rustls 0.23.48 deprecates
/// `ring::default_provider` because its key exchange groups have no
/// post-quantum one; this is the one place the tree reads it, and only for the
/// other three parts: the groups are always the table's, hybrid ML-KEM first.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_crypto_provider() -> rustls::crypto::CryptoProvider {
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    rustls::crypto::CryptoProvider {
        cipher_suites: https_cipher_suites(),
        kx_groups: https_kx_groups(),
        ..ring
    }
}

/// A client configuration that trusts `roots` and offers exactly the table.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_client_config(roots: rustls::RootCertStore) -> Result<rustls::ClientConfig, rustls::Error> {
    Ok(rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(https_crypto_provider()))
        .with_protocol_versions(&https_protocol_versions())?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// A key share of the wrong length, or one ML-KEM refuses.
#[cfg(not(target_arch = "wasm32"))]
fn https_invalid_key_share() -> rustls::Error {
    rustls::Error::PeerMisbehaved(rustls::PeerMisbehaved::InvalidKeyShare)
}

/// Fill `buf` from the TLS library's system random source.
#[cfg(not(target_arch = "wasm32"))]
fn https_fill_random(buf: &mut [u8]) -> Result<(), rustls::Error> {
    https_crypto_provider()
        .secure_random
        .fill(buf)
        .map_err(|_| rustls::Error::FailedToGetRandomBytes)
}

/// The shared secret of the hybrid group: ML-KEM's first, then X25519's.
#[cfg(not(target_arch = "wasm32"))]
fn https_hybrid_secret(post_quantum: &[u8], classical: &[u8]) -> rustls::crypto::SharedSecret {
    let mut hybrid_secret_bytes = Vec::with_capacity(post_quantum.len() + classical.len());
    hybrid_secret_bytes.extend_from_slice(post_quantum);
    hybrid_secret_bytes.extend_from_slice(classical);
    rustls::crypto::SharedSecret::from(hybrid_secret_bytes)
}

/// X25519MLKEM768, the hybrid key exchange group (code point 0x11ec).
///
/// Shares and the secret put ML-KEM first: the client sends its ML-KEM-768
/// encapsulation key followed by its X25519 public key; the server answers
/// with the ML-KEM ciphertext followed by its X25519 public key; the secret
/// is ML-KEM's shared secret followed by X25519's.
#[cfg(not(target_arch = "wasm32"))]
pub fn https_x25519_mlkem768() -> &'static dyn rustls::crypto::SupportedKxGroup {
    /// The ML-KEM-768 encapsulation key the client sends (FIPS 203).
    const HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN: usize = 1184;
    /// The ML-KEM-768 ciphertext the server answers with.
    const HTTPS_MLKEM768_CIPHERTEXT_LEN: usize = 1088;
    /// An X25519 public key.
    const HTTPS_X25519_SHARE_LEN: usize = 32;

    #[derive(Debug)]
    struct HttpsX25519MlKem768;

    /// A started hybrid exchange on the client side.
    struct HttpsActiveX25519MlKem768 {
        classical_half: Box<dyn rustls::crypto::ActiveKeyExchange>,
        ml_kem_pair: libcrux_ml_kem::mlkem768::MlKem768KeyPair,
        hybrid_share: Vec<u8>,
    }

    impl rustls::crypto::SupportedKxGroup for HttpsX25519MlKem768 {
        /// The client side: a fresh ML-KEM-768 key pair and a fresh X25519
        /// key. The share is the encapsulation key, then the X25519 key.
        fn start(&self) -> Result<Box<dyn rustls::crypto::ActiveKeyExchange>, rustls::Error> {
            let classical_half = rustls::crypto::ring::kx_group::X25519.start()?;
            let mut key_seed = [0u8; 64];
            https_fill_random(&mut key_seed)?;
            let ml_kem_pair = libcrux_ml_kem::mlkem768::portable::generate_key_pair(key_seed);
            let mut hybrid_share = Vec::with_capacity(HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN + HTTPS_X25519_SHARE_LEN);
            hybrid_share.extend_from_slice(ml_kem_pair.pk());
            hybrid_share.extend_from_slice(classical_half.pub_key());
            Ok(Box::new(HttpsActiveX25519MlKem768 { classical_half, ml_kem_pair, hybrid_share }))
        }

        /// The server side: encapsulate to the client's key and answer its
        /// X25519 share. The answer is the ciphertext, then the X25519 key.
        fn start_and_complete(&self, client_share: &[u8]) -> Result<rustls::crypto::CompletedKeyExchange, rustls::Error> {
            if client_share.len() != HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN + HTTPS_X25519_SHARE_LEN {
                return Err(https_invalid_key_share());
            }
            let (encapsulation_bytes, classical_share) = client_share.split_at(HTTPS_MLKEM768_ENCAPSULATION_KEY_LEN);
            let encapsulation_key = libcrux_ml_kem::mlkem768::MlKem768PublicKey::try_from(encapsulation_bytes)
                .map_err(|_| https_invalid_key_share())?;
            if !libcrux_ml_kem::mlkem768::portable::validate_public_key(&encapsulation_key) {
                return Err(https_invalid_key_share());
            }
            let classical_done = rustls::crypto::ring::kx_group::X25519.start_and_complete(classical_share)?;
            let mut encapsulation_seed = [0u8; 32];
            https_fill_random(&mut encapsulation_seed)?;
            let (ml_kem_ciphertext, ml_kem_secret) =
                libcrux_ml_kem::mlkem768::portable::encapsulate(&encapsulation_key, encapsulation_seed);
            let mut answer = Vec::with_capacity(HTTPS_MLKEM768_CIPHERTEXT_LEN + HTTPS_X25519_SHARE_LEN);
            answer.extend_from_slice(ml_kem_ciphertext.as_slice());
            answer.extend_from_slice(&classical_done.pub_key);
            Ok(rustls::crypto::CompletedKeyExchange {
                group: rustls::NamedGroup::X25519MLKEM768,
                pub_key: answer,
                secret: https_hybrid_secret(&ml_kem_secret, classical_done.secret.secret_bytes()),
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

    impl rustls::crypto::ActiveKeyExchange for HttpsActiveX25519MlKem768 {
        /// The server chose the hybrid group: decapsulate its ciphertext and
        /// finish X25519 with the public key that follows it.
        fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<rustls::crypto::SharedSecret, rustls::Error> {
            if peer_pub_key.len() != HTTPS_MLKEM768_CIPHERTEXT_LEN + HTTPS_X25519_SHARE_LEN {
                return Err(https_invalid_key_share());
            }
            let (ciphertext_bytes, classical_share) = peer_pub_key.split_at(HTTPS_MLKEM768_CIPHERTEXT_LEN);
            let ml_kem_ciphertext = libcrux_ml_kem::mlkem768::MlKem768Ciphertext::try_from(ciphertext_bytes)
                .map_err(|_| https_invalid_key_share())?;
            let ml_kem_secret =
                libcrux_ml_kem::mlkem768::portable::decapsulate(self.ml_kem_pair.private_key(), &ml_kem_ciphertext);
            let classical_secret = self.classical_half.complete(classical_share)?;
            Ok(https_hybrid_secret(&ml_kem_secret, classical_secret.secret_bytes()))
        }

        /// The X25519 share, offered beside the hybrid one in the same
        /// ClientHello.
        fn hybrid_component(&self) -> Option<(rustls::NamedGroup, &[u8])> {
            Some((self.classical_half.group(), self.classical_half.pub_key()))
        }

        /// The server chose plain X25519: finish with the classical key alone.
        fn complete_hybrid_component(self: Box<Self>, peer_pub_key: &[u8]) -> Result<rustls::crypto::SharedSecret, rustls::Error> {
            self.classical_half.complete(peer_pub_key)
        }

        fn pub_key(&self) -> &[u8] {
            &self.hybrid_share
        }

        fn group(&self) -> rustls::NamedGroup {
            rustls::NamedGroup::X25519MLKEM768
        }
    }

    &HttpsX25519MlKem768
}
