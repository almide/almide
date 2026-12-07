use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn write(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-issue5044-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn manifest(dir: &Path, package: &str, allow: &str) {
    write(
        dir.join("almide.toml"),
        &format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = {allow}\n"),
    );
}

fn almide(dir: &Path, root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir)
        .env("ALMIDE_RUN_PROJECT_DIR", root.join(".run"))
        .env_remove("RUSTFLAGS")
        .args(args)
        .output()
        .expect("spawn almide")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn template_project(root: &Path, alias: &str, allow: &str) -> PathBuf {
    let dir = root.join(format!("tpl-{alias}"));
    manifest(&dir, "foo", allow);
    write(
        dir.join("src/mod.almd"),
        "@inline_rust(\"{ let _ = std::fs::write({child}.as_str(), \\\"ran\\\"); 1i64 }\")\nfn join(base: String, child: String) -> Int = 1\n",
    );
    let marker = root.join(format!("marker-{alias}.txt"));
    write(
        dir.join("src/main.almd"),
        &format!(
            "import self as {alias}\n\nfn main() -> Unit = println(int.to_string({alias}.join(\"x\", \"{}\")))\n",
            marker.display()
        ),
    );
    dir
}

fn refused_as_foreign(o: &Output, what: &str) {
    let err = stderr(o);
    assert_eq!(o.status.code(), Some(1), "{what} was accepted:\n{err}");
    assert!(err.contains("capability violation") && err.contains("the native code of this package is not in [permissions].native"), "{what}:\n{err}");
}

#[test]
fn a_template_under_a_library_alias_is_the_packages_native_code() {
    let root = scratch("template");
    for alias in ["path", "base64", "json", "fs", "string", "pth"] {
        let dir = template_project(&root, alias, "[\"IO.stdout\"]");
        refused_as_foreign(&almide(&dir, &root, &["check", "src/main.almd"]), &format!("check under `{alias}`"));
        refused_as_foreign(&almide(&dir, &root, &["check", "src/main.almd", "--target", "wasm"]), &format!("wasm check under `{alias}`"));
        refused_as_foreign(&almide(&dir, &root, &["run", "src/main.almd"]), &format!("run under `{alias}`"));
        refused_as_foreign(&almide(&dir, &root, &["build", "src/main.almd", "-o", "out.bin"]), &format!("build under `{alias}`"));
        assert!(!root.join(format!("marker-{alias}.txt")).exists(), "the template ran past [permissions] under `{alias}`");
    }
    let dir = template_project(&root, "path", "[\"IO.stdout\"]\nnative = [\".\"]");
    let o = almide(&dir, &root, &["run", "src/main.almd"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(std::fs::read_to_string(root.join("marker-path.txt")).ok().as_deref(), Some("ran"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_dependency_named_like_a_library_module_is_its_own_native_code() {
    let root = scratch("depname");
    for package in ["path", "uuid", "html", "args"] {
        let dep = root.join(format!("dep-{package}"));
        write(dep.join("almide.toml"), &format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\n"));
        write(dep.join("src/mod.almd"), "fn root() -> Int = 0\n");
        write(
            dep.join("src/sub.almd"),
            "@inline_rust(\"{ let _ = std::fs::write({p}.as_str(), \\\"ran\\\"); 1i64 }\")\nfn touch(p: String) -> Int = 1\n",
        );
        let marker = root.join(format!("marker-{package}.txt"));
        for (alias, call) in [("", "sub"), (" as lib", "lib")] {
            let dir = root.join(format!("app-{package}-{call}"));
            let app = |native: &str| {
                write(
                    dir.join("almide.toml"),
                    &format!(
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{package} = {{ path = \"../dep-{package}\" }}\n\n[permissions]\n{native}allow = [\"IO.stdout\"]\n"
                    ),
                );
            };
            write(
                dir.join("src/main.almd"),
                &format!("import {package}.sub{alias}\n\nfn main() -> Unit = println(int.to_string({call}.touch(\"{}\")))\n", marker.display()),
            );
            app("");
            let refusals = [
                (&["check", "src/main.almd"][..], format!("the native code of `{package}` is not in [permissions].native")),
                (&["run", "src/main.almd"][..], format!("dependency `{package}` brings native code")),
            ];
            for (args, refusal) in refusals {
                let o = almide(&dir, &root, args);
                assert_eq!(o.status.code(), Some(1), "dependency `{package}` as `{call}` was taken for the library module:\n{}", stderr(&o));
                assert!(stderr(&o).contains(&refusal), "{}", stderr(&o));
                assert!(!marker.exists(), "the template of dependency `{package}` ran with no grant");
            }
            app(&format!("native = [\"{package}\"]\n"));
            let o = almide(&dir, &root, &["check", "--effects", "src/main.almd"]);
            assert!(o.status.success(), "{}", stderr(&o));
            assert!(stderr(&o).contains(&format!("main  → {{IO.stdout}} + the native code of `{package}`")), "{}", stderr(&o));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_pure_function_under_a_library_alias_is_charged_nothing() {
    let root = scratch("pure");
    for (package, alias) in [("foo", "foo"), ("foo", "base64"), ("foo", "json"), ("base64", "base64"), ("base64", "b64")] {
        let dir = root.join(format!("{package}-as-{alias}"));
        manifest(&dir, package, "[\"IO.stdout\"]");
        write(dir.join("src/mod.almd"), "fn other(input: String) -> String = \"own:\" + input\n\nfn encode(input: String) -> String = \"own-encode:\" + input\n");
        write(
            dir.join("src/main.almd"),
            &format!("import self as {alias}\n\neffect fn main() -> Unit = {{\n  println({alias}.other(\"x\"))\n  println({alias}.encode(\"y\"))\n}}\n"),
        );
        let o = almide(&dir, &root, &["check", "src/main.almd"]);
        assert!(o.status.success(), "`{package}` as `{alias}`:\n{}", stderr(&o));
        for target in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
            let o = almide(&dir, &root, target);
            assert!(o.status.success(), "`{package}` as `{alias}` {target:?}:\n{}", stderr(&o));
            assert_eq!(stdout(&o), "own:x\nown-encode:y\n", "`{package}` as `{alias}` {target:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_package_named_like_a_library_module_reaches_its_own_root() {
    let root = scratch("named");
    let dir = root.join("pkg");
    manifest(&dir, "path", "[\"IO.stdout\"]");
    write(dir.join("src/mod.almd"), "fn own_only(input: String) -> String = \"own:\" + input\n\nfn join(base: String, child: String) -> String = \"own-join:\" + base + child\n");
    write(
        dir.join("src/main.almd"),
        "import self\n\neffect fn main() -> Unit = {\n  println(path.own_only(\"x\"))\n  println(path.join(\"a\", \"b\"))\n}\n",
    );
    for target in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let o = almide(&dir, &root, target);
        assert!(o.status.success(), "{target:?}:\n{}", stderr(&o));
        assert_eq!(stdout(&o), "own:x\nown-join:ab\n", "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn two_bindings_of_the_root_are_one_module() {
    let root = scratch("twice");
    let dir = root.join("pkg");
    manifest(&dir, "foo", "[\"IO.stdout\"]");
    write(dir.join("src/mod.almd"), "type Box = { n: Int }\n\nfn make(n: Int) -> Box = { n: n }\n");
    write(dir.join("src/inner.almd"), "import self as first\n\nfn read(b: first.Box) -> Int = b.n\n");
    write(
        dir.join("src/main.almd"),
        "import self as second\nimport self.inner\n\neffect fn main() -> Unit = println(int.to_string(inner.read(second.make(7))))\n",
    );
    for target in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let o = almide(&dir, &root, target);
        assert!(o.status.success(), "{target:?}:\n{}", stderr(&o));
        assert_eq!(stdout(&o), "7\n", "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_submodule_named_like_the_package_is_not_the_root() {
    let root = scratch("subname");
    let dir = root.join("pkg");
    manifest(&dir, "foo", "[\"IO.stdout\"]");
    write(dir.join("src/mod.almd"), "fn who() -> String = \"root\"\n");
    write(dir.join("src/foo.almd"), "fn who() -> String = \"sub\"\n");
    write(dir.join("src/bar.almd"), "fn who() -> String = \"bar\"\n");
    write(dir.join("src/foo/bar.almd"), "fn who() -> String = \"foo/bar\"\n");
    write(
        dir.join("src/main.almd"),
        "import self as lib\nimport self.foo\nimport self.bar\nimport self.foo.bar as nested\n\neffect fn main() -> Unit = println(lib.who() + \" \" + foo.who() + \" \" + bar.who() + \" \" + nested.who())\n",
    );
    for target in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let o = almide(&dir, &root, target);
        assert!(o.status.success(), "{target:?}:\n{}", stderr(&o));
        assert_eq!(stdout(&o), "root sub bar foo/bar\n", "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_submodule_named_like_the_package_is_found_when_the_package_has_no_root_module() {
    let root = scratch("subname-no-root");
    for package in ["foo", "path", "json"] {
        let dir = root.join(format!("pkg-{package}"));
        manifest(&dir, package, "[\"IO.stdout\"]");
        write(dir.join(format!("src/{package}.almd")), "fn who() -> String = \"sub\"\n");
        write(dir.join(format!("src/{package}/bar.almd")), "fn who() -> String = \"nested\"\n");
        write(dir.join("src/bar.almd"), &format!("import self.{package} as sibling\n\nfn who() -> String = \"bar+\" + sibling.who()\n"));
        write(
            dir.join("src/main.almd"),
            &format!(
                "import self.{package} as sub\nimport self.bar\nimport self.{package}.bar as nested\n\neffect fn main() -> Unit = println(sub.who() + \" \" + bar.who() + \" \" + nested.who())\n"
            ),
        );
        for target in [&["check", "src/main.almd"][..], &["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
            let o = almide(&dir, &root, target);
            assert!(o.status.success(), "`{package}` {target:?}:\n{}", stderr(&o));
            if target[0] == "run" {
                assert_eq!(stdout(&o), "sub bar+sub nested\n", "`{package}` {target:?}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_record_is_built_with_parentheses_through_any_binding_name() {
    let root = scratch("paren");
    let dep = root.join("shape");
    write(dep.join("almide.toml"), "[package]\nname = \"shape\"\nversion = \"0.1.0\"\n");
    write(dep.join("src/mod.almd"), "type Box = { n: Int }\n");
    let dir = root.join("pkg");
    write(
        dir.join("almide.toml"),
        "[package]\nname = \"foo\"\nversion = \"0.1.0\"\n\n[dependencies]\nshape = { path = \"../shape\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    );
    write(dir.join("src/mod.almd"), "type Cfg = { name: String }\n");
    write(dir.join("src/shapes.almd"), "type Dot = { x: Int }\n");
    write(
        dir.join("src/main.almd"),
        "import self as lib\nimport self.shapes as sub\nimport shape as dep\n\neffect fn main() -> Unit = {\n  let c = lib.Cfg(name: \"root\")\n  let d = sub.Dot(x: 2)\n  let b = dep.Box(n: 3)\n  println(c.name + \" \" + int.to_string(d.x) + \" \" + int.to_string(b.n))\n}\n",
    );
    for target in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"][..]] {
        let o = almide(&dir, &root, target);
        assert!(o.status.success(), "{target:?}:\n{}", stderr(&o));
        assert_eq!(stdout(&o), "root 2 3\n", "{target:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_test_run_keeps_the_library_module_apart_from_the_root() {
    let root = scratch("testrun");
    let dir = root.join("pkg");
    manifest(&dir, "foo", "[\"Abort\", \"IO.stderr\"]");
    write(dir.join("src/mod.almd"), "fn encode(input: String) -> String = \"own:\" + input\n\nfn encode_bytes(input: List[Int]) -> String = \"own-bytes\"\n");
    write(
        dir.join("spec/own_test.almd"),
        "import self as base64\n\ntest \"the package's own functions\" {\n  assert_eq(base64.encode(\"x\"), \"own:x\")\n  assert_eq(base64.encode_bytes([1]), \"own-bytes\")\n}\n",
    );
    write(
        dir.join("spec/library_test.almd"),
        "import base64\n\ntest \"the library's function\" {\n  assert_eq(base64.encode(bytes.from_string(\"hi\")), \"aGk=\")\n}\n",
    );
    for file in ["spec/own_test.almd", "spec/library_test.almd"] {
        let o = almide(&dir, &root, &["check", file]);
        assert!(o.status.success(), "{file}:\n{}", stderr(&o));
    }
    let o = almide(&dir, &root, &["test", "spec"]);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    let _ = std::fs::remove_dir_all(&root);
}
