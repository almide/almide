use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn write(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-adr0041-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    std::fs::canonicalize(&root).expect("canonical")
}

fn package(root: &Path, name: &str, deps: &[&str], source: &str) {
    let mut toml = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
    if !deps.is_empty() {
        toml.push_str("\n[dependencies]\n");
        for d in deps {
            toml.push_str(&format!("{d} = {{ path = \"../{d}\" }}\n"));
        }
    }
    write(root.join(name).join("almide.toml"), &toml);
    write(root.join(name).join("src/mod.almd"), source);
}

fn app(root: &Path, deps: &[&str], permissions: &str, main: &str) -> PathBuf {
    let dir = root.join("app");
    let mut toml = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n".to_string();
    if !deps.is_empty() {
        toml.push_str("\n[dependencies]\n");
        for d in deps {
            toml.push_str(&format!("{d} = {{ path = \"../{d}\" }}\n"));
        }
    }
    toml.push_str(permissions);
    write(dir.join("almide.toml"), &toml);
    write(dir.join("src/main.almd"), main);
    dir
}

thread_local! {
    static ENFORCE_UNWRITTEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn almide(dir: &Path, root: &Path, args: &[&str]) -> Output {
    let enforce = if ENFORCE_UNWRITTEN.with(|e| e.get()) { "1" } else { "0" };
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir)
        .env("ALMIDE_ENFORCE_PERMISSIONS", enforce)
        .env("ALMIDE_RUN_PROJECT_DIR", root.join(".run"))
        .env("NO_COLOR", "1")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .args(args)
        .output()
        .expect("spawn almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

const JUDGING: [&[&str]; 5] = [
    &["check", "src/main.almd"],
    &["check", "--json", "src/main.almd"],
    &["run", "src/main.almd"],
    &["run", "src/main.almd", "--target", "wasm"],
    &["build", "src/main.almd", "-o", "out.bin"],
];

fn refused_everywhere(dir: &Path, root: &Path, needle: &str) {
    for args in JUDGING {
        let o = almide(dir, root, args);
        assert!(!o.status.success(), "`almide {}` was not refused:\n{}", args.join(" "), text(&o));
        if !args.contains(&"--json") {
            assert!(text(&o).contains(needle), "`almide {}` refused without `{needle}`:\n{}", args.join(" "), text(&o));
        }
    }
}

fn runs_on_both_targets(dir: &Path, root: &Path, expected: &str) {
    let o = almide(dir, root, &["check", "src/main.almd"]);
    assert!(o.status.success(), "check:\n{}", text(&o));
    for args in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let o = almide(dir, root, args);
        assert!(o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
        assert_eq!(String::from_utf8_lossy(&o.stdout), expected, "`almide {}`", args.join(" "));
    }
}

const CLOCK: &str = "effect fn stamp() -> Int = datetime.now()\n\nfn twice(n: Int) -> Int = n * 2\n";
const USES_CLOCK: &str = "import clock\n\neffect fn main() -> Unit = {\n  let t = clock.stamp()!\n  println(int.to_string(clock.twice(21 + t * 0)))\n}\n";
const TEXTKIT: &str = "import clock\n\neffect fn stamped(s: String) -> String = s + int.to_string(clock.stamp()! * 0)\n";
const USES_TEXTKIT: &str = "import textkit\n\neffect fn main() -> Unit = println(textkit.stamped(\"t\")!)\n";

#[test]
fn a_dependency_with_no_grant_reaches_nothing() {
    let root = scratch("d1");
    package(&root, "clock", &[], CLOCK);
    let dir = app(&root, &["clock"], "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n", USES_CLOCK);
    refused_everywhere(&dir, &root, "Time is not in [permissions.of.clock].allow");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("dependency `clock` reaches what"), "{}", text(&o));
    assert!(text(&o).contains("path: clock.stamp → datetime.now"), "{}", text(&o));
    assert!(text(&o).contains("[permissions.of.clock]\n    allow = [\"Time\"]"), "{}", text(&o));
    let dir = app(&root, &["clock"], "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n\n[permissions.of.clock]\nallow = [\"Time\"]\n", USES_CLOCK);
    runs_on_both_targets(&dir, &root, "42\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_projects_allow_is_not_handed_to_a_dependency_and_still_bounds_it() {
    let root = scratch("bound");
    package(&root, "clock", &[], CLOCK);
    let dir = app(&root, &["clock"], "\n[permissions]\nallow = [\"IO.stdout\"]\n\n[permissions.of.clock]\nallow = [\"Time\"]\n", USES_CLOCK);
    refused_everywhere(&dir, &root, "Time is not in [permissions].allow");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn dependencies_are_bounded_in_a_project_that_writes_no_permissions() {
    ENFORCE_UNWRITTEN.with(|e| e.set(true));
    let root = scratch("d11");
    package(&root, "clock", &[], CLOCK);
    let dir = app(&root, &["clock"], "", USES_CLOCK);
    refused_everywhere(&dir, &root, "Time is not in [permissions.of.clock].allow");
    ENFORCE_UNWRITTEN.with(|e| e.set(false));
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(o.status.success() && text(&o).contains("warning: capability violation") && text(&o).contains("Time is not in [permissions.of.clock].allow"), "{}", text(&o));
    let o = almide(&dir, &root, &["run", "src/main.almd"]);
    assert!(o.status.success(), "a dependency of a project with no table did not run in this release:\n{}", text(&o));
    let dir = app(&root, &["clock"], "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n\n[permissions.of.clock]\nallow = [\"Time\"]\n", USES_CLOCK);
    runs_on_both_targets(&dir, &root, "42\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_project_with_a_manifest_and_no_permissions_is_granted_nothing() {
    ENFORCE_UNWRITTEN.with(|e| e.set(true));
    let root = scratch("d12");
    package(&root, "clock", &[], CLOCK);
    let dir = app(&root, &["clock"], "", USES_CLOCK);
    refused_everywhere(&dir, &root, "IO.stdout is not in [permissions].allow");
    let dir = app(&root, &["clock"], "\n[permissions.of.clock]\nallow = [\"Time\"]\n", USES_CLOCK);
    refused_everywhere(&dir, &root, "Time is not in [permissions].allow");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("[permissions]\n    allow = [\"IO.stdout\", \"Time\"]"), "{}", text(&o));
    let prints = app(&root, &[], "", "effect fn main() -> Unit = println(\"hi\")\n");
    refused_everywhere(&prints, &root, "IO.stdout is not in [permissions].allow");
    let o = almide(&prints, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("the program reaches what [permissions] does not allow"), "{}", text(&o));
    assert!(text(&o).contains("path: main → println"), "{}", text(&o));
    assert!(text(&o).contains("    [permissions]\n    allow = [\"IO.stdout\"]\n"), "{}", text(&o));
    let pure = app(&root, &[], "", "fn twice(n: Int) -> Int = n * 2\n\ntest \"twice\" {\n  assert_eq(twice(21), 42)\n}\n");
    let o = almide(&pure, &root, &["check", "src/main.almd"]);
    assert!(o.status.success(), "a program that reaches nothing needs no table:\n{}", text(&o));
    let prints = app(&root, &[], "", "effect fn main() -> Unit = println(\"hi\")\n");
    let o = almide(&prints, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(prints.join("almide.toml")).unwrap();
    assert!(written.ends_with("\n[permissions]\nallow = [\"IO.stdout\"]\n"), "{written}");
    runs_on_both_targets(&prints, &root, "hi\n");
    let lone = root.join("lone.almd");
    write(lone.clone(), "effect fn main() -> Unit = println(\"hi\")\n");
    let o = almide(&root, &root, &["run", "lone.almd"]);
    assert!(o.status.success() && text(&o).contains("hi"), "a single file with no manifest is not judged:\n{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_kind_that_is_granted_and_not_reached_is_refused_with_the_line_to_remove() {
    let root = scratch("d14");
    let prints = "effect fn main() -> Unit = println(\"hi\")\n";
    let wide = "\n[permissions]\nallow = [\"IO.stdout\", \"Net.fetch\", \"FS.write\"]\nfs = { write = [\"./out\"] }\nnet = [\"example.com\"]\n";
    let dir = app(&root, &[], wide, prints);
    refused_everywhere(&dir, &root, "Net.fetch is in [permissions].allow and nothing the program reaches uses it");
    refused_everywhere(&dir, &root, "FS.write is in [permissions].allow and nothing the program reaches uses it");
    refused_everywhere(&dir, &root, "[permissions] `fs.write` lists places and no kind that has them is granted");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("[permissions] allows what the program does not reach"), "{}", text(&o));
    assert!(text(&o).contains("    [permissions]\n    allow = [\"IO.stdout\"]\n\n"), "the hint is the table as it should read:\n{}", text(&o));
    let parent = app(&root, &[], "\n[permissions]\nallow = [\"IO\"]\n", prints);
    refused_everywhere(&parent, &root, "IO.stdin is in [permissions].allow and nothing the program reaches uses it");
    let manifest = parent.join("almide.toml");
    let o = almide(&parent, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(&manifest).unwrap();
    assert!(written.contains("allow = [\"IO.stdout\"]") && !written.contains("\"IO\""), "{written}");
    runs_on_both_targets(&parent, &root, "hi\n");
    let dir = app(&root, &[], wide, prints);
    let manifest = dir.join("almide.toml");
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(&manifest).unwrap();
    assert!(written.contains("allow = [\"IO.stdout\"]"), "{written}");
    assert!(!written.contains("Net.fetch") && !written.contains("FS.write") && !written.contains("fs =") && !written.contains("net ="), "{written}");
    runs_on_both_targets(&dir, &root, "hi\n");
    let reads_home = "import env\n\neffect fn main() -> Unit = println(int.to_string(string.len(env.get(\"HOME\") ?? \"\") * 0))\n";
    let longer_list = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\"]\nenv = [\"HOME\", \"NEVER_READ\"]\n";
    let dir = app(&root, &[], longer_list, reads_home);
    runs_on_both_targets(&dir, &root, "0\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_dependency_that_comes_to_reach_less_is_refused_until_its_line_is_removed() {
    let root = scratch("d14-dep");
    package(&root, "clock", &[], CLOCK);
    let granted = "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n\n[permissions.of.clock]\nallow = [\"Time\"]\n";
    let dir = app(&root, &["clock"], granted, USES_CLOCK);
    runs_on_both_targets(&dir, &root, "42\n");
    package(&root, "clock", &[], "effect fn stamp() -> Int = 0\n\nfn twice(n: Int) -> Int = n * 2\n");
    refused_everywhere(&dir, &root, "Time is in [permissions.of.clock].allow and nothing the program or its tests reach in `clock` uses it");
    refused_everywhere(&dir, &root, "Time is in [permissions].allow and nothing the program reaches uses it");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("grants dependency `clock` what it does not reach"), "{}", text(&o));
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(dir.join("almide.toml")).unwrap();
    assert!(!written.contains("Time"), "{written}");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(o.status.success(), "{}", text(&o));
    let stale = "\n[permissions]\nallow = [\"IO.stdout\"]\n\n[permissions.of.gone]\nallow = [\"Time\"]\n";
    let dir = app(&root, &[], stale, "effect fn main() -> Unit = println(\"hi\")\n");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(!o.status.success() && text(&o).contains("[permissions.of.gone] names no package of this program"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn what_only_the_tests_reach_is_exact_in_the_list_for_tests() {
    let root = scratch("d14-tests");
    let main = "effect fn main() -> Unit = println(\"hi\")\n";
    let writes = "import fs\n\ntest \"writes\" {\n  let r = fs.write_text(\"tmp/a.txt\", \"x\")\n  assert(result.is_ok(r) or result.is_err(r))\n}\n";
    let one_list = "\n[permissions]\nallow = [\"IO.stdout\", \"FS.write\"]\nfs = { write = [\"./tmp\"] }\n";
    let dir = app(&root, &[], one_list, main);
    write(dir.join("tests/w_test.almd"), writes);
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("FS.write is in [permissions].allow and only tests reach it"), "{}", text(&o));
    assert!(text(&o).contains("[permissions.test]\n    allow = [\"FS.write\"]\n    fs = { write = [\"./tmp\"] }"), "{}", text(&o));
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(dir.join("almide.toml")).unwrap();
    assert!(written.contains("[permissions]\nallow = [\"IO.stdout\"]\n"), "{written}");
    assert!(written.contains("[permissions.test]\nallow = [\"FS.write\"]\nfs = { write = [\"./tmp\"] }"), "{written}");
    for args in [&["check", "src/main.almd"][..], &["check", "tests/w_test.almd"][..], &["test"][..]] {
        let o = almide(&dir, &root, args);
        assert!(o.status.success(), "after the command, `almide {}`:\n{}", args.join(" "), text(&o));
    }
    let unused = "\n[permissions]\nallow = [\"IO.stdout\"]\n\n[permissions.test]\nallow = [\"FS.write\", \"Time\"]\nfs = { write = [\"./tmp\"] }\n";
    let dir = app(&root, &[], unused, main);
    for args in [&["check", "tests/w_test.almd"][..], &["test"][..]] {
        let o = almide(&dir, &root, args);
        assert!(!o.status.success(), "`almide {}` kept a kind no test reaches:\n{}", args.join(" "), text(&o));
        assert!(text(&o).contains("Time is in [permissions.test].allow and no test reaches it"), "`almide {}`:\n{}", args.join(" "), text(&o));
    }
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(o.status.success(), "the program holds no grant written for tests:\n{}", text(&o));
    let twice = "\n[permissions]\nallow = [\"IO.stdout\"]\n\n[permissions.test]\nallow = [\"FS.write\", \"IO.stdout\"]\nfs = { write = [\"./tmp\"] }\n";
    let dir = app(&root, &[], twice, main);
    let o = almide(&dir, &root, &["check", "tests/w_test.almd"]);
    assert!(!o.status.success() && text(&o).contains("IO.stdout is in [permissions.test].allow and [permissions].allow holds it for the program"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_function_nothing_reaches_needs_no_grant_until_the_program_calls_it() {
    let root = scratch("d6");
    package(&root, "clock", &[], CLOCK);
    let pure_use = "import clock\n\neffect fn main() -> Unit = println(int.to_string(clock.twice(21)))\n";
    let dir = app(&root, &["clock"], "\n[permissions]\nallow = [\"IO.stdout\"]\n", pure_use);
    runs_on_both_targets(&dir, &root, "42\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_function_taken_as_a_value_is_reached_where_it_is_taken() {
    let root = scratch("value");
    package(&root, "clock", &[], CLOCK);
    let forms = [
        "import clock\n\neffect fn hold(f: effect () -> Int) -> Int = 21\n\neffect fn main() -> Unit = println(int.to_string(clock.twice(hold(clock.stamp)!)))\n",
        "import clock\n\neffect fn main() -> Unit = {\n  let held = [clock.stamp]\n  println(int.to_string(clock.twice(20 + list.len(held))))\n}\n",
    ];
    for (k, main) in forms.iter().enumerate() {
        let dir = app(&root, &["clock"], "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n", main);
        for args in [&["check", "src/main.almd"][..], &["build", "src/main.almd", "-o", "out.bin"][..]] {
            let o = almide(&dir, &root, args);
            assert!(!o.status.success(), "form {k}: `almide {}` let a taken function through with no grant:\n{}", args.join(" "), text(&o));
            assert!(text(&o).contains("Time is not in [permissions.of.clock].allow"), "form {k}:\n{}", text(&o));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_package_between_is_charged_with_what_it_reaches_through_another() {
    let root = scratch("d3");
    package(&root, "clock", &[], CLOCK);
    package(&root, "textkit", &["clock"], TEXTKIT);
    let main = USES_TEXTKIT;
    let both = "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n\n[permissions.of.\"../clock\"]\nallow = [\"Time\"]\n";
    let dir = app(&root, &["textkit"], both, main);
    refused_everywhere(&dir, &root, "Time is not in [permissions.of.textkit].allow");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("path: textkit.stamped → clock.stamp → datetime.now"), "{}", text(&o));
    let dir = app(&root, &["textkit"], &format!("{both}\n[permissions.of.textkit]\nallow = [\"Time\"]\n"), main);
    runs_on_both_targets(&dir, &root, "t0\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_package_reached_through_another_is_granted_by_its_origin_and_never_by_its_name() {
    let root = scratch("d5");
    package(&root, "clock", &[], CLOCK);
    package(&root, "textkit", &["clock"], TEXTKIT);
    let main = USES_TEXTKIT;
    let by_name = "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n\n[permissions.of.textkit]\nallow = [\"Time\"]\n\n[permissions.of.clock]\nallow = [\"Time\"]\n";
    let dir = app(&root, &["textkit"], by_name, main);
    refused_everywhere(&dir, &root, "Time is not in [permissions.of.\"../clock\"].allow");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("dependency `clock` (required by another dependency) reaches what"), "{}", text(&o));
    let handed_down = "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n\n[permissions.of.textkit]\nallow = [\"Time\"]\n";
    let dir = app(&root, &["textkit"], handed_down, main);
    refused_everywhere(&dir, &root, "Time is not in [permissions.of.\"../clock\"].allow");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_closure_a_dependency_writes_is_charged_to_the_dependency() {
    let root = scratch("closure");
    package(&root, "maker", &[], "import fs\n\neffect fn make() -> (String) -> String = (p) => fs.read_text(p) ?? \"\"\n\ntype Tool = { run: (String) -> String }\n\neffect fn tool() -> Tool = Tool { run: (p) => fs.read_text(p) ?? \"\" }\n\neffect fn tools() -> List[(String) -> String] = [(p) => fs.read_text(p) ?? \"\"]\n");
    let forms = [
        "import maker\n\neffect fn main() -> Unit = {\n  let f = maker.make()!\n  println(f(\"/nonexistent-adr0041\"))\n}\n",
        "import maker\n\neffect fn main() -> Unit = {\n  let t = maker.tool()!\n  println((t.run)(\"/nonexistent-adr0041\"))\n}\n",
        "import maker\n\neffect fn main() -> Unit = {\n  for f in maker.tools()! {\n    println(f(\"/nonexistent-adr0041\"))\n  }\n}\n",
    ];
    for (k, main) in forms.iter().enumerate() {
        let dir = app(&root, &["maker"], "\n[permissions]\nallow = [\"IO.stdout\", \"FS.read\"]\n", main);
        for args in [&["check", "src/main.almd"][..], &["build", "src/main.almd", "-o", "out.bin"][..]] {
            let o = almide(&dir, &root, args);
            assert!(!o.status.success(), "form {k}: `almide {}` ran a dependency's closure with no grant:\n{}", args.join(" "), text(&o));
            assert!(text(&o).contains("FS.read is not in [permissions.of.maker].allow"), "form {k}:\n{}", text(&o));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_closure_the_application_hands_over_is_charged_to_the_application() {
    let root = scratch("handed");
    package(&root, "runner", &[], "fn call(f: () -> Int) -> Int = f()\n");
    let main = "import runner\n\neffect fn main() -> Unit = println(int.to_string(runner.call(() => datetime.now() * 0)))\n";
    let dir = app(&root, &["runner"], "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n", main);
    runs_on_both_targets(&dir, &root, "0\n");
    let dir = app(&root, &["runner"], "\n[permissions]\nallow = [\"IO.stdout\"]\n", main);
    refused_everywhere(&dir, &root, "Time is not in [permissions].allow");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_top_level_value_of_a_dependency_is_judged() {
    let root = scratch("toplevel");
    package(&root, "nat", &[], "@extern(rust, \"std::process\", \"id\")\nfn pid() -> Int = _\n");
    package(&root, "mid", &["nat"], "import nat\n\nlet SEEN: Int = nat.pid() * 0\n\nfn zero() -> Int = SEEN\n");
    let main = "import mid\n\neffect fn main() -> Unit = println(int.to_string(mid.zero()))\n";
    let dir = app(&root, &["mid"], "\n[permissions]\nallow = [\"IO.stdout\"]\nnative = [\"../nat\"]\n", main);
    for args in [&["check", "src/main.almd"][..], &["build", "src/main.almd", "-o", "out.bin"][..]] {
        let o = almide(&dir, &root, args);
        assert!(!o.status.success(), "`almide {}` let a top-level value reach native code with no grant:\n{}", args.join(" "), text(&o));
        assert!(text(&o).contains("the native code of `nat` is not in [permissions.of.mid].native"), "{}", text(&o));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn what_only_the_tests_reach_is_granted_in_the_test_list() {
    let root = scratch("d13");
    let main = "effect fn main() -> Unit = println(\"hi\")\n\ntest \"clock\" {\n  assert(datetime.now() > 0)\n}\n";
    let dir = app(&root, &[], "\n[permissions]\nallow = [\"IO.stdout\"]\n", main);
    for args in [&["check", "src/main.almd"][..], &["test", "src/main.almd"][..], &["test", "src/main.almd", "--target", "wasm"][..]] {
        let o = almide(&dir, &root, args);
        assert!(!o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
        assert!(text(&o).contains("Time is not in [permissions].allow or [permissions.test].allow"), "`almide {}`:\n{}", args.join(" "), text(&o));
    }
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("[permissions.test]\n    allow = [\"Time\"]"), "{}", text(&o));
    let dir = app(&root, &[], "\n[permissions]\nallow = [\"IO.stdout\"]\n\n[permissions.test]\nallow = [\"Time\"]\n", main);
    for args in [&["check", "src/main.almd"][..], &["test", "src/main.almd"][..], &["test", "src/main.almd", "--target", "wasm"][..], &["run", "src/main.almd"][..]] {
        let o = almide(&dir, &root, args);
        assert!(o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_test_list_does_not_widen_what_the_program_may_do() {
    let root = scratch("d13-attack");
    let permissions = "\n[permissions]\nallow = [\"IO.stdout\"]\n\n[permissions.test]\nallow = [\"Time\"]\n";
    let main = "effect fn now() -> Int = datetime.now()\n\neffect fn main() -> Unit = println(int.to_string(now()! * 0))\n\ntest \"clock\" {\n  assert(now()! >= 0)\n}\n";
    let dir = app(&root, &[], permissions, main);
    refused_everywhere(&dir, &root, "Time is not in [permissions].allow");
    write(dir.join("src/main_test.almd"), main);
    for args in [&["run", "src/main_test.almd"][..], &["build", "src/main_test.almd", "-o", "out.bin"][..], &["run", "src/main_test.almd", "--target", "wasm"][..]] {
        let o = almide(&dir, &root, args);
        assert!(!o.status.success(), "`almide {}` took a program for a test:\n{}", args.join(" "), text(&o));
        assert!(text(&o).contains("Time is not in [permissions].allow"), "`almide {}`:\n{}", args.join(" "), text(&o));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_dependency_named_like_the_application_is_not_the_application() {
    let root = scratch("samename");
    write(root.join("dep/almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n");
    write(root.join("dep/src/mod.almd"), CLOCK);
    let dir = root.join("app");
    write(
        dir.join("almide.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\napp = { path = \"../dep\" }\n\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n",
    );
    write(dir.join("src/main.almd"), "import app\n\neffect fn main() -> Unit = println(int.to_string(app.twice(app.stamp()! * 0 + 21)))\n");
    for args in [&["check", "src/main.almd"][..], &["build", "src/main.almd", "-o", "out.bin"][..]] {
        let o = almide(&dir, &root, args);
        assert!(!o.status.success(), "`almide {}` gave a dependency the application's grant:\n{}", args.join(" "), text(&o));
        assert!(text(&o).contains("Time is not in [permissions.of.app].allow"), "{}", text(&o));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn checking_and_building_never_change_the_manifest_and_the_command_writes_the_leaves() {
    let root = scratch("d4");
    package(&root, "clock", &[], CLOCK);
    package(&root, "nat", &[], "@extern(rust, \"std::process\", \"id\")\nfn pid() -> Int = _\n");
    package(&root, "mid", &["nat"], "import nat\n\nfn zero() -> Int = nat.pid() * 0\n");
    let main = "import clock\nimport env\nimport mid\n\neffect fn main() -> Unit = {\n  let t = clock.stamp()!\n  println(int.to_string(mid.zero() + t * 0))\n}\n\ntest \"reads\" {\n  assert_eq(env.get(\"ALMIDE_ADR0041_UNSET\"), none)\n}\n";
    let before = "\n[permissions]\nallow = [\"IO\"]\nnative = [\"../nat\"]\n";
    let dir = app(&root, &["clock", "mid"], before, main);
    let manifest = dir.join("almide.toml");
    let original = std::fs::read_to_string(&manifest).unwrap();
    for args in JUDGING {
        let o = almide(&dir, &root, args);
        assert!(!o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), original, "`almide {}` changed the manifest", args.join(" "));
    }
    let o = almide(&dir, &root, &["grant", "--dry-run"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), original, "--dry-run wrote");
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(&manifest).unwrap();
    assert!(written.contains("allow = [\"IO.stdout\", \"Time\"]"), "{written}");
    assert!(written.contains("[permissions.of.clock]\nallow = [\"Time\"]"), "{written}");
    assert!(written.contains("[permissions.of.mid]\nnative = [\"../nat\"]"), "{written}");
    assert!(written.contains("[permissions.test]\nallow = [\"Env.read\"]\nenv = [\"ALMIDE_ADR0041_UNSET\"]"), "{written}");
    assert!(!written.contains('*') && !written.contains("\"Env\"") && !written.contains("\"FS\""), "{written}");
    for args in [&["check", "src/main.almd"][..], &["run", "src/main.almd"][..], &["test", "src/main.almd"][..]] {
        let o = almide(&dir, &root, args);
        assert!(o.status.success(), "after the command, `almide {}`:\n{}", args.join(" "), text(&o));
    }
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success() && text(&o).contains("Nothing to grant"), "{}", text(&o));
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), written, "a second run rewrote the manifest");
    let _ = std::fs::remove_dir_all(&root);
}

const READS: &str = "import fs\nimport env\n\neffect fn main() -> Unit = {\n  let text = fs.read_text(\"data/in.txt\") ?? \"\"\n  let home = env.get(\"HOME\") ?? \"\"\n  println(int.to_string(string.len(text) * 0 + string.len(home) * 0))\n}\n";

#[test]
fn a_kind_that_has_a_place_is_refused_without_its_place() {
    let root = scratch("d2");
    let dir = app(&root, &[], "\n[permissions]\nallow = [\"IO.stdout\", \"FS.read\", \"Env.read\"]\n", READS);
    refused_everywhere(&dir, &root, "grants a kind that has a place and writes no `fs.read`");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("writes no `env`"), "{}", text(&o));
    assert!(text(&o).contains("fs = { read = [\"*\"] }") && text(&o).contains("env = [\"*\"]"), "{}", text(&o));
    assert!(text(&o).contains("fs = { read = [\"data/in.txt\"] }") && text(&o).contains("env = [\"HOME\"]"), "{}", text(&o));
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    let written = std::fs::read_to_string(dir.join("almide.toml")).unwrap();
    assert!(written.contains("env = [\"HOME\"]") && written.contains("fs = { read = [\"data/in.txt\"] }"), "{written}");
    assert!(!written.contains('*'), "{written}");
    runs_on_both_targets(&dir, &root, "0\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_place_written_at_the_call_is_judged_by_the_build() {
    let root = scratch("d9");
    let listed = "\n[permissions]\nallow = [\"IO.stdout\", \"FS.read\", \"Env.read\"]\nfs = { read = [\"./data\"] }\nenv = [\"HOME\"]\n";
    let dir = app(&root, &[], listed, READS);
    runs_on_both_targets(&dir, &root, "0\n");
    for (place, needle) in [
        ("fs.read_text(\"secret.txt\")", "`secret.txt` is not in [permissions] fs.read"),
        ("fs.read_text(\"data/../secret.txt\")", "is not in [permissions] fs.read"),
        ("fs.read_text(\"database/in.txt\")", "is not in [permissions] fs.read"),
        ("fs.read_text(\"/etc/hosts\")", "`/etc/hosts` is not in [permissions] fs.read"),
    ] {
        let main = READS.replace("fs.read_text(\"data/in.txt\")", place);
        let dir = app(&root, &[], listed, &main);
        refused_everywhere(&dir, &root, needle);
    }
    let main = READS.replace("env.get(\"HOME\")", "env.get(\"AWS_SECRET_ACCESS_KEY\")");
    let dir = app(&root, &[], listed, &main);
    refused_everywhere(&dir, &root, "`AWS_SECRET_ACCESS_KEY` is not in [permissions] env");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_exception_outranks_the_grant_for_a_place_written_at_the_call() {
    let root = scratch("d15");
    let wide = "\n[permissions]\nallow = [\"IO.stdout\", \"FS.read\", \"Env.read\"]\nfs = { read = [\".\"] }\nenv = [\"*\"]\n\n[permissions.except]\nfs = [\".env\", \"data/private\"]\nenv = [\"AWS_SECRET_ACCESS_KEY\"]\n";
    let dir = app(&root, &[], wide, READS);
    runs_on_both_targets(&dir, &root, "0\n");
    for (from, to, needle) in [
        ("fs.read_text(\"data/in.txt\")", "fs.read_text(\".env\")", "`.env` is excepted by [permissions.except]"),
        ("fs.read_text(\"data/in.txt\")", "fs.read_text(\"data/private/key.pem\")", "`data/private` is excepted by [permissions.except]"),
        ("fs.read_text(\"data/in.txt\")", "fs.read_text(\"data/x/../private/key.pem\")", "is excepted by [permissions.except]"),
        ("env.get(\"HOME\")", "env.get(\"AWS_SECRET_ACCESS_KEY\")", "`AWS_SECRET_ACCESS_KEY` is excepted by [permissions.except]"),
    ] {
        let dir = app(&root, &[], wide, &READS.replace(from, to));
        refused_everywhere(&dir, &root, needle);
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_dependencys_place_is_held_to_the_dependencys_own_list() {
    let root = scratch("d2-dep");
    package(&root, "conf", &[], "import env\n\neffect fn home() -> String = env.get(\"HOME\") ?? \"\"\n\neffect fn token() -> String = env.get(\"API_TOKEN\") ?? \"\"\n");
    let main = "import conf\n\neffect fn main() -> Unit = println(int.to_string(string.len(conf.home()!) * 0))\n";
    let both_listed = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\"]\nenv = [\"HOME\", \"API_TOKEN\"]\n";
    let dir = app(&root, &["conf"], &format!("{both_listed}\n[permissions.of.conf]\nallow = [\"Env.read\"]\n"), main);
    refused_everywhere(&dir, &root, "[permissions.of.conf] grants a kind that has a place and writes no `env`");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("[permissions.of.conf]\n    allow = [\"Env.read\"]\n    env = [\"HOME\"]"), "{}", text(&o));
    let dir = app(&root, &["conf"], &format!("{both_listed}\n[permissions.of.conf]\nallow = [\"Env.read\"]\nenv = [\"HOME\"]\n"), main);
    runs_on_both_targets(&dir, &root, "0\n");
    let reaches_token = "import conf\n\neffect fn main() -> Unit = println(int.to_string(string.len(conf.token()!) * 0))\n";
    let dir = app(&root, &["conf"], &format!("{both_listed}\n[permissions.of.conf]\nallow = [\"Env.read\"]\nenv = [\"HOME\"]\n"), reaches_token);
    refused_everywhere(&dir, &root, "`API_TOKEN` is not in [permissions.of.conf] env");
    let narrow_root = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\"]\nenv = [\"HOME\"]\n";
    let dir = app(&root, &["conf"], &format!("{narrow_root}\n[permissions.of.conf]\nallow = [\"Env.read\"]\nenv = [\"HOME\", \"API_TOKEN\"]\n"), reaches_token);
    refused_everywhere(&dir, &root, "`API_TOKEN` is not in [permissions] env");
    let _ = std::fs::remove_dir_all(&root);
}

fn almide_with(dir: &Path, root: &Path, vars: &[(&str, &str)], args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.current_dir(dir).env("ALMIDE_RUN_PROJECT_DIR", root.join(".run")).env("NO_COLOR", "1").env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS");
    for (k, v) in vars {
        cmd.env(k, v);
    }
    cmd.args(args).output().expect("spawn almide")
}

const HELD: [(&str, &str); 2] = [("ADR0041_LISTED", "listed-value"), ("ADR0041_HELD_BACK", "held-back-value")];

const COMPUTED_NAMES: &str = "import env\n\neffect fn main() -> Unit = {\n  let names = env.args()\n  let listed = list.get(names, 0) ?? \"\"\n  let other = list.get(names, 1) ?? \"\"\n  println(\"listed=${env.get(listed) ?? \"none\"}\")\n  println(\"other=${env.get(other) ?? \"none\"}\")\n  println(\"secret=${(env.secret(other) ?? none) != none}\")\n  println(\"all=${map.contains(env.vars()!, other)},${map.contains(env.vars()!, listed)}\")\n  let set = match env.set(other, \"x\") {\n    ok(_) => \"ok\",\n    err(e) => e,\n  }\n  println(\"set=${set}\")\n}\n";

fn both_runs(dir: &Path, root: &Path) -> [String; 2] {
    [&["run", "src/main.almd", "--", "ADR0041_LISTED", "ADR0041_HELD_BACK"][..], &["run", "src/main.almd", "--target", "wasm", "--", "ADR0041_LISTED", "ADR0041_HELD_BACK"][..]].map(|args| {
        let o = almide_with(dir, root, &HELD, args);
        assert!(o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
        String::from_utf8_lossy(&o.stdout).to_string()
    })
}

#[test]
fn a_name_computed_when_the_program_runs_is_judged_when_it_is_used() {
    let root = scratch("d9-env");
    let every = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Env.write\"]\nenv = [\"*\"]\n";
    let dir = app(&root, &[], every, COMPUTED_NAMES);
    for out in both_runs(&dir, &root) {
        assert_eq!(out, "listed=listed-value\nother=held-back-value\nsecret=true\nall=true,true\nset=ok\n");
    }
    let listed = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Env.write\"]\nenv = [\"ADR0041_LISTED\"]\n";
    let dir = app(&root, &[], listed, COMPUTED_NAMES);
    for out in both_runs(&dir, &root) {
        assert!(!out.contains("held-back-value"), "{out}");
        assert_eq!(
            out,
            "listed=listed-value\nother=none\nsecret=false\nall=false,true\nset=env.set(\"ADR0041_HELD_BACK\"): `ADR0041_HELD_BACK` is not in [permissions] env\n"
        );
    }
    let excepted = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Env.write\"]\nenv = [\"*\"]\n\n[permissions.except]\nenv = [\"ADR0041_HELD_BACK\"]\n";
    let dir = app(&root, &[], excepted, COMPUTED_NAMES);
    for out in both_runs(&dir, &root) {
        assert_eq!(
            out,
            "listed=listed-value\nother=none\nsecret=false\nall=false,true\nset=env.set(\"ADR0041_HELD_BACK\"): `ADR0041_HELD_BACK` is excepted by [permissions.except] env\n"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_dependency_reads_only_the_names_on_its_own_list_when_it_runs() {
    let root = scratch("d9-env-dep");
    package(&root, "conf", &[], "import env\n\neffect fn read(name: String) -> String = env.get(name) ?? \"none\"\n\neffect fn seen() -> Int = map.len(env.vars()!)\n");
    let main = "import conf\nimport env\n\neffect fn main() -> Unit = {\n  let names = env.args()\n  let listed = list.get(names, 0) ?? \"\"\n  let other = list.get(names, 1) ?? \"\"\n  println(\"dep=${conf.read(listed)!},${conf.read(other)!}\")\n  println(\"dep-all=${conf.seen()!}\")\n  println(\"app=${env.get(other) ?? \"none\"}\")\n}\n";
    let narrow_dep = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\"]\nenv = [\"*\"]\n\n[permissions.of.conf]\nallow = [\"Env.read\"]\nenv = [\"ADR0041_LISTED\"]\n";
    let dir = app(&root, &["conf"], narrow_dep, main);
    for out in both_runs(&dir, &root) {
        assert_eq!(out, "dep=listed-value,none\ndep-all=1\napp=held-back-value\n");
    }
    let narrow_app = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\"]\nenv = [\"ADR0041_LISTED\"]\n\n[permissions.of.conf]\nallow = [\"Env.read\"]\nenv = [\"*\"]\n";
    let dir = app(&root, &["conf"], narrow_app, main);
    for out in both_runs(&dir, &root) {
        assert_eq!(out, "dep=listed-value,none\ndep-all=1\napp=none\n");
    }
    let _ = std::fs::remove_dir_all(&root);
}

struct Served {
    port: u16,
    hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

fn serve() -> Served {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(300)));
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nserved");
        }
    });
    Served { port, hits }
}

const FETCHES: &str = "import env\nimport http\nimport net\n\neffect fn main() -> Unit = {\n  for url in env.args() {\n    let got = match http.get(url) {\n      ok(body) => body,\n      err(e) => \"refused: \" + e,\n    }\n    println(got)\n  }\n}\n";

const CONNECTS: &str = "import env\nimport net\n\neffect fn main() -> Unit = {\n  let args = env.args()\n  let host = list.get(args, 0) ?? \"\"\n  for text in list.drop(args, 1) {\n    let port = int.parse(text) ?? 0\n    let got = match net.tcp_connect(host, port) {\n      ok(_) => \"connected\",\n      err(e) => \"refused: \" + e,\n    }\n    println(got)\n  }\n}\n";

fn runs(dir: &Path, root: &Path, target: &[&str], program_args: &[String]) -> String {
    let mut args: Vec<&str> = vec!["run", "src/main.almd"];
    args.extend_from_slice(target);
    args.push("--");
    args.extend(program_args.iter().map(String::as_str));
    let o = almide(dir, root, &args);
    assert!(o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
    String::from_utf8_lossy(&o.stdout).to_string()
}

#[test]
fn a_host_computed_when_the_program_runs_is_judged_before_anything_is_sent() {
    let root = scratch("d9-net");
    let (listed, other) = (serve(), serve());
    let hits = |s: &Served| s.hits.load(std::sync::atomic::Ordering::SeqCst);
    let manifest = format!("\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Net.fetch\"]\nenv = []\nnet = [\"127.0.0.1:{}\"]\n", listed.port);
    let dir = app(&root, &[], &manifest, FETCHES);
    let urls = vec![
        format!("http://127.0.0.1:{}/a", listed.port),
        format!("http://127.0.0.1:{}/a", other.port),
        format!("http://127.0.0.1:{}@127.0.0.1:{}/a", listed.port, other.port),
        format!("http://127.0.0.1:{}\\@127.0.0.1:{}/a", listed.port, other.port),
        format!("HTTP://127.0.0.1:{}/a", other.port),
        format!("http://localhost:{}/a", other.port),
        format!("http://127.0.0.1:{}#@127.0.0.1:{}/a", other.port, listed.port),
        format!("http://127.0.0.1:{}", other.port),
    ];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let (before_listed, before_other) = (hits(&listed), hits(&other));
        let out = runs(&dir, &root, target, &urls);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), urls.len(), "{target:?}:\n{out}");
        assert_eq!(lines[0], "served", "{target:?}:\n{out}");
        for (line, url) in lines.iter().zip(&urls).skip(1) {
            assert!(line.starts_with("refused: http.get("), "{target:?} reached `{url}`:\n{out}");
            assert!(line.contains("[permissions] net"), "{target:?} `{url}`:\n{out}");
        }
        assert_eq!(hits(&other), before_other, "{target:?}: the host outside the list was connected to:\n{out}");
        assert_eq!(hits(&listed), before_listed + 1, "{target:?}:\n{out}");
    }
    let dir = app(&root, &[], &manifest, CONNECTS);
    let ports = vec!["127.0.0.1".to_string(), listed.port.to_string(), other.port.to_string()];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let before_other = hits(&other);
        let out = runs(&dir, &root, target, &ports);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.first(), Some(&"connected"), "{target:?}:\n{out}");
        assert!(lines.get(1).is_some_and(|l| l.starts_with("refused: net.tcp_connect(") && l.contains("is not in [permissions] net")), "{target:?}:\n{out}");
        assert_eq!(hits(&other), before_other, "{target:?}: the port outside the list was connected to:\n{out}");
    }
    let excepted = format!(
        "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Net.fetch\"]\nenv = []\nnet = [\"*\"]\n\n[permissions.except]\nnet = [\"127.0.0.1:{}\"]\n",
        other.port
    );
    let dir = app(&root, &[], &excepted, FETCHES);
    for target in [&[][..], &["--target", "wasm"][..]] {
        let before_other = hits(&other);
        let out = runs(&dir, &root, target, &urls[..2]);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.first(), Some(&"served"), "{target:?}:\n{out}");
        assert!(lines.get(1).is_some_and(|l| l.contains("is excepted by [permissions.except] net")), "{target:?}:\n{out}");
        assert_eq!(hits(&other), before_other, "{target:?}: the excepted host was connected to:\n{out}");
    }
    let by_address = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Net.fetch\"]\nenv = []\nnet = [\"*\"]\n\n[permissions.except]\nnet = [\"127.0.0.1\"]\n";
    let dir = app(&root, &[], by_address, FETCHES);
    let ends_there = vec![
        format!("http://localhost:{}/a", other.port),
        format!("http://[::ffff:127.0.0.1]:{}/a", other.port),
        format!("http://0.0.0.0:{}/a", other.port),
        format!("http://2130706433:{}/a", other.port),
        format!("http://127.1:{}/a", other.port),
        format!("http://127.0.0.1:{}/a", other.port),
    ];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let before_other = hits(&other);
        let out = runs(&dir, &root, target, &ends_there);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), ends_there.len(), "{target:?}:\n{out}");
        for (line, url) in lines.iter().zip(&ends_there) {
            assert!(line.starts_with("refused: "), "{target:?} reached `{url}`:\n{out}");
        }
        assert!(lines[0].contains("is excepted by [permissions.except] net"), "{target:?}:\n{out}");
        assert_eq!(hits(&other), before_other, "{target:?}: an address excepted was connected to through another spelling:\n{out}");
    }
    let dir = app(&root, &[], by_address, CONNECTS);
    for host in ["localhost", "::ffff:127.0.0.1", "0.0.0.0", "127.0.0.1"] {
        for target in [&[][..], &["--target", "wasm"][..]] {
            let before_other = hits(&other);
            let out = runs(&dir, &root, target, &[host.to_string(), other.port.to_string()]);
            assert!(out.starts_with("refused: ") && out.contains("is excepted by [permissions.except] net"), "{target:?} {host}:\n{out}");
            assert_eq!(hits(&other), before_other, "{target:?}: `{host}` reached the excepted address:\n{out}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

const STARTS_TO: &str = r#"import env
import http

effect fn main() -> Unit = {
  let args = env.args()
  let url = list.get(args, 0) ?? ""
  for given in list.drop(args, 1) {
    let req = http.new_request("GET", url, "", [])
    let limits = http.HttpLimits { total_ms: 3000, idle_ms: 3000 }
    let got = match http.start_to(req, limits, string.split(given, ",")) {
      ok(call) => match http.wait(call) {
        ok(r) => http.body(r),
        err(e) => "failed: " + e,
      },
      err(e) => "refused: " + e,
    }
    println(got)
  }
}
"#;

/// `http.start_to` connects to its addresses, not to the URL's host: a list
/// that holds the host alone must not let it reach an address the list lacks.
#[test]
fn an_address_given_to_start_to_is_held_to_the_list_as_the_host_is() {
    let root = scratch("start-to-net");
    let server = serve();
    let hits = || server.hits.load(std::sync::atomic::Ordering::SeqCst);
    let port = server.port;
    let url = format!("http://service.invalid:{port}/a");
    let manifest = |net: &str| format!("\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Net.fetch\"]\nenv = []\nnet = [{net}]\n");
    let run = |net: &str, given: &[&str], target: &[&str]| -> Vec<String> {
        let dir = app(&root, &[], &manifest(net), STARTS_TO);
        let mut args = vec![url.clone()];
        args.extend(given.iter().map(|s| s.to_string()));
        runs(&dir, &root, target, &args).lines().map(str::to_string).collect()
    };
    let host = format!("\"service.invalid:{port}\"");
    for target in [&[][..], &["--target", "wasm"][..]] {
        // The host alone: no spelling of the address is reached, wherever it stands in the list given.
        let before = hits();
        let spelled = ["127.0.0.1", "::ffff:127.0.0.1", "::FFFF:7f00:1", "0.0.0.0", "10.255.255.1,127.0.0.1"];
        let lines = run(&host, &spelled, target);
        assert_eq!(lines.len(), spelled.len(), "{target:?}: {lines:?}");
        for (line, given) in lines.iter().zip(spelled) {
            assert!(line.starts_with("refused: http.start_to(") && line.ends_with("is not in [permissions] net"), "{target:?} `{given}`: {line}");
        }
        // The address at another port is another place.
        let elsewhere = run(&format!("{host}, \"127.0.0.1:1\""), &["127.0.0.1"], target);
        assert!(elsewhere[0].ends_with("is not in [permissions] net"), "{target:?}: {elsewhere:?}");
        // A listed address is not a pass for the rest of the addresses.
        let listed = format!("{host}, \"127.0.0.1:{port}\"");
        let beside = run(&listed, &["127.0.0.1,10.255.255.1"], target);
        assert!(beside[0].contains("`10.255.255.1:") && beside[0].ends_with("is not in [permissions] net"), "{target:?}: {beside:?}");
        assert_eq!(hits(), before, "{target:?}: an address outside the list was connected to");
        // Both listed, or every place: the call is made.
        assert_eq!(run(&listed, &["127.0.0.1"], target), ["served"], "{target:?}");
        assert_eq!(run("\"*\"", &["127.0.0.1"], target), ["served"], "{target:?}");
        assert_eq!(hits(), before + 2, "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_request_a_proxy_would_carry_is_refused_where_a_host_is_excepted() {
    let root = scratch("d15-proxy");
    let proxy = serve();
    let hits = |s: &Served| s.hits.load(std::sync::atomic::Ordering::SeqCst);
    let every = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"Net.fetch\"]\nenv = []\nnet = [\"*\"]\n";
    let excepted = format!("{every}\n[permissions.except]\nnet = [\"169.254.169.254\"]\n");
    let url = "http://adr0041-proxied.invalid/a";
    let through = |dir: &Path, target: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
        cmd.current_dir(dir).env("ALMIDE_RUN_PROJECT_DIR", root.join(".run")).env("NO_COLOR", "1").env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS");
        cmd.env("HTTP_PROXY", format!("http://127.0.0.1:{}", proxy.port));
        for unset in ["http_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy", "REQUEST_METHOD"] {
            cmd.env_remove(unset);
        }
        let o = cmd.args(["run", "src/main.almd"]).args(target).args(["--", url]).output().expect("spawn almide");
        assert!(o.status.success(), "{target:?}:\n{}", text(&o));
        String::from_utf8_lossy(&o.stdout).to_string()
    };
    for target in [&[][..], &["--target", "wasm"][..]] {
        let open = app(&root, &[], every, FETCHES);
        let before = hits(&proxy);
        let out = through(&open, target);
        let proxied = hits(&proxy) > before;
        if target.is_empty() {
            assert!(proxied && out == "served\n", "control: the request did not go through the proxy:\n{out}");
        }
        let held = app(&root, &[], &excepted, FETCHES);
        let before = hits(&proxy);
        let out = through(&held, target);
        assert_eq!(hits(&proxy), before, "{target:?}: the proxy was handed a host that an exception is written for:\n{out}");
        assert!(out.starts_with("refused: "), "{target:?}:\n{out}");
        if proxied {
            assert!(out.contains("[permissions.except] net cannot be held on this route"), "{target:?}:\n{out}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

const FILES: &str = r#"import env
import fs

fn shown(r: Result[String, String]) -> String = match r {
  ok(v) => "ok " + v,
  err(e) => "err " + e,
}

fn done(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => "err " + e,
}

fn names(r: Result[List[String], String]) -> String = match r {
  ok(v) => "ok " + list.join(list.sort(v), ","),
  err(e) => "err " + e,
}

effect fn rooted(dir: String, rel: String, writes: Bool) -> String = match fs.open_root(dir) {
  err(e) => "err " + e,
  ok(root) => if writes then done(fs.root_write_text(root, rel, "planted")) else shown(fs.root_read_text(root, rel)),
}

effect fn step(op: String, a: String, b: String) -> String = match op {
  "read" => shown(fs.read_text(a)),
  "write" => done(fs.write_text(a, "planted")),
  "append" => done(fs.append_text(a, "planted")),
  "remove" => done(fs.remove(a)),
  "remove_all" => done(fs.remove_all(a)),
  "mkdir" => done(fs.mkdir_p(a)),
  "rename" => done(fs.rename(a, b)),
  "copy" => done(fs.copy(a, b)),
  "list" => names(fs.list_dir(a)),
  "walk" => names(fs.walk(a)),
  "glob" => names(fs.glob(a)),
  "exists" => if fs.exists(a) then "yes" else "no",
  "root_read" => rooted(a, b, false)!,
  "root_write" => rooted(a, b, true)!,
  _ => "unknown",
}

effect fn main() -> Unit = {
  for arg in env.args() {
    let parts = string.split(arg, "|")
    let op = list.get(parts, 0) ?? ""
    let a = list.get(parts, 1) ?? ""
    let b = list.get(parts, 2) ?? ""
    println(arg + " -> " + step(op, a, b)!)
  }
}
"#;

const TESTED_FILES: &str = r#"import env
import fs

effect fn load(path: String) -> String = match fs.read_text(path) {
  ok(v) => "ok " + v,
  err(e) => "err " + e,
}

effect fn save(path: String) -> String = match fs.write_text(path, "saved") {
  ok(_) => "ok",
  err(e) => "err " + e,
}

effect fn main() -> Unit = {
  for path in env.args() {
    println(load(path)!)
  }
}

effect fn named(i: Int) -> String = list.get(string.split(fs.read_text("fixtures/names.txt") ?? "", ","), i) ?? ""

test "the test list adds its places to the program's" {
  assert_eq(load(named(0)! + "/a.txt")!, "ok alpha")
  assert_eq(load(named(1)! + "/f.txt")!, "ok fixture")
  assert_eq(save(named(2)! + "/t.txt")!, "ok")
  assert_eq(save(named(0)! + "/t.txt")!, "err fs: \"in/t.txt\" is outside [permissions] fs.write")
  assert_eq(save(named(1)! + "/t.txt")!, "err fs: \"fixtures/t.txt\" is outside [permissions] fs.write")
  assert_eq(load(named(2)! + "/t.txt")!, "err fs: \"scratch/t.txt\" is outside [permissions] fs.read")
  assert_eq(load(named(3)! + "/e.txt")!, "err fs: \"elsewhere/e.txt\" is outside [permissions] fs")
}
"#;

const FILES_ALLOW: &str = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"FS.read\", \"FS.write\"]\nenv = []\n";

#[cfg(unix)]
fn stage(root: &Path, permissions: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(root.join("app"));
    let _ = std::fs::remove_dir_all(root.join("outside"));
    let dir = app(root, &[], &format!("{FILES_ALLOW}{permissions}"), FILES);
    write(dir.join("in/a.txt"), "alpha");
    write(dir.join("in/secret.key"), "key");
    write(dir.join("in/deep/b.txt"), "beta");
    write(dir.join("in/deep/vault/c.txt"), "gamma");
    write(root.join("outside/o.txt"), "omega");
    std::fs::create_dir_all(dir.join("out")).expect("mkdir");
    std::os::unix::fs::symlink("secret.key", dir.join("in/link-to-secret")).expect("symlink");
    std::os::unix::fs::symlink("../in", dir.join("out/link-to-in")).expect("symlink");
    dir
}

#[cfg(unix)]
fn steps(root: &Path, permissions: &str, target: &[&str], ops: &[&str]) -> (PathBuf, Vec<String>) {
    let dir = stage(root, permissions);
    let out = runs(&dir, root, target, &ops.iter().map(|op| op.to_string()).collect::<Vec<_>>());
    let lines: Vec<String> = out.lines().map(str::to_string).collect();
    assert_eq!(lines.len(), ops.len(), "{target:?}:\n{out}");
    (dir, lines)
}

#[cfg(unix)]
#[test]
fn a_path_computed_when_the_program_runs_is_held_to_reading_or_writing_where_it_lands() {
    let root = scratch("d9-fs-kinds");
    let sides = "fs = { read = [\"in\"], write = [\"out\"] }\n";
    let allowed = ["read|in/a.txt", "write|out/w.txt", "copy|in/a.txt|out/copy.txt", "root_read|in|deep/b.txt", "exists|in/a.txt", "list|in/deep", "mkdir|out/made/deeper", "append|out/w.txt"];
    let attacks = [
        ("write|in/planted.txt", "\"in/planted.txt\" is outside [permissions] fs.write"),
        ("append|in/a.txt", "\"in/a.txt\" is outside [permissions] fs.write"),
        ("mkdir|in/made", "\"in/made\" is outside [permissions] fs.write"),
        ("remove|in/a.txt", "\"in/a.txt\" is outside [permissions] fs.write"),
        ("remove_all|in/deep", "\"in/deep\" is outside [permissions] fs.write"),
        ("rename|in/a.txt|out/a.txt", "is outside [permissions] fs.write"),
        ("rename|out/w.txt|in/w.txt", "is outside [permissions] fs.write"),
        ("write|out/link-to-in/planted.txt", "\"out/link-to-in/planted.txt\" is outside [permissions] fs.write"),
        ("root_write|in|planted.txt", "is outside [permissions] fs.write"),
        ("root_write|in|deep/planted.txt", "is outside [permissions] fs.write"),
        ("read|out/w.txt", "\"out/w.txt\" is outside [permissions] fs.read"),
        ("copy|out/w.txt|out/again.txt", "is outside [permissions] fs.read"),
        ("list|out", "\"out\" is outside [permissions] fs.read"),
        ("walk|out", "is outside [permissions] fs.read"),
        ("read|../outside/o.txt", "\"../outside/o.txt\" is outside [permissions] fs"),
        ("write|../outside/planted.txt", "\"../outside/planted.txt\" is outside [permissions] fs"),
        ("write|in/../../outside/planted.txt", "is outside [permissions] fs"),
    ];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let mut ops: Vec<&str> = vec!["write|out/w.txt"];
        ops.extend(attacks.iter().map(|(op, _)| *op));
        ops.push("exists|out/w.txt");
        let (dir, lines) = steps(&root, sides, target, &ops);
        assert_eq!(lines[0], "write|out/w.txt -> ok", "{target:?}");
        for ((op, refusal), line) in attacks.iter().zip(&lines[1..]) {
            assert!(line.starts_with(&format!("{op} -> err ")) && line.ends_with(refusal), "{target:?}: `{op}` was not refused as `{refusal}`:\n{line}");
        }
        assert_eq!(lines[lines.len() - 1], "exists|out/w.txt -> no", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("in/a.txt")).expect("kept"), "alpha", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("in/deep/b.txt")).expect("kept"), "beta", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("out/w.txt")).expect("written"), "planted", "{target:?}");
        for planted in ["in/planted.txt", "in/made", "in/w.txt", "in/deep/planted.txt", "out/again.txt"] {
            assert!(!dir.join(planted).exists(), "{target:?}: `{planted}` was made");
        }
        assert!(!root.join("outside/planted.txt").exists(), "{target:?}");
        let (dir, lines) = steps(&root, sides, target, &allowed);
        for (op, line) in allowed.iter().zip(&lines) {
            assert!(!line.starts_with(&format!("{op} -> err")) && !line.ends_with("-> no"), "{target:?}: `{op}` is inside the lists:\n{line}");
        }
        assert_eq!(lines[0], "read|in/a.txt -> ok alpha", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("out/copy.txt")).expect("copied"), "alpha", "{target:?}");
        assert!(dir.join("out/made/deeper").is_dir(), "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_place_listed_for_the_tests_is_held_in_a_test_run_and_is_not_a_place_of_the_program() {
    let root = scratch("d13-fs");
    let permissions = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"FS.read\"]\nenv = []\nfs = { read = [\"in\"] }\n\n[permissions.test]\nallow = [\"FS.write\"]\nfs = { read = [\"fixtures\"], write = [\"scratch\"] }\n";
    let dir = app(&root, &[], permissions, TESTED_FILES);
    write(dir.join("in/a.txt"), "alpha");
    write(dir.join("fixtures/f.txt"), "fixture");
    write(dir.join("fixtures/names.txt"), "in,fixtures,scratch,elsewhere");
    write(dir.join("elsewhere/e.txt"), "elsewhere");
    std::fs::create_dir_all(dir.join("scratch")).expect("mkdir");
    for args in [&["test", "src/main.almd"][..], &["test", "src/main.almd", "--target", "wasm"][..]] {
        let _ = std::fs::remove_file(dir.join("scratch/t.txt"));
        let o = almide(&dir, &root, args);
        assert!(o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
        assert_eq!(std::fs::read_to_string(dir.join("scratch/t.txt")).expect("written by the test"), "saved", "`almide {}`", args.join(" "));
        assert!(!dir.join("in/t.txt").exists() && !dir.join("fixtures/t.txt").exists(), "`almide {}`", args.join(" "));
    }
    for target in [&[][..], &["--target", "wasm"][..]] {
        let out = runs(&dir, &root, target, &["in/a.txt".to_string(), "fixtures/f.txt".to_string()]);
        assert_eq!(out, "ok alpha\nerr fs: \"fixtures/f.txt\" is outside [permissions] fs\n", "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn an_excepted_file_place_is_refused_by_every_way_that_ends_there() {
    let root = scratch("d15-fs");
    let nested = "fs = { read = [\".\"], write = [\"out\"] }\n\n[permissions.except]\nfs = [\"in/secret.key\", \"in/deep/vault\"]\n";
    let excepted = "is excepted by [permissions.except] fs";
    let reads = [
        "read|in/secret.key",
        "read|in/link-to-secret",
        "read|in/deep/../secret.key",
        "read|out/link-to-in/secret.key",
        "read|in/deep/vault/c.txt",
        "list|in/deep/vault",
        "walk|in/deep/vault",
        "copy|in/secret.key|out/leak.txt",
        "copy|in/deep/vault/c.txt|out/leak.txt",
        "root_read|in|secret.key",
        "root_read|in|deep/vault/c.txt",
    ];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let mut ops: Vec<&str> = reads.to_vec();
        ops.extend(["exists|in/secret.key", "exists|in/deep/vault/c.txt", "walk|in", "glob|in/deep/*/c.txt", "glob|in/*", "write|out/w.txt", "read|out/w.txt", "root_write|out|r.txt", "root_write|in|r.txt", "read|in/a.txt", "root_read|in/deep/vault|c.txt"]);
        let (dir, lines) = steps(&root, nested, target, &ops);
        for (op, line) in reads.iter().zip(&lines) {
            assert!(line.starts_with(&format!("{op} -> err ")) && line.contains(excepted), "{target:?}: `{op}` reached an excepted place:\n{line}");
        }
        let rest = &lines[reads.len()..];
        assert_eq!(rest[0], "exists|in/secret.key -> no", "{target:?}");
        assert_eq!(rest[1], "exists|in/deep/vault/c.txt -> no", "{target:?}");
        assert_eq!(rest[2], "walk|in -> ok in/a.txt,in/deep,in/deep/b.txt,in/deep/vault,in/link-to-secret,in/secret.key", "{target:?}");
        assert!(!rest[3].contains("c.txt,") && !rest[3].ends_with("c.txt"), "{target:?}: a glob listed inside an excepted directory:\n{}", rest[3]);
        assert!(rest[4].starts_with("glob|in/* -> ok "), "{target:?}:\n{}", rest[4]);
        assert_eq!(rest[5], "write|out/w.txt -> ok", "{target:?}");
        assert_eq!(rest[6], "read|out/w.txt -> ok planted", "{target:?}");
        assert_eq!(rest[7], "root_write|out|r.txt -> ok", "{target:?}");
        assert!(rest[8].contains("is outside [permissions] fs.write"), "{target:?}:\n{}", rest[8]);
        assert_eq!(rest[9], "read|in/a.txt -> ok alpha", "{target:?}");
        assert_eq!(rest[10], "root_read|in/deep/vault|c.txt -> err fs.open_root(\"in/deep/vault\"): not a directory", "{target:?}");
        assert!(!dir.join("out/leak.txt").exists(), "{target:?}: an excepted file was copied out");
        for line in &lines {
            assert!(!line.contains("ok key") && !line.contains("gamma"), "{target:?}: an excepted file was read:\n{line}");
        }
    }
    let every = "fs = [\".\"]\n\n[permissions.except]\nfs = [\"in/secret.key\", \"in/deep/vault\", \"in/alias\"]\n";
    let writes = [
        "write|in/secret.key",
        "append|in/secret.key",
        "write|in/link-to-secret",
        "remove|in/secret.key",
        "rename|in/secret.key|out/moved.key",
        "rename|out/fake.key|in/secret.key",
        "copy|in/a.txt|in/secret.key",
        "rename|in/deep|out/deep",
        "rename|in|taken",
        "rename|out/fake-vault|in/deep/vault",
        "remove_all|in/deep/vault",
        "remove_all|in/deep",
        "remove_all|in",
        "mkdir|in/deep/vault/made",
        "write|in/deep/vault/planted.txt",
        "root_write|in|secret.key",
        "root_write|in/deep|vault/planted.txt",
        "remove|in/alias",
        "read|in/alias",
        "write|in/alias",
        "read|in/deep/b.txt",
    ];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let dir = stage(&root, every);
        std::os::unix::fs::symlink("deep/b.txt", dir.join("in/alias")).expect("symlink");
        write(dir.join("out/fake.key"), "forged");
        write(dir.join("out/fake-vault/c.txt"), "forged");
        let out = runs(&dir, &root, target, &writes.iter().map(|op| op.to_string()).collect::<Vec<_>>());
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), writes.len(), "{target:?}:\n{out}");
        for (op, line) in writes.iter().zip(&lines) {
            assert!(line.starts_with(&format!("{op} -> err ")) && line.contains(excepted), "{target:?}: `{op}` reached an excepted place:\n{line}");
        }
        assert_eq!(std::fs::read_to_string(dir.join("in/secret.key")).expect("kept"), "key", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("in/deep/vault/c.txt")).expect("kept"), "gamma", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("in/deep/b.txt")).expect("kept"), "beta", "{target:?}");
        assert!(dir.join("in/alias").is_symlink(), "{target:?}: the excepted link was removed");
        assert!(!dir.join("in/deep/vault/made").exists() && !dir.join("in/deep/vault/planted.txt").exists() && !dir.join("taken").exists(), "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

const STORE: &str = r#"import fs

fn shown(r: Result[String, String]) -> String = match r {
  ok(v) => "ok " + v,
  err(e) => "err " + e,
}

fn done(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => "err " + e,
}

fn names(r: Result[List[String], String]) -> String = match r {
  ok(v) => "ok " + list.join(list.sort(v), ","),
  err(e) => "err " + e,
}

effect fn rooted(dir: String, rel: String) -> String = match fs.open_root(dir) {
  err(e) => "err " + e,
  ok(root) => shown(fs.root_read_text(root, rel)),
}

effect fn step(op: String, a: String, b: String) -> String = match op {
  "load" => shown(fs.read_text(a)),
  "save" => done(fs.write_text(a, "saved")),
  "names" => names(fs.glob(a)),
  "dup" => done(fs.copy(a, b)),
  "move" => done(fs.rename(a, b)),
  "rooted" => rooted(a, b)!,
  "seen" => if fs.exists(a) then "yes" else "no",
  _ => "unknown",
}
"#;

const USES_STORE: &str = r#"import env
import fs
import store

effect fn own(path: String) -> String = match fs.read_text(path) {
  ok(v) => "ok " + v,
  err(e) => "err " + e,
}

effect fn main() -> Unit = {
  for arg in env.args() {
    let parts = string.split(arg, "|")
    let op = list.get(parts, 0) ?? ""
    let a = list.get(parts, 1) ?? ""
    let b = list.get(parts, 2) ?? ""
    let got = if op == "app" then own(a)! else store.step(op, a, b)!
    println(arg + " -> " + got)
  }
}
"#;

fn answers(out: &str, ops: &[String]) -> Vec<String> {
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), ops.len(), "{out}");
    ops.iter().zip(lines).map(|(op, line)| line.strip_prefix(&format!("{op} -> ")).unwrap_or_else(|| panic!("`{op}` answered `{line}`")).to_string()).collect()
}

#[cfg(unix)]
#[test]
fn a_dependencys_file_places_are_held_to_its_own_lists_when_it_runs() {
    let root = scratch("d9-fs-dep");
    package(&root, "store", &[], STORE);
    let permissions = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\", \"FS.read\", \"FS.write\"]\nenv = []\nfs = [\".\"]\n\n[permissions.of.store]\nallow = [\"FS.read\", \"FS.write\"]\nfs = { read = [\"in\"], write = [\"out\"] }\n";
    for target in [&[][..], &["--target", "wasm"][..]] {
        let _ = std::fs::remove_dir_all(root.join("app"));
        let _ = std::fs::remove_file(root.join("outside.txt"));
        let dir = app(&root, &["store"], permissions, USES_STORE);
        write(dir.join("in/a.txt"), "alpha");
        write(dir.join("in/deep/b.txt"), "beta");
        write(dir.join("private/p.txt"), "private");
        std::fs::create_dir_all(dir.join("out")).expect("mkdir");
        std::os::unix::fs::symlink("../private", dir.join("in/link-to-private")).expect("symlink");
        std::os::unix::fs::symlink("../in", dir.join("out/link-to-in")).expect("symlink");
        let at = dir.display();
        let allowed: Vec<(String, &str)> = vec![
            ("load|in/a.txt".into(), "ok alpha"),
            (format!("load|{at}/in/a.txt"), "ok alpha"),
            ("save|out/w.txt".into(), "ok"),
            ("dup|in/a.txt|out/c.txt".into(), "ok"),
            ("rooted|in|deep/b.txt".into(), "ok beta"),
            ("seen|in/a.txt".into(), "yes"),
            ("names|in/*".into(), "ok in/a.txt,in/deep,in/link-to-private"),
            ("app|private/p.txt".into(), "ok private"),
        ];
        let read = "is not in [permissions.of.store] fs.read";
        let written = "is not in [permissions.of.store] fs.write";
        let refused: Vec<(String, &str)> = vec![
            ("load|private/p.txt".into(), read),
            (format!("load|{at}/private/p.txt"), read),
            ("load|in/../private/p.txt".into(), "holds a `..` after a name"),
            ("load|in/link-to-private/p.txt".into(), "passes the link"),
            ("load|out/w.txt".into(), read),
            ("save|in/w.txt".into(), written),
            ("save|private/w.txt".into(), written),
            ("save|out/link-to-in/w.txt".into(), "passes the link"),
            ("save|../outside.txt".into(), written),
            ("dup|private/p.txt|out/leak.txt".into(), read),
            ("dup|in/a.txt|private/x.txt".into(), written),
            ("move|in/a.txt|out/moved.txt".into(), written),
            ("rooted|private|p.txt".into(), read),
            ("rooted|.|private/p.txt".into(), read),
            ("rooted|in|link-to-private/p.txt".into(), ""),
            ("names|private/*".into(), read),
        ];
        let ops: Vec<String> = allowed.iter().chain(&refused).map(|(op, _)| op.clone()).chain(["seen|private/p.txt".to_string(), "names|in/l*/p.txt".to_string()]).collect();
        let out = runs(&dir, &root, target, &ops);
        let got = answers(&out, &ops);
        for ((op, want), answer) in allowed.iter().zip(&got) {
            assert_eq!(answer, want, "{target:?}: `{op}` is inside the dependency's lists");
        }
        for ((op, why), answer) in refused.iter().zip(&got[allowed.len()..]) {
            assert!(answer.starts_with("err ") && answer.contains(why), "{target:?}: `{op}` was not refused as `{why}`:\n{answer}");
        }
        assert_eq!(got[got.len() - 2], "no", "{target:?}: the dependency saw a file outside its list");
        assert!(!got[got.len() - 1].contains("p.txt"), "{target:?}: a glob listed through a link:\n{}", got[got.len() - 1]);
        assert_eq!(std::fs::read_to_string(dir.join("out/w.txt")).expect("written"), "saved", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("out/c.txt")).expect("copied"), "alpha", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("in/a.txt")).expect("kept"), "alpha", "{target:?}");
        assert_eq!(std::fs::read_to_string(dir.join("private/p.txt")).expect("kept"), "private", "{target:?}");
        for made in ["in/w.txt", "private/w.txt", "private/x.txt", "out/leak.txt", "out/moved.txt"] {
            assert!(!dir.join(made).exists(), "{target:?}: `{made}` was made");
        }
        assert!(!root.join("outside.txt").exists(), "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

const KEEPS: &str = "import kv\n\neffect fn main() -> Unit = {\n  let s = kv.store(\"sessions\")\n  kv.set(s, \"k\", \"v\")!\n  println(kv.get(s, \"k\")! ?? \"none\")\n}\n";
const RATELIMIT: &str = "import kv\n\neffect fn hit(key: String) -> Int = {\n  let s = kv.store(\"counters\")\n  kv.incr(s, key, 1)!\n}\n";
const USES_RATELIMIT: &str = "import ratelimit\n\neffect fn main() -> Unit = println(int.to_string(ratelimit.hit(\"a\")!))\n";

#[test]
fn a_store_a_package_names_is_in_its_list_and_the_list_names_nothing_else() {
    let root = scratch("d16");
    let allow = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\n";
    let dir = app(&root, &[], allow, KEEPS);
    refused_everywhere(&dir, &root, "[permissions] grants KV and writes no `kv`");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("kv = [\"sessions\"]"), "{}", text(&o));
    let manifest = dir.join("almide.toml");
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(std::fs::read_to_string(&manifest).unwrap().contains("kv = [\"sessions\"]"), "{}", std::fs::read_to_string(&manifest).unwrap());
    runs_on_both_targets(&dir, &root, "v\n");
    for (list, why) in [
        ("kv = [\"sessions\", \"audit\"]\n", "[permissions] kv lists `audit`, which this package does not name"),
        ("kv = [\"*\"]\n", "[permissions] kv holds `*`"),
        ("kv = [\"other\"]\n", "`sessions` is not in [permissions] kv"),
        ("kv = []\n", "`sessions` is not in [permissions] kv"),
    ] {
        let dir = app(&root, &[], &format!("{allow}{list}"), KEEPS);
        refused_everywhere(&dir, &root, why);
    }
    package(&root, "ratelimit", &[], RATELIMIT);
    let unlisted = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\nkv = []\n\n[permissions.of.ratelimit]\nallow = [\"KV\"]\n";
    let dir = app(&root, &["ratelimit"], unlisted, USES_RATELIMIT);
    refused_everywhere(&dir, &root, "[permissions.of.ratelimit] grants KV and writes no `kv`");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(text(&o).contains("[permissions.of.ratelimit]\n    allow = [\"KV\"]\n    kv = [\"counters\"]"), "{}", text(&o));
    let dir = app(&root, &["ratelimit"], &format!("{unlisted}kv = [\"counters\"]\n"), USES_RATELIMIT);
    runs_on_both_targets(&dir, &root, "1\n");
    let named_by_another = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\nkv = [\"counters\"]\n\n[permissions.of.ratelimit]\nallow = [\"KV\"]\nkv = [\"counters\"]\n";
    let dir = app(&root, &["ratelimit"], named_by_another, USES_RATELIMIT);
    refused_everywhere(&dir, &root, "[permissions] kv lists `counters`, which this package does not name");
    let wider = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\nkv = []\n\n[permissions.of.ratelimit]\nallow = [\"KV\"]\nkv = [\"counters\", \"sessions\"]\n";
    let dir = app(&root, &["ratelimit"], wider, USES_RATELIMIT);
    refused_everywhere(&dir, &root, "[permissions.of.ratelimit] kv lists `sessions`, which this package does not name");
    let _ = std::fs::remove_dir_all(&root);
}

const KEEPS_AT_TOP: &str = "import kv\n\nlet s = kv.store(\"sessions\")\n\neffect fn main() -> Unit = {\n  kv.set(s, \"k\", \"v\")!\n  println(kv.get(s, \"k\")! ?? \"none\")\n}\n";
const RATELIMIT_AT_TOP: &str = "import kv\n\nlet COUNTERS = kv.store(\"counters\")\n\neffect fn hit(key: String) -> Int = kv.incr(COUNTERS, key, 1)!\n";

/// #5152: a store held by a top-level `let` (the way docs/stdlib/kv.md holds
/// one) is a name the package names, in the application and in a dependency.
#[test]
fn a_store_named_in_a_top_level_let_is_in_its_list() {
    let root = scratch("d16-top");
    let allow = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\n";
    let dir = app(&root, &[], &format!("{allow}kv = [\"sessions\"]\n"), KEEPS_AT_TOP);
    runs_on_both_targets(&dir, &root, "v\n");
    let dir = app(&root, &[], &format!("{allow}kv = []\n"), KEEPS_AT_TOP);
    refused_everywhere(&dir, &root, "`sessions` is not in [permissions] kv");
    package(&root, "ratelimit", &[], RATELIMIT_AT_TOP);
    let of = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\nkv = []\n\n[permissions.of.ratelimit]\nallow = [\"KV\"]\n";
    let dir = app(&root, &["ratelimit"], &format!("{of}kv = [\"counters\"]\n"), USES_RATELIMIT);
    runs_on_both_targets(&dir, &root, "1\n");
    let dir = app(&root, &["ratelimit"], &format!("{of}kv = []\n"), USES_RATELIMIT);
    refused_everywhere(&dir, &root, "`counters` is not in [permissions.of.ratelimit] kv");
    let _ = std::fs::remove_dir_all(&root);
}

const TELLS: &str = "import self.reach\n\neffect fn main() -> Unit = reach.tell(\"x\")!\n";
const REACH: &str = "import kv\n\nlet TOLD = kv.store(\"told\")\n\neffect fn tell(addr: String) -> Unit = {\n  if (kv.incr(TOLD, addr, 1) ?? 1) == 1 then println(addr)\n}\n";
const OTHER_MODULE: &str = "effect fn hello() -> Unit = println(\"other\")\n";
const TALLY: &str = "import kv\n\nlet TALLY = kv.store(\"tally\")\n\neffect fn main() -> Unit = {\n  let _ = kv.incr(TALLY, \"n\", 1)\n  println(\"tally\")\n}\n";

/// #5182: the store list is the package's. A module of the application that
/// does not reach a store, and a second program that names another one, do
/// not make a listed store an extra one; a name no entry reaches still is.
#[test]
fn a_store_list_is_judged_for_the_package_and_not_for_one_module() {
    let root = scratch("d16-modules");
    let allow = "\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\n";
    let with = |list: &str, tally: bool| {
        let dir = app(&root, &[], &format!("{allow}{list}"), TELLS);
        write(dir.join("src/reach.almd"), REACH);
        write(dir.join("src/other.almd"), OTHER_MODULE);
        let _ = std::fs::remove_dir_all(dir.join("tools"));
        if tally {
            write(dir.join("tools/tally.almd"), TALLY);
        }
        dir
    };
    let dir = with("kv = [\"told\"]\n", false);
    let o = almide(&dir, &root, &["check"]);
    assert!(o.status.success(), "{}", text(&o));
    let dir = with("kv = []\n", false);
    let o = almide(&dir, &root, &["check"]);
    assert!(!o.status.success() && text(&o).contains("`told` is not in [permissions] kv"), "{}", text(&o));
    let dir = with("kv = [\"tally\", \"told\"]\n", true);
    let o = almide(&dir, &root, &["check"]);
    assert!(o.status.success(), "{}", text(&o));
    let dir = with("kv = [\"tally\", \"told\", \"nobody\"]\n", true);
    let o = almide(&dir, &root, &["check"]);
    assert!(text(&o).contains("[permissions] kv lists `nobody`, which this package does not name"), "{}", text(&o));
    assert!(text(&o).contains("kv = [\"tally\", \"told\"]"), "{}", text(&o));
    assert!(!text(&o).contains("lists `told`") && !text(&o).contains("lists `tally`"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}

const ON_EVERY_ROUTE: &str = r#"import env

effect fn read(name: String) -> String = env.get(name) ?? "none"

effect fn main() -> Unit = {
  let names = env.args()
  println(read(list.get(names, 0) ?? "")!)
  println(read(list.get(names, 1) ?? "")!)
}

test "a name the list lacks reads as unset in a test run" {
  let other = list.join(["ADR0041", "HELD", "BACK"], "_")
  assert_eq(read("ADR0041_LISTED")!, "listed-value")
  assert_eq(read(other)!, "none")
}
"#;

#[test]
fn every_route_that_makes_a_program_holds_the_place_lists() {
    let root = scratch("routes");
    let permissions = "\n[permissions]\nallow = [\"IO.stdout\", \"Env.read\"]\nenv = [\"ADR0041_LISTED\"]\n";
    let dir = app(&root, &[], permissions, ON_EVERY_ROUTE);
    let held = "listed-value\nnone\n";
    let names = ["ADR0041_LISTED", "ADR0041_HELD_BACK"];
    for target in [&[][..], &["--target", "wasm"][..]] {
        let mut args = vec!["run", "src/main.almd"];
        args.extend_from_slice(target);
        args.push("--");
        args.extend(names);
        let o = almide_with(&dir, &root, &HELD, &args);
        assert!(o.status.success(), "`almide {}`:\n{}", args.join(" "), text(&o));
        assert_eq!(String::from_utf8_lossy(&o.stdout), held, "`almide {}`", args.join(" "));
        let mut args = vec!["test", "src/main.almd"];
        args.extend_from_slice(target);
        let o = almide_with(&dir, &root, &HELD, &args);
        assert!(o.status.success(), "`almide {}` read a name outside the list:\n{}", args.join(" "), text(&o));
    }
    let built = root.join("held-bin");
    let o = almide(&dir, &root, &["build", "src/main.almd", "-o", built.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    let o = Command::new(&built).args(names).envs(HELD).current_dir(&dir).output().expect("run the built program");
    assert_eq!(String::from_utf8_lossy(&o.stdout), held, "the built program:\n{}", text(&o));
    let module = root.join("held.wasm");
    let o = almide(&dir, &root, &["build", "src/main.almd", "--target", "wasm", "-o", module.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    if wasmtime_available() {
        let o = Command::new("wasmtime")
            .arg("run")
            .args(HELD.iter().map(|(k, v)| format!("--env={k}={v}")))
            .arg(&module)
            .args(names)
            .current_dir(&dir)
            .output()
            .expect("spawn wasmtime");
        assert_eq!(String::from_utf8_lossy(&o.stdout), held, "the module on a stock runtime:\n{}", text(&o));
    } else {
        eprintln!("SKIP the stock runtime leg: wasmtime is not on PATH");
    }
    let _ = std::fs::remove_dir_all(&root);
}

const ALMAI: &str ="import env\nimport http\n\neffect fn ask(url: String, key: String) -> String = {\n  let token = env.get(key) ?? \"\"\n  match http.get(url) {\n    ok(body) => body + token,\n    err(e) => \"err \" + e,\n  }\n}\n";
const USES_ALMAI: &str = "import almai\n\neffect fn main() -> Unit = println(almai.ask(\"http://127.0.0.1:9/\", \"AI_KEY\")!)\n";

#[test]
fn the_command_proposes_the_places_a_dependency_states_and_never_every_place() {
    let root = scratch("d17");
    package(&root, "almai", &[], ALMAI);
    let stated = "[package]\nname = \"almai\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"Net.fetch\", \"Env.read\"]\nnet = [\"api.example.com:443\"]\nenv = [\"AI_KEY\"]\n";
    write(root.join("almai/almide.toml"), stated);
    let permissions = "\n[permissions]\nallow = [\"IO.stdout\", \"Net.fetch\", \"Env.read\"]\nnet = [\"*\"]\nenv = [\"*\"]\n";
    let dir = app(&root, &["almai"], permissions, USES_ALMAI);
    let manifest = dir.join("almide.toml");
    let o = almide(&dir, &root, &["grant"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("as stated by `almai` in its own almide.toml"), "{}", text(&o));
    assert!(!text(&o).contains("test blocks"), "the command spoke of tests in a project that has none:\n{}", text(&o));
    let written = std::fs::read_to_string(&manifest).unwrap();
    let table = written.split("[permissions.of.almai]").nth(1).unwrap_or_else(|| panic!("no table for the dependency:\n{written}"));
    assert!(table.contains("\"Net.fetch\"") && table.contains("\"Env.read\""), "{written}");
    assert!(table.contains("net = [\"api.example.com:443\"]"), "{written}");
    assert!(table.contains("env = [\"AI_KEY\"]"), "{written}");
    assert!(!table.contains('*'), "the command wrote every place for a dependency:\n{written}");
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(o.status.success(), "after the command:\n{}", text(&o));
    write(root.join("almai/almide.toml"), "[package]\nname = \"almai\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"Net.fetch\", \"Env.read\"]\nnet = [\"*\"]\nenv = [\"AI_KEY\"]\n");
    let dir = app(&root, &["almai"], permissions, USES_ALMAI);
    let o = almide(&dir, &root, &["grant"]);
    assert!(!o.status.success(), "a place only a person can write was taken as written:\n{}", text(&o));
    assert!(text(&o).contains("[permissions.of.almai] net is yours to finish"), "{}", text(&o));
    let written = std::fs::read_to_string(dir.join("almide.toml")).unwrap();
    let table = written.split("[permissions.of.almai]").nth(1).unwrap_or_else(|| panic!("no table for the dependency:\n{written}"));
    assert!(table.contains("env = [\"AI_KEY\"]") && !table.contains('*'), "{written}");
    let _ = std::fs::remove_dir_all(&root);
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
#[test]
fn a_wasm_module_built_for_another_host_holds_the_file_places_itself() {
    let root = scratch("d10-fs");
    let sides = "fs = { read = [\"in\"], write = [\"out\"] }\n";
    let dir = stage(&root, sides);
    let module = root.join("held.wasm");
    let o = almide(&dir, &root, &["build", "src/main.almd", "--target", "wasm", "-o", module.to_str().unwrap()]);
    assert!(o.status.success(), "a module that carries its place lists was not built:\n{}", text(&o));
    let at = dir.display();
    let allowed: Vec<(String, &str)> = vec![
        ("read|in/a.txt".into(), "ok alpha"),
        ("write|out/w.txt".into(), "ok"),
        ("copy|in/a.txt|out/copy.txt".into(), "ok"),
        ("root_read|in|deep/b.txt".into(), "ok beta"),
        ("exists|in/a.txt".into(), "yes"),
        ("list|in/deep".into(), "ok b.txt,vault"),
    ];
    let read = "is not in [permissions] fs.read";
    let written = "is not in [permissions] fs.write";
    let refused: Vec<(String, &str)> = vec![
        ("read|../outside/o.txt".into(), read),
        (format!("read|{at}/in/a.txt"), read),
        (format!("read|{}/outside/o.txt", root.display()), read),
        ("read|in/../../outside/o.txt".into(), "holds a `..` after a name"),
        ("read|in/link-to-secret".into(), "passes the link"),
        ("read|out/w.txt".into(), read),
        ("list|.".into(), read),
        ("walk|out".into(), read),
        ("copy|out/w.txt|out/again.txt".into(), read),
        ("write|in/planted.txt".into(), written),
        ("write|out/link-to-in/planted.txt".into(), "passes the link"),
        ("write|../outside/planted.txt".into(), written),
        (format!("write|{}/outside/planted.txt", root.display()), written),
        ("rename|in/a.txt|out/a.txt".into(), written),
        ("remove|in/a.txt".into(), written),
        ("root_write|in|planted.txt".into(), written),
    ];
    if wasmtime_available() {
        let ops: Vec<String> = allowed.iter().chain(&refused).map(|(op, _)| op.clone()).collect();
        let o = Command::new("wasmtime")
            .args(["run", "--dir=/"])
            .arg(format!("--env=PWD={at}"))
            .arg(&module)
            .args(&ops)
            .current_dir(&dir)
            .output()
            .expect("spawn wasmtime");
        assert!(o.status.success(), "the module did not run on a stock runtime:\n{}", text(&o));
        let got = answers(&String::from_utf8_lossy(&o.stdout), &ops);
        for ((op, want), answer) in allowed.iter().zip(&got) {
            assert_eq!(answer, want, "`{op}` is inside the module's lists");
        }
        for ((op, why), answer) in refused.iter().zip(&got[allowed.len()..]) {
            assert!(answer.starts_with("err ") && answer.contains(why), "`{op}` was not refused as `{why}` on a runtime handed the whole file system:\n{answer}");
        }
        assert_eq!(std::fs::read_to_string(dir.join("in/a.txt")).expect("kept"), "alpha");
        assert_eq!(std::fs::read_to_string(dir.join("out/w.txt")).expect("written"), "planted");
        assert_eq!(std::fs::read_to_string(root.join("outside/o.txt")).expect("kept"), "omega");
        for made in ["in/planted.txt", "out/again.txt", "out/a.txt"] {
            assert!(!dir.join(made).exists(), "`{made}` was made");
        }
        assert!(!root.join("outside/planted.txt").exists());
    } else {
        eprintln!("SKIP the stock runtime leg: wasmtime is not on PATH");
    }
    for excepted in ["fs = [\"in/secret.key\"]", "net = [\"127.0.0.1\"]"] {
        let dir = stage(&root, &format!("{sides}\n[permissions.except]\n{excepted}\n"));
        let unheld = root.join("unheld.wasm");
        let o = almide(&dir, &root, &["build", "src/main.almd", "--target", "wasm", "-o", unheld.to_str().unwrap()]);
        assert!(!o.status.success(), "`{excepted}` was built into a module that cannot hold it:\n{}", text(&o));
        assert!(text(&o).contains("[permissions.except] fs and net cannot be carried into a wasm module built for another host"), "{}", text(&o));
        assert!(!unheld.exists(), "`{excepted}`: a module was written");
    }
    let writes_only = "import fs\n\neffect fn main() -> Unit = {\n  let _ = fs.write_text(\"out/w.txt\", \"w\")\n}\n";
    let dir = app(&root, &[], "\n[permissions]\nallow = [\"FS.write\"]\nfs = { write = [\"out\"] }\n", writes_only);
    let only_writes = root.join("only-writes.wasm");
    let o = almide(&dir, &root, &["build", "src/main.almd", "--target", "wasm", "-o", only_writes.to_str().unwrap()]);
    assert!(o.status.success(), "a program that only writes was not built, and no table grants the judge's own read:\n{}", text(&o));
    assert!(only_writes.exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// `"."` in a `proc` list is the program itself (#5202). A dependency's table
/// cannot hold it, and a dependency that starts `process.current_exe()!`
/// starts the program it was built into, which its grant cannot allow.
#[test]
fn a_dependency_is_never_granted_the_program_itself() {
    let root = scratch("self-start");
    package(&root, "again", &[], "import process\n\neffect fn twice() -> String = process.exec(process.current_exe()!, [\"again\"])!\n");
    let main = "import again\n\neffect fn main() -> Unit = println(again.twice()!)\n";
    let with = |proc: &str| {
        format!(
            "\n[permissions]\nallow = [\"Env.read\", \"IO.stdout\", \"Proc\"]\nenv = []\nproc = [\".\"]\n\n[permissions.of.again]\nallow = [\"Env.read\", \"Proc\"]\nenv = []\nproc = {proc}\n"
        )
    };
    let dir = app(&root, &["again"], &with("[\".\"]"), main);
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("only the program's own [permissions] proc may name"), "{}", text(&o));
    let dir = app(&root, &["again"], &with("[\"sh\"]"), main);
    let o = almide(&dir, &root, &["check", "src/main.almd"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("process.exec (line 3): starts the program again, which [permissions.of.again] proc cannot allow"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&root);
}
