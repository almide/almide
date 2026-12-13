fn main() {
    embed_diagnostic_docs();
    emit_version_line();
}

fn emit_version_line() {
    println!("cargo:rerun-if-env-changed=ALMIDE_BUILD_PROVENANCE");
    println!("cargo:rerun-if-env-changed=ALMIDE_BUILD_SHA");
    let kind = match std::env::var("ALMIDE_BUILD_PROVENANCE").as_deref() {
        Ok("release") => "release",
        _ => "dev",
    };
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    let line = match std::env::var("ALMIDE_BUILD_SHA") {
        Ok(sha) if !sha.trim().is_empty() => {
            let short: String = sha.trim().chars().take(9).collect();
            format!("{} ({}, {})", version, kind, short)
        }
        _ => format!("{} ({})", version, kind),
    };
    println!("cargo:rustc-env=ALMIDE_VERSION_LINE={}", line);
}

fn embed_diagnostic_docs() {
    let docs_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/diagnostics");
    println!("cargo:rerun-if-changed={}", docs_dir.display());
    let mut codes: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(&docs_dir)
        .expect("docs/diagnostics must exist — `almide explain` embeds it")
        .filter_map(|e| {
            let path = e.ok()?.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            (path.extension()?.to_str()? == "md"
                && stem.starts_with('E')
                && stem[1..].chars().all(|c| c.is_ascii_digit()))
            .then_some((stem, path))
        })
        .collect();
    codes.sort();
    let mut out = String::from(
        "/// Every diagnostic doc under docs/diagnostics, embedded at build time (#923).\n\
         static DIAGNOSTIC_DOCS: &[(&str, &str)] = &[\n",
    );
    for (code, path) in &codes {
        out.push_str(&format!(
            "    ({:?}, include_str!({:?})),\n",
            code,
            path.display().to_string()
        ));
    }
    out.push_str("];\n");
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("diagnostic_docs.rs");
    std::fs::write(dest, out).expect("write diagnostic_docs.rs");
}
