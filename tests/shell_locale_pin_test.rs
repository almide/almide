use std::fs;
use std::path::{Path, PathBuf};

const TOOLING_DIRS: &[&str] = &["scripts", "proofs", "docs"];

fn shell_scripts(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if p.is_dir() {
            if name == "target" || name == "node_modules" {
                continue;
            }
            shell_scripts(&p, out);
        } else if name.ends_with(".sh") {
            out.push(p);
        }
    }
}

fn invokes_sort(src: &str) -> bool {
    src.lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with('#')
        })
        .any(|l| {
            l.contains("| sort") || l.contains("|sort") || l.trim_start().starts_with("sort ")
        })
}

#[test]
fn every_sorting_script_pins_the_collation_locale() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for d in TOOLING_DIRS {
        shell_scripts(&root.join(d), &mut files);
    }
    assert!(
        !files.is_empty(),
        "found no shell scripts under {TOOLING_DIRS:?} — the walker is broken, not the repo"
    );

    let mut offenders = Vec::new();
    for f in &files {
        let Ok(src) = fs::read_to_string(f) else { continue };
        if invokes_sort(&src) && !src.contains("LC_ALL") {
            offenders.push(f.strip_prefix(&root).unwrap().to_string_lossy().to_string());
        }
    }

    assert!(
        offenders.is_empty(),
        "these scripts sort without pinning the collation locale, so their output depends on \
         the machine that ran them (#1031). Add `export LC_ALL=C` next to `set -euo pipefail`:\n  {}",
        offenders.join("\n  ")
    );
}
