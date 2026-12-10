// proc_detach_sys (#5128, owner ruling 2026-12-10): `process.spawn_detached`'s
// double fork, the one thing about a detached child std has no safe form of —
// a new session (setsid) and a second fork in the child before it execs.
// process_core.rs includes this file, so native (runtime/rs/src/process.rs,
// through process_core) and the embedded wasm host (almide-wasm-run, which
// takes the workspace's `forbid(unsafe_code)` and cannot carry a copy) run
// the same code. These lines were sys.rs's until the embedded host served the
// function; tests/net_unix_core.rs fails if `unsafe` appears in another file
// of this crate or a block here lacks its SAFETY line.
//
// Splice discipline (lib.rs): no `crate::` paths, no `use` lines; the one
// inline `mod` carries the lint allowance.

#[cfg(unix)]
#[allow(unsafe_code)]
mod almide_proc_detach_sys {
    // SAFETY: the libc signatures of setsid(2), fork(2), write(2) and
    // _exit(2), identical on Linux and macOS / BSD; only the wrappers below
    // call them.
    unsafe extern "C" {
        fn setsid() -> i32;
        fn fork() -> i32;
        fn write(fd: i32, buf: *const u8, count: usize) -> isize;
        fn _exit(status: i32) -> !;
    }

    /// Starts `command` fully detached: the classic double fork. The child
    /// std forks runs `detach_in_child` before its exec: it starts a new
    /// session (no controlling terminal, its own process group), forks the
    /// grandchild, writes the grandchild's pid to a pipe and ends at once; the
    /// grandchild returns to std and execs the program. This process reaps
    /// the child right away, and init reaps the grandchild when it ends, so no
    /// zombie and no thread is left here. A grandchild that cannot exec
    /// reports it through std's own exec-error pipe, which it inherits, so
    /// `spawn` still answers that err. Answers the grandchild's pid.
    pub fn spawn_detached(command: &mut std::process::Command) -> std::io::Result<i32> {
        let (mut reader, writer) = std::io::pipe()?;
        let fd = std::os::fd::AsRawFd::as_raw_fd(&writer);
        // SAFETY: pre_exec's closure runs in the forked child before exec, and
        // detach_in_child calls only async-signal-safe functions (setsid,
        // fork, write, _exit) and touches no lock or allocation.
        unsafe { std::os::unix::process::CommandExt::pre_exec(command, move || detach_in_child(fd)) };
        let mut middle = command.spawn()?;
        drop(writer);
        let _ = middle.wait();
        let mut pid = [0u8; 4];
        std::io::Read::read_exact(&mut reader, &mut pid)?;
        Ok(i32::from_ne_bytes(pid))
    }

    /// The forked child's half of [`spawn_detached`].
    fn detach_in_child(fd: i32) -> std::io::Result<()> {
        // SAFETY: setsid takes nothing and touches no memory of ours; fork
        // runs only once setsid succeeded, in a child that runs only
        // async-signal-safe code until exec (the grandchild) or _exit (this
        // child). Either failure is -1 with its own errno.
        let pid = unsafe { if setsid() < 0 { -1 } else { fork() } };
        if pid < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if pid > 0 {
            let bytes = pid.to_ne_bytes();
            // SAFETY: four bytes of a local array to the pipe's write end,
            // which this process holds open, then _exit, which runs no atexit
            // handler and flushes nothing of the parent's.
            unsafe { write(fd, bytes.as_ptr(), bytes.len()); _exit(0) }
        }
        Ok(())
    }
}
