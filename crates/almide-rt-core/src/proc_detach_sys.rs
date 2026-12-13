// proc_detach_sys (#5128, owner ruling 2026-12-10, amended the same day):
// `process.spawn_detached`'s start in a session of its own, the one thing
// about a detached child std has no form of (Command can set a process group,
// never a session). process_core.rs includes this file, so native
// (runtime/rs/src/process.rs, through process_core) and the embedded wasm host
// (almide-wasm-run, which takes the workspace's `forbid(unsafe_code)` and
// cannot carry a copy) run the same code. tests/net_unix_core.rs fails if
// `unsafe` appears in another file of this crate or a block here lacks its
// SAFETY line.
//
// It started as a double fork; fork copies the caller's whole address space
// into the overcommit account, and inside the embedded host (wasmtime's
// reservations) a 16 GB machine refused it (ENOMEM). posix_spawn starts a
// child without that copy, on both legs.
//
// Splice discipline (lib.rs): no `crate::` paths, no `use` lines; the one
// inline `mod` carries the lint allowance.

#[cfg(unix)]
#[allow(unsafe_code)]
mod almide_proc_detach_sys {
    type CChar = std::ffi::c_char;

    /// Room for glibc's posix_spawnattr_t (336 bytes) and
    /// posix_spawn_file_actions_t (80 bytes), musl's and macOS's (a pointer),
    /// 8-byte aligned: the functions below only ever see its address.
    #[repr(C, align(8))]
    struct Opaque([u8; 512]);

    #[cfg(target_os = "macos")]
    const POSIX_SPAWN_SETSID: i16 = 0x0400;
    #[cfg(not(target_os = "macos"))]
    const POSIX_SPAWN_SETSID: i16 = 0x80;

    // SAFETY: the libc signatures of posix_spawn(3) and its attribute and
    // file-action helpers and of waitpid(2), identical on Linux (glibc, musl)
    // and macOS / BSD with the opaque types passed by pointer; only
    // spawn_detached below calls them.
    unsafe extern "C" {
        fn posix_spawnattr_init(attr: *mut Opaque) -> i32;
        fn posix_spawnattr_setflags(attr: *mut Opaque, flags: i16) -> i32;
        fn posix_spawnattr_destroy(attr: *mut Opaque) -> i32;
        fn posix_spawn_file_actions_init(fa: *mut Opaque) -> i32;
        fn posix_spawn_file_actions_adddup2(fa: *mut Opaque, fd: i32, newfd: i32) -> i32;
        fn posix_spawn_file_actions_destroy(fa: *mut Opaque) -> i32;
        fn posix_spawn(pid: *mut i32, path: *const CChar, fa: *const Opaque, attr: *const Opaque, argv: *const *mut CChar, envp: *const *mut CChar) -> i32;
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }

    /// The detach step: a shell in its own new session (POSIX_SPAWN_SETSID,
    /// so no controlling terminal) started with its stdout and stderr on the
    /// log its caller opened (never its path, which could be another file by
    /// then), that takes its stdin from /dev/null, enters `dir`, starts the
    /// program in the
    /// background (in that session, not its leader, so it can never take a
    /// terminal), writes its pid to fd 3 and ends at once. This process reaps
    /// the step; init reaps the program when it ends. No fork of this
    /// process, no thread, no zombie.
    ///
    /// `dir` enters as chdir(2) would take it: [`step_dir`] spells a relative
    /// one so that `cd` reads neither an option nor `-` (the directory before)
    /// nor looks it up along `CDPATH`, and `-P` leaves its `..` to the system.
    const STEP: &str = "dir=$1; shift; exec </dev/null || exit 125; \
        if [ -n \"$dir\" ]; then cd -P \"$dir\" || exit 126; fi; \"$@\" 3>&- & echo $! >&3";

    fn step_dir(dir: &str) -> String {
        if dir.is_empty() || dir.starts_with('/') { dir.to_string() } else { format!("./{dir}") }
    }

    fn cstr(s: &std::ffi::OsStr) -> std::io::Result<std::ffi::CString> {
        std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(s)).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))
    }

    fn check(rc: i32) -> std::io::Result<()> {
        if rc == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(rc)) }
    }

    /// Starts `program` with `args` fully detached, its output going to
    /// `log` (open for append), in `dir` when it is not empty. `program` is a path the caller
    /// has resolved and checked. Answers the program's pid.
    pub fn spawn_detached(program: &std::ffi::OsStr, args: &[&std::ffi::OsStr], log: &std::fs::File, dir: &str) -> std::io::Result<i32> {
        let mut words: Vec<std::ffi::CString> = vec![cstr("/bin/sh".as_ref())?, cstr("-c".as_ref())?, cstr(STEP.as_ref())?];
        words.push(cstr("almide-detach".as_ref())?);
        words.push(cstr(step_dir(dir).as_ref())?);
        words.push(cstr(program)?);
        for a in args {
            words.push(cstr(a)?);
        }
        let env: Vec<std::ffi::CString> = std::env::vars_os()
            .filter_map(|(k, v)| {
                let mut kv = k.into_encoded_bytes();
                kv.push(b'=');
                kv.extend_from_slice(&v.into_encoded_bytes());
                std::ffi::CString::new(kv).ok()
            })
            .collect();
        let mut argv: Vec<*mut CChar> = words.iter().map(|w| w.as_ptr() as *mut CChar).collect();
        argv.push(std::ptr::null_mut());
        let mut envp: Vec<*mut CChar> = env.iter().map(|w| w.as_ptr() as *mut CChar).collect();
        envp.push(std::ptr::null_mut());
        let (mut reader, writer) = std::io::pipe()?;
        let wfd = std::os::fd::AsRawFd::as_raw_fd(&writer);
        let lfd = std::os::fd::AsRawFd::as_raw_fd(log);
        let mut attr = Opaque([0; 512]);
        let mut fa = Opaque([0; 512]);
        // SAFETY: attr is a live, aligned buffer larger than posix_spawnattr_t.
        check(unsafe { posix_spawnattr_init(&mut attr) })?;
        // SAFETY: attr was initialized above.
        let flagged = check(unsafe { posix_spawnattr_setflags(&mut attr, POSIX_SPAWN_SETSID) });
        // SAFETY: fa is a live, aligned buffer larger than posix_spawn_file_actions_t.
        let made = flagged.and_then(|_| check(unsafe { posix_spawn_file_actions_init(&mut fa) }));
        // The log first: its descriptor may be 3, which the pipe then takes.
        let duped = made.as_ref().map_err(|e| std::io::Error::from(e.kind())).and_then(|_| {
            [(lfd, 1), (lfd, 2), (wfd, 3)].into_iter().try_for_each(|(fd, to)| {
                // SAFETY: fa was initialized; fd is the log or the pipe's write end, both open until spawn returns.
                check(unsafe { posix_spawn_file_actions_adddup2(&mut fa, fd, to) })
            })
        });
        let mut pid = 0i32;
        // SAFETY: every pointer is live for the call: the path and argv / envp
        // (null-terminated arrays of NUL-terminated strings owned above), and
        // the initialized attr and fa.
        let spawned = duped.and_then(|_| check(unsafe { posix_spawn(&mut pid, words[0].as_ptr(), &fa, &attr, argv.as_ptr(), envp.as_ptr()) }));
        if made.is_ok() {
            // SAFETY: fa was initialized and is destroyed once.
            unsafe { posix_spawn_file_actions_destroy(&mut fa) };
        }
        // SAFETY: attr was initialized and is destroyed once.
        unsafe { posix_spawnattr_destroy(&mut attr) };
        drop(writer);
        spawned?;
        let mut text = String::new();
        let read = std::io::Read::read_to_string(&mut reader, &mut text);
        let mut status = 0i32;
        // SAFETY: pid is the step this call just started, ours to reap once.
        while unsafe { waitpid(pid, &mut status, 0) } < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {}
        read?;
        text.trim().parse::<i32>().map_err(|_| match (status >> 8) & 0xff {
            126 => std::io::Error::new(std::io::ErrorKind::NotFound, format!("cannot enter the directory {dir:?}")),
            _ => std::io::Error::other("the detach step ended without starting the program"),
        })
    }
}
