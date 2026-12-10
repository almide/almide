//! The p3 component's fs service is the p1 fs service
//! (`crates/almide-wasi/src/fs_service.wat`) with its preview-1 import lines
//! replaced by the adapter (`src/p3_fs_adapter.wat`). A preview-1 function
//! the service imports and the adapter does not define leaves the spliced
//! text naming a function nothing declares, and every p3 component carrying
//! the fs service fails to build — #5132's `fd_datasync` did exactly that,
//! seen only by a counted inspection. This holds the two texts together, so
//! the next fs op that reaches a new preview-1 import cannot break the p3
//! leg silently.

use std::collections::BTreeSet;
use std::path::Path;

/// `$name` of every `(import "wasi_snapshot_preview1" "<field>" (func $name ...`.
fn preview1_imports(wat: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in wat.lines() {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix("(import \"wasi_snapshot_preview1\"") else { continue };
        let Some(at) = rest.find("(func $") else { continue };
        let name: String = rest[at + "(func $".len()..]
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ')')
            .collect();
        out.insert(name);
    }
    out
}

/// `$name` of every `(func $name` the text defines (an import's inner
/// `(func $name` is not a definition: those lines start with `(import`).
fn defined_funcs(wat: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in wat.lines() {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix("(func $") else { continue };
        out.insert(rest.chars().take_while(|c| !c.is_whitespace() && *c != ')').collect());
    }
    out
}

fn read(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn every_preview1_import_of_the_fs_service_has_an_adapter_function() {
    let service = read("../almide-wasi/src/fs_service.wat");
    let adapter = read("src/p3_fs_adapter.wat");
    let (_, funcs) = adapter.split_once(";; @@FUNCS@@").expect("the adapter's @@FUNCS@@ marker");
    let imports = preview1_imports(&service);
    assert!(imports.len() >= 10, "read only {} preview-1 imports from the fs service — the scan went blind", imports.len());
    assert!(imports.contains("fd_datasync"), "the scan missed fd_datasync (#5132)");
    let defined = defined_funcs(funcs);
    let missing: Vec<&String> = imports.iter().filter(|n| !defined.contains(*n)).collect();
    assert!(
        missing.is_empty(),
        "the fs service imports preview-1 function(s) the p3 adapter does not define: {missing:?} — \
         add each to crates/almide-wasm-run/src/p3_fs_adapter.wat over wasi:filesystem@0.3.0"
    );
}

#[test]
fn the_scan_names_a_missing_adapter_function() {
    let service = "(module\n  (import \"wasi_snapshot_preview1\" \"fd_sync\" (func $fd_sync (param i32) (result i32)))\n)";
    let adapter_funcs = "  (func $fd_close (param $fd i32) (result i32)\n    (i32.const 0))\n";
    let imports = preview1_imports(service);
    let defined = defined_funcs(adapter_funcs);
    assert_eq!(imports.iter().filter(|n| !defined.contains(*n)).collect::<Vec<_>>(), vec!["fd_sync"]);
}
