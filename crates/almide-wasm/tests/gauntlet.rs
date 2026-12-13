mod harness;
use harness::run_wasm;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const RUN_FLOOR: usize = 30;

fn gauntlet_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/gauntlet").canonicalize().expect("spec/gauntlet exists")
}

fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/gauntlet-manifest.txt")
}

fn cells(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut singles: Vec<_> = std::fs::read_dir(root.join("cells"))
        .expect("cells/")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "almd"))
        .collect();
    singles.sort();
    for p in singles {
        out.push((format!("cells/{}", p.file_name().unwrap().to_string_lossy()), p));
    }
    for sub in ["cells", "pkg"] {
        let mut dirs: Vec<_> = std::fs::read_dir(root.join(sub))
            .expect("gauntlet subdir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("almide.toml").is_file())
            .collect();
        dirs.sort();
        for d in dirs {
            out.push((
                format!("{sub}/{}", d.file_name().unwrap().to_string_lossy()),
                d.join("src/main.almd"),
            ));
        }
    }
    out
}

fn verdict(entry: &Path) -> String {
    let text = std::fs::read_to_string(entry).expect("cell source");
    let path = entry.to_string_lossy();
    let ir = match almide_spine::s5::lower_to_ir(&path, &text) {
        Ok(ir) => ir,
        Err(e) => {
            let first = e.lines().next().unwrap_or("").trim();
            return format!("reject\t{first}");
        }
    };
    match almide_wasm::emit_program(&ir) {
        Ok(bytes) => {
            let run = run_wasm(&bytes).expect("engine runs the module");
            use sha2::Digest;
            let mut h = String::new();
            for b in sha2::Sha256::digest(run.stdout.as_bytes()) {
                let _ = write!(h, "{b:02x}");
            }
            format!("run\texit={} sha256={h}", run.exit)
        }
        Err(almide_wasm::EmitError::Unsupported(r)) => format!("wall\t{r}"),
        Err(almide_wasm::EmitError::OwnershipLowering(d)) => panic!("{d}"),
    }
}

#[test]
fn gauntlet_matches_manifest() {
    let root = gauntlet_root();
    let mut rows = String::new();
    let mut run_count = 0usize;
    for (name, entry) in cells(&root) {
        let v = verdict(&entry);
        if v.starts_with("run\t") {
            run_count += 1;
        }
        rows.push_str(&format!("{v}\t{name}\n"));
    }
    let mp = manifest_path();
    if std::env::var("ALMIDE_UPDATE_GAUNTLET").is_ok() {
        std::fs::write(&mp, &rows).expect("write manifest");
    }
    let want = std::fs::read_to_string(&mp)
        .expect("golden/gauntlet-manifest.txt exists — generate with ALMIDE_UPDATE_GAUNTLET=1");
    if rows != want {
        let diff: Vec<String> = want
            .lines()
            .zip(rows.lines())
            .filter(|(w, g)| w != g)
            .map(|(w, g)| format!("  manifest: {w}\n  actual:   {g}"))
            .collect();
        panic!(
            "gauntlet drift ({} row(s)) — every change, regression OR improvement, is ratified by \
             regenerating: ALMIDE_UPDATE_GAUNTLET=1 cargo test --release -p almide-wasm --test gauntlet\n{}",
            diff.len().max(want.lines().count().abs_diff(rows.lines().count())),
            diff.join("\n")
        );
    }
    assert!(
        run_count >= RUN_FLOOR,
        "run rows fell to {run_count} < RUN_FLOOR {RUN_FLOOR} — a running cell was demoted"
    );
}
