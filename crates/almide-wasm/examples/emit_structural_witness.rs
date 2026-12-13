fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(rel), Some(fn_name)) = (args.next(), args.next()) else {
        eprintln!("usage: emit_structural_witness <fixture-rel-path> <fn-name>");
        std::process::exit(2);
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(almide_corpus::resolve(&root, &rel))
        .unwrap_or_else(|e| {
            eprintln!("read {rel}: {e}");
            std::process::exit(2);
        });
    let ir = almide_spine::s5::lower_to_ir(&rel, &text).unwrap_or_else(|e| {
        eprintln!("front: {e}");
        std::process::exit(2);
    });
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir);
    for (name, cert) in almide_wasm::witness::take() {
        if name == fn_name && !cert.starts_with('!') {
            print!("{cert}");
            return;
        }
    }
    eprintln!("fn {fn_name} has no certificate in {rel} — not witnessed, or declined / poisoned (a phase-A coverage regression)");
    std::process::exit(2);
}
