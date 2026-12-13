/// A `wasi:sockets` `error-code` case, in the order sockets.wit 0.3 declares
/// them (the p3 shim derives its discriminants from the same list).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NetErrorClass {
    AccessDenied,
    NotSupported,
    InvalidArgument,
    OutOfMemory,
    Timeout,
    InvalidState,
    AddressNotBindable,
    AddressInUse,
    RemoteUnreachable,
    ConnectionRefused,
    ConnectionBroken,
    ConnectionReset,
    ConnectionAborted,
    DatagramTooLarge,
    Other,
}

/// The class's text: what follows `<fn>: ` in an err.
pub fn net_class_text(c: NetErrorClass) -> &'static str {
    match c {
        NetErrorClass::AccessDenied => "permission denied",
        NetErrorClass::NotSupported => "operation not supported",
        NetErrorClass::InvalidArgument => "invalid argument",
        NetErrorClass::OutOfMemory => "out of memory",
        NetErrorClass::Timeout => "timed out",
        NetErrorClass::InvalidState => "invalid socket state",
        NetErrorClass::AddressNotBindable => "address not available",
        NetErrorClass::AddressInUse => "address already in use",
        NetErrorClass::RemoteUnreachable => "host unreachable",
        NetErrorClass::ConnectionRefused => "connection refused",
        NetErrorClass::ConnectionBroken => "connection broken",
        NetErrorClass::ConnectionReset => "connection reset",
        NetErrorClass::ConnectionAborted => "connection aborted",
        NetErrorClass::DatagramTooLarge => "datagram too large",
        NetErrorClass::Other => "network error",
    }
}

fn net_errno_class(errno: i32) -> Option<NetErrorClass> {
    #[cfg(target_os = "linux")]
    const ROWS: &[(i32, NetErrorClass)] = &[
        (106, NetErrorClass::InvalidState),
        (89, NetErrorClass::InvalidState),
        (90, NetErrorClass::DatagramTooLarge),
        (105, NetErrorClass::OutOfMemory),
        (92, NetErrorClass::NotSupported),
        (96, NetErrorClass::NotSupported),
        (93, NetErrorClass::NotSupported),
        (91, NetErrorClass::NotSupported),
        (94, NetErrorClass::NotSupported),
        (97, NetErrorClass::NotSupported),
        (95, NetErrorClass::NotSupported),
        (112, NetErrorClass::RemoteUnreachable),
        (64, NetErrorClass::RemoteUnreachable),
    ];
    #[cfg(target_vendor = "apple")]
    const ROWS: &[(i32, NetErrorClass)] = &[
        (56, NetErrorClass::InvalidState),
        (39, NetErrorClass::InvalidState),
        (40, NetErrorClass::DatagramTooLarge),
        (55, NetErrorClass::OutOfMemory),
        (42, NetErrorClass::NotSupported),
        (46, NetErrorClass::NotSupported),
        (43, NetErrorClass::NotSupported),
        (41, NetErrorClass::NotSupported),
        (44, NetErrorClass::NotSupported),
        (47, NetErrorClass::NotSupported),
        (102, NetErrorClass::NotSupported),
        (64, NetErrorClass::RemoteUnreachable),
    ];
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    const ROWS: &[(i32, NetErrorClass)] = &[];
    ROWS.iter().find(|(e, _)| *e == errno).map(|(_, c)| *c)
}

/// Classify an io error as the stock host does. `WouldBlock` is a read or
/// write that outlived `SO_RCVTIMEO`/`SO_SNDTIMEO` (Unix answers EAGAIN where
/// Windows answers `TimedOut`); `BrokenPipe` is a send to a closed peer.
pub fn net_classify(e: &std::io::Error) -> NetErrorClass {
    type K = std::io::ErrorKind;
    match e.kind() {
        K::PermissionDenied => NetErrorClass::AccessDenied,
        K::AddrInUse => NetErrorClass::AddressInUse,
        K::AddrNotAvailable => NetErrorClass::AddressNotBindable,
        K::ConnectionAborted => NetErrorClass::ConnectionAborted,
        K::ConnectionRefused => NetErrorClass::ConnectionRefused,
        K::ConnectionReset => NetErrorClass::ConnectionReset,
        K::BrokenPipe => NetErrorClass::ConnectionBroken,
        K::InvalidInput => NetErrorClass::InvalidArgument,
        K::NotConnected => NetErrorClass::InvalidState,
        K::OutOfMemory => NetErrorClass::OutOfMemory,
        K::TimedOut | K::WouldBlock => NetErrorClass::Timeout,
        K::Unsupported => NetErrorClass::NotSupported,
        K::HostUnreachable | K::NetworkUnreachable | K::NetworkDown => NetErrorClass::RemoteUnreachable,
        _ => e.raw_os_error().and_then(net_errno_class).unwrap_or(NetErrorClass::Other),
    }
}

/// `<head>: <class text>` — `head` is `tcp_read`, or `tcp_connect(h:p)`.
pub fn net_io_error_text(head: &str, e: &std::io::Error) -> String {
    format!("{head}: {}", net_class_text(net_classify(e)))
}

/// The texts decided before any transport call, shared so every leg prints
/// them from one place.
pub fn net_err_invalid_handle(kind: &str, h: i64) -> String {
    format!("invalid {kind} handle: {h}")
}
pub fn net_err_closed_handle(kind: &str, h: i64) -> String {
    format!("{kind} handle {h} is closed")
}
pub fn net_err_negative_len(f: &str, len: i64) -> String {
    format!("{f}: negative length {len}")
}
pub fn net_err_timeout_not_positive(ms: i64) -> String {
    format!("tcp_read_timeout: timeout must be positive (got {ms} ms)")
}
pub fn net_err_short_read(got: usize, want: i64) -> String {
    format!("tcp_read_exact: connection closed after {got} of {want} bytes")
}
pub fn net_err_port_range(head: &str) -> String {
    format!("{head}: port out of range 0..=65535")
}
pub fn net_err_unresolvable(f: &str, host: &str) -> String {
    format!("{f}: cannot resolve host {}", almide_rt_errtext_quote(host))
}
