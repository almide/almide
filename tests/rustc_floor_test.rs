use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/novel.rs"]
mod novel;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn floor() -> (u32, u32, u32) {
    let src = std::fs::read_to_string(root().join("src/cli/rustc_floor.rs")).unwrap();
    let line = src.lines().find(|l| l.starts_with("pub(crate) const MIN_RUSTC")).expect("MIN_RUSTC");
    let tuple = line.split('=').nth(1).unwrap().trim().trim_end_matches(';').trim_matches(|c| c == '(' || c == ')');
    let v: Vec<u32> = tuple.split(',').map(|p| p.trim().parse().unwrap()).collect();
    (v[0], v[1], v[2])
}

fn dotted((a, b, c): (u32, u32, u32)) -> String {
    format!("{a}.{b}.{c}")
}

#[test]
fn the_floor_includes_the_cve_fix_and_the_docs_and_ci_agree_with_it() {
    let f = floor();
    assert!(f >= (1, 77, 2), "MIN_RUSTC {} is below 1.77.2 (CVE-2024-24576)", dotted(f));
    for doc in ["docs/specs/cli.md", "proofs/TRUSTED_BASE.md"] {
        let text = std::fs::read_to_string(root().join(doc)).unwrap();
        assert!(text.contains(&format!("rustc {}", dotted(f))), "{doc} does not state the rustc floor {} (MIN_RUSTC)", dotted(f));
    }
    let ci = std::fs::read_to_string(root().join(".github/workflows/ci.yml")).unwrap();
    let pin = ci.lines().find_map(|l| l.trim().strip_prefix("RUST_TOOLCHAIN: \"")).and_then(|r| r.split('"').next()).expect("RUST_TOOLCHAIN in ci.yml");
    let p: Vec<u32> = pin.split('.').map(|x| x.parse().unwrap()).collect();
    assert!((p[0], p[1], p[2]) >= f, "CI pins {pin}, below MIN_RUSTC {}", dotted(f));
}

fn real_rustc() -> PathBuf {
    let o = Command::new("rustc").args(["--print", "sysroot"]).output().expect("no rustc on PATH");
    let sysroot = String::from_utf8(o.stdout).unwrap();
    let p = Path::new(sysroot.trim()).join("bin").join(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    assert!(p.exists(), "no rustc at {}", p.display());
    p
}

fn fake_rustc(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let src = dir.join("fake_rustc.rs");
    std::fs::write(
        &src,
        r#"fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    if args.len() == 2 && args[0] == "--print" && args[1] == "sysroot" {
        match std::fs::read_to_string(home.join("redirect")) {
            Ok(other) => println!("{}", other.trim()),
            Err(_) => println!("{}", home.display()),
        }
        return;
    }
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-vV") {
        use std::io::Write;
        let path = std::env::var("ALMIDE_VERSION_PROBES").unwrap();
        writeln!(std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap(), "probe").unwrap();
        let version = std::fs::read_to_string(home.join("version")).map(|v| v.trim().to_string())
            .unwrap_or_else(|_| std::env::var("ALMIDE_FAKE_RUSTC_VERSION").unwrap());
        println!("rustc {} (0000000 2020-01-01)", version);
        if args[0] == "-vV" {
            let real = std::env::var("ALMIDE_REAL_RUSTC").unwrap();
            let out = std::process::Command::new(real).arg("-vV").output().unwrap();
            for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
                println!("{line}");
            }
        }
        return;
    }
    let real = std::env::var("ALMIDE_REAL_RUSTC").unwrap();
    let st = std::process::Command::new(real).args(&args).status().unwrap();
    std::process::exit(st.code().unwrap_or(1));
}
"#,
    )
    .unwrap();
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let out = bin.join(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    let st = Command::new(real_rustc()).arg(&src).arg("-o").arg(&out).status().unwrap();
    assert!(st.success(), "the stub rustc did not compile");
    bin
}

fn build_with(bin: &Path, version: &str) -> (bool, String, PathBuf, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let src = tmp.path().join("p.almd");
    std::fs::write(&src, format!("effect fn main() -> Unit = {{\n  println(\"floor {nonce}\")\n}}\n")).unwrap();
    let out = tmp.path().join(format!("p{}", std::env::consts::EXE_SUFFIX));
    let mut dirs = vec![bin.to_path_buf()];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", src.to_str().unwrap(), "-o", out.to_str().unwrap()])
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .env("ALMIDE_FAKE_RUSTC_VERSION", version)
        .env("ALMIDE_REAL_RUSTC", real_rustc())
        .env("ALMIDE_VERSION_PROBES", tmp.path().join("version-probes"))
        .env_remove("RUSTC")
        .current_dir(tmp.path())
        .output()
        .unwrap();
    let probes = std::fs::read_to_string(tmp.path().join("version-probes")).unwrap();
    assert_eq!(probes.lines().count(), 1, "discovery, the floor and the build-cache identity must share one version probe");
    (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned(), out, tmp)
}

#[test]
fn a_rustc_below_the_floor_is_refused_and_the_floor_itself_builds() {
    let f = floor();
    let stub = tempfile::tempdir().unwrap();
    let bin = fake_rustc(stub.path());
    let below = if f.2 > 0 { (f.0, f.1, f.2 - 1) } else { (f.0, f.1 - 1, 99) };
    for old in ["1.77.1".to_string(), dotted(below)] {
        let (ok, err, _, _t) = build_with(&bin, &old);
        assert!(!ok, "a native build with rustc {old} was accepted");
        assert!(err.contains(&format!("rustc {old} is too old")), "no refusal naming {old}:\n{err}");
        assert!(err.contains(&dotted(f)) && err.contains("rustup update"), "the refusal does not name the floor and the fix:\n{err}");
    }
    let (ok, err, out, _t) = build_with(&bin, &dotted(f));
    assert!(!err.contains("too old"), "rustc {} (the floor) was refused:\n{err}", dotted(f));
    assert!(ok, "the build with rustc {} failed:\n{err}", dotted(f));
    let run = Command::new(&out).output().unwrap();
    assert!(String::from_utf8_lossy(&run.stdout).starts_with("floor "), "the accepted build does not run");
}

fn build_env(envs: &[(&str, &std::ffi::OsStr)]) -> (bool, String) {
    let tmp = tempfile::tempdir().unwrap();
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let src = tmp.path().join("p.almd");
    std::fs::write(&src, format!("effect fn main() -> Unit = {{\n  println(\"floor {nonce}\")\n}}\n")).unwrap();
    let out = tmp.path().join(format!("p{}", std::env::consts::EXE_SUFFIX));
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.args(["build", src.to_str().unwrap(), "-o", out.to_str().unwrap()])
        .env("ALMIDE_REAL_RUSTC", real_rustc())
        .env("ALMIDE_VERSION_PROBES", tmp.path().join("version-probes"))
        .env("ALMIDE_FAKE_RUSTC_VERSION", "1.70.0")
        .env_remove("RUSTC")
        .env_remove("CARGO_BUILD_RUSTC")
        .current_dir(tmp.path());
    for (k, v) in envs {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn every_spelling_of_the_build_rustc_is_judged() {
    let stub = tempfile::tempdir().unwrap();
    let old = fake_rustc(stub.path()).join(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    for key in ["RUSTC", "CARGO_BUILD_RUSTC"] {
        let (ok, err) = build_env(&[(key, old.as_os_str())]);
        assert!(!ok, "{key}=<rustc 1.70.0> was accepted:\n{err}");
        assert!(err.contains("rustc 1.70.0 is too old"), "{key}: no refusal naming 1.70.0:\n{err}");
    }
    let not_rustc = stub.path().join("fake_rustc.rs");
    let (ok, err) = build_env(&[("RUSTC", not_rustc.as_os_str())]);
    assert!(!ok, "a RUSTC whose version cannot be read was accepted:\n{err}");
    assert!(err.contains("could not read the rustc version"), "{err}");
}

#[test]
fn a_rustc_proxy_is_judged_by_the_toolchain_it_selects() {
    let f = floor();
    let toolchains = tempfile::tempdir().unwrap();
    let selected = toolchains.path().join(novel::path_segment());
    fake_rustc(&selected);
    std::fs::write(selected.join("version"), "1.70.0").unwrap();
    let proxy = toolchains.path().join(novel::path_segment());
    let proxy_bin = fake_rustc(&proxy);
    std::fs::write(proxy.join("version"), dotted(f)).unwrap();
    std::fs::write(proxy.join("redirect"), selected.to_string_lossy().as_bytes()).unwrap();
    let mut dirs = vec![proxy_bin];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let path = std::env::join_paths(dirs).unwrap();
    let (ok, err) = build_env(&[("PATH", path.as_os_str())]);
    assert!(!ok, "a proxy reporting rustc {} that selects a rustc 1.70.0 toolchain was accepted:\n{err}", dotted(f));
    assert!(err.contains("rustc 1.70.0 is too old"), "no refusal naming the selected toolchain's 1.70.0:\n{err}");
}
