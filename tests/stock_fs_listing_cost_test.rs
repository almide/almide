use std::path::{Path, PathBuf};
use std::process::Command;

const ENTRIES: usize = 6000;

const FUEL: u64 = 150_000_000;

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

fn has_wasmtime() -> bool {
    let ok = Command::new("wasmtime").arg("--version").output().is_ok();
    if !ok {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: wasmtime is not on PATH");
        eprintln!("skipping: wasmtime is not on PATH");
    }
    ok
}

fn probe_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-stock-listing-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("d/sub")).expect("mkdir");
    for i in 0..ENTRIES {
        std::fs::write(dir.join(format!("d/f{}", 100_000 + i)), "a").expect("write");
    }
    std::fs::write(dir.join("d/sub/inner"), "a").expect("write");
    dir
}

fn program(call: &str) -> String {
    format!(
        "import fs\n\neffect fn main() -> Unit = {{\n  let xs = {call}!\n  println(\"${{list.len(xs)}}\")\n  println(xs |> list.join(\",\"))\n}}\n"
    )
}

fn native(dir: &Path) -> String {
    let o = Command::new(almide_bin()).args(["run", "probe.almd"]).current_dir(dir).output().expect("spawn almide");
    assert!(o.status.success(), "native run failed:\n{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).expect("utf8")
}

fn build_stock(dir: &Path) {
    let o = Command::new(almide_bin())
        .args(["build", "probe.almd", "--target", "wasm", "-o", "probe.wasm"])
        .current_dir(dir)
        .output()
        .expect("spawn almide");
    assert!(o.status.success(), "stock build failed:\n{}", String::from_utf8_lossy(&o.stderr));
}

fn stock_fueled(dir: &Path) -> String {
    build_stock(dir);
    let o = Command::new("wasmtime")
        .args(["run", "--dir=.", "-W"])
        .arg(format!("fuel={FUEL}"))
        .arg("probe.wasm")
        .current_dir(dir)
        .output()
        .expect("spawn wasmtime");
    assert!(
        o.status.success(),
        "the stock listing did not finish within {FUEL} instructions for {ENTRIES} entries \
         (a quadratic sort?):\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).expect("utf8")
}

fn check(tag: &str, call: &str) {
    if !has_wasmtime() {
        return;
    }
    let dir = probe_dir(tag);
    std::fs::write(dir.join("probe.almd"), program(call)).expect("write");
    let want = native(&dir);
    assert!(want.lines().next().is_some_and(|n| n.parse::<usize>().unwrap() >= ENTRIES), "native: {want:.80}");
    let got = stock_fueled(&dir);
    assert!(got == want, "stock {call} differs from native (first 200 bytes):\n{:.200}\nvs\n{:.200}", got, want);
    let _ = std::fs::remove_dir_all(&dir);
}

fn readdir_calls(dir: &Path) -> Option<usize> {
    let o = Command::new("wasmtime")
        .args(["run", "--dir=.", "probe.wasm"])
        .env("WASMTIME_LOG", "wasmtime_wasi=trace")
        .current_dir(dir)
        .output()
        .expect("spawn wasmtime");
    assert!(o.status.success(), "stock run failed");
    let log = String::from_utf8_lossy(&o.stderr);
    let calls = log.lines().filter(|l| l.contains("fd_readdir") && l.contains("cookie=")).count();
    (calls > 0).then_some(calls)
}

#[test]
fn stock_list_dir_reads_in_logarithmic_passes() {
    if !has_wasmtime() {
        return;
    }
    let dir = probe_dir("passes");
    std::fs::write(dir.join("probe.almd"), program("fs.list_dir(\"d\")")).expect("write");
    build_stock(&dir);
    let Some(calls) = readdir_calls(&dir) else {
        eprintln!("skipping: this wasmtime does not trace fd_readdir");
        return;
    };
    let bytes = ENTRIES * (24 + 7);
    let doubling = (bytes / 16384 + 1).next_power_of_two().trailing_zeros() as usize + 1;
    assert!(
        calls <= doubling,
        "{calls} fd_readdir passes for {ENTRIES} entries; a doubling buffer needs at most {doubling}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stock_list_dir_reads_a_directory_its_size_bounds_in_one_pass() {
    if !has_wasmtime() {
        return;
    }
    let dir = probe_dir("one-pass");
    let st_size = std::fs::metadata(dir.join("d")).expect("stat d").len() as usize;
    let bytes = (ENTRIES + 3) * (24 + 7);
    if 4 * st_size < bytes {
        eprintln!("skipping: this filesystem's directory size ({st_size} B) does not bound its {bytes} B of dirents");
        return;
    }
    std::fs::write(dir.join("probe.almd"), program("fs.list_dir(\"d\")")).expect("write");
    build_stock(&dir);
    let Some(calls) = readdir_calls(&dir) else {
        eprintln!("skipping: this wasmtime does not trace fd_readdir");
        return;
    };
    assert_eq!(calls, 1, "{calls} fd_readdir passes for {ENTRIES} entries in a directory of {st_size} B");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stock_list_dir_sorts_in_n_log_n() {
    check("list_dir", "fs.list_dir(\"d\")");
}

#[test]
fn stock_walk_sorts_in_n_log_n() {
    check("walk", "fs.walk(\"d\")");
}

#[test]
fn stock_glob_sorts_in_n_log_n() {
    check("glob", "fs.glob(\"d/*\")");
}
