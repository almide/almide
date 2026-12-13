use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

#[test]
fn unique_by_keyed_by_record_variant_and_float_builds_and_dedups_native() {
    let dir = std::env::temp_dir().join(format!("almd_1812_pin_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("unique_by_user_key.almd");
    std::fs::write(
        &src,
        concat!(
            "type K = { a: String, n: Int }\n",
            "type Parity = | Even | Odd\n",
            "type Tag = | Lo(Int) | Hi\n",
            "fn main() -> Unit = {\n",
            "  println(\"${list.unique_by([\"ab\", \"abc\", \"ad\", \"bc\", \"b\", \"bd\"], (s) => K { a: string.take(s, 1), n: string.len(s) % 2 })}\")\n",
            "  println(\"${list.unique_by([1, 2, 3, 4, 5], (x) => if x % 2 == 0 then Even else Odd)}\")\n",
            "  println(\"${list.unique_by([1, 4, 7, 10, 12, 2], (x) => if x < 10 then Lo(x % 3) else Hi)}\")\n",
            "  println(\"${list.unique_by([1, 2, 3], (x) => if x == 1 then 0.0 else -0.0)}\")\n",
            "  println(\"${list.unique_by([1, 2, 3], (x) => 0.0 / 0.0)}\")\n",
            "}\n",
        ),
    )
    .unwrap();
    let source = std::fs::read_to_string(&src).unwrap();
    let (rust, certificates) =
        almide_mir::pipeline::try_render_rust_source_certified(&source).unwrap();
    assert!(certificates.iter().any(|(kind, _, _)| kind == "ownership"));
    assert!(certificates
        .iter()
        .any(|(kind, _, _)| kind == "native-calls"));
    let generated = dir.join("certified.rs");
    let binary = dir.join("certified");
    std::fs::write(&generated, rust).unwrap();
    let compiled = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
        .arg("--edition=2021")
        .arg(&generated)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let certified = Command::new(binary).output().unwrap();
    let out = Command::new(almide_bin())
        .args(["run", src.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("failed to spawn almide");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    std::fs::remove_dir_all(&dir).ok();
    assert!(
        !stderr.contains("E0277"),
        "a user-type key needs Eq + Hash again:\n{stderr}"
    );
    let expected = "[\"ab\", \"abc\", \"bc\", \"b\"]\n[1, 2]\n[1, 10, 2]\n[1]\n[1, 2, 3]\n";
    assert!(certified.status.success(), "{:?}", certified);
    assert!(certified.stderr.is_empty(), "{:?}", certified);
    assert_eq!(certified.stdout, expected.as_bytes());
    assert!(
        out.status.success() && stdout == expected,
        "unique_by over record/variant/Float keys must build and keep first occurrences natively:\nstdout={stdout}\nstderr={stderr}"
    );
}
