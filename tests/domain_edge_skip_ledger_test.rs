use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn almide_bin() -> Option<String> {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| {
        let release = repo().join("target/release/almide");
        if release.exists() {
            release.to_string_lossy().into_owned()
        } else {
            "almide".to_string()
        }
    });
    Command::new(&bin)
        .arg("--version")
        .output()
        .ok()
        .map(|_| bin)
}

fn python_available() -> bool {
    Command::new("python3").arg("--version").output().is_ok()
}

fn measure(bin: &str, stdlib_dir: &Path, out: &Path) -> String {
    let p = Command::new("python3")
        .arg(repo().join("tools/domain_edge_matrix.py"))
        .args(["--skips-only", "--only", "value", "--almide", bin])
        .arg("--stdlib")
        .arg(stdlib_dir)
        .arg("--json")
        .arg(out)
        .env(
            "PATH",
            format!(
                "/opt/homebrew/bin:{}",
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .output()
        .expect("python3 tools/domain_edge_matrix.py");
    let stdout = String::from_utf8_lossy(&p.stdout).into_owned();
    assert!(
        p.status.success(),
        "tool failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&p.stderr)
    );
    stdout
}

fn gate(measured: &Path) -> (bool, String) {
    let p = Command::new("bash")
        .arg(repo().join("scripts/check-domain-edges.sh"))
        .args(["--only", "value", "--measured"])
        .arg(measured)
        .output()
        .expect("bash scripts/check-domain-edges.sh");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&p.stdout),
        String::from_utf8_lossy(&p.stderr)
    );
    (p.status.success(), text)
}

#[test]
fn a_forged_unbuildable_public_signature_is_named_and_fails_the_gate() {
    let (Some(bin), true) = (almide_bin(), python_available()) else {
        eprintln!("skip: almide binary or python3 unavailable");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("domain-edge-forged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let src = std::fs::read_to_string(repo().join("stdlib/value.almd")).unwrap();
    let needle = "fn index(p: Path, i: Int) -> Path =";
    assert!(
        src.contains(needle),
        "stdlib/value.almd no longer carries `{needle}`; update the forge"
    );
    let forged = src.replace(needle, "fn index(p: Widget, i: Int) -> Path =");
    std::fs::write(tmp.join("value.almd"), forged).unwrap();

    let out = tmp.join("measured.json");
    let summary = measure(&bin, &tmp, &out);
    assert!(
        summary.contains("coverage: 1 of 2 signatures exercised, skipped: [value.index(i): unbuildable: no VALUES entry for parameter type `Widget`]"),
        "the coverage line must NAME the forged skip and its reason:\n{summary}"
    );

    let (ok, text) = gate(&out);
    assert!(!ok, "the gate must fail on a skip that appeared:\n{text}");
    assert!(
        text.contains("UNDECLARED skipped slot") && text.contains("value.index(i): unbuildable"),
        "the gate must name the undeclared skip:\n{text}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn the_real_value_surface_is_fully_exercised_and_the_gate_passes() {
    let (Some(bin), true) = (almide_bin(), python_available()) else {
        eprintln!("skip: almide binary or python3 unavailable");
        return;
    };
    let out = std::env::temp_dir().join(format!("domain-edge-real-{}.json", std::process::id()));
    let summary = measure(&bin, &repo().join("stdlib"), &out);
    assert!(
        summary.contains("coverage: 2 of 2 signatures exercised, skipped: []"),
        "value's two public Int slots (`value.int(n)`, `value.index(i)`) must be exercised, not skipped:\n{summary}"
    );
    let (ok, text) = gate(&out);
    assert!(
        ok,
        "positive control: the committed ledger must pass:\n{text}"
    );
    let _ = std::fs::remove_file(&out);
}
