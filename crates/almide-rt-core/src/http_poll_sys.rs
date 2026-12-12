// http_poll_sys (#5139): the http server's readiness syscalls — epoll on
// Linux, kqueue on macOS — the one thing std has no form of. With them a
// connection that waits for its next request waits in the kernel, not on a
// thread of its own, and a few workers take the connections that are ready,
// several at a wake ([`HttpServerDesk::parked`] in http_server_core.rs).
//
// The owner ruled for this module on 2026-12-12: the calls are declared here
// and nowhere else, with no crate in between, so every line the server trusts
// is counted (proofs/runtime-unsafe-allowlist.toml) and carries its reason.
//
// A descriptor passed in is borrowed (`BorrowedFd`) for the call, and the
// poller's own descriptor is an `OwnedFd`, closed once. The interest is
// one-shot: a descriptor reports readable once and is then disarmed until
// [`Poller::arm`] is called for it again, so no two workers get the same
// connection. The layouts are the platform C structs: Linux's `epoll_event`
// is packed on x86_64 only, macOS's `kevent` is the 64-bit one.
//
// Splice discipline (lib.rs): no `crate::` paths, no `use` lines; the one
// inline `mod` carries the lint allowance. Elsewhere (Windows, the BSDs) there
// is no poller and the server keeps a thread for each connection.

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
mod almide_http_poll_sys {
    /// A readiness queue: tokens of descriptors that became readable.
    pub struct Poller {
        fd: std::os::fd::OwnedFd,
    }

    #[cfg(target_os = "linux")]
    mod sys {
        #[repr(C)]
        #[cfg_attr(target_arch = "x86_64", repr(packed))]
        #[derive(Clone, Copy)]
        pub struct EpollEvent {
            pub events: u32,
            pub data: u64,
        }

        pub const EPOLL_CLOEXEC: i32 = 0o2_000_000;
        pub const EPOLL_CTL_ADD: i32 = 1;
        pub const EPOLL_CTL_MOD: i32 = 3;
        pub const EPOLLIN: u32 = 0x1;
        pub const EPOLLRDHUP: u32 = 0x2000;
        pub const EPOLLONESHOT: u32 = 1 << 30;

        // SAFETY: the C library's own declarations, with the struct above.
        unsafe extern "C" {
            pub fn epoll_create1(flags: i32) -> i32;
            pub fn epoll_ctl(epfd: i32, op: i32, fd: i32, event: *mut EpollEvent) -> i32;
            pub fn epoll_wait(epfd: i32, events: *mut EpollEvent, maxevents: i32, timeout: i32) -> i32;
        }
    }

    #[cfg(target_os = "macos")]
    mod sys {
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Kevent {
            pub ident: usize,
            pub filter: i16,
            pub flags: u16,
            pub fflags: u32,
            pub data: isize,
            pub udata: usize,
        }

        #[repr(C)]
        pub struct Timespec {
            pub tv_sec: i64,
            pub tv_nsec: i64,
        }

        pub const EVFILT_READ: i16 = -1;
        pub const EV_ADD: u16 = 0x1;
        pub const EV_ONESHOT: u16 = 0x10;

        // SAFETY: the C library's own declarations, with the structs above.
        unsafe extern "C" {
            pub fn kqueue() -> i32;
            pub fn kevent(kq: i32, changes: *const Kevent, nchanges: i32, events: *mut Kevent, nevents: i32, timeout: *const Timespec) -> i32;
        }
    }

    /// A descriptor the call created, owned from here on.
    fn owned(fd: i32) -> std::io::Result<std::os::fd::OwnedFd> {
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` was just returned by the kernel for this process and is
        // held by nothing else, so this is its one owner.
        Ok(unsafe { <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fd) })
    }

    fn raw(fd: &std::os::fd::OwnedFd) -> i32 {
        std::os::fd::AsRawFd::as_raw_fd(fd)
    }

    /// Milliseconds for a wait, rounded up so a wait never ends early.
    #[cfg(target_os = "linux")]
    fn millis(timeout: std::time::Duration) -> i32 {
        i32::try_from(timeout.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
    }

    #[cfg(target_os = "linux")]
    impl Poller {
        pub fn new() -> std::io::Result<Poller> {
            // SAFETY: no pointer is passed; the result is checked by `owned`.
            Ok(Poller { fd: owned(unsafe { sys::epoll_create1(sys::EPOLL_CLOEXEC) })? })
        }

        /// Report `fd` once, as `token`, when it is readable or closed.
        /// `again`: it was armed before, and fired.
        pub fn arm(&self, fd: std::os::fd::BorrowedFd<'_>, token: u64, again: bool) -> std::io::Result<()> {
            let mut event = sys::EpollEvent { events: sys::EPOLLIN | sys::EPOLLRDHUP | sys::EPOLLONESHOT, data: token };
            let op = if again { sys::EPOLL_CTL_MOD } else { sys::EPOLL_CTL_ADD };
            // SAFETY: both descriptors are open for the call (one owned, one
            // borrowed) and `event` is a live, initialized epoll_event.
            let r = unsafe { sys::epoll_ctl(raw(&self.fd), op, std::os::fd::AsRawFd::as_raw_fd(&fd), &mut event) };
            if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
        }

        /// Wait up to `timeout` and push the tokens that fired, at most `max`.
        pub fn wait(&self, out: &mut std::vec::Vec<u64>, max: usize, timeout: std::time::Duration) -> std::io::Result<()> {
            let max = max.clamp(1, 64);
            let mut events = [sys::EpollEvent { events: 0, data: 0 }; 64];
            // SAFETY: `events` holds 64 epoll_events and the kernel writes at
            // most `max` (<= 64) of them.
            let n = unsafe { sys::epoll_wait(raw(&self.fd), events.as_mut_ptr(), max as i32, millis(timeout)) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                return if e.kind() == std::io::ErrorKind::Interrupted { Ok(()) } else { Err(e) };
            }
            out.extend(events[..n as usize].iter().map(|e| e.data));
            Ok(())
        }
    }

    #[cfg(target_os = "macos")]
    impl Poller {
        pub fn new() -> std::io::Result<Poller> {
            // SAFETY: no argument; the result is checked by `owned`.
            Ok(Poller { fd: owned(unsafe { sys::kqueue() })? })
        }

        /// Report `fd` once, as `token`, when it is readable or closed.
        pub fn arm(&self, fd: std::os::fd::BorrowedFd<'_>, token: u64, _again: bool) -> std::io::Result<()> {
            let ident = std::os::fd::AsRawFd::as_raw_fd(&fd) as usize;
            let change = sys::Kevent { ident, filter: sys::EVFILT_READ, flags: sys::EV_ADD | sys::EV_ONESHOT, fflags: 0, data: 0, udata: token as usize };
            // SAFETY: both descriptors are open for the call; `change` is one
            // initialized kevent and no event list is passed.
            let r = unsafe { sys::kevent(raw(&self.fd), &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
            if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
        }

        /// Wait up to `timeout` and push the tokens that fired, at most `max`.
        pub fn wait(&self, out: &mut std::vec::Vec<u64>, max: usize, timeout: std::time::Duration) -> std::io::Result<()> {
            let max = max.clamp(1, 64);
            let empty = sys::Kevent { ident: 0, filter: 0, flags: 0, fflags: 0, data: 0, udata: 0 };
            let mut events = [empty; 64];
            let at = sys::Timespec { tv_sec: timeout.as_secs() as i64, tv_nsec: i64::from(timeout.subsec_nanos()) };
            // SAFETY: `events` holds 64 kevents and the kernel writes at most
            // `max` (<= 64); `at` is a live timespec; no change list is passed.
            let n = unsafe { sys::kevent(raw(&self.fd), std::ptr::null(), 0, events.as_mut_ptr(), max as i32, &at) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                return if e.kind() == std::io::ErrorKind::Interrupted { Ok(()) } else { Err(e) };
            }
            out.extend(events[..n as usize].iter().map(|e| e.udata as u64));
            Ok(())
        }
    }
}
