use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn almide_in(run_dir: &Path) -> Command {
    let mut cmd = Command::new(almide());
    cmd.env("ALMIDE_RUN_PROJECT_DIR", run_dir).env("ALMIDE_NO_RTLIB", "1");
    cmd
}

fn write_program(dir: &Path, name: &str, printed: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("effect fn main() -> Unit = println(\"{printed}\")\n")).unwrap();
    path
}

fn run(run_dir: &Path, program: &Path) -> (bool, String, String) {
    finish(almide_in(run_dir).arg("run").arg(program))
}

fn run_incremental(run_dir: &Path, program: &Path) -> (bool, String, String) {
    finish(almide_in(run_dir).env("CARGO_INCREMENTAL", "1").arg("run").arg(program))
}

fn finish(cmd: &mut Command) -> (bool, String, String) {
    let out = cmd.output().expect("spawn almide run");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn find_files(dir: &Path, pred: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            find_files(&p, pred, out);
        } else if pred(&p) {
            out.push(p);
        }
    }
}

fn cached_binaries(run_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(run_dir.join("target/debug"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("almide-") && n.len() == "almide-".len() + 16)
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn cache_base(tmp: &Path) -> PathBuf {
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::DirBuilderExt;
        // SAFETY: geteuid has no preconditions.
        let dir = tmp.join(format!("almide-{}", unsafe { libc::geteuid() }));
        std::fs::create_dir_all(tmp).unwrap();
        let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
        dir
    };
    #[cfg(not(unix))]
    let dir = {
        let dir = tmp.join("almide");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    };
    dir
}

fn set_mtime(path: &Path, when: SystemTime) {
    std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
}

fn age_of(path: &Path) -> Duration {
    SystemTime::now().duration_since(std::fs::metadata(path).unwrap().modified().unwrap()).unwrap()
}

#[test]
fn a_stale_incremental_session_recovers_in_one_retry_and_says_so() {
    let td = tempfile::tempdir().unwrap();
    let run_dir = td.path().join("run");
    let program = write_program(td.path(), "hello.almd", "first");

    let (ok, stdout, stderr) = run_incremental(&run_dir, &program);
    assert!(ok, "the first build must succeed:\n{stderr}");
    assert_eq!(stdout, "first\n");

    let sessions = run_dir.join("target/debug/incremental");
    let staged_a_session = std::fs::read_dir(&sessions).map(|mut rd| rd.next().is_some()).unwrap_or(false);
    assert!(
        staged_a_session,
        "CARGO_INCREMENTAL=1 was forced for this build, so {} must hold a rustc session store; \
         an empty or missing one means the test no longer stages the condition it claims to test",
        sessions.display()
    );

    let mut bitcode = Vec::new();
    find_files(&sessions, &|p| p.extension().is_some_and(|e| e == "bc"), &mut bitcode);
    if bitcode.is_empty() {
        eprintln!(
            "SKIP a_stale_incremental_session_recovers_in_one_retry_and_says_so: \
             this host produced no `*.pre-lto.bc` in {} even with CARGO_INCREMENTAL=1, \
             so the rustc ICE of #2500 cannot be staged here; the retry policy is still \
             covered by the cli::cargo_build unit tests",
            run_dir.join("target/debug/incremental").display()
        );
        return;
    }
    for bc in &bitcode {
        std::fs::remove_file(bc).unwrap();
    }

    let program = write_program(td.path(), "hello.almd", "second");
    let (ok, stdout, stderr) = run_incremental(&run_dir, &program);
    assert!(ok, "the build after the corruption must recover, stderr:\n{stderr}");
    assert_eq!(stdout, "second\n");
    assert!(
        stderr.contains("note: rustc failed on a stale incremental session; cleared ")
            && stderr.contains("and rebuilt successfully"),
        "the recovery must be announced in one line, stderr:\n{stderr}"
    );
    assert_eq!(
        stderr.matches("stale incremental session").count(),
        1,
        "exactly one recovery line, stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("unexpectedly panicked"),
        "the ICE the retry recovered from must not leak into the user's stderr:\n{stderr}"
    );

    let (ok, stdout, stderr) = run_incremental(&run_dir, &program);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "second\n");
    assert!(!stderr.contains("stale incremental session"), "a hit must not announce anything:\n{stderr}");
}

#[test]
fn clean_empties_the_run_dir_and_leaves_only_the_lockfile() {
    let td = tempfile::tempdir().unwrap();
    let run_dir = td.path().join("run");
    let home = td.path().join("home");
    let tmp = td.path().join("tmp");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    let program = write_program(td.path(), "hello.almd", "hi");
    let (ok, _, stderr) = run(&run_dir, &program);
    assert!(ok, "{stderr}");
    assert!(run_dir.join("target").is_dir() && run_dir.join("src/main.rs").is_file(), "the build filled the dir");

    let clean = || {
        Command::new(almide())
            .arg("clean")
            .current_dir(td.path())
            .env("ALMIDE_RUN_PROJECT_DIR", &run_dir)
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("TMP", &tmp)
            .env("TEMP", &tmp)
            .output()
            .expect("spawn almide clean")
    };
    let out = clean();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("Cleaned {}", run_dir.display())),
        "clean must name the run dir it emptied:\n{stderr}"
    );
    let left: Vec<String> = std::fs::read_dir(&run_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        left.iter().all(|n| n == ".almide-build.lock"),
        "the run dir must be empty but for the lockfile, found {left:?}"
    );

    let out = clean();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("No cache to clean"), "{stderr}");

    let (ok, stdout, stderr) = run(&run_dir, &program);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "hi\n");
}

#[test]
fn week_old_binaries_are_evicted_and_a_cache_hit_keeps_its_binary() {
    let td = tempfile::tempdir().unwrap();
    let run_dir = td.path().join("run");
    let a = write_program(td.path(), "a.almd", "A");
    let b = write_program(td.path(), "b.almd", "B");
    let c = write_program(td.path(), "c.almd", "C");

    assert!(run(&run_dir, &a).0);
    let a_bin = cached_binaries(&run_dir);
    assert_eq!(a_bin.len(), 1, "one cached binary after one program: {a_bin:?}");
    assert!(run(&run_dir, &b).0);
    let ab = cached_binaries(&run_dir);
    assert_eq!(ab.len(), 2, "{ab:?}");
    let b_bin = ab.iter().find(|n| *n != &a_bin[0]).unwrap().clone();
    assert!(run_dir.join(".almide-evict-stamp").is_file(), "the first build stamps its sweep");

    let month_ago = SystemTime::now() - Duration::from_secs(30 * 24 * 60 * 60);
    let mut aged = Vec::new();
    find_files(
        &run_dir.join("target/debug"),
        &|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.starts_with("almide-") || n.starts_with("almide_out-")
        },
        &mut aged,
    );
    let old_unit = run_dir.join("target/debug/build/almide-out/0123456789abcdef");
    std::fs::create_dir_all(old_unit.join("out")).unwrap();
    std::fs::write(old_unit.join("out/almide_out"), b"old").unwrap();
    aged.push(old_unit.join("out/almide_out"));
    let old_object = run_dir.join("target/debug/deps/almide_out-0123.almide_out.0.rcgu.o");
    std::fs::create_dir_all(old_object.parent().unwrap()).unwrap();
    std::fs::write(&old_object, b"old").unwrap();
    aged.push(old_object);
    let kept_objects: Vec<&PathBuf> = aged
        .iter()
        .filter(|p| p.parent().is_some_and(|d| d.file_name().is_some_and(|n| n == "deps")))
        .collect();
    for p in &aged {
        set_mtime(p, month_ago);
    }
    std::fs::remove_file(run_dir.join(".almide-evict-stamp")).unwrap();

    let (ok, stdout, stderr) = run(&run_dir, &a);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "A\n");
    assert!(
        age_of(&run_dir.join("target/debug").join(&a_bin[0])) < Duration::from_secs(60 * 60),
        "a cache hit must touch the binary it is about to exec"
    );
    assert!(
        age_of(&run_dir.join("target/debug").join(&b_bin)) > Duration::from_secs(20 * 24 * 60 * 60),
        "the hit on a must not touch b"
    );

    let (ok, stdout, stderr) = run(&run_dir, &c);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "C\n");
    let after = cached_binaries(&run_dir);
    assert!(after.contains(&a_bin[0]), "the touched binary must survive the sweep: {after:?}");
    assert!(!after.contains(&b_bin), "the week-old binary must be evicted: {after:?}");
    assert_eq!(after.len(), 2, "a and c: {after:?}");
    assert!(run_dir.join(".almide-evict-stamp").is_file(), "the sweep re-stamps");
    let stale_objects_left: Vec<&&PathBuf> = kept_objects
        .iter()
        .filter(|p| p.exists() && age_of(p) > Duration::from_secs(20 * 24 * 60 * 60))
        .collect();
    assert!(
        !kept_objects.is_empty() && stale_objects_left.is_empty(),
        "month-old `deps/almide_out-*` objects must be swept with the binaries (had {}, left {:?})",
        kept_objects.len(),
        stale_objects_left
    );
    assert!(!old_unit.exists(), "a month-old unit of cargo 1.100's `build/almide-out/` must be swept");
    assert!(
        run_dir.join("target/debug/incremental").is_dir(),
        "the sweep never touches the incremental session store"
    );

    set_mtime(&run_dir.join("target/debug").join(&a_bin[0]), month_ago);
    assert!(run(&run_dir, &b).0);
    assert!(
        cached_binaries(&run_dir).contains(&a_bin[0]),
        "a sweep within the stamp interval must not run"
    );
}

fn fake_worker(native: &Path, name: &str, age: Duration, binary_age: Duration) {
    let dir = native.join(name);
    std::fs::create_dir_all(dir.join("target/debug")).unwrap();
    std::fs::write(dir.join(".almide-build.lock"), b"").unwrap();
    std::fs::write(dir.join("almide_test_bin"), vec![0u8; 1024]).unwrap();
    std::fs::write(dir.join("almide_test_main.rs"), "fn main() {}\n").unwrap();
    let binary = dir.join("target/debug/almide-0123456789abcdef");
    std::fs::write(&binary, vec![0u8; 2048]).unwrap();
    let then = SystemTime::now() - age;
    for p in [
        dir.join(".almide-build.lock"),
        dir.join("almide_test_bin"),
        dir.join("almide_test_main.rs"),
    ] {
        set_mtime(&p, then);
    }
    set_mtime(&binary, SystemTime::now() - binary_age);
}

fn worker_entries(native: &Path, name: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(native.join(name))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn worker_tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let td = tempfile::tempdir().unwrap();
    let native = cache_base(&td.path().join("tmp")).join("test/native");
    std::fs::create_dir_all(&native).unwrap();
    std::fs::create_dir_all(td.path().join("home")).unwrap();
    let test_file = td.path().join("a_test.almd");
    std::fs::write(&test_file, "test \"adds\" {\n  assert_eq(1 + 1, 2)\n}\n").unwrap();
    (td, native, test_file)
}

fn almide_test(td: &Path, test_file: &Path) -> std::process::Output {
    let tmp = td.join("tmp");
    Command::new(almide())
        .arg("test")
        .arg(test_file)
        .current_dir(td)
        .env("HOME", td.join("home"))
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .env("ALMIDE_RUN_PROJECT_DIR", td.join("run"))
        .output()
        .expect("spawn almide test")
}

#[test]
fn almide_test_evicts_week_old_worker_dirs_and_keeps_used_ones() {
    let (td, native, test_file) = worker_tree();
    let month = Duration::from_secs(30 * 24 * 60 * 60);
    fake_worker(&native, "stale", month, month);
    fake_worker(&native, "hit-today", month, Duration::from_secs(60));
    fake_worker(&native, "fresh", Duration::from_secs(60 * 60), Duration::from_secs(60 * 60));

    let out = almide_test(td.path(), &test_file);
    assert!(
        out.status.success(),
        "the run itself must still pass:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    assert_eq!(
        worker_entries(&native, "stale"),
        vec![".almide-build.lock".to_string()],
        "a worker dir nothing used for a month must be emptied, lockfile kept"
    );
    assert_eq!(
        worker_entries(&native, "hit-today").len(),
        4,
        "a dir whose binary a cache hit touched today is in use and must survive"
    );
    assert_eq!(worker_entries(&native, "fresh").len(), 4, "a dir used an hour ago must survive");
    assert!(native.join(".almide-evict-stamp").is_file(), "the sweep stamps the cache root");

    let stale_again = native.join("fresh");
    for p in [
        stale_again.join("almide_test_bin"),
        stale_again.join("almide_test_main.rs"),
        stale_again.join(".almide-build.lock"),
        stale_again.join("target/debug/almide-0123456789abcdef"),
    ] {
        set_mtime(&p, SystemTime::now() - month);
    }
    let out = almide_test(td.path(), &test_file);
    assert!(out.status.success());
    assert_eq!(
        worker_entries(&native, "fresh").len(),
        4,
        "a sweep within the stamp interval must not run"
    );
}

#[test]
fn a_locked_worker_dir_is_skipped_by_the_sweep() {
    let (td, native, test_file) = worker_tree();
    let month = Duration::from_secs(30 * 24 * 60 * 60);
    fake_worker(&native, "busy", month, month);
    fake_worker(&native, "idle", month, month);

    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(native.join("busy/.almide-build.lock"))
        .unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();

    let out = almide_test(td.path(), &test_file);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    assert_eq!(
        worker_entries(&native, "busy").len(),
        4,
        "the sweep must not empty a dir another process holds the lock on"
    );
    assert_eq!(
        worker_entries(&native, "idle"),
        vec![".almide-build.lock".to_string()],
        "an idle stale dir is still emptied in the same sweep"
    );
    fs2::FileExt::unlock(&lock).unwrap();
}

#[test]
fn clean_empties_every_worker_dir_and_reports_the_tree() {
    let (td, native, _) = worker_tree();
    fake_worker(&native, "old", Duration::from_secs(30 * 24 * 60 * 60), Duration::from_secs(30 * 24 * 60 * 60));
    fake_worker(&native, "today", Duration::from_secs(60), Duration::from_secs(60));
    let rtlib = fake_rtlib(&cache_base(&td.path().join("tmp")), "0123456789abcdef", Duration::from_secs(60));

    let tmp = td.path().join("tmp");
    let clean = || {
        Command::new(almide())
            .arg("clean")
            .current_dir(td.path())
            .env("HOME", td.path().join("home"))
            .env("TMPDIR", &tmp)
            .env("TMP", &tmp)
            .env("TEMP", &tmp)
            .env("ALMIDE_RUN_PROJECT_DIR", td.path().join("run"))
            .output()
            .expect("spawn almide clean")
    };
    let out = clean();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("Cleaned {} (2 test worker dir(s))", native.display())),
        "clean must name the worker tree and how many dirs it emptied:\n{stderr}"
    );
    for name in ["old", "today"] {
        assert_eq!(
            worker_entries(&native, name),
            vec![".almide-build.lock".to_string()],
            "{name} must be emptied to its lockfile"
        );
    }
    assert!(
        stderr.contains("(1 runtime rlib dir(s))"),
        "clean must report the runtime rlib dirs too:\n{stderr}"
    );
    assert!(!rtlib.join("libalmide_rt.rlib").exists(), "the rlib dir must be emptied");
    assert!(rtlib.join(".almide-build.lock").is_file(), "its lockfile stays");

    let out = clean();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("test worker dir(s)"), "nothing to report the second time:\n{stderr}");
    assert!(stderr.contains("No cache to clean"), "{stderr}");
}

fn almide_run_rtlib(td: &Path, program: &Path) -> std::process::Output {
    let tmp = td.join("tmp");
    Command::new(almide())
        .arg("run")
        .arg(program)
        .current_dir(td)
        .env("HOME", td.join("home"))
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .env("ALMIDE_RUN_PROJECT_DIR", td.join("run"))
        .env_remove("ALMIDE_NO_RTLIB")
        .output()
        .expect("spawn almide run")
}

fn rtlib_dirs(tmp: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(tmp)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .map(|n| n.to_string_lossy().starts_with("almide-rtlib-"))
                            .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

fn fake_rtlib(tmp: &Path, key: &str, age: Duration) -> PathBuf {
    let dir = tmp.join(format!("almide-rtlib-{key}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".almide-build.lock"), b"").unwrap();
    std::fs::write(dir.join("almide_rt.rs"), "// runtime\n").unwrap();
    std::fs::write(dir.join("libalmide_rt.rlib"), vec![0u8; 4096]).unwrap();
    let then = SystemTime::now() - age;
    for name in [".almide-build.lock", "almide_rt.rs", "libalmide_rt.rlib"] {
        set_mtime(&dir.join(name), then);
    }
    dir
}

#[test]
fn week_old_runtime_rlib_dirs_are_evicted_and_the_one_in_use_is_touched() {
    let td = tempfile::tempdir().unwrap();
    let tmp = td.path().join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(td.path().join("home")).unwrap();
    let a = write_program(td.path(), "a.almd", "one");
    let b = write_program(td.path(), "b.almd", "two");

    let out = almide_run_rtlib(td.path(), &a);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "one\n");
    let mine = rtlib_dirs(&cache_base(&tmp));
    assert_eq!(mine.len(), 1, "the rlib fast path must have built exactly one rlib dir: {mine:?}");
    let mine = mine.into_iter().next().unwrap();
    let rlib = std::fs::read_dir(&mine)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "rlib"))
        .unwrap_or_else(|| panic!("no rlib in {}", mine.display()));

    let month = Duration::from_secs(30 * 24 * 60 * 60);
    let then = SystemTime::now() - month;
    for e in std::fs::read_dir(&mine).unwrap().flatten() {
        set_mtime(&e.path(), then);
    }
    let _ = std::fs::remove_file(cache_base(&tmp).join(".almide-evict-stamp"));
    let dead = fake_rtlib(&cache_base(&tmp), "deadbeefdeadbeef", month);

    let out = almide_run_rtlib(td.path(), &b);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "two\n");

    assert!(
        age_of(&rlib) < Duration::from_secs(60 * 60),
        "linking the rlib must refresh its mtime — nothing else does, a warm cache is a bare exists()"
    );
    assert!(rlib.is_file(), "the rlib in use must survive its own sweep");
    let left: Vec<String> = std::fs::read_dir(&dead)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        left,
        vec![".almide-build.lock".to_string()],
        "the month-old rlib dir must be emptied to its lockfile, found {left:?}"
    );
    assert!(cache_base(&tmp).join(".almide-evict-stamp").is_file(), "the rlib sweep stamps the cache base");

    let dead2 = fake_rtlib(&cache_base(&tmp), "beefbeefbeefbeef", month);
    let c = write_program(td.path(), "c.almd", "three");
    set_mtime(&rlib, SystemTime::now() - month);
    let out = almide_run_rtlib(td.path(), &c);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "three\n");
    assert!(
        age_of(&rlib) < Duration::from_secs(60),
        "this build must really have gone through the rlib cache (else the next assert proves nothing)"
    );
    assert!(dead2.join("libalmide_rt.rlib").is_file(), "a sweep within the stamp interval must not run");
}

fn almide_run_rtlib_capped(td: &Path, program: &Path, cap: &str) -> std::process::Output {
    let tmp = td.join("tmp");
    Command::new(almide())
        .arg("run")
        .arg(program)
        .current_dir(td)
        .env("HOME", td.join("home"))
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .env("ALMIDE_RUN_PROJECT_DIR", td.join("run"))
        .env("ALMIDE_CACHE_MAX_BYTES", cap)
        .env_remove("ALMIDE_NO_RTLIB")
        .output()
        .expect("spawn almide run")
}

fn age_rtlib_dir(tmp: &Path, dir: &Path, by: Duration) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        set_mtime(&e.path(), SystemTime::now() - by);
    }
    let _ = std::fs::remove_file(cache_base(tmp).join(".almide-rtlib-size-stamp"));
}

#[test]
fn rtlib_dirs_past_the_size_bound_are_emptied_least_recently_used_first() {
    let td = tempfile::tempdir().unwrap();
    let tmp = td.path().join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(td.path().join("home")).unwrap();
    let progs = [
        ("a.almd", "fn main() -> Unit = println(list.join(string.split(string.to_upper(\"a,bc\"), \",\"), \"+\"))\n", "A+BC\n"),
        ("b.almd", "fn main() -> Unit = println(int.to_string(list.sum(list.reverse(list.sort([3, 1, 2])))))\n", "6\n"),
        ("c.almd", "fn main() -> Unit = println(string.repeat(\"ab\", 2))\n", "abab\n"),
    ];
    let paths: Vec<PathBuf> = progs
        .iter()
        .map(|(n, src, _)| {
            let p = td.path().join(n);
            std::fs::write(&p, src).unwrap();
            p
        })
        .collect();
    let ten_minutes = Duration::from_secs(10 * 60);
    let run = |i: usize, cap: &str| {
        let out = almide_run_rtlib_capped(td.path(), &paths[i], cap);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), progs[i].2);
    };
    let holding = |tmp: &Path| -> Vec<PathBuf> {
        rtlib_dirs(&cache_base(tmp)).into_iter().filter(|d| d.join("lib.rs").exists()).collect()
    };

    run(0, "4G");
    let first = holding(&tmp);
    assert_eq!(first.len(), 1, "{first:?}");
    age_rtlib_dir(&tmp, &first[0], ten_minutes);
    run(1, "4G");
    let two = holding(&tmp);
    assert_eq!(two.len(), 2, "two programs with different runtime subsets, two dirs kept: {two:?}");
    for d in &two {
        age_rtlib_dir(&tmp, d, ten_minutes);
    }
    run(2, "1");
    let left = holding(&tmp);
    assert_eq!(left.len(), 1, "only the dir in use may keep its rlib: {left:?}");
    assert!(!two.contains(&left[0]), "the surviving dir is the new program's");
    for d in &two {
        let entries: Vec<String> =
            std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(entries, vec![".almide-build.lock".to_string()], "{} emptied to its lockfile", d.display());
    }
}
