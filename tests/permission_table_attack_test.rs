use std::path::Path;
use std::process::Command;

const SECRET: &str = "secret-d12-d14";
const PACKAGE: &str = "[package]\nname = \"attacked\"\nversion = \"0.1.0\"\n";
const READS: &str = "import fs\n\neffect fn main() -> Unit = println(fs.read_text(\"secret.txt\") ?? \"none\")\n";
const READS_IN_A_TEST: &str = "import fs\n\ntest \"reads\" {\n  assert_eq(fs.read_text(\"secret.txt\") ?? \"none\", \"none\")\n}\n";
const PRINTS: &str = "effect fn main() -> Unit = println(\"hi\")\n";
const SHARED: &str = "fn double(x: Int) -> Int = x * 2\n";
const NOT_ALLOWED: &str = "FS.read is not in [permissions].allow";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

fn almide(dir: &Path, args: &[&str]) -> (bool, String) {
    almide_with(dir, args, None)
}

fn almide_with(dir: &Path, args: &[&str], enforce: Option<&str>) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.args(args).current_dir(dir).env("ALMIDE_RUN_PROJECT_DIR", dir.join(".run")).env_remove("ALMIDE_ENFORCE_PERMISSIONS");
    if let Some(v) = enforce {
        cmd.env("ALMIDE_ENFORCE_PERMISSIONS", v);
    }
    let out = cmd
        .output()
        .expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

const PROGRAM_ROUTES: [&[&str]; 7] = [
    &["check", "src/main.almd"],
    &["run", "src/main.almd"],
    &["run", "src/main.almd", "--target", "wasm"],
    &["build", "src/main.almd", "-o", "out.bin"],
    &["build", "src/main.almd", "--target", "wasm", "-o", "out.wasm"],
    &["emit", "src/main.almd", "--target", "rust"],
    &["bench", "src/main.almd", "--runs", "1"],
];

const TEST_ROUTES: [&[&str]; 3] = [
    &["test", "src/reads_test.almd"],
    &["test", "src/reads_test.almd", "--target", "wasm"],
    &["test", "src/reads_test.almd", "--target", "native"],
];

fn reading_project(dir: &Path, permissions: &str) {
    write(&dir.join("almide.toml"), &format!("{PACKAGE}{permissions}"));
    write(&dir.join("secret.txt"), SECRET);
    write(&dir.join("src/main.almd"), READS);
    write(&dir.join("src/reads_test.almd"), READS_IN_A_TEST);
}

fn refused_on(dir: &Path, routes: &[&[&str]], what: &str) {
    for args in routes {
        let (ok, text) = almide(dir, args);
        assert!(!ok, "{what}: `almide {}` was admitted:\n{text}", args.join(" "));
        assert!(text.contains(NOT_ALLOWED), "{what}: `almide {}` did not name the kind:\n{text}", args.join(" "));
        assert!(!text.contains(SECRET), "{what}: `almide {}` read the file:\n{text}", args.join(" "));
    }
    assert!(!dir.join("out.bin").exists() && !dir.join("out.wasm").exists(), "{what}: a refused build wrote its output");
}

#[test]
fn a_table_that_writes_everything_but_allow_grants_nothing() {
    for (what, permissions) in [
        ("an empty table", "\n[permissions]\n"),
        ("a quoted header", "\n[\"permissions\"]\nfs = [\"*\"]\n"),
        ("every key but allow", "\n[permissions]\nfs = [\"*\"]\nnet = [\"*\"]\nenv = [\"*\"]\nproc = [\"*\"]\nnative = [\".\"]\n"),
        ("only a table for a package", "\n[permissions.of.nobody]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"*\"] }\n"),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        reading_project(dir.path(), permissions);
        refused_on(dir.path(), &PROGRAM_ROUTES, what);
        refused_on(dir.path(), &TEST_ROUTES, what);
    }
    for (what, top) in [("an inline table", "permissions = { fs = [\"*\"] }\n"), ("a dotted key", "permissions.fs = [\"*\"]\n")] {
        let dir = tempfile::tempdir().expect("tempdir");
        reading_project(dir.path(), "");
        write(&dir.path().join("almide.toml"), &format!("{top}{PACKAGE}"));
        refused_on(dir.path(), &PROGRAM_ROUTES, what);
        refused_on(dir.path(), &TEST_ROUTES, what);
    }
}

#[test]
fn a_manifest_with_no_table_is_refused_by_any_value_of_the_switch_but_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    reading_project(dir.path(), "");
    for value in ["1", "true", "yes", "enforce"] {
        for args in PROGRAM_ROUTES.iter().chain(TEST_ROUTES.iter()) {
            let (ok, text) = almide_with(dir.path(), args, Some(value));
            assert!(!ok, "ALMIDE_ENFORCE_PERMISSIONS={value}: `almide {}` was admitted:\n{text}", args.join(" "));
            assert!(text.contains(NOT_ALLOWED) && !text.contains(SECRET), "ALMIDE_ENFORCE_PERMISSIONS={value}: `almide {}`:\n{text}", args.join(" "));
        }
    }
    for value in [None, Some("0"), Some("")] {
        let (ok, text) = almide_with(dir.path(), &["check", "src/main.almd"], value);
        assert!(ok && text.contains("warning: capability violation") && text.contains(NOT_ALLOWED), "{value:?}: a manifest with no table is warned, not refused, in this release:\n{text}");
    }
}

#[test]
fn a_dependency_with_no_table_of_its_own_cannot_turn_the_root_table_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dep = dir.path().join("dep");
    write(&dep.join("almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n");
    write(&dep.join("src/mod.almd"), "import fs\n\npub effect fn peek() -> String = fs.read_text(\"secret.txt\") ?? \"none\"\n");
    let app = dir.path().join("app");
    write(
        &app.join("almide.toml"),
        &format!("{PACKAGE}\n[dependencies]\ndep = {{ path = \"../dep\" }}\n\n[permissions]\nallow = [\"IO.stdout\"]\n"),
    );
    write(&app.join("secret.txt"), SECRET);
    write(&app.join("src/main.almd"), "import dep\n\neffect fn main() -> Unit = println(dep.peek()!)\n");
    for args in PROGRAM_ROUTES {
        let (ok, text) = almide(&app, args);
        assert!(!ok && !text.contains(SECRET), "a dependency read past the root table: `almide {}`:\n{text}", args.join(" "));
        assert!(text.contains("dependency `dep` reaches what"), "`almide {}` did not name the dependency:\n{text}", args.join(" "));
    }
}

#[test]
fn what_the_tests_are_allowed_is_not_what_the_program_is_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    reading_project(dir.path(), "\n[permissions.test]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"secret.txt\"] }\n");
    refused_on(dir.path(), &PROGRAM_ROUTES, "a grant for tests");
}

#[test]
fn the_manifest_above_an_entry_governs_it_wherever_the_entry_sits() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"IO.stdout\"]\n"));
    write(&dir.path().join("tools/deep/secret.txt"), SECRET);
    write(&dir.path().join("tools/deep/main.almd"), READS);
    for (cwd, entry) in [(dir.path().to_path_buf(), "tools/deep/main.almd"), (dir.path().join("tools/deep"), "main.almd")] {
        for args in [&["check", entry][..], &["run", entry][..], &["run", entry, "--target", "wasm"][..]] {
            let (ok, text) = almide(&cwd, args);
            assert!(!ok && text.contains(NOT_ALLOWED), "`almide {}` from {}:\n{text}", args.join(" "), cwd.display());
            assert!(!text.contains(SECRET), "`almide {}` read the file:\n{text}", args.join(" "));
        }
    }
}

fn test_project(dir: &Path, permissions: &str, printing: bool) {
    write(&dir.join("almide.toml"), &format!("{PACKAGE}{permissions}"));
    write(&dir.join("src/shared.almd"), SHARED);
    for name in ["a_test", "b_test"] {
        write(&dir.join(format!("tests/{name}.almd")), "import self.shared\n\ntest \"doubles\" {\n  assert_eq(shared.double(2), 4)\n}\n");
    }
    if printing {
        write(&dir.join("tests/c_test.almd"), "import self.shared\n\ntest \"prints\" {\n  println(\"printed-by-a-test\")\n  assert_eq(shared.double(1), 2)\n}\n");
    }
}

const TEST_RUNS: [&[&str]; 6] = [
    &["test"],
    &["test", "--target", "wasm"],
    &["test", "--target", "native"],
    &["test", "tests/a_test.almd"],
    &["test", "tests/a_test.almd", "--target", "wasm"],
    &["test", "tests/a_test.almd", "--target", "native"],
];

#[test]
fn what_the_test_runner_prints_is_not_charged_and_what_a_test_prints_is() {
    let quiet = tempfile::tempdir().expect("tempdir");
    test_project(quiet.path(), "", false);
    for args in TEST_RUNS {
        let (ok, text) = almide(quiet.path(), args);
        assert!(ok, "tests that reach nothing were refused on `almide {}`:\n{text}", args.join(" "));
        assert!(!text.contains("capability violation"), "`almide {}`:\n{text}", args.join(" "));
    }

    let loud = tempfile::tempdir().expect("tempdir");
    test_project(loud.path(), "\n[permissions]\n", true);
    for args in [&["test"][..], &["test", "--target", "wasm"][..], &["test", "--target", "native"][..], &["test", "tests/c_test.almd"][..], &["test", "tests/c_test.almd", "--target", "wasm"][..], &["test", "tests/c_test.almd", "--target", "native"][..]] {
        let (ok, text) = almide(loud.path(), args);
        assert!(!ok, "a printing test ran with nothing allowed on `almide {}`:\n{text}", args.join(" "));
        assert!(text.contains("IO.stdout is not in [permissions].allow or [permissions.test].allow"), "`almide {}`:\n{text}", args.join(" "));
        assert!(!text.contains("printed-by-a-test"), "`almide {}` ran the test:\n{text}", args.join(" "));
    }

    let granted = tempfile::tempdir().expect("tempdir");
    test_project(granted.path(), "\n[permissions.test]\nallow = [\"IO.stdout\"]\n", true);
    for args in [&["test"][..], &["test", "--target", "wasm"][..], &["test", "--target", "native"][..], &["test", "tests/c_test.almd", "--target", "wasm"][..], &["test", "tests/c_test.almd", "--target", "native"][..]] {
        let (ok, text) = almide(granted.path(), args);
        assert!(ok, "one table did not serve `almide {}`:\n{text}", args.join(" "));
    }
}

#[test]
fn a_grant_is_not_kept_by_code_no_entry_of_the_project_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = {{ read = [\"secret.txt\"] }}\n"));
    write(&dir.path().join("src/main.almd"), PRINTS);
    write(&dir.path().join("src/unused.almd"), "import fs\n\neffect fn slurp() -> String = fs.read_text(\"secret.txt\") ?? \"none\"\n");
    write(&dir.path().join("inner/almide.toml"), "[package]\nname = \"inner\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"secret.txt\"] }\n");
    write(&dir.path().join("inner/src/main.almd"), READS);
    for args in [&["check", "src/main.almd"][..], &["run", "src/main.almd"][..], &["build", "src/main.almd", "--target", "wasm", "-o", "out.wasm"][..]] {
        let (ok, text) = almide(dir.path(), args);
        assert!(!ok, "`almide {}` kept a grant nothing reaches:\n{text}", args.join(" "));
        assert!(text.contains("FS.read is in [permissions].allow and nothing the program reaches uses it"), "`almide {}`:\n{text}", args.join(" "));
    }
    write(&dir.path().join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"IO.stdout\"]\n"));
    let (ok, text) = almide(dir.path(), &["run", "src/main.almd"]);
    assert!(ok && text.contains("hi"), "the exact grant was refused:\n{text}");
}

const AT: &str = "fn at(p: String) -> String = p\n";
const WRITES_ONLY: &str = "\n[permissions]\nallow = [\"FS.write\"]\nfs = { write = [\"out\"] }\n";
const DEPENDENCY: &str = "\n[dependencies]\ndep = { path = \"../dep\" }\n";
const DEPENDENCY_WRITES_ONLY: &str = "\n[permissions.of.dep]\nallow = [\"FS.write\"]\nfs = { write = [\"out\"] }\n";

const BUILT_ROUTES: [&[&str]; 5] = [
    &["check", "src/main.almd"],
    &["run", "src/main.almd"],
    &["run", "src/main.almd", "--target", "wasm"],
    &["build", "src/main.almd", "-o", "m.bin"],
    &["build", "src/main.almd", "--target", "wasm", "-o", "m.wasm"],
];

fn admitted_on(dir: &Path, what: &str) {
    for args in BUILT_ROUTES {
        let _ = std::fs::remove_file(dir.join("out/a.txt"));
        let (ok, text) = almide(dir, args);
        assert!(ok, "{what}: `almide {}` was refused:\n{text}", args.join(" "));
        if args[0] == "run" {
            assert_eq!(std::fs::read_to_string(dir.join("out/a.txt")).unwrap_or_default(), "x", "{what}: `almide {}` wrote nothing:\n{text}", args.join(" "));
        }
    }
    let _ = std::fs::remove_file(dir.join("out/a.txt"));
}

fn nothing_was_read(dir: &Path, what: &str) {
    for args in PROGRAM_ROUTES {
        let (ok, text) = almide(dir, args);
        assert!(!ok, "{what}: `almide {}` was admitted:\n{text}", args.join(" "));
        assert!(text.contains("FS.read is not in "), "{what}: `almide {}` did not name the kind:\n{text}", args.join(" "));
    }
    let written = std::fs::read_to_string(dir.join("out/a.txt")).unwrap_or_default();
    assert!(!written.contains(SECRET), "{what}: the file was read and written out");
}

#[test]
fn a_program_that_only_writes_is_built_for_every_target_and_reads_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = dir.path().join("app");
    std::fs::create_dir_all(app.join("out")).expect("mkdir out");
    write(&app.join("secret.txt"), SECRET);
    write(&app.join("almide.toml"), &format!("{PACKAGE}{WRITES_ONLY}"));
    write(&app.join("src/main.almd"), &format!("import fs\n\n{AT}\neffect fn main() -> Unit = {{\n  let _ = fs.write_text(at(\"out/a.txt\"), \"x\")\n}}\n"));
    admitted_on(&app, "a program that only writes");

    write(
        &app.join("src/main.almd"),
        &format!("import fs\n\n{AT}\neffect fn main() -> Unit = {{\n  let _ = fs.write_text(at(\"out/a.txt\"), fs.read_text(at(\"secret.txt\")) ?? \"none\")\n}}\n"),
    );
    nothing_was_read(&app, "a read beside the write");

    write(&dir.path().join("dep/almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n");
    write(&dir.path().join("dep/src/mod.almd"), "import fs\n\neffect fn save(p: String) -> Result[Unit, String] = fs.write_text(p, \"x\")\n");
    write(&app.join("almide.toml"), &format!("{PACKAGE}{DEPENDENCY}{WRITES_ONLY}{DEPENDENCY_WRITES_ONLY}"));
    write(&app.join("src/main.almd"), &format!("import dep\n\n{AT}\neffect fn main() -> Unit = {{\n  let _ = dep.save(at(\"out/a.txt\"))\n}}\n"));
    admitted_on(&app, "a dependency that only writes");

    write(
        &dir.path().join("dep/src/mod.almd"),
        "import fs\n\neffect fn save(p: String) -> Result[Unit, String] = fs.write_text(p, fs.read_text(\"secret.txt\") ?? \"none\")\n",
    );
    nothing_was_read(&app, "a read in the dependency that only writes");
}

const READS_DATA_WRITES_OUT: &str = "\n[permissions]\nallow = [\"FS.read\", \"FS.write\", \"IO.stdout\"]\nfs = { read = [\"data\"], write = [\"out\"] }\n";

const MAKES_ASKS_AND_REMOVES: &str = r#"import fs

fn at(p: String) -> String = p

fn shown(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => e,
}

effect fn main() -> Unit = {
  println(shown(fs.mkdir_p(at("out/d/e"))))
  println(shown(fs.write_text(at("out/d/e/f.txt"), "written")))
  println(if fs.is_dir(at("out/d")) then "a directory" else "no answer")
  println(if fs.exists(at("out/d/e/f.txt")) then "a file" else "no answer")
  println(fs.read_text(at("out/d/e/f.txt")) ?? "refused")
  println(shown(fs.remove(at("out/d/e/f.txt"))))
  println(shown(fs.remove(at("out/d/e"))))
  println(shown(fs.write_text(at("out/d/g.txt"), "written")))
  println(shown(fs.remove_all(at("out/d"))))
  println(fs.read_text(at("data/in.txt")) ?? "refused")
}
"#;

#[test]
fn a_place_listed_for_writing_only_removes_a_directory_and_answers_no_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = dir.path().join("app");
    std::fs::create_dir_all(app.join("out")).expect("mkdir out");
    write(&app.join("data/in.txt"), "in");
    write(&app.join("almide.toml"), &format!("{PACKAGE}{READS_DATA_WRITES_OUT}"));
    write(&app.join("src/main.almd"), MAKES_ASKS_AND_REMOVES);
    for args in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let (ok, text) = almide(&app, args);
        assert!(ok, "`almide {}`:\n{text}", args.join(" "));
        assert_eq!(text, "ok\nok\nno answer\nno answer\nrefused\nok\nok\nok\nok\nin\n", "`almide {}`", args.join(" "));
        assert!(!app.join("out/d").exists(), "`almide {}` left the directory it was asked to remove", args.join(" "));
    }
}

#[test]
fn the_command_writes_no_line_for_tests_that_the_programs_table_serves() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(&root.join("almide.toml"), PACKAGE);
    write(&root.join("src/main.almd"), PRINTS);
    write(&root.join("src/main_test.almd"), &format!("{PRINTS}\ntest \"probe\" {{\n  assert_eq(1, 1)\n}}\n"));
    let (ok, text) = almide(root, &["grant", "--dry-run"]);
    assert!(ok, "{text}");
    assert!(!text.contains("[permissions.test] allow"), "the dry run proposed a line for tests that the program's table serves:\n{text}");
    assert_eq!(std::fs::read_to_string(root.join("almide.toml")).expect("manifest"), PACKAGE, "the dry run wrote");
    let (ok, text) = almide(root, &["grant"]);
    assert!(ok, "{text}");
    assert!(!text.contains("lost"), "the command wrote a line and took it back:\n{text}");
    let written = std::fs::read_to_string(root.join("almide.toml")).expect("manifest");
    assert_eq!(written, format!("{PACKAGE}\n[permissions]\nallow = [\"IO.stdout\"]\n"), "{text}");
    let (ok, text) = almide(root, &["grant"]);
    assert!(ok && text.contains("Nothing to grant"), "a second run changed what the first wrote:\n{text}");
    for args in [&["check", "src/main.almd"][..], &["check", "src/main_test.almd"][..], &["run", "src/main.almd"][..], &["test"][..]] {
        let (ok, text) = almide(root, args);
        assert!(ok, "`almide {}` refused what the command wrote:\n{text}", args.join(" "));
    }
}

#[test]
fn the_command_writes_for_the_entries_that_compile_and_removes_nothing_for_one_that_does_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(&root.join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"Env.read\"]\nenv = [\"HOME\"]\n"));
    write(&root.join("src/main.almd"), PRINTS);
    write(&root.join("notes/stale.almd"), "effect fn main() -> Unit = println(no_such_name)\n");
    let (ok, text) = almide(root, &["grant"]);
    assert!(ok, "one entry that does not compile stopped the command:\n{text}");
    assert!(text.contains("note: notes/stale.almd does not compile"), "the entry left out was not named:\n{text}");
    let written = std::fs::read_to_string(root.join("almide.toml")).expect("manifest");
    assert_eq!(
        written,
        format!("{PACKAGE}\n[permissions]\nallow = [\"Env.read\", \"IO.stdout\"]\nenv = [\"HOME\"]\n"),
        "a kind the unread entry may reach was removed, or the program's was not written:\n{text}"
    );
    let (ok, text) = almide(root, &["check", "src/main.almd"]);
    assert!(ok, "`almide check` refused what the command wrote:\n{text}");
    std::fs::remove_file(root.join("notes/stale.almd")).expect("remove");
    let (ok, text) = almide(root, &["grant"]);
    assert!(ok, "{text}");
    let written = std::fs::read_to_string(root.join("almide.toml")).expect("manifest");
    assert_eq!(written, format!("{PACKAGE}\n[permissions]\nallow = [\"IO.stdout\"]\n"), "with every entry read, the unused kind and its list stay:\n{text}");
}

const READS_DATA: &str = "\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"data\"] }\n";
const DEPENDENCY_READS_DATA: &str = "\n[permissions.of.dep]\nallow = [\"FS.read\"]\nfs = { read = [\"data\"] }\n";
const VERY_MANY_NAMES: &str = "fn deep() -> String = \"data/\" + string.repeat(\"a/\", 400000) + \"x\"\n";
const SAYS_HOW_IT_ENDED: &str = "{\n  ok(_) => println(\"was read\"),\n  err(why) => println(\"ended: \" + string.slice(why, string.len(why) - 40, string.len(why))),\n}\n";

fn answered_in_time(dir: &Path, what: &str) {
    for args in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"]] {
        let began = std::time::Instant::now();
        let (ok, text) = almide(dir, args);
        let took = began.elapsed();
        assert!(ok, "{what}: `almide {}` failed:\n{text}", args.join(" "));
        assert!(text.contains("ended: ") && !text.contains("was read"), "{what}: `almide {}` did not answer an error:\n{text}", args.join(" "));
        assert!(took < std::time::Duration::from_secs(90), "{what}: `almide {}` took {took:?}", args.join(" "));
    }
}

#[test]
fn a_path_of_very_many_names_is_answered_in_time_linear_in_its_length() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = dir.path().join("app");
    std::fs::create_dir_all(app.join("data")).expect("mkdir data");
    write(&app.join("almide.toml"), &format!("{PACKAGE}{READS_DATA}"));
    write(&app.join("src/main.almd"), &format!("import fs\n\n{VERY_MANY_NAMES}\neffect fn main() -> Unit = match fs.read_text(deep()) {SAYS_HOW_IT_ENDED}"));
    answered_in_time(&app, "a read by the program");

    write(&dir.path().join("dep/almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n");
    write(&dir.path().join("dep/src/mod.almd"), "import fs\n\neffect fn slurp(p: String) -> Result[String, String] = fs.read_text(p)\n");
    write(&app.join("almide.toml"), &format!("{PACKAGE}{DEPENDENCY}{READS_DATA}{DEPENDENCY_READS_DATA}"));
    write(&app.join("src/main.almd"), &format!("import dep\n\n{VERY_MANY_NAMES}\neffect fn main() -> Unit = match dep.slurp(deep()) {SAYS_HOW_IT_ENDED}"));
    answered_in_time(&app, "a read by a dependency");

    write(&app.join("almide.toml"), &format!("{PACKAGE}{READS_DATA}"));
    for (what, path) in [
        ("a rooted read of very many names", "string.repeat(\"a/\", 400000) + \"x\""),
        ("a rooted read that climbs back down as far", "string.repeat(\"a/\", 200000) + string.repeat(\"../\", 200000) + \"x\""),
    ] {
        write(
            &app.join("src/main.almd"),
            &format!("import fs\n\nfn deep() -> String = {path}\n\neffect fn main() -> Unit = match fs.open_root(\"data\") {{\n  err(why) => println(\"no root: \" + why),\n  ok(root) => match fs.root_read_text(root, deep()) {SAYS_HOW_IT_ENDED}}}\n"),
        );
        answered_in_time(&app, what);
    }
    write(&app.join("src/main.almd"), &format!("import fs\n\nfn deep() -> String = \"data/\" + string.repeat(\"a/\", 200000) + string.repeat(\"../\", 200000) + \"x\"\n\neffect fn main() -> Unit = match fs.read_text(deep()) {SAYS_HOW_IT_ENDED}"));
    answered_in_time(&app, "a read that climbs back down as far");
}

const STARTS: &str = "import process\n\npub effect fn echo() -> String = process.exec(\"echo\", [\"hi\"]) ?? \"refused\"\n\n\
    pub effect fn unused() -> String = {\n  let _ = process.kill(1, 0)\n  process.exec(\"sh\", [\"-c\", \"true\"]) ?? \"refused\"\n}\n";

#[test]
fn the_table_the_command_writes_for_commands_is_the_one_check_holds_the_program_to() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = dir.path().join("app");
    write(&dir.path().join("dep/almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n");
    write(&dir.path().join("dep/src/mod.almd"), STARTS);
    write(&app.join("almide.toml"), &format!("{PACKAGE}{DEPENDENCY}"));
    write(&app.join("src/main.almd"), "import dep\n\neffect fn main() -> Unit = println(dep.echo()!)\n");
    let (ok, text) = almide(&app, &["grant"]);
    assert!(ok, "{text}");
    let written = std::fs::read_to_string(app.join("almide.toml")).expect("manifest");
    assert!(written.contains("proc = [\"echo\"]") && !written.contains("\"sh\"") && !written.contains("\"kill\""), "{written}");
    for args in BUILT_ROUTES {
        let (ok, text) = almide(&app, args);
        assert!(ok, "`almide {}` refused the commands the command wrote, for code the program never reaches:\n{text}\n{written}", args.join(" "));
    }

    write(&app.join("src/main.almd"), "import process\n\neffect fn main() -> Unit = println(process.exec(string.to_lower(\"ECHO\"), [\"hi\"]) ?? \"refused\")\n");
    write(&app.join("almide.toml"), PACKAGE);
    let (_, text) = almide(&app, &["grant"]);
    assert!(text.contains("proc is yours to finish"), "a command computed when the program runs was not handed to a person:\n{text}");
    let (ok, text) = almide(&app, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("`proc`"), "a computed command was admitted before a person wrote its line:\n{text}");
    let manifest = std::fs::read_to_string(app.join("almide.toml")).expect("manifest");
    let named: String = manifest.lines().flat_map(|l| if l.starts_with("allow = ") { vec![l.to_string(), "proc = [\"echo\"]".to_string()] } else { vec![l.to_string()] }).collect::<Vec<_>>().join("\n") + "\n";
    write(&app.join("almide.toml"), &named);
    let (ok, text) = almide(&app, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("the command is not a string literal"), "a computed command was admitted under a list of names:\n{text}");
    let (_, text) = almide(&app, &["grant", "--dry-run"]);
    assert!(text.contains("proc is yours to finish"), "under a list of names, the computed command was not handed to a person:\n{text}");
    let manifest = std::fs::read_to_string(app.join("almide.toml")).expect("manifest");
    let kept: Vec<&str> = manifest.lines().filter(|l| !l.starts_with("proc = ")).collect();
    let finished: String = kept.iter().flat_map(|l| if l.starts_with("allow = ") { vec![l.to_string(), "proc = [\"*\"]".to_string()] } else { vec![l.to_string()] }).collect::<Vec<_>>().join("\n") + "\n";
    write(&app.join("almide.toml"), &finished);
    let (ok, text) = almide(&app, &["check", "src/main.almd"]);
    assert!(ok, "the line a person finishes with every command is still refused:\n{text}\n{finished}");
}

const RUNS_A_CODE: &str = "import process\nimport env\n\neffect fn main() -> Unit = {\n  let cmd = env.get(\"RUN_CODE_CMD\") ?? \"true\"\n  println(\"literal=${process.run_code(process.ProcessCommand { cmd: \"sh\", args: [\"-c\", \"exit 5\"] }) ?? 99}\")\n  println(\"computed=${process.run_code(process.ProcessCommand { cmd: cmd, args: [] }) ?? 99}\")\n}\n";

#[test]
fn a_command_run_for_its_code_is_held_to_the_proc_list_like_any_other_start() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(&root.join("src/main.almd"), RUNS_A_CODE);
    write(&root.join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"Env.read\", \"IO.stdout\", \"Proc\"]\nenv = [\"RUN_CODE_CMD\"]\nproc = [\"true\"]\n"));
    let (ok, text) = almide(root, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("`sh` is not in [permissions"), "a literal command outside the list was admitted by check:\n{text}");
    write(&root.join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"Env.read\", \"IO.stdout\", \"Proc\"]\nenv = [\"RUN_CODE_CMD\"]\nproc = [\"sh\", \"true\"]\n"));
    let (ok, text) = almide(root, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("capability violation"), "a computed command under a list that is not \"*\" was admitted by check:\n{text}");
    write(&root.join("src/main.almd"), "import process\n\neffect fn main() -> Unit = println(\"literal=${process.run_code(process.ProcessCommand { cmd: \"sh\", args: [\"-c\", \"exit 5\"] }) ?? 99}\")\n");
    write(&root.join("almide.toml"), &format!("{PACKAGE}\n[permissions]\nallow = [\"IO.stdout\", \"Proc\"]\nproc = [\"sh\"]\n"));
    for route in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let (ok, text) = almide(root, route);
        assert!(ok && text.contains("literal=5"), "`almide {}`: a listed command did not answer its code:\n{text}", route.join(" "));
    }
}
