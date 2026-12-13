use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The captured result of running a child process to completion (or
/// timing it out).
pub struct ProcResult {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Process exit code; `None` if the process was killed (signal) or
    /// timed out (see `timed_out`).
    pub exit_code: Option<i32>,
    /// `true` if the process exceeded its per-program timeout and was
    /// killed — a hang is itself a finding.
    pub timed_out: bool,
    /// `true` if the binary could not be spawned at all (e.g. `wasmtime`
    /// not installed). The ladder treats this as a *skip*, not a finding.
    pub spawn_failed: bool,
    /// Wall clock the child actually consumed (up to the kill on a
    /// timeout). The hang-vs-slow split (#1235) reports this, so a Slow
    /// finding carries its measured time instead of just "over budget".
    pub duration: Duration,
    /// The sandbox tree after the run ([`super::sandbox::snapshot`]), for a
    /// leg that ran in one; `None` for a build or check.
    pub tree: Option<String>,
    /// The signal that terminated the child (unix), `None` when it exited
    /// with a code. Read from the wait status, never from stderr.
    pub signal: Option<i32>,
    /// How far the host kernel's out-of-memory kill counter (`oom_kill` in
    /// `/proc/vmstat`) advanced while the child ran; `None` where the
    /// counter cannot be read (not Linux, or no procfs).
    pub host_oom_kills: Option<u64>,
}

impl ProcResult {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0) && !self.timed_out && !self.spawn_failed
    }
}

const EMBEDDED_LEG: &str = "almide-embedded-leg:";

/// Address-space ceiling for a fuzzed program's NATIVE run: wasm32's own
/// linear-memory ceiling, so both legs stop at the same size (#2611).
pub const NATIVE_MEMORY_CAP_BYTES: u64 = 4 << 30;

/// Did this native run stop because it hit [`NATIVE_MEMORY_CAP_BYTES`]? Rust's
/// allocation-error handler prints `memory allocation of N bytes failed` and
/// aborts; that line is how the cap is recognised.
pub fn native_hit_memory_cap(run: &ProcResult) -> bool {
    let stderr = String::from_utf8_lossy(&run.stderr);
    stderr.contains("memory allocation of ") && stderr.contains(" bytes failed")
}

/// Was this run killed by the HOST running out of memory (#4587)? A child
/// the kernel's out-of-memory killer picks dies by SIGKILL with no line of
/// its own: under memory pressure from the runner as a whole (parallel
/// workers, a cgroup limit below the 4 GiB cap) a program the cap would
/// have let finish is cut, while its sibling leg completes. That is a host
/// resource event, not a program observable.
///
/// Decided from the wait status and the kernel's own counter, never from
/// stderr: the child was killed by SIGKILL (or reports exit 137, the
/// 128+SIGKILL form a wrapper passes on), the harness did NOT send that kill
/// itself (a timeout kill is the hang family), and the host's `oom_kill`
/// counter advanced during the run. Without that counter evidence a kill
/// stays a finding, exactly as before; any other signal (SIGSEGV, SIGBUS,
/// SIGILL, SIGABRT without the alloc-error line) is a crash and is reported.
pub fn killed_by_host_oom(run: &ProcResult) -> bool {
    const SIGKILL: i32 = 9;
    if run.timed_out || run.spawn_failed {
        return false;
    }
    let killed = run.signal == Some(SIGKILL) || run.exit_code == Some(128 + SIGKILL);
    killed && run.host_oom_kills.is_some_and(|n| n > 0)
}

fn host_oom_kill_count() -> Option<u64> {
    let vmstat = std::fs::read_to_string("/proc/vmstat").ok()?;
    vmstat
        .lines()
        .find_map(|l| l.strip_prefix("oom_kill "))
        .and_then(|n| n.trim().parse().ok())
}

/// Locations of the external tools the ladder drives, plus this worker's
/// isolated scratch directory.
#[derive(Clone)]
pub struct Toolchain {
    /// Path to the freshly built `almide` binary.
    pub almide: PathBuf,
    /// Path to `wasmtime` (for executing the WASM build).
    pub wasmtime: PathBuf,
    /// This worker's isolated build scratch dir (passed as
    /// `ALMIDE_RUN_PROJECT_DIR`), so native cargo builds do not contend.
    pub scratch: PathBuf,
    /// Per-program wall-clock timeout. A program that outruns it is a
    /// hang finding.
    pub timeout: Duration,
    /// The live-heap rung: after a clean run, re-run the program on the
    /// embedded wasm host with the allocation counters armed and report
    /// the blocks still live at exit (`FindingKind::LeakAtExit`). On by
    /// default; `--no-leak-check` turns it off.
    pub leak_check: bool,
}

impl Toolchain {
    /// This toolchain with a different per-run budget. The hang-vs-slow
    /// confirm re-run (#1235) is the only caller.
    pub fn with_timeout(&self, timeout: Duration) -> Toolchain {
        Toolchain {
            timeout,
            ..self.clone()
        }
    }

    /// Drop the per-program artifacts `almide build` leaves in this worker's
    /// build dir (#2611). `almide build` keeps every program's binary as
    /// `target/<profile>/almide-<hash>` (and, where rustc keeps them, its
    /// `deps/almide_out-*` objects) as a content-keyed cache that only a
    /// week-old sweep evicts. That cache pays off for a user's edit loop, but
    /// every fuzzed program is distinct, so here it never hits and only
    /// grows: one kept binary per program, for the whole campaign, on the
    /// runner's disk. The ladder runs the `-o` copy, never the cached one.
    ///
    /// Called between programs, from the worker thread that owns this dir:
    /// no build can be running in it. The lockfile, cargo's own metadata and
    /// every directory (the dependency build cache, the incremental store)
    /// stay, so the next build is exactly as warm as before.
    pub fn prune_build_cache(&self) -> usize {
        let mut removed = 0;
        for profile in ["debug", "release"] {
            let dir = self.scratch.join("target").join(profile);
            for (sub, prefix) in [(dir.clone(), "almide-"), (dir.join("deps"), "almide_out-")] {
                let Ok(entries) = std::fs::read_dir(&sub) else {
                    continue;
                };
                for e in entries.flatten() {
                    let is_file = e.file_type().map(|t| t.is_file()).unwrap_or(false);
                    if is_file
                        && e.file_name().to_string_lossy().starts_with(prefix)
                        && std::fs::remove_file(e.path()).is_ok()
                    {
                        removed += 1;
                    }
                }
            }
        }
        removed
    }

    /// `almide check <file>` — type-check only.
    pub fn check(&self, file: &Path) -> ProcResult {
        self.run_almide(&["check", &file.to_string_lossy()])
    }

    /// `almide build <file> --target wasm -o <out>` — direct WASM emit.
    pub fn build_wasm(&self, file: &Path, out: &Path) -> ProcResult {
        let src = std::fs::read_to_string(file).unwrap_or_default();
        if crate::generator::needs_embedded(&src) {
            let checked = self.run_almide(&["check", &file.to_string_lossy()]);
            if checked.success() {
                let _ = std::fs::write(out, format!("{EMBEDDED_LEG}{}", absolute(file).display()));
            }
            return checked;
        }
        self.run_almide(&[
            "build",
            &file.to_string_lossy(),
            "--target",
            "wasm",
            crate::incomplete::FLAG,
            "-o",
            &out.to_string_lossy(),
        ])
    }

    /// `almide build <file> -o <out>` — native compile ONLY (cargo-backed).
    ///
    /// The native leg is built and executed as TWO timed steps, not one
    /// `almide run`. Under one budget, rustc's compile time was
    /// indistinguishable from the program's run time: on a loaded machine the
    /// compile alone blew the per-program timeout, the (cheap, rustc-free)
    /// wasm leg finished cleanly, and the ladder minted a phantom
    /// "native run hung while wasm succeeded" finding — a nightly-red class
    /// with no program divergence in it (seed 1785159097100061000 index 1206:
    /// 16s on an idle machine, nearly all of it rustc). A BUILD timeout is a
    /// toolchain resource event and skips; only the program's OWN wall-clock
    /// is hang evidence.
    pub fn build_native(&self, file: &Path, out: &Path) -> ProcResult {
        self.run_almide(&[
            "build",
            &file.to_string_lossy(),
            "-o",
            &out.to_string_lossy(),
        ])
    }

    /// Execute the native binary `build_native` produced. This is exactly the
    /// grandchild `almide run` used to exec — same stdout, same abort forms,
    /// same exit code — with the timeout now covering ONLY the program.
    pub fn run_native_bin(&self, bin: &Path) -> ProcResult {
        let bin = absolute(bin);
        self.run_sandboxed(|_, _| {
            let mut cmd = Command::new(&bin);
            cmd.args(super::sandbox::ARGS);
            native_memory_cap(&mut cmd);
            cmd
        })
    }
}

fn isolated(mut cmd: Command, env: &[(String, String)]) -> Command {
    let own: Vec<(std::ffi::OsString, std::ffi::OsString)> = cmd
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_os_string(), v?.to_os_string())))
        .collect();
    cmd.env_clear();
    cmd.envs(env.iter().map(|(k, v)| (k, v)));
    cmd.envs(own);
    cmd
}

impl Toolchain {
    fn guest_env(&self, dir: &Path) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = super::sandbox::ENV
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        env.extend(super::fixture::env().iter().cloned());
        env.push((
            "TMPDIR".into(),
            super::sandbox::tmp_of(dir).to_string_lossy().into_owned(),
        ));
        env.push(("NO_COLOR".into(), "1".into()));
        env.push((
            "ALMIDE_RUN_PROJECT_DIR".into(),
            absolute(&self.scratch).to_string_lossy().into_owned(),
        ));
        for k in ["PATH", "HOME"] {
            if let Ok(v) = std::env::var(k) {
                env.push((k.into(), v));
            }
        }
        env.push(("RUST_MIN_STACK".into(), "8388608".into()));
        env.push(("ALMIDE_CWD".into(), absolute(dir).to_string_lossy().into_owned()));
        env
    }
}

fn native_memory_cap(cmd: &mut Command) {
    #[cfg(unix)]
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            let lim = libc::rlimit {
                rlim_cur: NATIVE_MEMORY_CAP_BYTES as libc::rlim_t,
                rlim_max: NATIVE_MEMORY_CAP_BYTES as libc::rlim_t,
            };
            let _ = libc::setrlimit(libc::RLIMIT_AS, &lim);
            Ok(())
        });
    }
}

fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

impl Toolchain {
    /// `ALMIDE_WASM_ALLOC_COUNT=1 almide run <file> --target wasm` — the
    /// structural leg on the embedded host with the allocation counters
    /// armed; the `__ALMD_WASM_ALLOC … live=N` line lands on stderr.
    pub fn run_wasm_counted(&self, file: &Path) -> ProcResult {
        let file = absolute(file);
        self.run_sandboxed(|_, _| {
            let mut cmd = Command::new(&self.almide);
            cmd.args(["run", &file.to_string_lossy(), "--target", "wasm", crate::incomplete::FLAG, "--"]);
            cmd.args(super::sandbox::ARGS);
            cmd.env("ALMIDE_WASM_ALLOC_COUNT", "1");
            cmd
        })
    }

    /// `wasmtime <wasm>` — execute the WASM build.
    pub fn run_wasm(&self, wasm: &Path) -> ProcResult {
        let wasm = absolute(wasm);
        if let Some(src) = std::fs::read(&wasm)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.strip_prefix(EMBEDDED_LEG).map(String::from))
        {
            let almide = absolute(&self.almide);
            return self.run_sandboxed(|_, _| {
                let mut cmd = Command::new(&almide);
                cmd.args(["run", &src, "--target", "wasm", crate::incomplete::FLAG, "--"]);
                cmd.args(super::sandbox::ARGS);
                cmd
            });
        }
        self.run_sandboxed(|dir, env| {
            let mut cmd = Command::new(&self.wasmtime);
            let tmp = super::sandbox::tmp_of(dir);
            cmd.args(super::sandbox::stock_grants(&wasm));
            cmd.arg(format!("--dir={}::.", dir.display()));
            cmd.arg(format!("--dir={}::/tmp", tmp.display()));
            cmd.arg(format!("--dir={}::{}", tmp.display(), tmp.display()));
            let abs = absolute(dir);
            cmd.arg(format!("--dir={}::{}", abs.display(), abs.display()));
            for (k, v) in env {
                cmd.arg(format!("--env={k}={v}"));
            }
            cmd.arg(&wasm);
            cmd.args(super::sandbox::ARGS);
            cmd
        })
    }

    fn run_almide(&self, args: &[&str]) -> ProcResult {
        let mut cmd = Command::new(&self.almide);
        cmd.args(args);
        if let Some(root) = args
            .iter()
            .find(|a| a.ends_with(".almd"))
            .and_then(|f| project_root(Path::new(f)))
        {
            cmd.current_dir(root);
        }
        cmd.env("ALMIDE_RUN_PROJECT_DIR", &self.scratch);
        cmd.env("NO_COLOR", "1");
        self.spawn_timed(cmd)
    }

    fn spawn_timed(&self, cmd: Command) -> ProcResult {
        self.spawn_timed_with(cmd, None)
    }

    fn spawn_timed_with(&self, mut cmd: Command, stdin: Option<std::fs::File>) -> ProcResult {
        cmd.stdin(stdin.map(Stdio::from).unwrap_or_else(Stdio::null));
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        let oom_before = host_oom_kill_count();
        let started = Instant::now();
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return ProcResult {
                    stdout: Vec::new(),
                    stderr: format!("spawn failed: {e}").into_bytes(),
                    exit_code: None,
                    timed_out: false,
                    spawn_failed: true,
                    duration: Duration::ZERO,
                    tree: None,
                    signal: None,
                    host_oom_kills: None,
                };
            }
        };

        let out_pipe = child.stdout.take();
        let err_pipe = child.stderr.take();
        let out_handle = out_pipe.map(|mut o| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = o.read_to_end(&mut buf);
                buf
            })
        });
        let err_handle = err_pipe.map(|mut e| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = e.read_to_end(&mut buf);
                buf
            })
        });

        let deadline = started + self.timeout;
        let poll_interval = Duration::from_millis(POLL_INTERVAL_MS);

        let timed_out = loop {
            match child.try_wait() {
                Ok(Some(_status)) => break false,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        #[cfg(unix)]
                        unsafe {
                            libc::kill(-(child.id() as i32), libc::SIGKILL);
                        }
                        let _ = child.kill();
                        let _ = child.wait();
                        break true;
                    }
                    std::thread::sleep(poll_interval);
                }
                Err(_) => break false,
            }
        };

        let duration = started.elapsed();

        let stdout = out_handle.and_then(|h| h.join().ok()).unwrap_or_default();
        let mut stderr = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
        crate::incomplete::take(&mut stderr);
        let status = child.wait().ok();
        let exit_code = status.and_then(|s| s.code());
        #[cfg(unix)]
        let signal = {
            use std::os::unix::process::ExitStatusExt;
            status.and_then(|s| s.signal())
        };
        #[cfg(not(unix))]
        let signal = None;
        let host_oom_kills = oom_before
            .zip(host_oom_kill_count())
            .map(|(before, after)| after.saturating_sub(before));

        ProcResult {
            stdout,
            stderr,
            exit_code,
            timed_out,
            spawn_failed: false,
            duration,
            tree: None,
            signal,
            host_oom_kills,
        }
    }

    fn run_sandboxed(
        &self,
        build: impl FnOnce(&Path, &[(String, String)]) -> Command,
    ) -> ProcResult {
        let name = format!(
            "sbx-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )
        .replace(['(', ')'], "");
        let Ok((dir, stdin)) = super::sandbox::create_named(&self.scratch, &name) else {
            let env = self.guest_env(&self.scratch);
            return self.spawn_timed(isolated(build(&self.scratch, &env), &env));
        };
        let env = self.guest_env(&dir);
        let mut cmd = isolated(build(&dir, &env), &env);
        cmd.current_dir(&dir);
        let mut res = self.spawn_timed_with(cmd, std::fs::File::open(&stdin).ok());
        res.tree = Some(super::sandbox::snapshot(&dir));
        super::sandbox::remove(&dir, &stdin);
        res
    }
}

fn project_root(file: &Path) -> Option<PathBuf> {
    let src = file.parent()?;
    if src.file_name()? != "src" {
        return None;
    }
    let root = src.parent()?;
    root.join("almide.toml")
        .is_file()
        .then(|| root.to_path_buf())
}

const POLL_INTERVAL_MS: u64 = 10;

/// Whether `wasm` is an embedded-lane artifact (it names the checked source).
pub fn is_embedded_artifact(wasm: &Path) -> bool {
    std::fs::read(wasm)
        .map(|b| b.starts_with(EMBEDDED_LEG.as_bytes()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tc() -> Toolchain {
        Toolchain {
            almide: PathBuf::from("almide"),
            wasmtime: PathBuf::from("wasmtime"),
            scratch: std::env::temp_dir(),
            timeout: Duration::from_secs(10),
            leak_check: false,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_native_run_is_capped_at_the_wasm32_ceiling() {
        let dir = std::env::temp_dir().join(format!("xtarget-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("show-limit.sh");
        std::fs::write(&script, "#!/bin/sh\nulimit -v\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let r = tc().run_native_bin(&script);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            String::from_utf8_lossy(&r.stdout).trim(),
            (NATIVE_MEMORY_CAP_BYTES / 1024).to_string()
        );
    }

    #[test]
    fn the_cap_is_recognised_by_the_allocation_failure_line_only() {
        let run = |stderr: &str| ProcResult {
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
            exit_code: None,
            timed_out: false,
            spawn_failed: false,
            duration: Duration::ZERO,
            tree: None,
            signal: None,
            host_oom_kills: None,
        };
        assert!(native_hit_memory_cap(&run(
            "memory allocation of 4294967296 bytes failed\n"
        )));
        assert!(!native_hit_memory_cap(&run(
            "thread 'main' panicked at 'index out of bounds'\n"
        )));
        assert!(!native_hit_memory_cap(&run("")));
    }

    fn killed(signal: Option<i32>, exit: Option<i32>, oom: Option<u64>) -> ProcResult {
        ProcResult {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: exit,
            timed_out: false,
            spawn_failed: false,
            duration: Duration::ZERO,
            tree: None,
            signal,
            host_oom_kills: oom,
        }
    }

    #[test]
    fn a_host_oom_kill_is_recognised_by_signal_and_counter_only() {
        assert!(killed_by_host_oom(&killed(Some(9), None, Some(1))));
        assert!(killed_by_host_oom(&killed(None, Some(137), Some(2))));
        assert!(!killed_by_host_oom(&killed(Some(9), None, Some(0))));
        assert!(!killed_by_host_oom(&killed(Some(9), None, None)));
        assert!(!killed_by_host_oom(&killed(None, Some(137), None)));
        assert!(!killed_by_host_oom(&killed(Some(11), None, Some(1))));
        assert!(!killed_by_host_oom(&killed(Some(7), None, Some(1))));
        assert!(!killed_by_host_oom(&killed(Some(6), None, Some(1))));
        assert!(!killed_by_host_oom(&killed(None, Some(1), Some(1))));
        let mut hung = killed(Some(9), None, Some(1));
        hung.timed_out = true;
        assert!(!killed_by_host_oom(&hung));
    }

    #[cfg(unix)]
    #[test]
    fn the_terminating_signal_is_captured_from_the_wait_status() {
        let sh = |script: &str| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script]);
            tc().spawn_timed(cmd)
        };
        let k = sh("kill -KILL $$");
        assert_eq!((k.signal, k.exit_code), (Some(libc::SIGKILL), None));
        let s = sh("kill -SEGV $$");
        assert_eq!((s.signal, s.exit_code), (Some(libc::SIGSEGV), None));
        assert!(!killed_by_host_oom(&s));
        let e = sh("exit 3");
        assert_eq!((e.signal, e.exit_code), (None, Some(3)));
        #[cfg(target_os = "linux")]
        assert!(k.host_oom_kills.is_some(), "the counter is readable on Linux");
    }
}
