use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = r#"fn main() -> Unit = {
  let big = 9223372036854775807
  println(int.to_string(big + 1))
  println(int.to_string(int.abs(-9223372036854775807 - 1)))
}
"#;

const WRAPPED: &str = "-9223372036854775808\n-9223372036854775808\n";

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("almide-rt-profile-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

fn run_dir(tmp: &Path) -> PathBuf {
    std::fs::read_dir(tmp)
        .expect("tmp")
        .filter_map(|e| e.ok().map(|e| e.path().join("run")))
        .find(|p| p.join("almide-rustc.json").is_file())
        .unwrap_or_else(|| panic!("no rustc-built project under {}", tmp.display()))
}

fn strings(v: &serde_json::Value) -> Vec<String> {
    v.as_array().expect("argv").iter().map(|a| a.as_str().expect("arg").to_string()).collect()
}

fn has_pair(argv: &[String], a: &str, b: &str) -> bool {
    argv.windows(2).any(|w| w[0] == a && w[1] == b)
}

fn after(argv: &[String], flag: &str) -> String {
    let i = argv.iter().position(|a| a == flag).unwrap_or_else(|| panic!("no {flag} in {argv:?}"));
    argv[i + 1].clone()
}

fn replay(argv: &[String], swap: &[(&str, &str)]) {
    let args: Vec<String> = argv
        .iter()
        .map(|a| swap.iter().fold(a.clone(), |acc, (from, to)| acc.replace(from, to)))
        .collect();
    let out = Command::new("rustc").args(&args).output().expect("spawn rustc");
    assert!(out.status.success(), "replayed rustc failed:\n{}", String::from_utf8_lossy(&out.stderr));
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("mkdir");
    for e in std::fs::read_dir(from).expect("read_dir") {
        let e = e.expect("entry");
        let p = e.path();
        if p.is_dir() {
            copy_tree(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).expect("copy");
        }
    }
}

fn plant(file: &Path, header: &str, stmt: &str) {
    let src = std::fs::read_to_string(file).expect("read");
    let at = src.find(header).unwrap_or_else(|| panic!("`{header}` not in {}", file.display()));
    let open = at + src[at..].find('{').expect("fn body") + 1;
    let planted = format!("{}\n{stmt}\n{}", &src[..open], &src[open..]);
    std::fs::write(file, planted).expect("write");
}

#[test]
fn both_crates_build_without_debug_assertions_as_the_standard_build() {
    let work = scratch("build");
    let tmp = work.join("tmp");
    std::fs::create_dir_all(&tmp).expect("tmp");
    let src = work.join("p.almd");
    std::fs::write(&src, PROGRAM).expect("write program");
    let bin = work.join("p");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", src.to_str().unwrap(), "-o", bin.to_str().unwrap()])
        .env("TMPDIR", &tmp)
        .env("ALMIDE_VERIFIED_DEBUG", "1")
        .output()
        .expect("spawn almide");
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "almide build failed:\n{log}");
    assert!(log.contains("native: v1 trust-spine render"), "the probe must render on v1:\n{log}");
    let ran = Command::new(&bin).output().expect("run");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), WRAPPED, "overflow must wrap on the native leg");

    let run = run_dir(&tmp);
    assert!(!run.join("Cargo.toml").exists(), "cargo built the program; the rustc path was expected");
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(run.join("almide-rustc.json")).expect("record")).expect("json");
    let rt_argv = strings(record.get("runtime").expect("no runtime crate was split out"));
    let prog_argv = strings(&record["program"]);
    assert!(has_pair(&rt_argv, "-C", "debug-assertions=off"), "runtime keeps debug assertions: {rt_argv:?}");
    assert!(has_pair(&rt_argv, "-C", "overflow-checks=off"), "runtime overflow checks not pinned: {rt_argv:?}");
    assert!(has_pair(&prog_argv, "-C", "opt-level=1"), "program profile changed: {prog_argv:?}");
    assert!(has_pair(&prog_argv, "-C", "debug-assertions=off"), "program debug assertions not pinned off: {prog_argv:?}");
    assert!(has_pair(&prog_argv, "-C", "overflow-checks=off"), "program overflow checks not pinned: {prog_argv:?}");

    let main_rs = run.join("src/main.rs");
    let rt_dir = after(&rt_argv, "--out-dir");
    let prog_out = after(&prog_argv, "-o");

    let user = work.join("user");
    copy_tree(&run.join("src"), &user.join("src"));
    plant(&user.join("src/main.rs"), "fn main()", "debug_assert!(false, \"program-check\");");
    let user_bin = user.join("almide-out");
    replay(
        &prog_argv,
        &[(main_rs.to_str().unwrap(), user.join("src/main.rs").to_str().unwrap()), (&prog_out, user_bin.to_str().unwrap())],
    );
    let o = Command::new(&user_bin).output().expect("run");
    assert!(o.status.success(), "a debug_assert! in the program crate fired:\n{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), WRAPPED);

    let rt = work.join("rt");
    std::fs::create_dir_all(&rt).expect("mkdir");
    std::fs::copy(Path::new(&rt_dir).join("lib.rs"), rt.join("lib.rs")).expect("copy runtime");
    plant(&rt.join("lib.rs"), "pub fn from_i64(", "debug_assert!(false, \"runtime-check\");");
    replay(&rt_argv, &[(&rt_dir, rt.to_str().unwrap())]);
    let rt_bin = rt.join("almide-out");
    replay(&prog_argv, &[(&prog_out, rt_bin.to_str().unwrap()), (&rt_dir, rt.to_str().unwrap())]);
    let o = Command::new(&rt_bin).output().expect("run");
    assert!(o.status.success(), "a debug_assert! in the runtime crate fired:\n{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), WRAPPED);
    let _ = std::fs::remove_dir_all(&work);
}
