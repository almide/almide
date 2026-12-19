use std::path::{Path, PathBuf};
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

fn tool_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
}

const RUN: &str = "fn same(a: Bytes, b: Bytes, cap: Int) -> Int = {\n\
      var m = 0\n\
      while m < cap and a[m] == b[m] {\n\
        m = m + 1\n\
      }\n\
      m\n\
    }\n";

const STRIDE: &str = "fn same(a: Bytes, b: Bytes, cap: Int) -> Int = {\n\
      var m = 0\n\
      while m < cap and a[m] == b[m] {\n\
        m = m + 2\n\
      }\n\
      m\n\
    }\n";

const MAIN: &str = "import self.scan\n\
    fn here(a: Bytes, b: Bytes, cap: Int) -> Int = {\n\
      var m = 0\n\
      while m < cap and a[m] == b[m] {\n\
        m = m + 1\n\
      }\n\
      m\n\
    }\n\
    fn main() -> Unit = {\n\
      let a = bytes.from_list(list.map(0..<40, (i) => i % 7))\n\
      for cut in [0, 1, 7, 8, 9, 15, 16, 17, 31, 39] {\n\
        var w = bytes.thaw(bytes.from_list(list.map(0..<40, (i) => i % 7)))\n\
        w[cut] = 9\n\
        let b = bytes.freeze(w)\n\
        println(\"${cut} ${scan.same(a, b, 40)} ${here(a, b, 40)} ${scan.same(a, b, cut)} ${scan.same(a, b, 33)}\")\n\
      }\n\
      println(\"${scan.same(a, a, 40)} ${here(a, a, 40)} ${scan.same(a, a, 0)}\")\n\
    }\n";

fn package(scan: &str) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::Builder::new().prefix("almide-equal-run-module-").tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("almide.toml"), "[package]\nname = \"runs\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.join("src/scan.almd"), scan).unwrap();
    std::fs::write(dir.join("src/main.almd"), MAIN).unwrap();
    (tmp, dir)
}

fn bodies_with_a_trailing_zero_count(dir: &Path) -> usize {
    let out = dir.join("out.wasm");
    let built = Command::new(almide_bin())
        .current_dir(dir)
        .args(["build", "src/main.almd", "--target", "wasm", "-o"])
        .arg(&out)
        .output()
        .expect("failed to spawn almide");
    assert!(built.status.success(), "wasm build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let bytes = std::fs::read(&out).unwrap();
    let mut count = 0;
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = payload.expect("valid module") {
            let ops = body.get_operators_reader().expect("operators");
            count += usize::from(ops.into_iter().any(|op| matches!(op, Ok(wasmparser::Operator::I64Ctz))));
        }
    }
    count
}

#[test]
fn an_equal_run_in_an_imported_module_takes_eight_steps_at_once() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let (_keep_run, run) = package(RUN);
    let (_keep_stride, stride) = package(STRIDE);
    assert_eq!(
        bodies_with_a_trailing_zero_count(&run),
        bodies_with_a_trailing_zero_count(&stride) + 1,
        "the module's loop holds a prefix of its own"
    );
    let ran = Command::new(almide_bin())
        .current_dir(&run)
        .args(["run", "src/main.almd", "--target", "wasm"])
        .output()
        .expect("failed to spawn almide");
    assert!(ran.status.success(), "wasm run failed:\n{}", String::from_utf8_lossy(&ran.stderr));
    let expected = "0 0 0 0 0\n1 1 1 1 1\n7 7 7 7 7\n8 8 8 8 8\n9 9 9 9 9\n15 15 15 15 15\n16 16 16 16 16\n17 17 17 17 17\n31 31 31 31 31\n39 39 39 39 33\n40 40 0\n";
    assert_eq!(String::from_utf8_lossy(&ran.stdout), expected);
}
