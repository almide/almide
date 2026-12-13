//! `process.spawn_detached` opens its log once, under `[permissions] fs`
//! (C-393, C-490), and enters `dir` as the other spawns do, on both targets.
//!
//! - A log outside the granted directories, or reached through a link out of
//!   them, is refused before a child starts.
//! - The child writes to the file that was judged and opened: a directory
//!   swapped for a link afterwards moves nothing out.
//! - A `dir` that starts with `-`, is `-`, or is found along `CDPATH` is the
//!   directory of that name, never another one.
#![cfg(unix)]
use std::path::{Path, PathBuf};
use std::process::Command;

const TARGETS: [&[&str]; 2] = [&[], &["--target", "wasm"]];

const HELD: &str = "[package]\nname = \"detached\"\n\n[permissions]\nallow = [\"Proc\", \"FS.write\", \"IO.stdout\", \"Env.read\"]\nproc = [\"/bin/sh\"]\nenv = []\nfs = { write = [\"./data\"] }\n";

const STARTS: &str = r#"import env
import process

effect fn main() -> Unit = {
  for log in env.args() {
    match process.spawn_detached(
      process.ProcessCommand { cmd: "/bin/sh", args: ["-c", "echo leaked"] },
      log,
    ) {
      ok(_) => println("${log}: started"),
      err(e) => println("${log}: ${e}"),
    }
  }
}
"#;

fn tree(manifest: Option<&str>, program: &str) -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().expect("scratch");
    let base = std::fs::canonicalize(t.path()).expect("canonical scratch");
    let proj = base.join("proj");
    std::fs::create_dir_all(proj.join("data/sub")).expect("mkdir");
    std::fs::create_dir_all(base.join("outside/sub")).expect("mkdir");
    std::os::unix::fs::symlink(base.join("outside"), proj.join("data/link")).expect("symlink");
    std::os::unix::fs::symlink(base.join("outside/made.log"), proj.join("data/dangling.log")).expect("symlink");
    std::fs::write(proj.join("main.almd"), program).expect("write");
    if let Some(m) = manifest {
        std::fs::write(proj.join("almide.toml"), m).expect("write");
    }
    (t, proj)
}

fn run(dir: &Path, target: &[&str], envs: &[(&str, &Path)], args: &[String]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["run", "main.almd"])
        .args(target)
        .arg("--")
        .args(args)
        .envs(envs.iter().copied())
        .current_dir(dir)
        .output()
        .expect("spawn almide");
    assert!(o.status.success(), "{target:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).expect("utf8")
}

/// The files under `dir`, after the detached children had time to write.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("list") {
        let p = entry.expect("entry").path();
        if p.is_dir() { out.extend(files(&p)) } else { out.push(p) }
    }
    out
}

fn arrives(path: &Path, text: &str) -> bool {
    for _ in 0..100 {
        if std::fs::read_to_string(path).is_ok_and(|t| t.contains(text)) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

#[test]
fn a_log_outside_the_granted_directories_is_refused_on_both_targets() {
    let mut outs = Vec::new();
    for target in TARGETS {
        let (_t, proj) = tree(Some(HELD), STARTS);
        let logs = ["../outside/a.log", "data/link/b.log", "data/dangling.log", "beside.log", "data/in.log"].map(str::to_string);
        let out = run(&proj, target, &[], &logs);
        assert!(arrives(&proj.join("data/in.log"), "leaked"), "{target:?}: the granted log was not written:\n{out}");
        assert_eq!(files(&proj.join("../outside")), Vec::<PathBuf>::new(), "{target:?}: a log was made outside the granted directories:\n{out}");
        assert!(!proj.join("beside.log").exists(), "{target:?}: a log was made beside the granted directory:\n{out}");
        outs.push(out);
    }
    assert_eq!(outs[0], outs[1], "native and wasm differ");
    let lines: Vec<&str> = outs[0].lines().collect();
    for line in &lines[..4] {
        assert!(line.contains("is outside [permissions] fs"), "{line}");
    }
    assert_eq!(lines[4], "data/in.log: started");
}

#[test]
fn a_directory_flipped_to_a_link_never_carries_the_log_out_on_either_target() {
    for target in TARGETS {
        let (_t, proj) = tree(Some(HELD), STARTS);
        let outside = proj.join("../outside/sub");
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flipper = {
            let (proj, outside, stop) = (proj.clone(), outside.clone(), stop.clone());
            std::thread::spawn(move || {
                let (sub, aside) = (proj.join("data/sub"), proj.join("data/sub.real"));
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::fs::rename(&sub, &aside).unwrap();
                    std::os::unix::fs::symlink(&outside, &sub).unwrap();
                    std::fs::remove_file(&sub).unwrap();
                    std::fs::rename(&aside, &sub).unwrap();
                    // Long enough for some calls to meet the directory itself.
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
            })
        };
        let logs: Vec<String> = (0..400).map(|n| format!("data/sub/{n}.log")).collect();
        let out = run(&proj, target, &[], &logs);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        flipper.join().unwrap();
        assert!(out.lines().any(|l| l.ends_with(": started")), "{target:?}: no call met the intact directory:\n{out}");
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(files(&outside), Vec::<PathBuf>::new(), "{target:?}: a log went through the flipped link");
    }
}

const ENTERS: &str = r#"import env
import process

effect fn main() -> Unit = {
  for dir in env.args() {
    let _ = process.spawn_detached(
      process.ProcessCommand { cmd: "/bin/sh", args: ["-c", "echo here > entered"], dir: dir },
      "out.log",
    )!
  }
}
"#;

#[test]
fn a_dir_is_entered_by_its_name_whatever_the_shell_would_read_into_it() {
    for target in TARGETS {
        let (_t, proj) = tree(None, ENTERS);
        let elsewhere = proj.join("../outside");
        for d in ["work", "-P", "-", "data"] {
            std::fs::create_dir_all(proj.join(d)).expect("mkdir");
        }
        for d in ["work", "data"] {
            std::fs::create_dir_all(elsewhere.join(d)).expect("mkdir");
        }
        // `data/link/..` is the directory above the link's target, as chdir has it.
        let dirs = ["work", "-P", "-", "data/link/.."].map(str::to_string);
        run(&proj, target, &[("CDPATH", &elsewhere), ("OLDPWD", &elsewhere)], &dirs);
        for entered in [proj.join("work/entered"), proj.join("-P/entered"), proj.join("-/entered"), proj.join("../entered")] {
            assert!(arrives(&entered, "here"), "{target:?}: the child did not run in {}:\n{:?}", entered.display(), files(proj.parent().unwrap()));
        }
        assert_eq!(files(&elsewhere), Vec::<PathBuf>::new(), "{target:?}: a child ran somewhere else");
    }
}

/// A dependency's own list is judged where its source makes the call, by
/// `fs`, which neither the program nor the dependency imports.
#[test]
fn a_dependencys_log_is_held_to_its_own_list_though_nothing_imports_fs() {
    let held = "allow = [\"Proc\", \"FS.write\"]\nproc = [\"/bin/sh\"]\nfs = { write = [";
    let manifest = format!(
        "[package]\nname = \"app\"\n\n[dependencies]\nlib = {{ path = \"../lib\" }}\n\n[permissions]\n{}\".\"] }}\n\n[permissions.of.lib]\n{held}\"./data\"] }}\n",
        held.replace("[\"Proc\"", "[\"IO.stdout\", \"Proc\""),
    );
    let program = "import lib\n\neffect fn main() -> Unit = {\n  for log in [\"data/in.log\", \"beside.log\"] {\n    match lib.begin(log) {\n      ok(_) => println(\"${log}: started\"),\n      err(e) => println(\"${log}: ${e}\"),\n    }\n  }\n}\n";
    for target in TARGETS {
        let (_t, proj) = tree(Some(&manifest), program);
        std::fs::create_dir_all(proj.join("../lib/src")).expect("mkdir");
        std::fs::write(proj.join("../lib/almide.toml"), "[package]\nname = \"lib\"\n").expect("write");
        std::fs::write(
            proj.join("../lib/src/mod.almd"),
            "import process\n\neffect fn begin(log: String) -> Result[Int, String] = process.spawn_detached(process.ProcessCommand { cmd: \"/bin/sh\", args: [\"-c\", \"echo leaked\"] }, log)\n",
        )
        .expect("write");
        let out = run(&proj, target, &[], &[]);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "data/in.log: started", "{target:?}:\n{out}");
        assert!(lines[1].ends_with("is not in [permissions.of.lib] fs.write"), "{target:?}:\n{out}");
        assert!(arrives(&proj.join("data/in.log"), "leaked") && !proj.join("beside.log").exists(), "{target:?}:\n{out}");
    }
}
