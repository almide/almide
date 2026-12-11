//! A program that hosts wasm runs it on the wasmtime the toolchain embeds
//! (ADR-0043): the `wasmhost` crates of `RUNTIME_MODULE_CRATES` name the
//! version crates/almide-wasm-run pins, so one security release moves both.
//! (A test file, not a unit test: the pin is read from another package's
//! manifest, which a vendored almide-codegen does not ship, #3361.)

#[test]
fn wasmhost_links_the_wasmtime_the_toolchain_embeds() {
    let pinned = include_str!("../../almide-wasm-run/Cargo.toml")
        .lines()
        .find_map(|line| line.strip_prefix("wasmtime = { version = \""))
        .and_then(|rest| rest.split('"').next())
        .expect("crates/almide-wasm-run pins wasmtime");
    let crates = almide_codegen::RUNTIME_MODULE_CRATES
        .iter()
        .find(|(module, _)| *module == "wasmhost")
        .map(|(_, crates)| *crates)
        .expect("the wasmhost runtime module names its crates");
    for name in ["wasmtime", "wasmtime-wasi", "wasmtime-wasi-http"] {
        let spec = crates.iter().find(|(n, _)| *n == name).map(|(_, spec)| *spec).expect(name);
        assert!(spec.contains(&format!("version = \"{pinned}\"")), "{name}: {spec} (the toolchain pins {pinned})");
    }
}
