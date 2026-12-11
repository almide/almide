//! The crates.io crates the inlined runtime modules are written against (#3346).

/// Every runtime module whose source uses a crates.io crate, with those crates
/// as (name, Cargo spec): the `// @crate` lines of `stdlib/<module>.almd`
/// (#5148), THE one declaration both facts derive from (#3346):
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
/// generated code (the runtime is inlined as source). Why each crate is there
/// is written beside its line.
pub use almide_lang::stdlib_info::MODULE_CRATES as RUNTIME_MODULE_CRATES;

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

