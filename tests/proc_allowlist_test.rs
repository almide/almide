//! `[permissions] proc` (#2589, ADR-0025): the commands `process.*` may
//! start. The compiler checks it statically — a spawning call whose command
//! is a string literal outside the list, or not a literal at all, is refused
//! on `check`, `run` and `build`, native and wasm alike — and the embedded
//! host carries the same list as its run-time bound (unit-tested in
//! crates/almide-wasm-run/src/tests/host_process_test.rs). Without the key
//! nothing changes. `"."` on the list is this program itself, started as
//! `process.current_exe()!` (#5202).

use std::path::Path;
use std::process::Command;

fn project(dir: &Path, proc_line: &str, main: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("almide.toml"),
        format!("[package]\nname = \"proct\"\nversion = \"0.1.0\"\n\n[permissions]\n{proc_line}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.almd"), format!("import process\n\neffect fn main() -> Unit = {{\n{main}\n}}\n")).unwrap();
}

const SH_ONLY: &str = "allow = [\"IO.stdout\", \"Proc\"]\nproc = [\"sh\"]";
const EVERY_COMMAND: &str = "allow = [\"IO.stdout\", \"Proc\"]\nproc = [\"*\"]";

fn almide(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).args(args).current_dir(dir).output().expect("almide runs")
}

fn text(o: &std::process::Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_command_outside_the_list_is_refused_by_name_on_every_route() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), SH_ONLY, "  let out = process.exec(\"cargo\", [\"--version\"])!\n  println(out)");
    for args in [
        &["check", "src/main.almd"][..],
        &["run", "src/main.almd"],
        &["run", "src/main.almd", "--target", "wasm"],
        &["build", "src/main.almd", "--target", "wasm", "-o", "m.wasm"],
    ] {
        let o = almide(td.path(), args);
        assert!(!o.status.success(), "{args:?} must refuse:\n{}", text(&o));
        assert!(
            text(&o).contains("process.exec(\"cargo\") (line 4): `cargo` is not in [permissions] proc"),
            "{args:?}:\n{}",
            text(&o)
        );
    }
}

#[test]
fn a_command_the_list_cannot_check_is_refused_too() {
    let td = tempfile::TempDir::new().unwrap();
    project(
        td.path(),
        SH_ONLY,
        "  let cmd = string.trim(\" sh \")\n  let out = process.exec(cmd, [\"-c\", \"printf x\"])!\n  println(out)",
    );
    let o = almide(td.path(), &["check", "src/main.almd"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("the command is not a string literal, so [permissions] proc cannot check it"), "{}", text(&o));
    // A spawning fn passed as a value: its command is not visible at any call
    // site, so the build routes refuse it (they judge the linked IR, where the
    // value is the wrapper that calls it).
    project(td.path(), SH_ONLY, "  let f = process.exec\n  let out = f(\"cargo\", [\"--version\"])!\n  println(out)");
    for args in [&["run", "src/main.almd"][..], &["run", "src/main.almd", "--target", "wasm"]] {
        let o = almide(td.path(), args);
        assert!(!o.status.success(), "{args:?}: {}", text(&o));
        assert!(text(&o).contains("the command is not a string literal, so [permissions] proc cannot check it"), "{args:?}: {}", text(&o));
    }
}

#[test]
fn a_listed_command_runs_on_both_targets_and_every_command_written_bounds_nothing() {
    let main = "  let out = process.exec(\"sh\", [\"-c\", \"printf listed\"])!\n  println(out)";
    for proc_line in [SH_ONLY, EVERY_COMMAND] {
        let td = tempfile::TempDir::new().unwrap();
        project(td.path(), proc_line, main);
        for extra in [&[][..], &["--target", "wasm"]] {
            let mut args = vec!["run", "src/main.almd"];
            args.extend_from_slice(extra);
            let o = almide(td.path(), &args);
            assert!(o.status.success(), "{proc_line} {args:?}:\n{}", text(&o));
            assert_eq!(String::from_utf8_lossy(&o.stdout), "listed\n", "{proc_line} {args:?}");
        }
    }
    let computed = "  let cmd = \"s\" + \"h\"\n  let out = process.exec(cmd, [\"-c\", \"printf computed\"])!\n  println(out)";
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), EVERY_COMMAND, computed);
    for extra in [&[][..], &["--target", "wasm"]] {
        let mut args = vec!["run", "src/main.almd"];
        args.extend_from_slice(extra);
        let o = almide(td.path(), &args);
        assert!(o.status.success(), "every command, computed {args:?}:\n{}", text(&o));
        assert_eq!(String::from_utf8_lossy(&o.stdout), "computed\n", "{args:?}");
    }
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), "allow = [\"IO.stdout\", \"Proc\"]", main);
    for args in [&["check", "src/main.almd"][..], &["run", "src/main.almd"], &["run", "src/main.almd", "--target", "wasm"]] {
        let o = almide(td.path(), args);
        assert!(!o.status.success(), "no list {args:?}:\n{}", text(&o));
        assert!(text(&o).contains("grants a kind that has a place and writes no `proc`") && text(&o).contains("proc = [\"sh\"]"), "{}", text(&o));
        assert!(!String::from_utf8_lossy(&o.stdout).contains("listed"), "{args:?} ran the command");
    }
}

/// #4125: process.kill starts no child but reaches processes, so the
/// list bounds them as the `kill` command they used to run — on every route,
/// with the refused-spawn text. Listing `kill` lifts it.
#[test]
fn signalling_needs_kill_on_the_list() {
    let td = tempfile::TempDir::new().unwrap();
    for (call, line) in [
        ("  process.kill(-1, 0)!", "process.kill(\"kill\") (line 4): `kill` is not in [permissions] proc"),
    ] {
        project(td.path(), "allow = [\"Proc\"]\nproc = [\"echo\"]", call);
        for args in [
            &["check", "src/main.almd"][..],
            &["run", "src/main.almd"],
            &["run", "src/main.almd", "--target", "wasm"],
            &["build", "src/main.almd", "--target", "wasm", "-o", "m.wasm"],
        ] {
            let o = almide(td.path(), args);
            assert!(!o.status.success(), "{args:?} must refuse:\n{}", text(&o));
            assert!(text(&o).contains(line), "{args:?}:\n{}", text(&o));
        }
    }
    project(td.path(), "allow = [\"IO.stdout\", \"Proc\", \"Env.read\"]\nenv = []\nproc = [\"echo\", \"kill\"]", "  process.kill(process.pid(), 0)!\n  println(\"true\")");
    for extra in [&[][..], &["--target", "wasm"]] {
        let mut args = vec!["run", "src/main.almd"];
        args.extend_from_slice(extra);
        let o = almide(td.path(), &args);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
        assert_eq!(String::from_utf8_lossy(&o.stdout), "true\n", "{args:?}");
    }
}

/// A project whose `main` starts a command with the argument `again`, and
/// prints `second` when it is the one started so.
fn self_starter(dir: &Path, proc: &str, start: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("almide.toml"),
        format!("[package]\nname = \"selft\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"Env.read\", \"IO.stdout\", \"Proc\"]\nenv = []\nproc = {proc}\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.almd"),
        format!("import env\nimport process\n\neffect fn main() -> Unit =\n  if list.contains(env.args(), \"again\") then println(\"second\")\n  else {{\n{start}\n  }}\n"),
    )
    .unwrap();
}

#[test]
fn a_program_starts_itself_when_the_list_names_it() {
    for start in [
        "    println(process.exec(process.current_exe()!, [\"again\"])!)",
        "    let o = process.output(process.ProcessCommand { cmd: process.current_exe()!, args: [\"again\"] })!\n    println(string.trim(o.stdout))",
    ] {
        let td = tempfile::TempDir::new().unwrap();
        self_starter(td.path(), "[\".\"]", start);
        let o = almide(td.path(), &["check", "src/main.almd"]);
        assert!(o.status.success(), "{start}:\n{}", text(&o));
        let o = almide(td.path(), &["run", "src/main.almd"]);
        assert!(o.status.success(), "{start}:\n{}", text(&o));
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "second", "{start}");
        let o = almide(td.path(), &["build", "src/main.almd", "-o", "selft"]);
        assert!(o.status.success(), "{start}:\n{}", text(&o));
    }
}

#[test]
fn starting_itself_is_refused_when_the_list_does_not_name_it() {
    let td = tempfile::TempDir::new().unwrap();
    self_starter(td.path(), "[\"sh\"]", "    println(process.exec(process.current_exe()!, [\"again\"])!)");
    for args in [&["check", "src/main.almd"][..], &["run", "src/main.almd"]] {
        let o = almide(td.path(), args);
        assert!(!o.status.success(), "{args:?}:\n{}", text(&o));
        assert!(text(&o).contains("`.` is not in [permissions] proc"), "{args:?}:\n{}", text(&o));
        assert!(text(&o).contains("proc = [\"sh\", \".\"]"), "the line to write is proposed:\n{}", text(&o));
    }
}

/// `"."` opens the one written form. A path that went through a variable, a
/// fallback or a function is a computed command, as it was.
#[test]
fn naming_itself_opens_no_other_command() {
    for start in [
        "    let me = process.current_exe()!\n    println(process.exec(me, [\"again\"])!)",
        "    println(process.exec(process.current_exe() ?? \"sh\", [\"again\"])!)",
        "    println(process.exec(process.current_exe()! + \"x\", [\"again\"])!)",
        "    println(process.exec(string.trim(process.current_exe()!), [\"again\"])!)",
    ] {
        let td = tempfile::TempDir::new().unwrap();
        self_starter(td.path(), "[\".\"]", start);
        for args in [&["check", "src/main.almd"][..], &["run", "src/main.almd"]] {
            let o = almide(td.path(), args);
            assert!(!o.status.success(), "{start} {args:?}:\n{}", text(&o));
            assert!(text(&o).contains("the command is not a string literal, so [permissions] proc cannot check it"), "{start} {args:?}:\n{}", text(&o));
        }
    }
    let td = tempfile::TempDir::new().unwrap();
    self_starter(td.path(), "[\".\"]", "    let _ = process.current_exe()!\n    println(process.exec(\"sh\", [\"-c\", \"printf x\"])!)");
    let o = almide(td.path(), &["check", "src/main.almd"]);
    assert!(!o.status.success() && text(&o).contains("`sh` is not in [permissions] proc"), "{}", text(&o));
}

/// A call that also takes a file place is judged where it is used, which moves
/// its arguments out of the call: the command is still the literal the source
/// writes there (process.spawn_detached and its log).
#[test]
fn a_computed_log_leaves_the_command_as_the_source_wrote_it() {
    let call = |cmd: &str| format!("    let name = env.args() |> list.len\n    match process.spawn_detached(process.ProcessCommand {{ cmd: {cmd}, args: [\"-c\", \"true\"] }}, \"data/${{name}}.log\") {{\n      ok(_) => println(\"started\"),\n      err(e) => println(e),\n    }}");
    let checked = |proc: &str, body: &str| {
        let td = tempfile::TempDir::new().unwrap();
        self_starter(td.path(), proc, body);
        let manifest = td.path().join("almide.toml");
        let held = std::fs::read_to_string(&manifest).unwrap().replace("\"Proc\"]", "\"Proc\", \"FS.write\"]\nfs = { write = [\"data\"] }");
        std::fs::write(&manifest, held).unwrap();
        almide(td.path(), &["check", "src/main.almd"])
    };
    for (proc, cmd) in [("[\"/bin/sh\"]", "\"/bin/sh\""), ("[\".\"]", "process.current_exe()!")] {
        let o = checked(proc, &call(cmd));
        assert!(o.status.success(), "{cmd}:\n{}", text(&o));
    }
    let o = checked("[\"/bin/sh\"]", &call("\"/bin/cat\""));
    assert!(!o.status.success() && text(&o).contains("`/bin/cat` is not in [permissions] proc"), "{}", text(&o));
    for cmd in ["env.args() |> list.get(0) ?? \"/bin/sh\"", "process.current_exe() ?? \"/bin/sh\""] {
        let o = checked("[\"/bin/sh\", \".\"]", &call(cmd));
        assert!(!o.status.success() && text(&o).contains("the command is not a string literal"), "{cmd}:\n{}", text(&o));
    }
}
