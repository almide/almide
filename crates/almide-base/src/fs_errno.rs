/// One errno the legs spell: its WASI preview1 code, its POSIX number and
/// the exact `std::io::Error` `Display` text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsErrno {
    /// The POSIX name (`ENOENT`).
    pub name: &'static str,
    /// The WASI preview1 `errno` value the wasm hosts report.
    pub wasi: u16,
    /// The POSIX `errno` number — the `(os error N)` suffix.
    pub os: i32,
    /// `std::io::Error::from_raw_os_error(os).to_string()`, verbatim.
    pub text: &'static str,
}

const fn row(name: &'static str, wasi: u16, os: i32, text: &'static str) -> FsErrno {
    FsErrno { name, wasi, os, text }
}

pub const ENOENT: FsErrno = row("ENOENT", 44, 2, "No such file or directory (os error 2)");
pub const EACCES: FsErrno = row("EACCES", 2, 13, "Permission denied (os error 13)");
pub const ENOTDIR: FsErrno = row("ENOTDIR", 54, 20, "Not a directory (os error 20)");
pub const EISDIR: FsErrno = row("EISDIR", 31, 21, "Is a directory (os error 21)");
pub const EEXIST: FsErrno = row("EEXIST", 20, 17, "File exists (os error 17)");
pub const EPERM: FsErrno = row("EPERM", 63, 1, "Operation not permitted (os error 1)");
pub const EINVAL: FsErrno = row("EINVAL", 28, 22, "Invalid argument (os error 22)");
pub const EBADF: FsErrno = row("EBADF", 8, 9, "Bad file descriptor (os error 9)");
pub const EIO: FsErrno = row("EIO", 29, 5, "Input/output error (os error 5)");

/// Every row, in the order the renderers lay them out. Append, never insert:
/// the incumbent WAT derives its static-data addresses from this order.
pub const FS_ERRNOS: &[FsErrno] = &[ENOENT, EACCES, ENOTDIR, EISDIR, EEXIST, EPERM, EINVAL, EBADF, EIO];

/// The row for a WASI preview1 errno, if the table spells it.
pub fn by_wasi(errno: u16) -> Option<&'static FsErrno> {
    FS_ERRNOS.iter().find(|r| r.wasi == errno)
}

/// The row for a POSIX errno number, if the table spells it.
pub fn by_os(os: i32) -> Option<&'static FsErrno> {
    FS_ERRNOS.iter().find(|r| r.os == os)
}

include!("fs_errno_classified.rs");
include!("fs_read_bounded.rs");

/// Every WASI preview1 code either kind of row spells, with its text: the
/// Display rows, then the classified rows — the order the p1 fs service lays
/// its statics out in.
pub fn wasi_texts() -> impl Iterator<Item = (u16, &'static str)> {
    FS_ERRNOS
        .iter()
        .map(|r| (r.wasi, r.text))
        .chain(FS_CLASSIFIED_ERRNOS.iter().map(|r| (r.wasi, r.text)))
}

/// The text of a WASI preview1 errno, if either kind of row spells it.
pub fn text_by_wasi(errno: u16) -> Option<&'static str> {
    wasi_texts().find(|(c, _)| *c == errno).map(|(_, t)| t)
}

/// Rust's own `std::io::ErrorKind::WriteZero` message (`write_all` accepting
/// zero bytes) — a const of the standard library, not an OS string, so it is
/// the same on every host.
pub const WRITE_ZERO_TEXT: &str = "failed to write whole buffer";
/// Rust's own `read_to_string` `InvalidData` message — likewise host-independent.
pub const INVALID_UTF8_TEXT: &str = "stream did not contain valid UTF-8";

/// A HOST-LIMITATION row (#4391, C-450): WASI `ilseq` (25), which a stock
/// runtime answers when a directory holds an entry whose name is not UTF-8
/// (wasmtime's `fd_readdir` refuses the whole listing before the artifact
/// sees a byte of it). Native lists such a name as its lossy decode, so no
/// native leg answers this: it is the p1 fs service's classified text for a
/// refusal it cannot get past, never a raw `wasi errno 25`.
pub const FS_HOST_ILSEQ_WASI: u16 = 25;
pub const FS_HOST_ILSEQ_TEXT: &str = "the WASI host refuses a name that is not valid UTF-8";
