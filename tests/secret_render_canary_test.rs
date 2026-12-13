#![allow(dead_code)]

include!("wasm_runtime_test_parts/interp_leg.rs");

use std::path::{Path, PathBuf};
use std::process::Command;

const CANARY: &str = "CANARY4107x";
const FIXTURE: &str = "spec/wasm_cross/secret_never_rendered.almd";
const MASKS: &[&str] = &["Secret(***)", "Account(ana)"];

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("secret_render_canary").join(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn wasmtime_available() -> bool {
    let ok = Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok && std::env::var_os("ALMIDE_EXPECT_TOOLS").is_some() {
        panic!("ALMIDE_EXPECT_TOOLS is set but wasmtime is not on PATH");
    }
    ok
}

fn legs(file: &Path) -> Vec<(&'static str, String)> {
    let run = |extra: &[&str]| {
        let o = Command::new(almide()).arg("run").arg(file).args(extra).output().expect("almide runs");
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    };
    let mut out = vec![("native", run(&[]))];
    if wasmtime_available() {
        out.push(("wasm", run(&["--target", "wasm"])));
    } else {
        eprintln!("secret_render_canary: wasmtime not on PATH — wasm leg skipped");
    }
    let src = std::fs::read_to_string(file).unwrap();
    match run_interp_capture(&src) {
        InterpLeg::Ran(_, o, e) => out.push(("interp", format!("{o}{e}"))),
        InterpLeg::Skip(why) => panic!("the interpreter must vote on {}: {why}", file.display()),
    }
    out
}

fn test_reports() -> Vec<(&'static str, String)> {
    let dir = scratch("report");
    let file = dir.join("canary_report_test.almd");
    std::fs::write(&file, format!(r#"import secret

type Account = {{ name: String, password: String }}
fn Account.repr(a: Account) -> String = "Account(${{a.name}})"
type Login = {{ user: String, pw: Secret[String] }}

test "userrepr" {{
  assert_eq(Account {{ name: "ana", password: "{CANARY}" }}, Account {{ name: "ana", password: "x" }})
}}
test "secretfield" {{
  assert_eq(Login {{ user: "ana", pw: secret.new("{CANARY}") }}, Login {{ user: "bob", pw: secret.new("y") }})
}}
test "secretne" {{
  assert_ne(secret.new("{CANARY}"), secret.new("{CANARY}"))
}}
"#)).unwrap();
    let run = |extra: &[&str]| {
        let o = Command::new(almide()).arg("test").arg(&file).args(extra).output().expect("almide test runs");
        assert!(!o.status.success(), "the canary tests are written to fail");
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    };
    let mut out = vec![("test native", run(&[]))];
    if wasmtime_available() {
        let all = ["userrepr", "secretfield", "secretne"]
            .iter()
            .map(|t| run(&["--target", "wasm", "--run", t]))
            .collect::<Vec<_>>()
            .join("\n");
        out.push(("test wasm", all));
    }
    out
}

#[test]
fn no_renderer_prints_a_planted_canary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut runs = legs(&root.join(FIXTURE));
    runs.extend(test_reports());
    for (leg, text) in &runs {
        assert!(!text.contains(CANARY), "{leg}: the canary reached the output:\n{text}");
        for mask in MASKS {
            assert!(text.contains(mask), "{leg}: `{mask}` missing — an empty or broken run cannot pass:\n{text}");
        }
    }
}

#[test]
fn an_explicit_reveal_shows_the_canary_on_every_leg() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(root.join(FIXTURE)).unwrap();
    let twin = src.replacen(
        "  println(\"revealed length: ",
        "  println(\"revealed: ${secret.reveal(s)}\")\n  println(\"revealed length: ",
        1,
    );
    assert_ne!(twin, src, "the control's insertion point moved");
    let file = scratch("control").join("secret_revealed.almd");
    std::fs::write(&file, twin).unwrap();
    for (leg, text) in legs(&file) {
        assert!(text.contains(&format!("revealed: {CANARY}")), "{leg}: the reveal control did not show the canary:\n{text}");
    }
}

const GENERIC_AND_SET: &str = r#"import secret

type Vault = { keys: Set[Secret[String]] }

fn show[A](x: A) -> String = "${x}"

fn wrap[A](x: A) -> List[A] = [x]

fn twice[A](x: A) -> String = show([x, x])

fn main() -> Unit = {
  let s = secret.new("CANARY4107x")
  println(show(s))
  println(show(wrap(s)))
  println(show((s, 1)))
  println(show(some(s)))
  println(twice(s))
  println(show(Vault { keys: set.from_list([s]) }))
  println("${set.from_list([s])}")
  println("${Vault { keys: set.from_list([s]) }}")
  println("${some(set.from_list([s]))}")
  println("${set.from_list([secret.new(bytes.from_string("CANARY4107x"))])}")
  println("${map.from_list([(s, 1)])}")
  println(show(set.from_list([1, 2])))
}
"#;

const GENERIC_AND_SET_OUT: &str = "Secret(***)
[Secret(***)]
(Secret(***), 1)
some(Secret(***))
[Secret(***), Secret(***)]
Vault { keys: set.from_list([Secret(***)]) }
set.from_list([Secret(***)])
Vault { keys: set.from_list([Secret(***)]) }
some(set.from_list([Secret(***)]))
set.from_list([Secret(***)])
[Secret(***): 1]
set.from_list([1, 2])
";

fn stock_wasm(file: &Path) -> Option<String> {
    if !wasmtime_available() {
        return None;
    }
    let wasm = file.with_extension("wasm");
    let o = Command::new(almide()).arg("build").arg(file).args(["--target", "wasm", "-o"]).arg(&wasm).output().expect("almide builds");
    assert!(o.status.success(), "stock wasm build failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new("wasmtime").arg("run").arg(&wasm).output().expect("wasmtime runs");
    Some(format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn generic_bodies_and_sets_render_the_declared_form_on_every_leg() {
    let file = scratch("generic_set").join("secret_generic_set.almd");
    std::fs::write(&file, GENERIC_AND_SET).unwrap();
    let mut runs = legs(&file);
    if let Some(out) = stock_wasm(&file) {
        runs.push(("stock wasm", out));
    }
    assert!(runs.len() >= 2, "at least native and the interpreter must vote");
    for (leg, text) in &runs {
        assert!(!text.contains(CANARY), "{leg}: the canary reached the output:\n{text}");
        let want = if *leg == "interp" { GENERIC_AND_SET_OUT.trim_end() } else { GENERIC_AND_SET_OUT };
        assert_eq!(text, want, "{leg}: not the declared form, byte for byte");
    }
}

#[test]
fn a_generic_show_of_the_revealed_value_shows_the_canary() {
    let src = "import secret\nfn show[A](x: A) -> String = \"${x}\"\nfn main() -> Unit = {\n  let s = secret.new(\"CANARY4107x\")\n  println(show(secret.reveal(s)))\n  println(show([secret.reveal(s)]))\n}\n";
    let file = scratch("generic_control").join("secret_generic_revealed.almd");
    std::fs::write(&file, src).unwrap();
    for (leg, text) in legs(&file) {
        assert!(text.contains(&format!("{CANARY}\n[\"{CANARY}\"]")), "{leg}: the generic reveal control did not show the canary:\n{text}");
    }
}
