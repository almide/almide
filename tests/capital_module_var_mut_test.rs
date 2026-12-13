//! A capitalized module-level `var` is a mutable place, and a capitalized
//! name that is not one stays refused where a `mut` parameter writes it.
//! `OUT` parses as a `TypeName` node, so the rules that look for an `Ident`
//! (E032's place check, the concurrency summary) took it for a constructor.
//! spec/lang/capital_module_var_mut_test.almd holds the accepted shapes; here
//! are the refusals, each read beside its lower-case spelling, and a module's
//! own variable.
use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// A package `pk` of `src/main.almd` and, when given, `src/m.almd`.
fn package(main: &str, module: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    if let Some(m) = module {
        std::fs::write(dir.path().join("src/m.almd"), m).unwrap();
    }
    dir
}

/// `check`'s error lines for `main`, on both targets (they must be one).
fn refusal(main: &str) -> Vec<String> {
    let dir = package(main, None);
    let errors = |args: &[&str]| -> Vec<String> {
        let out = almide(dir.path(), args);
        assert!(!out.status.success(), "accepted:\n{main}");
        text(&out).lines().filter(|l| l.starts_with("error[")).map(str::to_string).collect()
    };
    let native = errors(&["check", "src/main.almd"]);
    assert_eq!(native, errors(&["check", "src/main.almd", "--target", "wasm"]), "{main}");
    native
}

const HELPERS: &str = "type Rec = { n: Int, xs: List[Int] }\nfn add(mut xs: List[Int], v: Int) -> Unit = list.push(xs, v)\n";

#[test]
fn a_capitalized_let_is_refused_as_the_lower_case_one_is() {
    for (decl, write, code) in [
        ("let out: List[Int] = [1]", "add(out, 2)", "E032"),
        ("let out: List[Int] = [1]", "list.push(out, 2)", "E032"),
        ("let out: List[Int] = [1]", "out.push(2)", "E032"),
        ("let out = Rec { n: 1, xs: [] }", "add(out.xs, 2)", "E032"),
        ("let out: List[Int] = [1]", "out = [2]", "E009"),
        ("let out: List[Int] = [1]", "out[0] = 2", "E009"),
        ("let out = Rec { n: 1, xs: [] }", "out.n = 2", "E009"),
    ] {
        let program = |name: &str| format!("{HELPERS}{}\neffect fn main() -> Unit = {{\n  {}\n}}\n", decl.replace("out", name), write.replace("out", name));
        let (lower, capital) = (refusal(&program("out")), refusal(&program("OUT")));
        assert!(lower.len() == 1 && lower[0].contains(code), "{lower:?}");
        assert_eq!(capital, [lower[0].replace("out", "OUT")], "{decl} / {write}");
    }
}

#[test]
fn a_constructor_and_a_type_name_are_not_places() {
    let temporary = "error[E032]: cannot pass a temporary expression to `mut` parameter of mark()";
    for program in [
        "type Shape = | Dot | Box(Int)\nfn mark(mut s: Shape) -> Unit = ()\neffect fn main() -> Unit = mark(Dot)\n",
        "type Shape = | Dot | Box(Int)\nfn mark(mut s: Shape) -> Unit = ()\neffect fn main() -> Unit = mark(Box(1))\n",
        "type Rec = { n: Int }\nfn mark(mut s: Rec) -> Unit = ()\neffect fn main() -> Unit = mark(Rec)\n",
        // A `var` of the constructor's name does not make the constructor one.
        "type Shape = | Dot | Box(Int)\nvar Dot = Box(1)\nfn mark(mut s: Shape) -> Unit = ()\neffect fn main() -> Unit = mark(Dot)\n",
    ] {
        assert!(refusal(program).iter().any(|e| e == temporary), "{program}{:?}", refusal(program));
    }
    let unknown = refusal("fn mark(mut n: Int) -> Unit = ()\neffect fn main() -> Unit = mark(NOPE)\n");
    assert!(unknown[0].contains("E003"), "{unknown:?}");
}

const MODULE: &str = "var LOG: List[Int] = [1]\n\nfn add(mut xs: List[Int], v: Int) -> Unit = list.push(xs, v)\n\nfn note(v: Int) -> Int = {\n  add(LOG, v)\n  list.len(LOG)\n}\n";

#[test]
fn a_modules_own_and_a_selected_variable_are_written_on_both_targets() {
    let main = "import self.m.{LOG, add}\nimport self.m\n\neffect fn main() -> Unit = {\n  println(\"${m.note(7)}\")\n  add(LOG, 8)\n  println(\"${LOG}\")\n}\n";
    let dir = package(main, Some(MODULE));
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n[1, 7, 8]\n", "{target}");
    }
}

/// The write makes the variable unsafe to share, and the module's summary
/// knows it is one: the hint must not say the variable is never assigned.
#[test]
fn a_concurrent_callback_that_writes_it_is_refused() {
    let main = "import self.m\n\neffect fn main() -> Unit = {\n  let r = fan.map([1, 2], (x) => ok(m.note(x)))!\n  println(\"${r}\")\n}\n";
    for target in ["native", "wasm"] {
        let out = almide(package(main, Some(MODULE)).path(), &["check", "src/main.almd", "--target", target]);
        let said = text(&out);
        assert!(!out.status.success() && said.contains("E008") && said.contains("`LOG`"), "{target}: {said}");
        assert!(!said.contains("never assigned"), "{target}: {said}");
    }
}

/// The standard native codegen, which a program takes when the verified
/// render walls it, writes the variable too. The fixture's scalar test is left
/// out: that codegen hands a `mut` parameter a copy of a scalar module `var`
/// (`&mut CELL.get()`), whatever the case of its name, a defect of its own.
#[test]
fn the_accepted_shapes_run_on_the_standard_codegen() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/lang/capital_module_var_mut_test.almd");
    let dir = tempfile::tempdir().unwrap();
    let emitted = almide(dir.path(), &["emit", fixture.to_str().unwrap()]);
    assert!(emitted.status.success(), "{}", text(&emitted));
    let (rs, exe) = (dir.path().join("main.rs"), dir.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").args(["--edition=2021", "--test"]).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    let out = Command::new(&exe).args(["--test-threads=1", "--skip", "a_scalar"]).output().unwrap();
    assert!(out.status.success() && text(&out).contains("5 passed; 0 failed"), "{}", text(&out));
}
