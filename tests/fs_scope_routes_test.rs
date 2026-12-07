//! #4816: `[permissions] fs` bounds the wasm test lane wherever it is run
//! from, and a wasm build carries the scope into the module it writes.
//! From outside the project the lane read the working directory's manifest
//! (none), so the test read a file outside the granted directory; a module
//! built with `--target wasm` read it under a host that preopened `/`.

use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).current_dir(dir).args(args).output().expect("spawn almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

const AT: &str = "fn at(p: String) -> String = p\n";

fn project(root: &Path) {
    std::fs::create_dir_all(root.join("fsp/src")).unwrap();
    std::fs::create_dir_all(root.join("fsp/data")).unwrap();
    std::fs::write(root.join("fsp/almide.toml"), "[package]\nname = \"fsp\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"data\"] }\n").unwrap();
    let outside = root.join("outside.txt");
    std::fs::write(&outside, "outside").unwrap();
    std::fs::write(
        root.join("fsp/src/r_test.almd"),
        format!("import fs\n{AT}test \"outside\" {{\n  assert_eq(fs.read_text(at(\"{}\")) ?? \"refused\", \"refused\")\n}}\n", outside.display()),
    )
    .unwrap();
    std::fs::write(
        root.join("fsp/src/main.almd"),
        format!("import fs\n{AT}effect fn main() -> Unit = println(fs.read_text(at(\"{}\")) ?? \"refused\")\n", outside.display()),
    )
    .unwrap();
}

#[test]
fn the_wasm_test_lane_takes_the_scope_from_the_test_files_project() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path());
    for args in [vec!["test", "fsp/src/r_test.almd", "--target", "wasm"], vec!["test", "fsp/src/r_test.almd"]] {
        let o = almide(td.path(), &args);
        assert!(o.status.success(), "`almide {}` from outside the project read outside the scope:\n{}", args.join(" "), text(&o));
        assert!(!text(&o).contains("miscompile"), "`almide {}`:\n{}", args.join(" "), text(&o));
    }
}

#[test]
fn a_wasm_build_of_an_fs_scoped_project_carries_the_scope() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path());
    let dir = td.path().join("fsp");
    let out = td.path().join("m.wasm");
    let o = almide(&dir, &["build", "src/main.almd", "--target", "wasm", "-o", out.to_str().unwrap()]);
    assert!(o.status.success(), "an fs-scoped program was not built as a module:\n{}", text(&o));
    assert!(out.exists(), "no module was written");
    let stock = Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success());
    if !stock {
        eprintln!("SKIP the stock runtime leg: wasmtime is not on PATH");
        return;
    }
    let o = Command::new("wasmtime")
        .args(["run", "--dir=/"])
        .arg(format!("--env=PWD={}", dir.display()))
        .arg(&out)
        .current_dir(&dir)
        .output()
        .expect("spawn wasmtime");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "refused\n", "a runtime handed the whole file system read outside the scope:\n{}", text(&o));
}

/// #4831: `almide bench` (native) bakes in the scope `almide run` bakes in;
/// it built the program with no scope, so a read outside `data` succeeded.
#[test]
fn bench_is_bounded_by_the_projects_fs_scope() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path());
    let outside = td.path().join("outside.txt");
    std::fs::write(
        td.path().join("fsp/src/bench_main.almd"),
        format!("import fs\n{AT}effect fn main() -> Unit = println(fs.read_text(at(\"{}\"))!)\n", outside.display()),
    )
    .unwrap();
    let o = almide(&td.path().join("fsp"), &["bench", "src/bench_main.almd", "--runs", "1"]);
    assert!(!o.status.success(), "bench read outside [permissions] fs:\n{}", text(&o));
    assert!(text(&o).contains("is outside [permissions] fs"), "{}", text(&o));
}

/// #4833: one native test run over two projects — `bounded` with `fs =
/// ["data"]`, `open` with every place — bounds the first project's tests and
/// not the second's, every time: the scope was a process-wide value the
/// parallel per-file checks overwrote, and both projects' files were one
/// program.
#[test]
fn a_native_test_run_over_two_projects_scopes_each_by_its_own_manifest() {
    let td = tempfile::TempDir::new().unwrap();
    let root = td.path();
    let outside = root.join("outside.txt");
    std::fs::write(&outside, "outside").unwrap();
    for (name, places, want) in [("bounded", "\"data\"", "refused"), ("open", "\"*\"", "outside")] {
        std::fs::create_dir_all(root.join(format!("{name}/data"))).unwrap();
        std::fs::write(
            root.join(format!("{name}/almide.toml")),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[permissions.test]\nallow = [\"FS.read\"]\nfs = {{ read = [{places}] }}\n"),
        )
        .unwrap();
        for i in 0..2 {
            std::fs::create_dir_all(root.join(format!("{name}/src"))).unwrap();
            std::fs::write(
                root.join(format!("{name}/src/r{i}_test.almd")),
                format!("import fs\n{AT}test \"scope\" {{\n  assert_eq(fs.read_text(at(\"{}\")) ?? \"refused\", \"{want}\")\n}}\n", outside.display()),
            )
            .unwrap();
        }
    }
    for round in 0..3 {
        let o = almide(root, &["test", ".", "--target", "native"]);
        assert!(o.status.success(), "round {round}: a test saw the other project's scope:\n{}", text(&o));
    }
}

/// #4843: `--target rust` prints the source the build compiles, the scope
/// included: the emitted source carried no scope, so a crate built from it
/// read outside `data`.
#[test]
fn emitted_rust_carries_the_projects_fs_scope() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path());
    let dir = td.path().join("fsp");
    for args in [vec!["src/main.almd", "--target", "rust"], vec!["emit", "src/main.almd", "--target", "rust"]] {
        let o = almide(&dir, &args);
        assert!(o.status.success(), "{}", text(&o));
        let src = String::from_utf8_lossy(&o.stdout);
        assert!(src.contains("__ALMIDE_FS_SCOPE_INSTALLED__"), "`almide {}` emitted no scope:\n{src}", args.join(" "));
        assert!(src.contains("__almide_fs_path!("), "`almide {}` emitted an unguarded fs call", args.join(" "));
    }
}

/// #4842: the wasmtime CLI test route preopens the granted roots, not `/`:
/// under `fs = ["data"]` a read outside `data` is refused there as on the
/// embedded lane. Skips without wasmtime unless `ALMIDE_EXPECT_TOOLS` is set.
#[test]
fn the_wasmtime_test_runner_is_bounded_by_the_fs_scope() {
    let has = Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success());
    if !has {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS is set but wasmtime is not on PATH");
        return;
    }
    let td = tempfile::TempDir::new().unwrap();
    project(td.path());
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(td.path().join("fsp"))
        .args(["test", "src/r_test.almd", "--target", "wasm"])
        .env("ALMIDE_TEST_WASM_RUNNER", "wasmtime")
        .output()
        .expect("spawn almide");
    assert!(o.status.success(), "the wasmtime runner read outside [permissions] fs:\n{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed (of 1 files)") && !text(&o).contains("native fallback"), "the file did not run under the wasmtime runner:\n{}", text(&o));

    std::fs::write(
        td.path().join("fsp/almide.toml"),
        "[package]\nname = \"fsp\"\nversion = \"0.1.0\"\n\n[permissions.test]\nallow = [\"FS.read\", \"FS.write\"]\nfs = { read = [\"data\"], write = [\"out\"] }\n",
    )
    .unwrap();
    std::fs::write(
        td.path().join("fsp/src/r_test.almd"),
        format!(
            "import fs\n{AT}test \"outside\" {{\n  assert_eq(fs.read_text(at(\"{}\")) ?? \"refused\", \"refused\")\n  let wrote = match fs.write_text(at(\"data/w.txt\"), \"w\") {{\n    ok(_) => \"wrote\",\n    err(_) => \"refused\",\n  }}\n  assert_eq(wrote, \"refused\")\n}}\n",
            td.path().join("outside.txt").display()
        ),
    )
    .unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(td.path().join("fsp"))
        .args(["test", "src/r_test.almd"])
        .env("ALMIDE_TEST_WASM_RUNNER", "wasmtime")
        .output()
        .expect("spawn almide");
    assert!(o.status.success(), "places listed apart for reading and for writing broke the run:\n{}", text(&o));
    assert!(text(&o).contains("a stock runtime opens a directory for reading and writing alike"), "the wasmtime runner was handed a place list it cannot hold:\n{}", text(&o));
}

/// #4842: an `ALMIDE_RUN_PROJECT_DIR` other users can write to is refused:
/// it holds the binaries a native run executes.
#[cfg(unix)]
#[test]
fn a_run_project_dir_others_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let td = tempfile::TempDir::new().unwrap();
    let shared = td.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    std::fs::write(td.path().join("m.almd"), "effect fn main() -> Unit = println(\"ran\")\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(td.path())
        .args(["build", "m.almd", "-o", "m-bin"])
        .env("ALMIDE_RUN_PROJECT_DIR", &shared)
        .output()
        .expect("spawn almide");
    assert!(!o.status.success(), "a world-writable ALMIDE_RUN_PROJECT_DIR was used:\n{}", text(&o));
    assert!(text(&o).contains("ALMIDE_RUN_PROJECT_DIR="), "{}", text(&o));
}
