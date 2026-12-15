use std::path::Path;
use std::process::Command;

#[path = "support/novel.rs"]
mod novel;

const READS_AND_WRITES: &str = "[package]\nname = \"scoped\"\n\n[permissions]\nallow = [\"FS.read\", \"FS.write\", \"IO.stdout\"]\nfs = [\"./data\"]\n";
const READS: &str = "[package]\nname = \"scoped\"\n\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"./data\"] }\n";
const READS_AND_FETCHES: &str =
    "[package]\nname = \"scoped\"\n\n[permissions]\nallow = [\"FS.read\", \"Net.fetch\", \"IO.stdout\"]\nfs = { read = [\"./data\"] }\nnet = [\"127.0.0.1:9\"]\n";
const SOCKETS_IN_DATA: &str =
    "[package]\nname = \"scoped\"\n\n[permissions]\nallow = [\"FS.read\", \"FS.write\", \"Net.fetch\", \"Net.listen\", \"IO.stdout\"]\nfs = [\"./data\"]\nnet = []\n";
const WRITES: &str = "[package]\nname = \"scoped\"\n\n[permissions]\nallow = [\"FS.write\", \"IO.stdout\"]\nfs = { write = [\"./data\"] }\n";

const ROOTED: &str = r#"import fs

fn show(label: String, r: Result[String, String]) -> Unit = match r {
  ok(v) => println("${label}: ok ${string.trim(v)}"),
  err(e) => println("${label}: err ${e}"),
}

fn at(p: String) -> String = p

effect fn main() -> Unit = {
  let root = fs.open_root("data")!
  show("nested", fs.root_read_text(root, "sub/a.txt"))
  show("dir link", fs.root_read_text(root, "link/s.txt"))
  show("file link", fs.root_read_text(root, "flink"))
  show("link write", fs.root_write_text(root, "link/new.txt", "x") |> result.map((_) => "written"))
  show("link list", fs.root_list_dir(root, "link") |> result.map((xs) => list.join(xs, ",")))
  show("link exists", fs.root_exists(root, "flink") |> result.map((b) => "${b}"))
  show("link remove", fs.root_remove(root, "flink") |> result.map((_) => "removed"))
  show("dotdot", fs.root_read_text(root, "sub/../../outside/s.txt"))
  show("plain outside", fs.read_text(at("../outside/s.txt")))
  show("plain link", fs.read_text("data/link/s.txt"))
  show("plain dangling", fs.write_text("data/dangling", "x") |> result.map((_) => "written"))
  println("exists outside: ${fs.exists(at("../outside/s.txt"))}")
  println("is_symlink link: ${fs.is_symlink("data/link")}")
}
"#;

fn tree(manifest: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
    let t = tempfile::tempdir().expect("scratch");
    let base = std::fs::canonicalize(t.path()).expect("canonical scratch");
    let proj = base.join("proj");
    let outside = base.join("outside");
    std::fs::create_dir_all(proj.join("data/sub")).expect("mkdir");
    std::fs::create_dir_all(&outside).expect("mkdir");
    std::fs::write(outside.join("s.txt"), "secret\n").expect("write");
    std::fs::write(proj.join("data/sub/a.txt"), "hello\n").expect("write");
    std::os::unix::fs::symlink(&outside, proj.join("data/link")).expect("symlink");
    std::os::unix::fs::symlink(outside.join("s.txt"), proj.join("data/flink")).expect("symlink");
    std::os::unix::fs::symlink(outside.join("made-through-link.txt"), proj.join("data/dangling")).expect("symlink");
    std::fs::write(proj.join("main.almd"), ROOTED).expect("write");
    if let Some(m) = manifest {
        std::fs::write(proj.join("almide.toml"), m).expect("write");
    }
    (t, proj)
}

fn run(dir: &Path, args: &[&str]) -> String {
    run_env(dir, args, &[])
}

fn run_env(dir: &Path, args: &[&str], envs: &[(&str, &Path)]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .envs(envs.iter().copied())
        .arg("run")
        .arg("main.almd")
        .args(args)
        .env("ALMIDE_VERIFIED_DEBUG", "1")
        .env("ALMIDE_NO_VERIFIED_OK", "1")
        .current_dir(dir)
        .output()
        .expect("spawn");
    assert!(o.status.success(), "{args:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if args.is_empty() {
        assert!(String::from_utf8_lossy(&o.stderr).contains("native: v1 trust-spine render"),
            "filesystem permissions must use v1, without implicit fallback: {}",
            String::from_utf8_lossy(&o.stderr));
    }
    String::from_utf8(o.stdout).expect("utf8")
}

#[test]
fn a_symlink_inside_a_root_pointing_outside_is_refused_alike_on_both_targets() {
    let (_t, proj) = tree(None);
    let native = run(&proj, &[]);
    let wasm = run(&proj, &["--target", "wasm"]);
    assert_eq!(native, wasm, "native and wasm differ");
    for line in [
        "nested: ok hello",
        "dir link: err fs: path escapes root: link/s.txt",
        "file link: err fs: path escapes root: flink",
        "link write: err fs: path escapes root: link/new.txt",
        "link list: err fs: path escapes root: link",
        "link exists: err fs: path escapes root: flink",
        "link remove: err fs: path escapes root: flink",
        "dotdot: err fs: path escapes root: sub/../../outside/s.txt",
        "plain outside: ok secret",
        "plain link: ok secret",
        "exists outside: true",
        "is_symlink link: true",
    ] {
        assert!(native.lines().any(|l| l == line), "missing `{line}` in:\n{native}");
    }
    assert!(!proj.join("../outside/new.txt").exists(), "a rooted write went through the link");
    assert!(proj.join("data/flink").is_symlink(), "a refused rooted remove took the link");
}

#[test]
fn the_stock_wasm_artifact_refuses_rooted_symlinks_alike() {
    let (_t, proj) = tree(None);
    let native = run(&proj, &[]);
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", "main.almd", "--target", "wasm", "-o", "main.wasm"])
        .current_dir(&proj)
        .output()
        .expect("spawn");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let base = proj.parent().unwrap().to_str().unwrap().to_string();
    let Ok(o) = Command::new("wasmtime")
        .args(["run", "--dir", &format!("{base}::{base}"), "--env", &format!("ALMIDE_CWD={}", proj.display()), "main.wasm"])
        .current_dir(&proj)
        .output()
    else {
        eprintln!("SKIP: no wasmtime CLI on PATH");
        return;
    };
    let rooted = |s: &str| s.lines().filter(|l| !l.starts_with("plain ")).map(str::to_string).collect::<Vec<_>>();
    let stock = String::from_utf8_lossy(&o.stdout).to_string();
    assert_eq!(rooted(&stock), rooted(&native), "stderr: {}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn permissions_fs_bounds_every_fs_call_alike_on_both_targets() {
    let (_t, proj) = tree(Some(READS_AND_WRITES));
    let native = run(&proj, &[]);
    let wasm = run(&proj, &["--target", "wasm"]);
    assert_eq!(native, wasm, "native and wasm differ");
    for line in [
        "nested: ok hello",
        "plain outside: err fs: \"../outside/s.txt\" is outside [permissions] fs",
        "plain link: err fs: \"data/link/s.txt\" is outside [permissions] fs",
        "plain dangling: err fs: \"data/dangling\" is outside [permissions] fs",
        "exists outside: false",
        "is_symlink link: false",
    ] {
        assert!(native.lines().any(|l| l == line), "missing `{line}` in:\n{native}");
    }
    assert!(!proj.join("../outside/made-through-link.txt").exists(), "a write followed a dangling link out");
}

#[test]
fn a_refused_path_is_written_with_its_control_characters_escaped_on_both_targets() {
    let (_t, proj) = tree(Some("[package]\nname = \"proj\"\n\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"./data\"] }\n"));
    std::fs::write(
        proj.join("main.almd"),
        "import fs\n\neffect fn main() -> Unit = {\n  match fs.read_text(list.join([\"../a\", \"forged\\u{1b}[31m\"], \"\\n\")) {\n    ok(_) => println(\"read\"),\n    err(e) => println(e),\n  }\n}\n",
    )
    .expect("write");
    for args in [&[][..], &["--target", "wasm"]] {
        assert_eq!(run(&proj, args), "fs: \"../a\\nforged\\u{1b}[31m\" is outside [permissions] fs\n", "{args:?}");
    }
}

const COMPONENT: &str = r#"import fs
import http

fn at(p: String) -> String = p

effect fn main() -> Unit = {
  let r: Result[HttpResponse, String] = http.get_response("http://127.0.0.1:9/x")
  println("${result.is_ok(r)}")
  println(fs.read_text("data/sub/a.txt") ?? "unreadable")
  println(fs.read_text(at("../outside/s.txt")) ?? "unreadable")
  println("${string.len(fs.read_text(at("/etc/hosts")) ?? "") > 0}")
}
"#;

#[test]
fn the_component_host_preopens_only_the_granted_roots() {
    let (_t, proj) = tree(Some(READS_AND_FETCHES));
    std::fs::write(proj.join("main.almd"), COMPONENT).expect("write");
    let wasm = run(&proj, &["--target", "wasm"]);
    assert_eq!(wasm, "false\nhello\n\nunreadable\nfalse\n", "the component host reached outside its preopens");
    std::fs::remove_file(proj.join("almide.toml")).expect("rm manifest");
    let wasm = run(&proj, &["--target", "wasm"]);
    let lines: Vec<&str> = wasm.lines().collect();
    assert_eq!((lines[1], lines.last().copied()), ("hello", Some("false")), "{wasm}");
}

const SCOPED_TEST: &str = r#"import fs

fn at(p: String) -> String = p

test "a path outside the scope is refused" {
  assert_eq(fs.read_text(at("../outside/s.txt")), err("fs: \"../outside/s.txt\" is outside [permissions] fs"))
  assert_eq(fs.read_text("data/link/s.txt"), err("fs: \"data/link/s.txt\" is outside [permissions] fs"))
  assert(not fs.exists(at("../outside/s.txt")))
}

test "a path inside the scope is read" {
  assert_eq(fs.read_text("data/sub/a.txt"), ok("hello\n"))
}
"#;

fn test_run(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .arg("test")
        .arg("scoped_test.almd")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("spawn");
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn almide_test_is_bounded_by_permissions_fs_on_both_targets() {
    let (_t, proj) = tree(Some(READS_AND_WRITES));
    std::fs::write(proj.join("scoped_test.almd"), SCOPED_TEST).expect("write");
    for args in [&["--target", "native"][..], &["--target", "wasm"][..], &[][..]] {
        let (ok, out) = test_run(&proj, args);
        assert!(ok, "{args:?}: the scoped test file failed:\n{out}");
    }
    std::fs::remove_file(proj.join("almide.toml")).expect("rm manifest");
    for args in [&["--target", "native"][..], &["--target", "wasm"][..]] {
        let (ok, out) = test_run(&proj, args);
        assert!(!ok, "{args:?}: without the key the outside read should succeed and the assertion fail:\n{out}");
    }
}

const RACE: &str = r#"import fs

effect fn main() -> Unit = {
  let root = fs.open_root("data")!
  var rooted_leaks = 0
  var rooted_reads = 0
  var checked_leaks = 0
  for i in list.range(0, 3000) {
    match fs.root_read_text(root, "sub/a.txt") {
      ok(t) => if string.contains(t, "secret") then { rooted_leaks = rooted_leaks + 1 } else { rooted_reads = rooted_reads + 1 },
      err(_) => (),
    }
    // The pre-#4084 shape: check for a symlink, then the plain call.
    if not fs.is_symlink("data/sub") then {
      match fs.read_text("data/sub/a.txt") {
        ok(t) => if string.contains(t, "secret") then { checked_leaks = checked_leaks + 1 } else (),
        err(_) => (),
      }
    } else ()
  }
  println("rooted leaks: ${rooted_leaks}")
  println("rooted reads: ${rooted_reads}")
  println("checked leaks: ${checked_leaks}")
}
"#;

#[test]
fn a_directory_flipped_to_a_symlink_during_rooted_reads_never_leaks_on_either_target() {
    let (_t, proj) = tree(None);
    let base = proj.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(base.join("outside/sub")).unwrap();
    std::fs::write(base.join("outside/sub/a.txt"), "secret\n").unwrap();
    std::fs::write(proj.join("main.almd"), RACE).unwrap();
    for args in [&[][..], &["--target", "wasm"][..]] {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flipper = {
            let (base, stop) = (base.clone(), stop.clone());
            std::thread::spawn(move || {
                let (sub, aside) = (base.join("proj/data/sub"), base.join("proj/data/sub.real"));
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::fs::rename(&sub, &aside).unwrap();
                    std::os::unix::fs::symlink(base.join("outside/sub"), &sub).unwrap();
                    std::fs::remove_file(&sub).unwrap();
                    std::fs::rename(&aside, &sub).unwrap();
                }
            })
        };
        let out = run(&proj, args);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        flipper.join().unwrap();
        eprintln!("{args:?}:\n{out}");
        assert!(out.lines().any(|l| l == "rooted leaks: 0"), "{args:?}: a rooted read followed the flipped symlink:\n{out}");
    }
}

const SCOPED_RACE: &str = r#"import fs

effect fn main() -> Unit = {
  var leaks = 0
  var reads = 0
  var refused = 0
  var missing = 0
  for _ in list.range(0, 3000) {
    match fs.read_text("data/sub/a.txt") {
      ok(t) => if string.contains(t, "secret") then { leaks = leaks + 1 } else { reads = reads + 1 },
      err(e) => if string.contains(e, "\"data/sub/a.txt\" is outside [permissions] fs") then { refused = refused + 1 } else { missing = missing + 1 },
    }
  }
  println("scoped leaks: ${leaks}")
  println("scoped reads: ${reads}")
  println("scoped refused: ${refused}")
  println("scoped mid-flip errors: ${missing}")
}
"#;

#[test]
fn a_directory_flipped_to_a_symlink_under_permissions_fs_never_leaks_on_either_target() {
    let (_t, proj) = tree(Some(READS));
    let base = proj.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(base.join("outside/sub")).unwrap();
    std::fs::write(base.join("outside/sub/a.txt"), "secret\n").unwrap();
    std::fs::write(proj.join("main.almd"), SCOPED_RACE).unwrap();
    for args in [&[][..], &["--target", "wasm"][..]] {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flipper = {
            let (base, stop) = (base.clone(), stop.clone());
            std::thread::spawn(move || {
                let (sub, aside) = (base.join("proj/data/sub"), base.join("proj/data/sub.real"));
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::fs::rename(&sub, &aside).unwrap();
                    std::os::unix::fs::symlink(base.join("outside/sub"), &sub).unwrap();
                    std::fs::remove_file(&sub).unwrap();
                    std::fs::rename(&aside, &sub).unwrap();
                }
            })
        };
        let out = run(&proj, args);
        let (data, path) = (proj.join("data"), proj.join("data/sub/a.txt"));
        let mut checked_leaks = 0;
        for _ in 0..20_000 {
            let inside = std::fs::canonicalize(&path).is_ok_and(|r| r.starts_with(&data));
            if inside && std::fs::read_to_string(&path).is_ok_and(|t| t.contains("secret")) {
                checked_leaks += 1;
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        flipper.join().unwrap();
        eprintln!("{args:?}:\n{out}check-then-call leaks (control): {checked_leaks}");
        assert!(out.lines().any(|l| l == "scoped leaks: 0"), "{args:?}: a scoped read followed the flipped symlink:\n{out}");
        let n = |k: &str| out.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        assert!(n("scoped reads: ") > 0 && n("scoped refused: ") > 0, "{args:?}: the flips did not land on both sides of the calls:\n{out}");
    }
}

#[test]
fn scoped_calls_do_not_rewrite_host_names_inside_user_strings() {
    let (_t, proj) = tree(Some(READS));
    std::fs::write(proj.join("main.almd"), r#"import fs
effect fn main() -> Unit = {
  println("almide_rt_fs_write(x)")
  println(string.trim(fs.read_text("data/sub/a.txt")!))
}
"#).unwrap();
    for args in [&[][..], &["--no-verified"][..], &["--target", "wasm"][..]] {
        assert_eq!(run(&proj, args), "almide_rt_fs_write(x)\nhello\n");
    }
}

const SOCKETS: &str = r#"import unix

fn show[T](label: String, r: Result[T, String]) -> Unit = match r {
  ok(_) => println("${label}: ok"),
  err(e) => println("${label}: err ${e}"),
}

fn at(p: String) -> String = p

effect fn main() -> Unit = {
  show("listen outside", unix.listen(at("../outside/out.sock")))
  show("listen through link", unix.listen("data/link/link.sock"))
  show("connect outside", unix.connect(at("../outside/any.sock")))
  show("listen inside", unix.listen("data/in.sock"))
}
"#;

#[test]
fn unix_socket_paths_are_bounded_by_permissions_fs_on_both_targets() {
    let mut outs = Vec::new();
    for args in [&[][..], &["--target", "wasm"][..]] {
        let (_t, proj) = tree(Some(SOCKETS_IN_DATA));
        std::fs::write(proj.join("main.almd"), SOCKETS).expect("write");
        let out = run(&proj, args);
        assert!(!proj.join("../outside/out.sock").exists(), "{args:?}: a socket file was made outside the granted directories");
        assert!(!proj.join("../outside/link.sock").exists(), "{args:?}: a socket file was made through a link out");
        assert!(proj.join("data/in.sock").exists(), "{args:?}: the granted directory refused a socket:\n{out}");
        outs.push(out);
    }
    assert_eq!(outs[0], outs[1], "native and wasm differ");
    for line in [
        "listen outside: err fs: \"../outside/out.sock\" is outside [permissions] fs",
        "listen through link: err fs: \"data/link/link.sock\" is outside [permissions] fs",
        "connect outside: err fs: \"../outside/any.sock\" is outside [permissions] fs",
        "listen inside: ok",
    ] {
        assert!(outs[0].lines().any(|l| l == line), "missing `{line}` in:\n{}", outs[0]);
    }
}

const SHM: &str = r#"import unix

effect fn main() -> Unit = match unix.shm_create(8) {
  ok(_) => println("shm: ok"),
  err(e) => println("shm: err ${e}"),
}
"#;

#[test]
fn shm_create_is_bounded_by_permissions_fs_on_both_targets() {
    let mut outs = Vec::new();
    for args in [&[][..], &["--target", "wasm"][..]] {
        let (_t, proj) = tree(Some(WRITES));
        std::fs::write(proj.join("main.almd"), SHM).expect("write");
        let base = proj.parent().expect("base").to_path_buf();
        let outside = base.join(novel::ident("rundir"));
        let inside = proj.join("data").join(novel::ident("rt"));
        std::fs::create_dir_all(&outside).expect("mkdir");
        std::fs::create_dir_all(&inside).expect("mkdir");
        let runtime_out = run_env(&proj, args, &[("XDG_RUNTIME_DIR", &outside)]);
        let temp_out = run_env(&proj, args, &[("XDG_RUNTIME_DIR", &base.join("not-a-dir")), ("TMPDIR", &outside)]);
        let granted = run_env(&proj, args, &[("XDG_RUNTIME_DIR", &inside)]);
        let line = format!("shm: err fs: \"{}\" is outside [permissions] fs\n", outside.display());
        assert_eq!(runtime_out, line, "{args:?}: the runtime directory outside the scope");
        assert_eq!(temp_out, line, "{args:?}: the temp dir outside the scope");
        assert_eq!(granted, "shm: ok\n", "{args:?}: a runtime directory inside the scope");
        outs.push((runtime_out.replace(&*outside.to_string_lossy(), "<outside>"), granted));
    }
    assert_eq!(outs[0], outs[1], "native and wasm differ");
}

#[test]
fn novel_a_socket_path_in_a_fresh_directory_outside_the_grant_is_refused() {
    let mut outs = Vec::new();
    for args in [&[][..], &["--target", "wasm"][..]] {
        let (_t, proj) = tree(Some(SOCKETS_IN_DATA));
        let dir = novel::ident("sockdir");
        std::fs::create_dir_all(proj.join("..").join(&dir)).expect("mkdir");
        std::fs::create_dir_all(proj.join("data").join(&dir)).expect("mkdir");
        let src = format!(
            "import unix\n\nfn show[T](label: String, r: Result[T, String]) -> Unit = match r {{\n  ok(_) => println(\"${{label}}: ok\"),\n  err(e) => println(\"${{label}}: err ${{e}}\"),\n}}\n\nfn at(p: String) -> String = p\n\neffect fn main() -> Unit = {{\n  show(\"listen\", unix.listen(at(\"../{dir}/s.sock\")))\n  show(\"connect\", unix.connect(at(\"../{dir}/s.sock\")))\n  show(\"inside\", unix.listen(\"data/{dir}/s.sock\"))\n}}\n"
        );
        std::fs::write(proj.join("main.almd"), src).expect("write");
        let out = run(&proj, args);
        assert!(!proj.join("..").join(&dir).join("s.sock").exists(), "{args:?}: a socket file was made outside the grant");
        let want = format!(
            "listen: err fs: \"../{dir}/s.sock\" is outside [permissions] fs\nconnect: err fs: \"../{dir}/s.sock\" is outside [permissions] fs\ninside: ok\n"
        );
        assert_eq!(out, want, "{args:?}");
        outs.push(out.replace(&dir, "<dir>"));
    }
    assert_eq!(outs[0], outs[1], "native and wasm differ");
}
