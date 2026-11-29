// net_unix_core (#3620): net's local half — Unix-domain stream sockets, the
// descriptors they carry beside their bytes (SCM_RIGHTS), and the
// shared-memory files such descriptors usually point at; the floor of
// Wayland, X11's shm extension, PipeWire and D-Bus fd passing. ONE source for
// two consumers, as net_core is for tcp:
//
// - runtime/rs/src/net.rs `include!`s this file verbatim and keeps one
//   `AlmideUnixTables` per thread, so the native `almide_rt_net_unix_*` and
//   `almide_rt_net_shm_*` intrinsics are thin wrappers over these methods;
// - almide-wasm-run links this crate and keeps one table per run for the
//   embedded host's interim ops 104..=116 (dropped with the run, which closes
//   every descriptor, as process exit does natively).
//
// Descriptors are the RAW OS numbers, on both legs: a descriptor is what
// crosses to the peer, and one received from it is a number the program
// passes on. The table holds every descriptor the program was given (opened
// here or received — at most MAX_FDS untaken per socket, the rest closed on
// receipt, #4124), each as an `OwnedFd`, and a call naming any other
// number — never issued, a standard stream, closed — is refused before any
// system call. That is what keeps a guest on the embedded host from reaching
// the host's own descriptors, and native answers the same by construction.
// Every descriptor is close-on-exec.
//
// The four syscalls std has no safe form of live in net_unix_sys.rs, the
// crate's one sanctioned `unsafe` module; this file is safe code.
//
// Splice discipline (lib.rs): no `crate::` paths, no `mod`, no `use` lines.

include!("net_unix_sys.rs");

/// `[permissions] fs` over a socket path (C-393, #4832): the decision a
/// consumer that bounds the file system installs — the embedded host's
/// scope; natively the guard wraps the call before it gets here. A path it
/// refuses is answered with its refusal before any socket is created. The
/// bind and connect are then made on the path as given, not beneath a held
/// descriptor: a socket address is a path the kernel resolves again.
static ALMIDE_UNIX_PATH_GATE: std::sync::OnceLock<fn(&str) -> Result<(), String>> = std::sync::OnceLock::new();

/// Install the socket path decision (once per process).
pub fn almide_unix_path_gate(gate: fn(&str) -> Result<(), String>) {
    let _ = ALMIDE_UNIX_PATH_GATE.set(gate);
}

fn almide_unix_path_admitted(path: &str) -> Result<(), String> {
    ALMIDE_UNIX_PATH_GATE.get().map_or(Ok(()), |gate| gate(path))
}

/// The descriptors one run (embedded) or one thread (native) holds, and the
/// ones each socket received that the program has not taken yet.
#[derive(Default)]
pub struct AlmideUnixTables {
    #[cfg(unix)]
    held: std::collections::BTreeMap<i64, std::os::fd::OwnedFd>,
    #[cfg(unix)]
    received: std::collections::BTreeMap<i64, std::collections::VecDeque<i64>>,
}

#[cfg(unix)]
fn almide_unix_timeout(ms: i64) -> i32 {
    if ms < 0 { -1 } else { ms.min(i64::from(i32::MAX)) as i32 }
}

/// Retry `f` while the call was interrupted by a signal.
#[cfg(unix)]
fn almide_unix_retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    loop {
        match f() {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            r => return r,
        }
    }
}

// The descriptors this thread came to hold while an `http.serve` handler
// runs on it (#4203) — per thread, as for tcp (net_core.rs).
thread_local! {
    static ALMIDE_UNIX_REQUEST: std::cell::RefCell<Option<std::vec::Vec<i64>>> = const { std::cell::RefCell::new(None) };
}

#[cfg_attr(not(unix), allow(dead_code))]
fn almide_unix_note(fd: i64) {
    ALMIDE_UNIX_REQUEST.with(|r| {
        if let Some(log) = r.borrow_mut().as_mut() {
            log.push(fd);
        }
    });
}

/// Start recording this thread's descriptors (a handler call begins).
pub fn almide_unix_request_begin() {
    ALMIDE_UNIX_REQUEST.with(|r| *r.borrow_mut() = Some(std::vec::Vec::new()));
}

/// Whether this thread is recording.
pub fn almide_unix_request_active() -> bool {
    ALMIDE_UNIX_REQUEST.with(|r| r.borrow().is_some())
}

/// Stop recording; answers what this thread came to hold since the begin.
pub fn almide_unix_request_end() -> std::vec::Vec<i64> {
    ALMIDE_UNIX_REQUEST.with(|r| r.borrow_mut().take().unwrap_or_default())
}

#[cfg(unix)]
impl AlmideUnixTables {
    /// How many descriptors the table holds.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    fn hold(&mut self, fd: std::os::fd::OwnedFd) -> i64 {
        let n = i64::from(std::os::fd::AsRawFd::as_raw_fd(&fd));
        self.held.insert(n, fd);
        almide_unix_note(n);
        n
    }

    /// Close each descriptor in `fds` the table still holds (#4203: what an
    /// aborted handler came to hold and left open). Answers how many.
    pub fn close_held(&mut self, fds: &[i64]) -> usize {
        let mut n = 0;
        for fd in fds {
            if self.held.contains_key(fd) {
                let _ = self.unix_close(*fd);
                n += 1;
            }
        }
        n
    }

    /// `fd` itself when the table holds it; else the err naming `call`.
    fn check(&self, call: &'static str, fd: i64) -> Result<i64, String> {
        if fd < 0 || fd > i64::from(i32::MAX) {
            return Err(format!("{call}: not a file descriptor: {fd}"));
        }
        if !self.held.contains_key(&fd) {
            return Err(format!("{call}: descriptor {fd} is not open in this program"));
        }
        Ok(fd)
    }

    fn borrow(&self, fd: i64) -> std::os::fd::BorrowedFd<'_> {
        std::os::fd::AsFd::as_fd(&self.held[&fd])
    }

    /// Run `f` on the held descriptor `fd` viewed as a `T` (a listener, a
    /// file), then hold it again.
    fn with_as<T, R>(&mut self, call: &'static str, fd: i64, f: impl FnOnce(&T) -> R) -> Result<R, String>
    where
        T: From<std::os::fd::OwnedFd>,
        std::os::fd::OwnedFd: From<T>,
    {
        let fd = self.check(call, fd)?;
        let owned = self.held.remove(&fd).ok_or_else(|| format!("{call}: descriptor {fd} is not open in this program"))?;
        let t = T::from(owned);
        let r = f(&t);
        self.held.insert(fd, std::os::fd::OwnedFd::from(t));
        Ok(r)
    }

    /// Connect a stream socket to the listener at `path`; its descriptor.
    pub fn unix_connect(&mut self, path: &str) -> Result<i64, String> {
        almide_unix_path_admitted(path)?;
        let s = std::os::unix::net::UnixStream::connect(path).map_err(|e| format!("unix_connect({}): {e}", almide_rt_errtext_escape(path)))?;
        Ok(self.hold(std::os::fd::OwnedFd::from(s)))
    }

    /// Listen for stream connections at `path` (which must not exist yet).
    pub fn unix_listen(&mut self, path: &str) -> Result<i64, String> {
        almide_unix_path_admitted(path)?;
        let l = std::os::unix::net::UnixListener::bind(path).map_err(|e| format!("unix_listen({}): {e}", almide_rt_errtext_escape(path)))?;
        Ok(self.hold(std::os::fd::OwnedFd::from(l)))
    }

    /// Wait for the next connection on `listener`; the connected descriptor.
    pub fn unix_accept(&mut self, listener: i64) -> Result<i64, String> {
        let r = self.with_as("unix_accept", listener, |l: &std::os::unix::net::UnixListener| l.accept())?;
        let (s, _) = r.map_err(|e| format!("unix_accept: {e}"))?;
        Ok(self.hold(std::os::fd::OwnedFd::from(s)))
    }

    /// Send all of `data`, the descriptors `fds` riding with its first byte.
    pub fn unix_send(&mut self, sock: i64, data: &[u8], fds: &[i64]) -> Result<(), String> {
        let sock = self.check("unix_send", sock)?;
        if fds.len() > almide_unix_sys::MAX_FDS {
            return Err(format!("unix_send: {} descriptors in one message (at most {})", fds.len(), almide_unix_sys::MAX_FDS));
        }
        if fds.is_empty() && data.is_empty() {
            return Ok(());
        }
        for &f in fds {
            self.check("unix_send", f)?;
        }
        let riders: std::vec::Vec<_> = fds.iter().map(|f| self.borrow(*f)).collect();
        let s = self.borrow(sock);
        let mut sent = almide_unix_retry(|| almide_unix_sys::send(&s, data, &riders)).map_err(|e| format!("unix_send: {e}"))?;
        while sent < data.len() {
            sent += almide_unix_retry(|| almide_unix_sys::send(&s, &data[sent..], &[])).map_err(|e| format!("unix_send: {e}"))?;
        }
        Ok(())
    }

    /// Up to `max` bytes — at most 64 KiB per call, the buffer is never `max`
    /// itself (#4123) — blocking until some arrive; empty once the peer
    /// closed. Descriptors that came with them wait for `unix_take_fds`, at
    /// most `MAX_FDS` per socket (#4124): one that arrives while that many
    /// wait untaken is closed on receipt and never held, so a peer cannot
    /// fill the program's descriptor table through a socket it only reads.
    pub fn unix_recv(&mut self, sock: i64, max: i64) -> Result<AlmideList<u8>, String> {
        let sock = self.check("unix_recv", sock)?;
        let mut buf = almide_list![0u8; (max.max(0) as usize).min(ALMIDE_UNIX_RECV_CHUNK)];
        let s = self.borrow(sock);
        let (n, fds) = almide_unix_retry(|| almide_unix_sys::recv(&s, &mut buf)).map_err(|e| format!("unix_recv: {e}"))?;
        let waiting = self.received.get(&sock).map_or(0, |q| q.len());
        let room = almide_unix_sys::MAX_FDS.saturating_sub(waiting);
        // `fds` beyond the room drop here: their OwnedFd closes them.
        let got: std::vec::Vec<i64> = fds.into_iter().take(room).map(|f| self.hold(f)).collect();
        if !got.is_empty() {
            self.received.entry(sock).or_default().extend(got);
        }
        buf.truncate(n);
        Ok(buf)
    }

    /// The descriptors received on `sock` so far and not yet taken, oldest
    /// first; they stay held, now the program's to use and close.
    pub fn unix_take_fds(&mut self, sock: i64) -> AlmideList<i64> {
        self.received.remove(&sock).map(|q| q.into_iter().collect()).unwrap_or_default()
    }

    /// Queue on `sock` the descriptors another table received for it, under
    /// the same bound `unix_recv` keeps (#4124): at most `MAX_FDS` wait
    /// untaken, and each one past that is closed here (its held entry is
    /// dropped), never queued. A host that runs a call on a scratch table and
    /// merges the result back (#4199) merges through this, so the scratch
    /// table's empty backlog cannot lift the bound.
    pub fn absorb_received(&mut self, sock: i64, fds: impl IntoIterator<Item = i64>) {
        let waiting = self.received.get(&sock).map_or(0, |q| q.len());
        let mut fds = fds.into_iter();
        let keep: std::vec::Vec<i64> = fds.by_ref().take(almide_unix_sys::MAX_FDS.saturating_sub(waiting)).collect();
        for n in fds {
            self.held.remove(&n);
        }
        if !keep.is_empty() {
            self.received.entry(sock).or_default().extend(keep);
        }
    }

    /// Whether `fd` has something to read (data, a connection, or the peer's
    /// close) within `timeout_ms` milliseconds; 0 checks without waiting, a
    /// negative timeout waits as long as it takes.
    pub fn unix_poll(&mut self, fd: i64, timeout_ms: i64) -> Result<bool, String> {
        let fd = self.check("unix_poll", fd)?;
        let b = [self.borrow(fd)];
        let ready = almide_unix_retry(|| almide_unix_sys::readable(&b, almide_unix_timeout(timeout_ms)))
            .map_err(|e| format!("unix_poll: {e}"))?;
        Ok(ready[0])
    }

    /// The descriptors among `fds` that have something to read within
    /// `timeout_ms` milliseconds, in the order given; empty when none did.
    pub fn unix_wait(&mut self, fds: &[i64], timeout_ms: i64) -> Result<AlmideList<i64>, String> {
        for &f in fds {
            self.check("unix_wait", f)?;
        }
        let b: std::vec::Vec<_> = fds.iter().map(|f| self.borrow(*f)).collect();
        let ready = almide_unix_retry(|| almide_unix_sys::readable(&b, almide_unix_timeout(timeout_ms)))
            .map_err(|e| format!("unix_wait: {e}"))?;
        Ok(fds.iter().zip(ready).filter(|(_, r)| *r).map(|(f, _)| *f).collect())
    }

    /// Close a descriptor the program holds. A socket's received descriptors
    /// that were never taken close with it.
    pub fn unix_close(&mut self, fd: i64) -> Result<(), String> {
        let fd = self.check("unix_close", fd)?;
        self.held.remove(&fd);
        for f in self.received.remove(&fd).unwrap_or_default() {
            self.held.remove(&f);
        }
        for q in self.received.values_mut() {
            q.retain(|f| *f != fd);
        }
        Ok(())
    }

    /// A new shared-memory file of `size` bytes, zero-filled, with no name
    /// left in any directory: its descriptor, to write into and pass on.
    pub fn shm_create(&mut self, size: i64) -> Result<i64, String> {
        // C-393: judged by the directory its file is made in, before anything
        // is made (natively the `@fs_shm_dir` guard wraps the call first).
        almide_unix_path_admitted(&almide_shm_dir().to_string_lossy())?;
        if size < 0 {
            return Err(format!("shm_create: negative size {size}"));
        }
        let file = almide_shm_open().map_err(|e| format!("shm_create({size}): {e}"))?;
        file.set_len(size as u64).map_err(|e| format!("shm_create({size}): {e}"))?;
        Ok(self.hold(std::os::fd::OwnedFd::from(file)))
    }

    /// Grow or shrink the shared-memory file `fd` to `size` bytes.
    pub fn shm_resize(&mut self, fd: i64, size: i64) -> Result<(), String> {
        self.check("shm_resize", fd)?;
        if size < 0 {
            return Err(format!("shm_resize: negative size {size}"));
        }
        self.with_as("shm_resize", fd, |f: &std::fs::File| f.set_len(size as u64))?
            .map_err(|e| format!("shm_resize: {e}"))
    }

    /// Write `data` into the shared-memory file `fd` at byte `offset`, inside
    /// its current size. A negative offset or a write past the end is the
    /// `unix.shm_write:` refusal, which `unix.shm_write` turns into an abort
    /// (an out-of-range write is a program error, R-unix-01); growing the file
    /// is `shm_resize`'s job.
    pub fn shm_write(&mut self, fd: i64, offset: i64, data: &[u8]) -> Result<(), String> {
        self.check("shm_write", fd)?;
        if offset < 0 {
            return Err(format!("unix.shm_write: negative offset {offset}"));
        }
        self.with_as("shm_write", fd, |f: &std::fs::File| {
            // The bound is a shared-memory FILE's size; any other descriptor
            // (a socket) is left to the OS, which refuses the write.
            let meta = f.metadata()?;
            let size = meta.len();
            let end = (offset as u64).checked_add(data.len() as u64);
            if meta.is_file() && end.is_none_or(|e| e > size) {
                return Ok(Err(format!(
                    "unix.shm_write: {} bytes at offset {offset} run past the end of the {size}-byte file",
                    data.len()
                )));
            }
            std::os::unix::fs::FileExt::write_all_at(f, data, offset as u64).map(Ok)
        })?
            .map_err(|e| format!("shm_write: {e}"))?
    }

    /// Up to `len` bytes of the file `fd` from byte `offset` (fewer at its end).
    pub fn shm_read(&mut self, fd: i64, offset: i64, len: i64) -> Result<AlmideList<u8>, String> {
        self.check("shm_read", fd)?;
        if offset < 0 || len < 0 {
            return Err(format!("shm_read: negative offset or length ({offset}, {len})"));
        }
        self.with_as("shm_read", fd, |f: &std::fs::File| almide_shm_read_at(f, offset as u64, len as usize))?
            .map_err(|e| format!("shm_read: {e}"))
    }
}

/// A shared-memory region's backing file: storage NO path names (#4850).
/// `[permissions] fs` bounds the paths a program reaches; a region is not
/// one, so its file is never reachable by a path, the program's or another
/// user's. Linux: an unnamed `O_TMPFILE` inode in the session's runtime
/// directory (a tmpfs), else the temp dir. Elsewhere: a fresh 0700 directory,
/// the file made in it, both unlinked at once.
#[cfg(unix)]
fn almide_shm_open() -> std::io::Result<std::fs::File> {
    almide_shm_open_in(&almide_shm_dir())
}

/// The directory a shared-memory region's file is made in: the session's
/// runtime directory when `$XDG_RUNTIME_DIR` names one, else the temp dir.
/// `[permissions] fs` judges `unix.shm_create` by it (C-393).
pub fn almide_shm_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from)
        .filter(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// O_TMPFILE = __O_TMPFILE | O_DIRECTORY. O_DIRECTORY is per arch (uapi
/// asm/fcntl.h): 0o40000 on arm, aarch64 and powerpc, where 0o200000 is
/// O_DIRECT, and 0o200000 elsewhere. tests/net_shm_backing.rs holds it to
/// `libc::O_TMPFILE` for the target it is built for.
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64")))]
#[doc(hidden)]
pub const ALMIDE_O_TMPFILE: i32 = 0o20_040_000;
#[cfg(all(target_os = "linux", not(any(target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64"))))]
#[doc(hidden)]
pub const ALMIDE_O_TMPFILE: i32 = 0o20_200_000;

#[cfg(target_os = "linux")]
#[doc(hidden)]
pub fn almide_shm_open_in(dir: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).write(true).custom_flags(ALMIDE_O_TMPFILE).mode(0o600).open(dir)
}

#[cfg(all(unix, not(target_os = "linux")))]
#[doc(hidden)]
pub fn almide_shm_open_in(dir: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    for attempt in 0..16u32 {
        let private = dir.join(format!("almide-shm-{}-{}-{}", std::process::id(), stamp, attempt));
        match std::fs::DirBuilder::new().mode(0o700).create(&private) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let path = private.join("region");
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&private);
        return file;
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free name"))
}

/// The most one `unix_recv` or one `shm_read` step takes into memory (#4123).
#[cfg(unix)]
const ALMIDE_UNIX_RECV_CHUNK: usize = 64 * 1024;

/// Up to `len` bytes from `offset`, the answer growing with the bytes the file
/// has (#4123): allocating the program's `len` up front aborted the process
/// on a huge one.
#[cfg(unix)]
fn almide_shm_read_at(f: &std::fs::File, offset: u64, len: usize) -> std::io::Result<AlmideList<u8>> {
    let mut chunk = ::std::vec![0u8; len.min(ALMIDE_UNIX_RECV_CHUNK)];
    let mut buf = AlmideList::new();
    while buf.len() < len {
        let want = (len - buf.len()).min(chunk.len());
        match almide_unix_retry(|| std::os::unix::fs::FileExt::read_at(f, &mut chunk[..want], offset + buf.len() as u64))? {
            0 => break,
            n => buf.extend_from_slice(&chunk[..n]),
        }
    }
    Ok(buf)
}

/// Off Unix there is nothing to hold: every call is the platform err.
#[cfg(not(unix))]
impl AlmideUnixTables {
    fn unsupported<T>(call: &'static str) -> Result<T, String> {
        Err(format!("{call}: Unix-domain sockets and shared-memory files need a Unix platform"))
    }
    pub fn held(&self) -> usize { 0 }
    pub fn close_held(&mut self, _: &[i64]) -> usize { 0 }
    pub fn unix_connect(&mut self, _: &str) -> Result<i64, String> { Self::unsupported("unix_connect") }
    pub fn unix_listen(&mut self, _: &str) -> Result<i64, String> { Self::unsupported("unix_listen") }
    pub fn unix_accept(&mut self, _: i64) -> Result<i64, String> { Self::unsupported("unix_accept") }
    pub fn unix_send(&mut self, _: i64, _: &[u8], _: &[i64]) -> Result<(), String> { Self::unsupported("unix_send") }
    pub fn unix_recv(&mut self, _: i64, _: i64) -> Result<AlmideList<u8>, String> { Self::unsupported("unix_recv") }
    pub fn unix_take_fds(&mut self, _: i64) -> AlmideList<i64> { AlmideList::new() }
    pub fn unix_poll(&mut self, _: i64, _: i64) -> Result<bool, String> { Self::unsupported("unix_poll") }
    pub fn unix_wait(&mut self, _: &[i64], _: i64) -> Result<AlmideList<i64>, String> { Self::unsupported("unix_wait") }
    pub fn unix_close(&mut self, _: i64) -> Result<(), String> { Self::unsupported("unix_close") }
    pub fn shm_create(&mut self, _: i64) -> Result<i64, String> { Self::unsupported("shm_create") }
    pub fn shm_resize(&mut self, _: i64, _: i64) -> Result<(), String> { Self::unsupported("shm_resize") }
    pub fn shm_write(&mut self, _: i64, _: i64, _: &[u8]) -> Result<(), String> { Self::unsupported("shm_write") }
    pub fn shm_read(&mut self, _: i64, _: i64, _: i64) -> Result<AlmideList<u8>, String> { Self::unsupported("shm_read") }
}
