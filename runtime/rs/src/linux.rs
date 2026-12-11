// linux — a Linux system's first process (ADR-0044, #5140, #5141): native only,
// declared `@targets(linux)` in stdlib/linux.almd, so no other build carries a
// call to it.
//
// No `unsafe`: the system calls are rustix's safe wrappers, and the signal
// handlers go through sys.rs, the runtime's one foreign-call file. No panic
// either: a process 1 that panics takes the kernel with it, so every failure
// is an err and a poisoned lock is read through.

#[cfg(target_os = "linux")]
mod almide_linux {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::os::unix::net::UnixStream;

    use super::almide_rt_sys_ffi::{set_signal, Disposition};

    const SIGCHLD: i32 = 17;
    /// What a person or a machine manager sends to stop or to nudge what runs:
    /// SIGHUP, SIGINT, SIGQUIT, SIGUSR1, SIGUSR2, SIGTERM. The numbers are
    /// Linux's on every architecture Rust has a Linux target for but MIPS and
    /// SPARC.
    const PASSED_ON: [i32; 6] = [1, 2, 3, 10, 12, 15];

    /// The signals that came and were not passed on yet, bit `n` for signal
    /// `n`, and the stream whose other end a waiter reads: the handler sets
    /// one and wakes the other. Handlers, and not a signal mask with
    /// sigwaitinfo, because a mask is one thread's: a second thread would
    /// take a signal this one blocks.
    static CAME: AtomicU32 = AtomicU32::new(0);
    static WAKE: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();

    struct Workload {
        pid: rustix::process::Pid,
        /// Each signal handled for it and what it did before.
        before: Vec<(i32, Disposition)>,
    }
    static WORKLOAD: Mutex<Option<Workload>> = Mutex::new(None);

    /// Runs in signal context: an atomic, and write(2) on a socket that never
    /// blocks. rustix makes the system call itself and leaves the interrupted
    /// code's errno alone.
    extern "C" fn came(signal: i32) {
        CAME.fetch_or(1 << signal, Ordering::SeqCst);
        if let Some((_, wake)) = WAKE.get() {
            let _ = rustix::io::write(wake, &[0]);
        }
    }

    fn wake_pair() -> std::io::Result<&'static (UnixStream, UnixStream)> {
        if WAKE.get().is_none() {
            let (wait, wake) = UnixStream::pair()?;
            wait.set_nonblocking(true)?;
            wake.set_nonblocking(true)?;
            let _ = WAKE.set((wait, wake));
        }
        WAKE.get().ok_or_else(|| std::io::Error::other("no wake stream"))
    }

    fn workload() -> std::sync::MutexGuard<'static, Option<Workload>> {
        WORKLOAD.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Handles SIGCHLD and the signals passed on, but those this process
    /// ignores: an ignored signal stays ignored by the workload too.
    fn handle() -> Vec<(i32, Disposition)> {
        let mut before = Vec::new();
        for signal in PASSED_ON.into_iter().chain([SIGCHLD]) {
            let was = set_signal(signal, Disposition::handler(came));
            if was == Disposition::IGNORE && signal != SIGCHLD {
                set_signal(signal, was);
            } else {
                before.push((signal, was));
            }
        }
        before
    }

    fn unhandle(before: Vec<(i32, Disposition)>) {
        for (signal, was) in before {
            set_signal(signal, was);
        }
    }

    pub fn start(program: &str, args: &[impl AsRef<std::ffi::OsStr>]) -> std::io::Result<i64> {
        let mut running = workload();
        if let Some(w) = running.as_ref() {
            return Err(std::io::Error::other(format!("the workload {} is still running", w.pid)));
        }
        wake_pair()?;
        rustix::process::set_child_subreaper(Some(rustix::process::getpid()))?;
        CAME.store(0, Ordering::SeqCst);
        // Handled before the start, so that a signal between the two is kept
        // for the workload. Its own start puts each one back to its default.
        let before = handle();
        let started = super::almide_rt_launch_command(program).args(args).spawn();
        let pid = started.and_then(|child| {
            rustix::process::Pid::from_raw(child.id() as i32).ok_or_else(|| std::io::Error::other("the child has no pid"))
        });
        match pid {
            Ok(pid) => {
                *running = Some(Workload { pid, before });
                Ok(i64::from(pid.as_raw_nonzero().get()))
            }
            Err(e) => {
                unhandle(before);
                let _ = rustix::process::set_child_subreaper(None);
                Err(e)
            }
        }
    }

    /// The workload's exit code, or -1 when `timeout_ms` passed first.
    pub fn wait(timeout_ms: i64) -> std::io::Result<i64> {
        let mut running = workload();
        let Some(w) = running.as_ref() else {
            return Err(std::io::Error::other("no workload is running"));
        };
        let deadline = match u64::try_from(timeout_ms) {
            Err(_) => return Err(std::io::Error::other(format!("the time limit {timeout_ms} is negative"))),
            Ok(0) => None,
            Ok(ms) => std::time::Instant::now().checked_add(std::time::Duration::from_millis(ms)),
        };
        let code = loop {
            let signals = CAME.swap(0, Ordering::SeqCst);
            for signal in PASSED_ON.into_iter().filter(|s| signals & (1 << s) != 0) {
                let _ = super::almide_rt_sys_ffi::send_signal(w.pid.as_raw_nonzero().get(), signal);
            }
            match reap(w.pid) {
                Ok(None) => {}
                Ok(Some(code)) => break Ok(code),
                Err(e) => break Err(std::io::Error::from(e)),
            }
            if !sleep(deadline)? {
                return Ok(-1);
            }
        };
        if let Some(w) = running.take() {
            unhandle(w.before);
        }
        code
    }

    /// Waits for every child that has ended; the workload's exit code once it
    /// is among them.
    fn reap(workload: rustix::process::Pid) -> rustix::io::Result<Option<i64>> {
        loop {
            match rustix::process::wait(rustix::process::WaitOptions::NOHANG) {
                Ok(None) => return Ok(None),
                Ok(Some((pid, status))) if pid == workload => return Ok(Some(i64::from(exit_code(status)))),
                Ok(Some(_)) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// As a shell reports it: the code, or 128 and the signal that ended it.
    fn exit_code(status: rustix::process::WaitStatus) -> i32 {
        status.exit_status().or_else(|| status.terminating_signal().map(|s| 128 + s)).unwrap_or(255)
    }

    /// Sleeps until a handler wakes it; false when `deadline` passed first.
    fn sleep(deadline: Option<std::time::Instant>) -> std::io::Result<bool> {
        let (wait, _) = wake_pair()?;
        let left = match deadline {
            None => None,
            Some(at) => match at.checked_duration_since(std::time::Instant::now()) {
                None => return Ok(false),
                Some(left) => rustix::time::Timespec::try_from(left).ok(),
            },
        };
        let mut polled = [rustix::event::PollFd::new(wait, rustix::event::PollFlags::IN)];
        match rustix::event::poll(&mut polled, left.as_ref()) {
            Ok(0) => return Ok(false),
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
        // What woke it is in CAME; the bytes only say that something came.
        let mut bytes = [0u8; 64];
        while matches!(std::io::Read::read(&mut &*wait, &mut bytes), Ok(n) if n == bytes.len()) {}
        Ok(true)
    }

    pub fn power_off() -> std::io::Result<()> {
        if std::process::id() != 1 {
            return Err(std::io::Error::other(format!("only process 1 may power the machine off, and this is process {}", std::process::id())));
        }
        rustix::fs::sync();
        Ok(rustix::system::reboot(rustix::system::RebootCommand::PowerOff)?)
    }

    pub fn since_boot_ns() -> i64 {
        let now = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
        (now.tv_sec as i64).saturating_mul(1_000_000_000).saturating_add(now.tv_nsec as i64)
    }

    pub fn mount(source: &str, target: &str, fstype: &str, flags: i64, data: &str) -> std::io::Result<()> {
        let data = std::ffi::CString::new(data)?;
        let flags = rustix::mount::MountFlags::from_bits_truncate(flags as u32);
        Ok(rustix::mount::mount(source, target, fstype, flags, data.as_c_str())?)
    }

    // ── rtnetlink(7): one request, one acknowledgement ──

    const NLMSG_ERROR: u16 = 2;
    const NLM_F_REQUEST_ACK: u16 = 1 | 4;
    const NLM_F_REPLACE_CREATE: u16 = 0x100 | 0x400;
    const RTM_NEWLINK: u16 = 16;
    const RTM_NEWADDR: u16 = 20;
    const RTM_NEWROUTE: u16 = 24;
    const IFF_UP: u32 = 1;
    const IFA_ADDRESS: u16 = 1;
    const IFA_LOCAL: u16 = 2;
    const IFA_BROADCAST: u16 = 4;
    const RTA_OIF: u16 = 4;
    const RTA_GATEWAY: u16 = 5;
    const HEADER: usize = 16;

    struct Route(rustix::fd::OwnedFd);

    impl Route {
        fn open() -> rustix::io::Result<Route> {
            use rustix::net::{socket_with, AddressFamily, SocketFlags, SocketType};
            // No protocol is 0, which is NETLINK_ROUTE.
            socket_with(AddressFamily::NETLINK, SocketType::RAW, SocketFlags::CLOEXEC, None).map(Route)
        }

        fn index(&self, interface: &str) -> rustix::io::Result<u32> {
            rustix::net::netdevice::name_to_index(&self.0, interface)
        }

        fn ask(&self, kind: u16, flags: u16, body: &[u8]) -> std::io::Result<()> {
            let mut message = Vec::with_capacity(HEADER + body.len());
            message.extend_from_slice(&((HEADER + body.len()) as u32).to_ne_bytes());
            message.extend_from_slice(&kind.to_ne_bytes());
            message.extend_from_slice(&(NLM_F_REQUEST_ACK | flags).to_ne_bytes());
            message.extend_from_slice(&[0; 8]); // sequence and port: one request on a socket of its own
            message.extend_from_slice(body);
            rustix::net::send(&self.0, &message, rustix::net::SendFlags::empty())?;
            let mut answer = [0u8; 4096];
            let (n, _) = rustix::net::recv(&self.0, &mut answer[..], rustix::net::RecvFlags::empty())?;
            let answer = &answer[..n.min(4096)];
            match (answer.get(4..6), answer.get(HEADER..HEADER + 4)) {
                (Some(kind), Some(errno)) if kind == NLMSG_ERROR.to_ne_bytes() => {
                    match i32::from_ne_bytes([errno[0], errno[1], errno[2], errno[3]]) {
                        0 => Ok(()),
                        e => Err(std::io::Error::from_raw_os_error(e.saturating_neg())),
                    }
                }
                _ => Err(std::io::Error::other("the kernel's answer is not an acknowledgement")),
            }
        }
    }

    /// One attribute (`struct rtattr`), padded to 4 bytes.
    fn attribute(out: &mut Vec<u8>, kind: u16, value: &[u8]) {
        out.extend_from_slice(&((4 + value.len()) as u16).to_ne_bytes());
        out.extend_from_slice(&kind.to_ne_bytes());
        out.extend_from_slice(value);
        out.resize(out.len().next_multiple_of(4), 0);
    }

    /// The address family and the address's bytes.
    fn bytes_of(address: &str) -> std::io::Result<(u8, Vec<u8>)> {
        match address.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(a)) => Ok((2, a.octets().to_vec())),
            Ok(std::net::IpAddr::V6(a)) => Ok((10, a.octets().to_vec())),
            Err(e) => Err(std::io::Error::other(format!("{address:?}: {e}"))),
        }
    }

    pub fn interface_up(interface: &str) -> std::io::Result<()> {
        let route = Route::open()?;
        // struct ifinfomsg: family, pad, type, index, flags, change mask.
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&route.index(interface)?.to_ne_bytes());
        body.extend_from_slice(&IFF_UP.to_ne_bytes());
        body.extend_from_slice(&IFF_UP.to_ne_bytes());
        route.ask(RTM_NEWLINK, 0, &body)
    }

    pub fn add_address(interface: &str, address: &str, prefix: i64) -> std::io::Result<()> {
        let (family, bytes) = bytes_of(address)?;
        let bits = bytes.len() as i64 * 8;
        if !(0..=bits).contains(&prefix) {
            return Err(std::io::Error::other(format!("the prefix {prefix} is not 0 to {bits}")));
        }
        let route = Route::open()?;
        // struct ifaddrmsg: family, prefix, flags, scope, index.
        let mut body = vec![family, prefix as u8, 0, 0];
        body.extend_from_slice(&route.index(interface)?.to_ne_bytes());
        attribute(&mut body, IFA_LOCAL, &bytes);
        attribute(&mut body, IFA_ADDRESS, &bytes);
        // The broadcast address SIOCSIFADDR would set; a /31 or /32 has none.
        if let (&[a, b, c, d], 0..=30) = (bytes.as_slice(), prefix) {
            let last = u32::from_be_bytes([a, b, c, d]) | (u32::MAX >> prefix);
            attribute(&mut body, IFA_BROADCAST, &last.to_be_bytes());
        }
        route.ask(RTM_NEWADDR, NLM_F_REPLACE_CREATE, &body)
    }

    pub fn set_default_route(interface: &str, gateway: &str) -> std::io::Result<()> {
        const TABLE_MAIN: u8 = 254;
        const BY_BOOT: u8 = 3;
        const UNICAST: u8 = 1;
        let (family, bytes) = bytes_of(gateway)?;
        let route = Route::open()?;
        // struct rtmsg: family, destination and source prefixes, tos, table,
        // protocol, scope, type, flags. A destination of 0 bits is everything.
        let mut body = vec![family, 0, 0, 0, TABLE_MAIN, BY_BOOT, 0, UNICAST, 0, 0, 0, 0];
        attribute(&mut body, RTA_GATEWAY, &bytes);
        attribute(&mut body, RTA_OIF, &route.index(interface)?.to_ne_bytes());
        route.ask(RTM_NEWROUTE, NLM_F_REPLACE_CREATE, &body)
    }
}

/// `linux.<call>(<operand>): <the platform's text>`, as process's and fs's errs read.
#[cfg(target_os = "linux")]
fn almide_linux_err(call: &str, operand: &str, e: std::io::Error) -> AlmideString {
    AlmideString::from(format!("linux.{call}({operand}): {e}"))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux_start_workload(program: &str, args: &[AlmideString]) -> Result<i64, AlmideString> {
    almide_stdout_flush();
    let args: Vec<&str> = args.iter().map(|a| &**a).collect();
    almide_linux::start(program, &args).map_err(|e| almide_linux_err("start_workload", &almide_rt_errtext_quote(program), e))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux___os_wait_workload(timeout_ms: i64) -> Result<i64, AlmideString> {
    almide_linux::wait(timeout_ms).map_err(|e| almide_linux_err("wait_workload", &timeout_ms.to_string(), e))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux_power_off() -> Result<(), AlmideString> {
    almide_stdout_flush();
    almide_linux::power_off().map_err(|e| almide_linux_err("power_off", "", e))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux_since_boot_ns() -> i64 {
    almide_linux::since_boot_ns()
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux___os_mount(source: &str, target: &str, fstype: &str, flags: i64, data: &str) -> Result<(), AlmideString> {
    almide_linux::mount(source, target, fstype, flags, data)
        .map_err(|e| almide_linux_err("mount", &format!("{}, {}", almide_rt_errtext_quote(source), almide_rt_errtext_quote(target)), e))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux_interface_up(interface: &str) -> Result<(), AlmideString> {
    almide_linux::interface_up(interface).map_err(|e| almide_linux_err("interface_up", &almide_rt_errtext_quote(interface), e))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux___os_add_address(interface: &str, address: &str, prefix: i64) -> Result<(), AlmideString> {
    almide_linux::add_address(interface, address, prefix)
        .map_err(|e| almide_linux_err("add_address", &format!("{}, {address}/{prefix}", almide_rt_errtext_quote(interface)), e))
}

#[cfg(target_os = "linux")]
pub fn almide_rt_linux___os_set_default_route(interface: &str, gateway: &str) -> Result<(), AlmideString> {
    almide_linux::set_default_route(interface, gateway)
        .map_err(|e| almide_linux_err("set_default_route", &format!("{}, {gateway}", almide_rt_errtext_quote(interface)), e))
}
