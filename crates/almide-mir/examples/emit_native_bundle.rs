use std::io::Write;

fn fail(msg: &str) -> ! {
    let _ = writeln!(std::io::stderr(), "{msg}");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [src, out] = args.as_slice() else { fail("usage: emit_native_bundle <program.almd> <out.rs>") };
    let text = std::fs::read_to_string(src).unwrap_or_else(|e| fail(&format!("read {src}: {e}")));
    let (rust, certs) = std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(move || almide_mir::pipeline::try_render_rust_source_certified(&text))
        .expect("spawn")
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e))
        .unwrap_or_else(|e| fail(&format!("{src} walls on the verified native renderer: {e}")));
    std::fs::write(out, &rust).unwrap_or_else(|e| fail(&format!("write {out}: {e}")));
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(rust.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let path = std::path::absolute(out).map(|p| p.display().to_string()).unwrap_or(out.clone());
    let mut bundle = format!(
        "almide-certificate-bundle 5\nproducer almide-mir emit_native_bundle\nsource {src}\nartifact sha256 {hex} {path}\n"
    );
    for (prop, name, cert) in certs {
        bundle.push_str(&format!("witness {prop} {} {name}\n{cert}\n", cert.len()));
    }
    let _ = std::io::stdout().write_all(bundle.as_bytes());
}
