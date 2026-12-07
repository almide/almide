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

fn almide(dir: &Path, root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir)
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
    let root = scratch("d11");
    package(&root, "clock", &[], CLOCK);
    let dir = app(&root, &["clock"], "", USES_CLOCK);
    refused_everywhere(&dir, &root, "Time is not in [permissions.of.clock].allow");
    let dir = app(&root, &["clock"], "\n[permissions.of.clock]\nallow = [\"Time\"]\n", USES_CLOCK);
    runs_on_both_targets(&dir, &root, "42\n");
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
        "import clock\n\neffect fn main() -> Unit = {\n  let f = clock.stamp\n  println(int.to_string(clock.twice(21)))\n}\n",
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
    package(&root, "maker", &[], "fn make() -> () -> Int = () => datetime.now()\n\ntype Tool = { run: () -> Int }\n\nfn tool() -> Tool = Tool { run: () => datetime.now() }\n\nfn tools() -> List[() -> Int] = [() => datetime.now()]\n");
    let forms = [
        "import maker\n\neffect fn main() -> Unit = {\n  let f = maker.make()\n  println(int.to_string(f() * 0))\n}\n",
        "import maker\n\neffect fn main() -> Unit = {\n  let t = maker.tool()\n  println(int.to_string((t.run)() * 0))\n}\n",
        "import maker\n\neffect fn main() -> Unit = {\n  for f in maker.tools() {\n    println(int.to_string(f() * 0))\n  }\n}\n",
    ];
    for (k, main) in forms.iter().enumerate() {
        let dir = app(&root, &["maker"], "\n[permissions]\nallow = [\"IO.stdout\", \"Time\"]\n", main);
        for args in [&["check", "src/main.almd"][..], &["build", "src/main.almd", "-o", "out.bin"][..]] {
            let o = almide(&dir, &root, args);
            assert!(!o.status.success(), "form {k}: `almide {}` ran a dependency's closure with no grant:\n{}", args.join(" "), text(&o));
            assert!(text(&o).contains("Time is not in [permissions.of.maker].allow"), "form {k}:\n{}", text(&o));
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
    assert!(written.contains("allow = [\"IO\", \"Time\"]"), "{written}");
    assert!(written.contains("[permissions.of.clock]\nallow = [\"Time\"]"), "{written}");
    assert!(written.contains("[permissions.of.mid]\nnative = [\"../nat\"]"), "{written}");
    assert!(written.contains("[permissions.test]\nallow = [\"Env.read\"]"), "{written}");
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
