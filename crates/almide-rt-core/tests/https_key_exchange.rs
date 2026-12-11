//! The HTTPS client's offer (docs/roadmap/active/replaceable-cryptography.md,
//! row 6): the table in src/http_kx_core.rs is what a handshake proposes, and
//! a peer that knows the hybrid group X25519MLKEM768 ends up with it.
//!
//! - The table is pinned row by row: a change to what the client offers is an
//!   edit here too, never a side effect of a TLS library upgrade.
//! - The stdlib http client is driven end to end against TLS servers on
//!   loopback that REPORT the key exchange group they negotiated in the
//!   response body. One server knows the hybrid group, one does not; a plain
//!   client without the hybrid group is the control that shows the report is
//!   the server's view and not a constant.
//! - The hybrid secret's order is checked against a server side assembled from
//!   the two primitives by hand, so both halves of the group cannot agree on a
//!   wrong order unnoticed.
//! - ML-KEM-768 is checked against a vector produced by an independent
//!   implementation (Go's crypto/mlkem; the generator is quoted at the vector
//!   test), so the dependency and the seed layout are not taken on trust.
//!
//! The trust variable is read from the process environment, so the client
//! runs in a CHILD process (this test binary re-executed on `child_request`),
//! as in http_client_audit.rs.

use almide_rt_core::http_client_core as client;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const MLKEM768_ENCAPSULATION_KEY_LEN: usize = 1184;
const MLKEM768_CIPHERTEXT_LEN: usize = 1088;
const X25519_SHARE_LEN: usize = 32;

type Groups = Vec<&'static dyn rustls::crypto::SupportedKxGroup>;

/// The classical groups only, X25519 first, as a peer without the hybrid
/// group offers them. Named, not the ring provider's default list: rustls
/// 0.23.48 moved SECP384R1 to the front of that list.
fn classical_groups() -> Groups {
    vec![
        rustls::crypto::ring::kx_group::X25519,
        rustls::crypto::ring::kx_group::SECP256R1,
        rustls::crypto::ring::kx_group::SECP384R1,
    ]
}

// ── the table ──

#[test]
fn the_offer_is_the_table() {
    let provider = client::https_crypto_provider();
    let groups: Vec<rustls::NamedGroup> = provider.kx_groups.iter().map(|g| g.name()).collect();
    assert_eq!(
        groups,
        [
            rustls::NamedGroup::X25519MLKEM768,
            rustls::NamedGroup::X25519,
            rustls::NamedGroup::secp256r1,
            rustls::NamedGroup::secp384r1,
        ]
    );
    let suites: Vec<rustls::CipherSuite> = provider.cipher_suites.iter().map(|s| s.suite()).collect();
    assert_eq!(
        suites,
        [
            rustls::CipherSuite::TLS13_AES_256_GCM_SHA384,
            rustls::CipherSuite::TLS13_AES_128_GCM_SHA256,
            rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
            rustls::CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
            rustls::CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
            rustls::CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
            rustls::CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
            rustls::CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
            rustls::CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
        ]
    );
    let versions: Vec<rustls::ProtocolVersion> = client::https_protocol_versions().iter().map(|v| v.version).collect();
    assert_eq!(versions, [rustls::ProtocolVersion::TLSv1_3, rustls::ProtocolVersion::TLSv1_2]);
}

// ── the hybrid group, without a network ──

#[test]
fn the_shares_put_ml_kem_first_and_both_sides_agree() {
    let group = client::https_x25519_mlkem768();
    assert_eq!(group.name(), rustls::NamedGroup::X25519MLKEM768);
    assert!(group.usable_for_version(rustls::ProtocolVersion::TLSv1_3));
    assert!(!group.usable_for_version(rustls::ProtocolVersion::TLSv1_2));

    let active = group.start().expect("start the client side");
    let client_share = active.pub_key().to_vec();
    assert_eq!(client_share.len(), MLKEM768_ENCAPSULATION_KEY_LEN + X25519_SHARE_LEN);
    // The X25519 key offered on its own is the one at the tail of the hybrid
    // share: ML-KEM's part comes first.
    let (classical_group, classical_share) = active.hybrid_component().expect("a hybrid group names its classical half");
    assert_eq!(classical_group, rustls::NamedGroup::X25519);
    assert_eq!(classical_share, &client_share[MLKEM768_ENCAPSULATION_KEY_LEN..]);

    let server = group.start_and_complete(&client_share).expect("the server side accepts the share");
    assert_eq!(server.group, rustls::NamedGroup::X25519MLKEM768);
    assert_eq!(server.pub_key.len(), MLKEM768_CIPHERTEXT_LEN + X25519_SHARE_LEN);

    let secret = active.complete(&server.pub_key).expect("the client side accepts the answer");
    assert_eq!(secret.secret_bytes().len(), 64);
    assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
}

/// The secret is ML-KEM's shared secret followed by X25519's
/// (draft-ietf-tls-ecdhe-mlkem). The server side here is assembled from the
/// two primitives directly, not from the group's own server half, so a
/// combiner that put the halves in the wrong order on BOTH of its sides
/// would still fail this test.
#[test]
fn the_secret_is_ml_kem_then_x25519() {
    let group = client::https_x25519_mlkem768();
    let active = group.start().expect("start the client side");
    let client_share = active.pub_key().to_vec();
    let (encapsulation_bytes, x25519_share) = client_share.split_at(MLKEM768_ENCAPSULATION_KEY_LEN);

    let encapsulation_key =
        libcrux_ml_kem::mlkem768::MlKem768PublicKey::try_from(encapsulation_bytes).expect("a 1184-byte encapsulation key");
    let (ciphertext, ml_kem_secret) = libcrux_ml_kem::mlkem768::portable::encapsulate(&encapsulation_key, [7u8; 32]);
    let x25519 = rustls::crypto::ring::kx_group::X25519.start_and_complete(x25519_share).expect("X25519 accepts the share");

    let mut answer = ciphertext.as_slice().to_vec();
    answer.extend_from_slice(&x25519.pub_key);
    let mut expected = ml_kem_secret.to_vec();
    expected.extend_from_slice(x25519.secret.secret_bytes());

    let secret = active.complete(&answer).expect("the client side accepts the answer");
    assert_eq!(secret.secret_bytes(), expected.as_slice());
}

#[test]
fn the_classical_half_completes_alone() {
    let group = client::https_x25519_mlkem768();
    let active = group.start().expect("start the client side");
    let (_, classical_share) = active.hybrid_component().expect("a hybrid group names its classical half");
    // A server that only knows X25519 answers the classical share.
    let server = rustls::crypto::ring::kx_group::X25519.start_and_complete(classical_share).expect("X25519 accepts the share");
    let secret = active.complete_hybrid_component(&server.pub_key).expect("the classical half completes");
    assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
}

fn is_invalid_key_share<T>(r: Result<T, rustls::Error>) -> bool {
    matches!(r, Err(rustls::Error::PeerMisbehaved(rustls::PeerMisbehaved::InvalidKeyShare)))
}

#[test]
fn a_malformed_share_is_refused() {
    let group = client::https_x25519_mlkem768();
    let good = group.start().expect("start").pub_key().to_vec();

    // The server side: a share one byte short, one byte long, and one whose
    // ML-KEM key fails the modulus check (every coefficient out of range).
    assert!(is_invalid_key_share(group.start_and_complete(&good[..good.len() - 1])));
    let mut long = good.clone();
    long.push(0);
    assert!(is_invalid_key_share(group.start_and_complete(&long)));
    let mut out_of_range = good.clone();
    out_of_range[..MLKEM768_ENCAPSULATION_KEY_LEN].fill(0xff);
    assert!(is_invalid_key_share(group.start_and_complete(&out_of_range)));

    // The client side: an answer of the wrong length.
    let answer = group.start_and_complete(&good).expect("a well-formed share is accepted").pub_key;
    assert!(is_invalid_key_share(group.start().expect("start").complete(&answer[..answer.len() - 1])));
}

// ── ML-KEM-768 against an independent implementation ──

/// One field of tests/data/mlkem768_reference_vector.txt, hex-decoded.
fn reference(field: &str) -> Vec<u8> {
    let text = include_str!("data/mlkem768_reference_vector.txt");
    let hex = text
        .lines()
        .find_map(|l| l.strip_prefix(field).and_then(|r| r.strip_prefix('=')))
        .unwrap_or_else(|| panic!("the reference vector has no `{field}` line"));
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("the reference vector is hex"))
        .collect()
}

/// The vector is the output of Go's crypto/mlkem (go1.27rc2) for the seed
/// 00 01 .. 3f, produced by:
///
/// ```text
/// seed := make([]byte, mlkem.SeedSize); for i := range seed { seed[i] = byte(i) }
/// dk, _ := mlkem.NewDecapsulationKey768(seed)
/// shared, ct := dk.EncapsulationKey().Encapsulate()
/// // printed: seed, dk.EncapsulationKey().Bytes(), ct, shared
/// ```
///
/// The same seed must expand to the same encapsulation key here, and the
/// ciphertext Go made must decapsulate to Go's shared secret.
#[test]
fn ml_kem_768_agrees_with_an_independent_implementation() {
    let seed: [u8; 64] = reference("seed").try_into().expect("a 64-byte seed");
    let key_pair = libcrux_ml_kem::mlkem768::portable::generate_key_pair(seed);
    assert_eq!(key_pair.pk().as_slice(), reference("encapsulation_key").as_slice());

    let ciphertext = libcrux_ml_kem::mlkem768::MlKem768Ciphertext::try_from(reference("ciphertext").as_slice())
        .expect("a 1088-byte ciphertext");
    let shared = libcrux_ml_kem::mlkem768::portable::decapsulate(key_pair.private_key(), &ciphertext);
    assert_eq!(shared.as_slice(), reference("shared_secret").as_slice());
}

// ── the stdlib http client against servers that report the group ──

/// A CA and a `localhost` leaf signed by it: the CA as PEM and as DER, and a
/// server configuration that presents the leaf and knows `groups`.
fn tls_material(groups: Groups) -> Result<(String, rustls::pki_types::CertificateDer<'static>, rustls::ServerConfig), Box<dyn std::error::Error>> {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
    let ca_key = KeyPair::generate()?;
    let mut ca_params = CertificateParams::new(Vec::<String>::new())?;
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.distinguished_name.push(rcgen::DnType::CommonName, "almide key exchange test CA");
    let ca = ca_params.self_signed(&ca_key)?;
    let leaf_key = KeyPair::generate()?;
    let leaf_params = CertificateParams::new(vec!["localhost".to_string()])?;
    let issuer = rcgen::Issuer::from_params(&ca_params, &ca_key);
    let leaf = leaf_params.signed_by(&leaf_key, &issuer)?;
    let chain = vec![leaf.der().clone()];
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(leaf_key.serialize_der().into());
    let provider = rustls::crypto::CryptoProvider { kx_groups: groups, ..client::https_crypto_provider() };
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
    Ok((ca.pem(), ca.der().clone(), cfg))
}

/// Answer one TLS request on `tcp` with the key exchange group this server
/// negotiated, as the body.
fn serve_reporting_the_group(cfg: Arc<rustls::ServerConfig>, mut tcp: TcpStream) {
    tcp.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let Ok(mut conn) = rustls::ServerConnection::new(cfg) else { return };
    {
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        let mut head = Vec::new();
        let mut b = [0u8; 1024];
        while !head.ends_with(b"\r\n\r\n") {
            match tls.read(&mut b) {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&b[..n]),
            }
        }
    }
    let body = match conn.negotiated_key_exchange_group() {
        Some(group) => format!("{:?}", group.name()),
        None => "none".to_string(),
    };
    let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
    let _ = tls.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    tls.conn.send_close_notify();
    let _ = tls.flush();
}

/// A TLS server on loopback that knows `groups` and reports the negotiated
/// one, for `connections` connections. Returns (port, CA PEM path, CA DER).
fn reporting_origin(groups: Groups, connections: usize) -> (u16, std::path::PathBuf, rustls::pki_types::CertificateDer<'static>) {
    let (ca_pem, ca_der, cfg) = tls_material(groups).expect("generate the test CA, leaf and server config");
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("almide-kx-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the CA directory");
    let ca_path = dir.join("ca.pem");
    std::fs::write(&ca_path, ca_pem).expect("write the CA PEM");

    let cfg = Arc::new(cfg);
    let l = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let port = l.local_addr().expect("a bound listener has an address").port();
    thread::spawn(move || {
        for _ in 0..connections {
            let Ok((tcp, _)) = l.accept() else { return };
            serve_reporting_the_group(cfg.clone(), tcp);
        }
    });
    (port, ca_path, ca_der)
}

/// GET `url` with the stdlib http client in a fresh process that trusts the
/// CA at `ca` and has no proxy configured. `ok <status> <body>` or `err …`.
fn stdlib_get(url: &str, ca: &std::path::Path) -> String {
    let mut cmd = Command::new(std::env::current_exe().expect("the test binary path"));
    cmd.args(["--exact", "child_request", "--nocapture", "--test-threads=1"]);
    for v in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy", "SSL_CERT_DIR", "REQUEST_METHOD"] {
        cmd.env_remove(v);
    }
    cmd.env("HTTPS_KX_CHILD_URL", url);
    cmd.env("SSL_CERT_FILE", ca);
    let out = cmd.output().expect("run child");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    stdout
        .lines()
        .find_map(|l| l.split_once("RESULT:").map(|(_, r)| r))
        .map(str::to_string)
        .unwrap_or_else(|| panic!("child printed no RESULT line\nstdout:\n{stdout}\nstderr:\n{}", String::from_utf8_lossy(&out.stderr)))
}

/// The child side of [`stdlib_get`]. A no-op in an ordinary test run.
#[test]
fn child_request() {
    let Ok(url) = std::env::var("HTTPS_KX_CHILD_URL") else { return };
    let headers: Vec<(String, String)> = Vec::new();
    match client::request_response("GET", &url, "", &headers) {
        Ok((status, _, body)) => println!("RESULT:ok {status} {body}"),
        Err(e) => println!("RESULT:err {e}"),
    }
}

/// GET `/` with a plain TLS client that offers `groups` and trusts `ca`.
/// The response body.
fn plain_get(port: u16, ca: rustls::pki_types::CertificateDer<'static>, groups: Groups) -> String {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(ca).expect("the test CA is a certificate");
    let provider = rustls::crypto::CryptoProvider { kx_groups: groups, ..client::https_crypto_provider() };
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("the ring provider supports the default versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from("localhost").expect("a DNS name");
    let mut conn = rustls::ClientConnection::new(Arc::new(cfg), name).expect("a client connection");
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).expect("connect to the loopback server");
    tcp.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
    tls.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").expect("send the request");
    let mut response = String::new();
    let _ = tls.read_to_string(&mut response);
    response.rsplit("\r\n\r\n").next().unwrap_or_default().to_string()
}

#[test]
fn a_peer_that_knows_the_hybrid_group_negotiates_it() {
    let (port, ca, _) = reporting_origin(client::https_kx_groups(), 1);
    assert_eq!(stdlib_get(&format!("https://localhost:{port}/"), &ca), "ok 200 X25519MLKEM768");
}

#[test]
fn a_peer_without_the_hybrid_group_is_still_reached_on_x25519() {
    let (port, ca, _) = reporting_origin(classical_groups(), 1);
    assert_eq!(stdlib_get(&format!("https://localhost:{port}/"), &ca), "ok 200 X25519");
}

/// The control: the same hybrid-capable server reports X25519 for a client
/// whose offer lacks the hybrid group, and the hybrid group for one that
/// carries the table. The report follows the client's offer.
#[test]
fn the_reported_group_follows_what_the_client_offers() {
    let (port, _, ca) = reporting_origin(client::https_kx_groups(), 2);
    assert_eq!(plain_get(port, ca.clone(), classical_groups()), "X25519");
    assert_eq!(plain_get(port, ca, client::https_kx_groups()), "X25519MLKEM768");
}
