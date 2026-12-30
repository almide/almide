use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use almide::stdlib_info::targets::{declared_stdlib_targets, Targets};

fn write(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

fn project(name: &str, decl: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-declared-targets-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(root.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n");
    write(root.join("src/limited.almd"), &format!("@targets({decl})\nfn f(n: Int) -> Int = n * 2\n"));
    write(
        root.join("src/main.almd"),
        "import limited\n\nfn main() -> Unit = println(int.to_string(limited.f(21)))\n",
    );
    root
}

fn almide(root: &Path, authority: bool, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.current_dir(root).env("ALMIDE_RUN_PROJECT_DIR", root.join(".run")).env_remove("RUSTFLAGS");
    if authority {
        c.arg("--stdlib-authority").arg(root.join("src"));
    }
    c.args(args).output().expect("spawn almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_function_declared_for_almides_host_is_refused_on_stock_wasm_and_runs_on_its_targets() {
    let root = project("host", "native, embedded");
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "wasm"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(t.contains("error[E081]: `limited.f` is not available on --target wasm"), "{t}");
    assert!(t.contains("reason: `limited.f` needs Almide's host: it runs on the native target and under Almide's host"), "{t}");
    assert!(t.contains("declares it `@targets(native, embedded)`"), "{t}");
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "wasi"]);
    assert!(text(&o).contains("`limited.f` is not available on --target wasi"), "{}", text(&o));
    let o = almide(&root, true, &["run", "src/main.almd", "--target", "wasm"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout) == "42\n", "{}", text(&o));
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "native"]);
    assert!(o.status.success(), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_function_declared_native_is_refused_on_every_wasm_target() {
    let root = project("native", "native");
    let o = almide(&root, true, &["run", "src/main.almd", "--target", "wasm"]);
    let t = text(&o);
    assert!(!o.status.success(), "{t}");
    assert!(t.contains("`limited.f` exists only on the native target"), "{t}");
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "wasm"]);
    assert!(text(&o).contains("`limited.f` exists only on the native target"), "{}", text(&o));
    let o = almide(&root, true, &["run", "src/main.almd"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout) == "42\n", "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_function_declared_linux_is_refused_on_every_other_native_target() {
    let root = project("linux", "linux");
    for triple in ["aarch64-apple-darwin", "x86_64-pc-windows-msvc", "aarch64-linux-android"] {
        let o = almide(&root, true, &["build", "src/main.almd", "--target", triple, "-o", "out"]);
        let t = text(&o);
        assert_eq!(o.status.code(), Some(1), "{triple}: {t}");
        assert!(t.contains("error[E081]: `limited.f` is not available on the native target"), "{triple}: {t}");
        assert!(t.contains("reason: `limited.f` exists only on the native target for Linux"), "{triple}: {t}");
        assert!(t.contains("declares it `@targets(linux)`"), "{triple}: {t}");
    }
    for target in ["wasm", "wasi"] {
        let o = almide(&root, true, &["check", "src/main.almd", "--target", target]);
        assert!(text(&o).contains("`limited.f` exists only on the native target for Linux"), "{target}: {}", text(&o));
    }
    assert!(almide(&root, true, &["check", "src/main.almd"]).status.success());
    let o = almide(&root, true, &["run", "src/main.almd"]);
    if cfg!(target_os = "linux") {
        assert!(o.status.success() && String::from_utf8_lossy(&o.stdout) == "42\n", "{}", text(&o));
    } else {
        assert!(!o.status.success() && text(&o).contains("exists only on the native target for Linux"), "{}", text(&o));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_test_declared_off_this_host_is_a_declared_skip() {
    let root = project("linux-test", "linux");
    write(root.join("src/limited_test.almd"), "import self.limited\n\ntest \"f doubles\" {\n  assert_eq(limited.f(21), 42)\n}\n");
    write(root.join("src/free_test.almd"), "test \"one\" {\n  assert_eq(1, 1)\n}\n");
    for lane in [&["test"][..], &["test", "--target", "rust"][..]] {
        let o = almide(&root, true, lane);
        let t = text(&o);
        assert!(o.status.success(), "{lane:?}: {t}");
        let skipped = t.contains("SKIP ./src/limited_test.almd") || t.contains("SKIP src/limited_test.almd");
        if cfg!(target_os = "linux") {
            assert!(!skipped && t.contains("2 tests in 2 files"), "{lane:?}: {t}");
        } else {
            assert!(skipped && t.contains("1 file skipped") && t.contains("All 1 test file(s) passed"), "{lane:?}: {t}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_entry_file_per_system_shares_one_manifest() {
    let root = project("entries", "linux");
    write(root.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n");
    write(root.join("src/main.almd"), "fn main() -> Unit = println(\"any system\")\n");
    write(
        root.join("src/main_linux.almd"),
        "import limited\nimport datetime\n\neffect fn main() -> Unit = {\n  let _ = datetime.now()\n  println(int.to_string(limited.f(21)))\n}\n",
    );
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "native"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = almide(&root, true, &["check", "src/main_linux.almd", "--target", "native"]);
    assert_eq!(o.status.success(), cfg!(target_os = "linux"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_function_declared_without_native_is_refused_on_the_native_target() {
    let root = project("wasm", "wasm");
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "native"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(t.contains("error[E081]: `limited.f` is not available on the native target"), "{t}");
    assert!(t.contains("`limited.f` exists only on the wasm targets"), "{t}");
    let o = almide(&root, true, &["check", "src/main.almd", "--target", "wasm"]);
    assert!(o.status.success(), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_declaration_is_the_stdlibs_and_reads_only_its_words() {
    let root = project("user", "native");
    let o = almide(&root, false, &["check", "src/main.almd"]);
    let t = text(&o);
    assert_ne!(o.status.code(), Some(0), "{t}");
    assert!(t.contains("E085") && t.contains("@targets on fn 'f' outside the stdlib"), "{t}");
    let _ = std::fs::remove_dir_all(&root);
    let root = project("typo", "nativ");
    for args in [&["check", "src/main.almd", "--target", "wasm"][..], &["check", "src/main.almd", "--target", "native"][..]] {
        let o = almide(&root, true, args);
        let t = text(&o);
        assert_eq!(o.status.code(), Some(1), "{t}");
        assert!(t.contains("its `@targets` declaration does not read: `@targets` has no target `nativ`"), "{t}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

const SWEPT: &[&str] = &["stock-p1", "p3-component", "embedded"];

const OUTSIDE: &[&str] = &["native-only-forever", "host-capability"];

fn matrix(text: &str) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    let mut blocks: Vec<String> = Vec::new();
    for line in text.lines() {
        if line == "[[unavailable]]" {
            blocks.push(String::new());
        } else if line.starts_with('[') {
            blocks.push(String::from("#"));
        } else if let Some(b) = blocks.last_mut() {
            b.push_str(line);
            b.push('\n');
        }
    }
    for b in blocks {
        let field = |k: &str| b.lines().find_map(|l| l.strip_prefix(&format!("{k} = \"")).and_then(|r| r.strip_suffix('"')).map(str::to_string));
        let Some(f) = field("fn") else { continue };
        let legs = b.lines().find_map(|l| l.strip_prefix("legs = [")).unwrap_or("");
        let entry: &mut std::collections::BTreeMap<String, String> = out.entry(f).or_default();
        for leg in legs.trim_end_matches(']').split(',').map(|s| s.trim().trim_matches('"')).filter(|s| !s.is_empty()) {
            if let Some(class) = field(&format!("class-{leg}")).or_else(|| field("class")) {
                entry.insert(leg.to_string(), class);
            }
        }
    }
    out
}

fn agreement_problems(declared: &[(String, Targets)], matrix_text: &str) -> Vec<String> {
    let rows = matrix(matrix_text);
    let mut out = Vec::new();
    for (f, t) in declared {
        for leg in SWEPT {
            let class = rows.get(f).and_then(|r| r.get(*leg));
            match (t.on_leg(leg), class) {
                (false, None) => out.push(format!("{f}: declared `@targets({})`, and the matrix has no row on {leg}", t.spelling())),
                (false, Some(c)) if !OUTSIDE.contains(&c.as_str()) => {
                    out.push(format!("{f}: outside its declaration on {leg}, and the matrix class there is {c} (want one of {OUTSIDE:?})"))
                }
                (true, Some(c)) if c == "native-only-forever" => {
                    out.push(format!("{f}: declared on {leg}, and the matrix says native-only-forever there"))
                }
                _ => {}
            }
        }
    }
    out
}

#[test]
fn the_stdlibs_declarations_agree_with_the_availability_matrix() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("proofs/target-availability.toml")).expect("matrix");
    let declared: Vec<(String, Targets)> = declared_stdlib_targets()
        .iter()
        .map(|(m, f, t)| (format!("{m}.{f}"), t.clone().unwrap_or_else(|e| panic!("{m}.{f}: {e}"))))
        .collect();
    let problems = agreement_problems(&declared, &text);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_agreement_refuses_its_negative_controls() {
    let host = Targets::parse_args("native, embedded").unwrap();
    let native = Targets::parse_args("native").unwrap();
    let row = |legs: &str, class: &str| format!("schema = 3\n\n[[unavailable]]\nfn = \"m.f\"\nlegs = [{legs}]\nclass = \"{class}\"\n\n[ratchet]\nclass = \"x\"\n");
    let decl = |t: Targets| vec![("m.f".to_string(), t)];
    assert!(agreement_problems(&decl(host), &row("\"stock-p1\", \"p3-component\"", "host-capability")).is_empty());
    assert!(agreement_problems(&decl(native), &row("\"stock-p1\", \"p3-component\", \"embedded\"", "native-only-forever")).is_empty());
    assert!(agreement_problems(&decl(Targets::ALL), "schema = 3\n").is_empty());
    assert_eq!(agreement_problems(&decl(host), "schema = 3\n").len(), 2);
    assert_eq!(agreement_problems(&decl(native), &row("\"stock-p1\", \"p3-component\"", "native-only-forever")).len(), 1);
    assert_eq!(agreement_problems(&decl(host), &row("\"stock-p1\", \"p3-component\"", "pending-port")).len(), 2);
    assert_eq!(agreement_problems(&decl(host), &row("\"stock-p1\", \"p3-component\", \"embedded\"", "native-only-forever")).len(), 1);
}
