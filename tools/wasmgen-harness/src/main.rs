fn main() {
    let args: Vec<String> = std::env::args().collect();
    let inp = args.get(1).expect("usage: wasmgen-harness <in.almd> <out.wasm>");
    let outp = args.get(2).expect("usage: wasmgen-harness <in.almd> <out.wasm>");
    let source = std::fs::read_to_string(inp).expect("read input");
    let bundled = almide_mir::pipeline::bundled_self_modules(&source);
    let opts = almide::wasm_route::RouteOptions { skip_stock_audit: true, ..Default::default() };
    let modules = almide::wasm_route::ModuleSource::Provided(&bundled);
    match almide::wasm_route::render_wasm_routed("in.almd", &source, modules, opts) {
        Ok(routed) => {
            let mut bytes = routed.bytes.clone();
            if let Ok(wasi) = routed.stock_wasi() {
                bytes.extend_from_slice(&wasi);
            }
            std::fs::write(outp, &bytes).expect("write output");
        }
        Err(e) => {
            eprintln!("WALL: {e:?}");
            std::process::exit(3);
        }
    }
}
