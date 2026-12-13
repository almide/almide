//! same-line `// fresh-fn: <why>` marker — or it is a clone dropping a

use std::path::{Path, PathBuf};

const GUARDED_EMPTIES: &[&str] = &["mutated_params: vec![]", "mutated_params: Vec::new()"];

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("readable dir").flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rust_sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn empty_mutated_params_is_declared_fresh() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for e in std::fs::read_dir(&crates).expect("crates/").flatten() {
        let src = e.path().join("src");
        if src.is_dir() {
            rust_sources(&src, &mut files);
        }
    }
    assert!(files.len() > 50, "source sweep looks broken: {} files", files.len());
    let mut offences = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).expect("readable source");
        for (i, line) in text.lines().enumerate() {
            if GUARDED_EMPTIES.iter().any(|g| line.contains(g)) && !line.contains("fresh-fn:") {
                offences.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(
        offences.is_empty(),
        "empty `mutated_params` without a `// fresh-fn: <why>` marker — a clone that drops \
         this flag silently loses mut-param writeback (the c3 class). Either propagate the \
         original's flags, or state why the function is genuinely fresh:\n{}",
        offences.join("\n")
    );
}
