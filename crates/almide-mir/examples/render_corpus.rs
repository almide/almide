use std::io::{BufRead, Write};

fn main() {
    let reasons = std::env::args().any(|arg| arg == "--reasons");
    std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let path = line.expect("stdin");
                let path = path.trim();
                if path.is_empty() {
                    continue;
                }
                let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
                let roots = almide::project::permissions_project_for(path).and_then(|p| p.fs_allow);
                let verdict = match almide_mir::pipeline::try_render_rust_source_scoped(&src, roots) {
                    Ok(_) => "OK".to_string(),
                    Err(e) if reasons => format!("WALL\t{}", e.to_string().replace(['\t', '\n', '\r'], " ")),
                    Err(_) => "WALL".to_string(),
                };
                writeln!(std::io::stdout(), "{path}\t{verdict}").expect("write stdout");
            }
        })
        .expect("spawn")
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e));
}
