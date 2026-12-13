// process_core's byte-level calls: process.output_bytes and
// process.spawn_detached (#5129, #5128). `include!`d by process_core.rs, so
// both of its consumers compile it, and inlined at embed time like every
// runtime `include!`.

// ── output_bytes and spawn_detached (#5129, #5128) ──
//
// Both consumers run these: native's wrappers add the stdout flush, SIGPIPE
// ignored around the stdin write and the `waitpid` stop probe; the embedded
// host serves them as host ops 162 and 163 (host_process.rs).

/// Copy `r` into `buf` until it ends, keeping at most `max` bytes (0: all)
/// and reading the rest away, so the child never waits on a full pipe; `cut`
/// is set when anything was dropped.
fn almide_proc_capped_pump<R: std::io::Read + Send + 'static>(
    r: Option<R>,
    buf: std::sync::Arc<std::sync::Mutex<std::vec::Vec<u8>>>,
    max: usize,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().spawn(move || {
        let Some(mut r) = r else { return };
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk) {
                Ok(0) => return,
                Ok(n) => {
                    let mut held = buf.lock().unwrap_or_else(|p| p.into_inner());
                    let room = if max == 0 { n } else { max.saturating_sub(held.len()).min(n) };
                    held.extend_from_slice(&chunk[..room]);
                    if room < n {
                        cut.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    })
}

/// Write `input` into the child's stdin on a thread of its own, so a child
/// that writes before it reads never deadlocks against the parent. A child
/// that exits without reading makes the write fail (the caller ignores
/// SIGPIPE), never the program end.
fn almide_proc_stdin_writer(w: std::process::ChildStdin, input: std::vec::Vec<u8>) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().spawn(move || {
        let mut w = w;
        let _ = std::io::Write::write_all(&mut w, &input);
    })
}

/// `process.output_bytes`'s two ceilings: the deadline in milliseconds (0:
/// none) and the bytes kept of each output (0: all).
pub struct AlmideProcBytesLimits {
    pub timeout_ms: i64,
    pub max: i64,
}

/// What the output pumps fill: stdout, stderr, and whether anything was cut.
struct AlmideProcBytesCapture {
    out: std::sync::Arc<std::sync::Mutex<std::vec::Vec<u8>>>,
    err: std::sync::Arc<std::sync::Mutex<std::vec::Vec<u8>>>,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// The command `process.output_bytes` spawns: both outputs piped, stdin
/// piped only when there is something to write, in a process group of its
/// own on unix.
fn almide_proc_bytes_command(cmd: &str, args: &[impl AsRef<str>], dir: &str, stdin: &[u8]) -> std::process::Command {
    let mut command = almide_rt_launch_command(cmd);
    command
        .args(args.iter().map(|a| a.as_ref()))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(if stdin.is_empty() { std::process::Stdio::null() } else { std::process::Stdio::piped() });
    if !dir.is_empty() {
        command.current_dir(dir);
    }
    #[cfg(unix)]
    {
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    command
}

/// Starts the two output pumps, then the stdin writer when the child has a
/// stdin; the threads to join.
fn almide_proc_bytes_threads(
    child: &mut std::process::Child,
    stdin: &[u8],
    limit: usize,
    capture: &AlmideProcBytesCapture,
) -> std::io::Result<std::vec::Vec<std::thread::JoinHandle<()>>> {
    let mut threads = ::std::vec::Vec::new();
    let (o, e) = almide_proc_capped_pump(child.stdout.take(), capture.out.clone(), limit, capture.cut.clone())
        .and_then(|o| almide_proc_capped_pump(child.stderr.take(), capture.err.clone(), limit, capture.cut.clone()).map(|e| (o, e)))?;
    threads.extend([o, e]);
    if let Some(w) = child.stdin.take() {
        threads.push(almide_proc_stdin_writer(w, stdin.to_vec())?);
    }
    Ok(threads)
}

/// The call's operand for an error text: the directory, if one was given, and
/// the program, each quoted by C-418's rule.
fn almide_proc_bytes_operand(cmd: &str, dir: &str) -> String {
    if dir.is_empty() {
        almide_proc_q(cmd)
    } else {
        format!("{}, {}", almide_proc_q(dir), almide_proc_q(cmd))
    }
}

/// One look at the child: its status once it has exited. A terminal stop or
/// a failed look stops the child's tree and is the call's error.
fn almide_proc_bytes_poll(
    child: &mut std::process::Child,
    poll: fn(&mut std::process::Child) -> std::io::Result<AlmideChildPoll>,
    (cmd, dir): (&str, &str),
) -> Result<Option<std::process::ExitStatus>, String> {
    let operand = almide_proc_bytes_operand(cmd, dir);
    match poll(child) {
        Ok(AlmideChildPoll::Running) => Ok(None),
        Ok(AlmideChildPoll::Exited(s)) => Ok(Some(s)),
        Ok(AlmideChildPoll::TerminalStop(sig)) => {
            almide_proc_stop_tree(child);
            Err(format!(
                "process.output_bytes({operand}): the child was stopped by {sig}: it tried to use the terminal from a \
                 background process group; run terminal programs with process.run"
            ))
        }
        Err(e) => {
            almide_proc_stop_tree(child);
            Err(almide_proc_call_err("process.output_bytes", &operand, e))
        }
    }
}

/// `process.output_bytes`: `process.output` with stdin as bytes, written on a
/// thread of its own while both outputs are read, and each output kept up to
/// `limits.max` bytes (0: all). Answers the exit code, stdout, stderr and
/// whether anything was cut.
pub fn almide_proc_output_bytes(
    cmd: &str,
    args: &[impl AsRef<str>],
    dir: &str,
    stdin: &[u8],
    limits: AlmideProcBytesLimits,
    poll: fn(&mut std::process::Child) -> std::io::Result<AlmideChildPoll>,
) -> Result<(i64, std::vec::Vec<u8>, std::vec::Vec<u8>, bool), String> {
    let AlmideProcBytesLimits { timeout_ms, max } = limits;
    let call = "process.output_bytes";
    let operand = almide_proc_bytes_operand(cmd, dir);
    if max < 0 {
        return Err(format!("{call}({operand}): max is {max}, below 0"));
    }
    let mut child = almide_proc_bytes_command(cmd, args, dir, stdin).spawn().map_err(|e| almide_proc_call_err(call, &operand, e))?;
    almide_proc_take_killed(child.id());
    let capture = AlmideProcBytesCapture {
        out: std::sync::Arc::new(std::sync::Mutex::new(std::vec::Vec::new())),
        err: std::sync::Arc::new(std::sync::Mutex::new(std::vec::Vec::new())),
        cut: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let mut threads = match almide_proc_bytes_threads(&mut child, stdin, max as usize, &capture) {
        Ok(threads) => threads,
        Err(e) => {
            almide_proc_stop_tree(&mut child);
            return Err(almide_proc_call_err(call, &operand, e));
        }
    };
    let deadline = (timeout_ms > 0).then(|| std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64));
    let mut exited: Option<std::process::ExitStatus> = None;
    loop {
        if exited.is_none() {
            exited = almide_proc_bytes_poll(&mut child, poll, (cmd, dir))?;
        }
        if let Some(status) = exited.filter(|_| threads.iter().all(|t| t.is_finished())) {
            for t in threads.drain(..) {
                let _ = t.join();
            }
            let code = almide_proc_child_code(child.id(), Some(status));
            let take = |b: &std::sync::Mutex<std::vec::Vec<u8>>| std::mem::take(&mut *b.lock().unwrap_or_else(|p| p.into_inner()));
            return Ok((code, take(&capture.out), take(&capture.err), capture.cut.load(std::sync::atomic::Ordering::Relaxed)));
        }
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            almide_proc_stop_tree(&mut child);
            return Err(format!("exec timed out after {timeout_ms}ms"));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// How `process.spawn_detached` opens its log: the opener a consumer that
/// bounds the file system installs (`[permissions] fs`, C-393), which opens it
/// beneath the granted root's held descriptor, or the plain open. A refused
/// log's error holds the scope's marker, and the consumer names the path.
static ALMIDE_PROC_LOG_OPENER: std::sync::OnceLock<fn(&str) -> std::io::Result<std::fs::File>> = std::sync::OnceLock::new();

/// Install the log opener (once per process).
pub fn almide_proc_log_opener(open: fn(&str) -> std::io::Result<std::fs::File>) {
    let _ = ALMIDE_PROC_LOG_OPENER.set(open);
}

fn almide_proc_open_log(log: &str) -> std::io::Result<std::fs::File> {
    match ALMIDE_PROC_LOG_OPENER.get() {
        Some(open) => open(log),
        None => std::fs::OpenOptions::new().create(true).append(true).open(log),
    }
}

/// `process.spawn_detached`: a child in a session of its own (no
/// controlling terminal), not ours (init reaps it), its stdin empty and its
/// stdout and stderr appended to `log` (proc_detach_sys.rs). The program is
/// found as every spawn finds it (the launch `PATH`, launch_core.rs) and must
/// be an executable file, checked here so a name that runs nothing is an err
/// as a failed exec is for the other spawns. Answers the child's pid.
pub fn almide_proc_spawn_detached(
    log: &str,
    cmd: &str,
    args: &[impl AsRef<str>],
    dir: &str,
    stdin: &str,
    timeout_ms: i64,
) -> Result<i64, String> {
    let call = "process.spawn_detached";
    let operand = if dir.is_empty() { almide_proc_q(cmd) } else { format!("{}, {}", almide_proc_q(dir), almide_proc_q(cmd)) };
    if !stdin.is_empty() {
        return Err(format!("{call}({operand}): a detached child reads no stdin, so c.stdin must be empty"));
    }
    if timeout_ms != 0 {
        return Err(format!("{call}({operand}): a detached child has no deadline, so c.timeout_ms must be 0"));
    }
    let logged = || format!("{operand}, {}", almide_proc_q(log));
    // Opened once, here: a log the program could not write is this call's
    // err, and the child writes to this file whatever the path names later.
    let file = almide_proc_open_log(log).map_err(|e| almide_proc_call_err(call, &logged(), e))?;
    #[cfg(unix)]
    {
        let program = almide_rt_launch_program(cmd);
        let runnable = std::path::Path::new(&program).is_absolute() || program.to_string_lossy().contains('/');
        let found = runnable
            && std::fs::metadata(std::path::Path::new(dir).join(&program))
                .is_ok_and(|m| m.is_file() && std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0);
        if !found {
            // ENOENT, the err a failed exec of a missing program gives the other spawns.
            return Err(almide_proc_call_err(call, &operand, std::io::Error::from_raw_os_error(2)));
        }
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| std::ffi::OsStr::new(a.as_ref())).collect();
        almide_proc_detach_sys::spawn_detached(&program, &args, &file, dir).map(i64::from).map_err(|e| almide_proc_call_err(call, &operand, e))
    }
    #[cfg(not(unix))]
    {
        let second = file.try_clone().map_err(|e| almide_proc_call_err(call, &logged(), e))?;
        let mut command = almide_rt_launch_command(cmd);
        command
            .args(args.iter().map(|a| a.as_ref()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(file))
            .stderr(std::process::Stdio::from(second));
        if !dir.is_empty() {
            command.current_dir(dir);
        }
        let child = command.spawn().map_err(|e| almide_proc_call_err(call, &operand, e))?;
        Ok(child.id() as i64)
    }
}
