//! The crates.io crates the inlined runtime modules are written against (#3346).

/// The TLS crates the `http` runtime module (and `sse`, whose streaming
/// transport is `http`) is written against. rustls from 0.23.43: the hybrid
/// key exchange group (almide-rt-core's http_kx_core.rs) is written against
/// its `hybrid_component` hooks. libcrux-ml-kem is that group's ML-KEM-768 —
/// pure Rust, so the set still asks a build machine for nothing beyond what
/// ring already does.
const TLS_CRATES: &[(&str, &str)] = &[
    ("rustls", r#"{ version = "0.23.43", default-features = false, features = ["ring", "logging", "std", "tls12"] }"#),
    ("webpki-roots", "0.26"),
    ("rustls-native-certs", "0.8"),
    ("libcrux-ml-kem", r#"{ version = "0.0.12", default-features = false, features = ["mlkem768"] }"#),
];

/// Every runtime module whose source uses a crates.io crate, with those crates
/// as (name, Cargo spec) — THE one table both facts derive from (#3346):
///
/// - which crates a generated project's manifest declares, on every build
///   route (bin, `--cdylib`, `--repr-c`, test, `almide run`):
///   [`runtime_crate_deps`]. The bin route once chose an HTTP template and
///   appended `flate2` while the cdylib route declared neither, so a cdylib
///   using `zlib` failed with E0433 on `flate2`;
/// - which modules stay out of the bare-rustc `almide_rt` rlib
///   ([`crate::emit_runtime_crate`]): programs using them take the cargo path.
///
/// A module is in use when its `almide_rt_<module>_` symbols appear in the
/// generated code (the runtime is inlined as source).
pub const RUNTIME_MODULE_CRATES: &[(&str, &[(&str, &str)])] = &[
    ("http", TLS_CRATES),
    ("zlib", &[("flate2", "1"), ("miniz_oxide", "0.8")]),
    ("wasmhost", WASMHOST_CRATES),
];

/// The crates the `wasmhost` runtime module (ADR-0043) is written against:
/// the wasmtime the toolchain embeds (crates/almide-wasm-run, same version
/// and the features a guest run needs), WASI 0.1 to 0.3 and `wasi:http`, and
/// the crates the outgoing-request path is written with (#5136): hyper's
/// client over tokio-rustls, with rustls and webpki-roots as `http` names
/// them. wasmtime-wasi-http is taken without `default-send-request`: a
/// guest's request leaves only as the program's policy says, to the
/// addresses it gives. sha2 finds a guest compiled before, and rustix whose the file it was
/// kept in is.
const WASMHOST_CRATES: &[(&str, &str)] = &[
    ("wasmtime", r#"{ version = "51.0.1", default-features = false, features = ["anyhow", "async", "backtrace", "gc", "gc-copying", "gc-drc", "gc-null", "parallel-compilation", "cranelift", "pooling-allocator", "demangle", "addr2line", "runtime", "component-model", "component-model-async", "threads", "std"] }"#),
    ("wasmtime-wasi", r#"{ version = "51.0.1", default-features = false, features = ["p1", "p2", "p3"] }"#),
    ("wasmtime-wasi-http", r#"{ version = "51.0.1", default-features = false, features = ["p2", "p3", "component-model-async"] }"#),
    ("tokio", r#"{ version = "1", features = ["rt-multi-thread", "time", "net", "macros", "sync", "signal"] }"#),
    ("http", "1"),
    ("http-body-util", "0.1"),
    ("hyper", r#"{ version = "1", features = ["client", "server", "http1"] }"#),
    ("tokio-rustls", r#"{ version = "0.26", default-features = false, features = ["ring", "tls12"] }"#),
    ("rustls", r#"{ version = "0.23.43", default-features = false, features = ["ring", "logging", "std", "tls12"] }"#),
    ("webpki-roots", "0.26"),
    ("sha2", "0.10"),
    // wasmtime's own: whose a file of compiled code must be (geteuid).
    ("rustix", r#"{ version = "1", features = ["process"] }"#),
    // The outgoing TLS offer is http's (http_kx_core.rs, included by
    // wasmhost_core.rs): its hybrid group's ML-KEM-768.
    ("libcrux-ml-kem", r#"{ version = "0.0.12", default-features = false, features = ["mlkem768"] }"#),
];

/// The crates.io dependencies (name, Cargo spec) generated Rust `rs_code`
/// needs for its inlined runtime modules, each crate once, in table order.
///
/// A module is in use when an IDENTIFIER spells one of its symbols, or a
/// path in the selected runtime bodies names one of its external crates.
/// The native floor can carry an internal helper without its public wrapper.
/// ([`crate::rust_idents`]): a user string literal `"almide_rt_zlib_"` is
/// emitted verbatim and must not add flate2 to the manifest (#3486).
pub fn runtime_crate_deps(rs_code: &str) -> Vec<(&'static str, &'static str)> {
    let mut reserved = Vec::new();
    let mut paths = std::collections::HashSet::new();
    let mut previous = ["", ""];
    for token in crate::rust_idents::tokens(rs_code) {
        if token.starts_with("almide_rt_") { reserved.push(token); }
        if token == ":" && previous[1] == ":" { paths.insert(previous[0]); }
        previous = [previous[1], token];
    }
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    for (module, crates) in RUNTIME_MODULE_CRATES {
        let prefix = format!("almide_rt_{module}_");
        // A crate two modules name is the first one's by path: `rustls::` is
        // http's, though wasmhost's forwarding is written with it too.
        let external_path = crates.iter().any(|(name, _)| {
            let shared = RUNTIME_MODULE_CRATES
                .iter()
                .take_while(|(m, _)| m != module)
                .any(|(_, cs)| cs.iter().any(|(n, _)| n == name));
            let ident = name.replace('-', "_");
            !shared && paths.contains(ident.as_str())
        });
        if !reserved.iter().any(|id| id.starts_with(&prefix)) && !external_path {
            continue;
        }
        for &(name, spec) in crates.iter() {
            if !out.iter().any(|(n, _)| *n == name) {
                out.push((name, spec));
            }
        }
    }
    out
}

