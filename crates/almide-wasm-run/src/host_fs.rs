// The `almide.fs_call` op dispatch of the embedded host: the fs, env, http
// and random ops a structural wasm guest crosses to, each answering
// `(status<<32 | len, buffer)`. `include!`d by host.rs (split out for the
// 800-line file budget); everything here is host.rs's module scope.

/// io_err — VERBATIM the native runtime's formatting, so error strings
/// (`fs.read_text("/nope/x"): No such file or directory (os error 2)`) match by
/// construction. The twin lives in `runtime/rs/src/fs.rs`; #2090 gave both the
/// call name and the operand, and they move together or C-215 breaks.
///
/// The structural wasm leg crosses `almide.fs_call` to THIS host for every
/// `fs.*` call, so this file — not the generated WAT — is where the default
/// `--target wasm` message is built. An io error's suffix goes through the
/// same classifier native's does (`almide_base::fs_errno::fs_io_error_text`,
/// C-273): ENOTEMPTY / ENAMETOOLONG / EXDEV answer their errno-free text.
fn io_err(call: &str, args: &str, e: impl FsErrSuffix) -> String {
    format!("{call}({args}): {}", e.fs_err_suffix())
}
/// What follows `<call>(<args>): ` — an io error's classified-or-Display
/// text, or a fixed message verbatim.
trait FsErrSuffix {
    fn fs_err_suffix(&self) -> String;
}
impl FsErrSuffix for std::io::Error {
    fn fs_err_suffix(&self) -> String {
        almide_base::fs_errno::fs_io_error_text(self)
    }
}
impl FsErrSuffix for &str {
    fn fs_err_suffix(&self) -> String {
        (*self).to_string()
    }
}
/// Source-shaped quoting — the twin of `fs.rs`'s `fs_q`: quotes plus C-418's
/// control/bidi escapes, the ONE function every leg runs (almide-base's
/// err_text.rs, #4126). Deliberately not `{:?}`; see fs.rs for why.
fn q(s: &str) -> String {
    almide_base::err_text::almide_rt_errtext_quote(s)
}
/// The Almide call an fs op came from — ONE table with the p1 fs service
/// (`almide_wasi::fs_op_name`), so the stock-runtime artifact and this host
/// cannot spell a call two ways (#2090, #2742).
use crate::wasi::fs_op_name;
/// Every fs call below goes through `std::fs`'s names in the shared facade:
/// the plain `std::fs` call without `[permissions] fs`, and beneath the
/// granted root's held descriptor under it (host_fs_scope.rs, #4084) — the
/// same core the native runtime's scoped calls run.
use almide_rt_core::fs_beneath_core::almide_sfs as sfs;

/// Length-prefixed string frames (u32 LE + bytes) — the list-of-strings
/// result encoding the guest decoder walks.
fn frames(names: &[String]) -> Vec<u8> {
    let mut b = Vec::new();
    for n in names {
        b.extend_from_slice(&(n.len() as u32).to_le_bytes());
        b.extend_from_slice(n.as_bytes());
    }
    b
}

/// status<<32 | len: 0 = ok, 1 = err (buffer holds the message), 2 =
/// ok-none (the *_if_exists shapes). `flag` rides len for bool ops.
/// Parse the http_framed cell frame (#1710 increment 3): decimal
/// CHAR-count lengths (string.len semantics — the guest counts chars,
/// so this parser walks chars, not bytes), `<len>\n<payload>` cells:
/// method, body, then key/value pairs until the frame ends.
type HttpFrame = (String, String, Vec<(String, String)>);

fn parse_http_frame(frame: &str) -> Result<HttpFrame, String> {
    fn cell(rest: &str) -> Result<(String, &str), String> {
        let nl = rest.find('\n').ok_or_else(|| "malformed http frame (missing length)".to_string())?;
        let n: usize = rest[..nl].parse().map_err(|_| "malformed http frame (bad length)".to_string())?;
        let tail = &rest[nl + 1..];
        if tail.chars().count() < n {
            return Err("malformed http frame (short cell)".to_string());
        }
        let byte_end = tail.char_indices().nth(n).map(|(i, _)| i).unwrap_or(tail.len());
        Ok((tail[..byte_end].to_string(), &tail[byte_end..]))
    }
    let (method, rest) = cell(frame)?;
    let (body, mut rest) = cell(rest)?;
    let mut headers = Vec::new();
    while !rest.is_empty() {
        let (k, r1) = cell(rest)?;
        let (v, r2) = cell(r1)?;
        headers.push((k, v));
        rest = r2;
    }
    Ok((method, body, headers))
}

fn pack(status: i64, len: usize) -> i64 {
    (status << 32) | (len as i64 & 0xFFFF_FFFF)
}

/// The WRITE-side ops — split from fs_dispatch for the complexity
/// budget. Bodies verbatim from the native runtime (io_err = Display).
fn fs_dispatch_w(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    use std::path::Path;
    let _writing = sfs::writing();
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    let unit = |r: Result<(), String>| match r {
        Ok(()) => (pack(0, 0), Vec::new()),
        Err(m) => err_s(m),
    };
    match op {
        2 | 15 => unit(sfs::write(a, b).map_err(|e| io_err(fs_op_name(op), &q(a), e))),
        // write_bytes: b is the guest List[Int] payload — i64 LE slots,
        // low byte each (native `x as u8`).
        3 => {
            let (slots, _) = b.as_chunks::<8>();
            let data: Vec<u8> = slots.iter().map(|c| i64::from_le_bytes(*c) as u8).collect();
            unit(sfs::write(a, &data).map_err(|e| io_err(fs_op_name(op), &q(a), e)))
        }
        7 => unit(sfs::create_dir_all(a).map_err(|e| io_err(fs_op_name(op), &q(a), e))),
        8 => {
            let p = Path::new(a);
            unit(if sfs::is_dir(p) {
                sfs::remove_dir(a).map_err(|e| io_err(fs_op_name(op), &q(a), e))
            } else {
                sfs::remove_file(a).map_err(|e| io_err(fs_op_name(op), &q(a), e))
            })
        }
        9 => {
            let p = Path::new(a);
            unit(if sfs::is_dir(p) {
                sfs::remove_dir_all(a).map_err(|e| io_err(fs_op_name(op), &q(a), e))
            } else {
                sfs::remove_file(a).map_err(|e| io_err(fs_op_name(op), &q(a), e))
            })
        }
        _ => unit(
            sfs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(a)
                .and_then(|mut f| {
                    std::io::Write::write_all(&mut f, b)?;
                    if op == 164 { f.sync_data() } else { Ok(()) }
                })
                .map_err(|e| io_err(fs_op_name(op), &q(a), e)),
        ),
    }
}

/// The structured READ ops (temp dir / list_dir / read_lines /
/// if-exists / read_bytes) — split for the complexity budget.
/// The streaming walkers' answer (ops 51/52, `fold_lines` / `for_each_line`).
/// Native reads line by line, so invalid UTF-8 errs only when the line holding
/// it is read — AFTER the callbacks for the lines before it ran (C-220). A
/// valid file is status 0 and its lines; an invalid one is status 3 (#3758):
/// the frames of every line before the first invalid one, then the err
/// message as the LAST frame, which the guest answers once it has folded the
/// rest. The first invalid line is the one holding `valid_up_to` — a `\n` is
/// ASCII, so every line ending before it is valid and that one is not.
fn stream_line_frames(op: i32, a: &str, bytes: Vec<u8>) -> (i64, Vec<u8>) {
    let k = match std::str::from_utf8(&bytes) {
        Ok(t) => {
            let lines: Vec<String> = t.lines().map(str::to_string).collect();
            let buf = frames(&lines);
            return (pack(0, buf.len()), buf);
        }
        Err(e) => e.valid_up_to(),
    };
    let start = bytes[..k].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let prefix = std::str::from_utf8(&bytes[..start]).unwrap_or_default();
    let mut lines: Vec<String> = prefix.lines().map(str::to_string).collect();
    lines.push(io_err(fs_op_name(op), &q(a), almide_base::fs_errno::INVALID_UTF8_TEXT));
    let buf = frames(&lines);
    (pack(3, buf.len()), buf)
}

fn fs_dispatch_r2(op: i32, a: &str) -> (i64, Vec<u8>) {
    let ok_text = |t: String| (pack(0, t.len()), t.into_bytes());
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    match op {
        // A new private temp dir under an OS-entropy name, created
        // exclusively (#4113): native's fs_temp_create.
        10 => match almide_rt_core::fs_beneath_core::fs_temp_create(a, true) {
            Ok(p) => ok_text(p),
            Err((p, e)) => err_s(io_err(fs_op_name(op), &q(&p), e)),
        },
        11 => match sfs::read_dir(a) {
            Ok(entries) => {
                let mut names = Vec::new();
                for entry in entries {
                    match entry {
                        Ok(e) => names.push(e.file_name().to_string_lossy().to_string()),
                        Err(e) => return err_s(io_err(fs_op_name(op), &q(a), e)),
                    }
                }
                names.sort();
                let buf = frames(&names);
                (pack(0, buf.len()), buf)
            }
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
        // 51/52 (fold_lines / for_each_line) are op 12's body under their own
        // name (#2090). They MUST share this arm: the `_` fallthrough below is the
        // raw-BYTES reader, and routing them there fed the guest bytes where it
        // decodes length-prefixed frames — `fs.fold_lines` then summed an empty
        // walk and answered 0 instead of 6, silently.
        12 => match sfs::read_to_string_bounded(a) {
            Ok(t) => {
                let lines: Vec<String> = t.lines().map(str::to_string).collect();
                let buf = frames(&lines);
                (pack(0, buf.len()), buf)
            }
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
        51 | 52 => match sfs::read(a) {
            Ok(bytes) => stream_line_frames(op, a, bytes),
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
        // Absence is the READ's own NotFound, as native classifies it
        // (C-215): an `exists` pre-check read a symlink loop (ELOOP) or a
        // file parent (ENOTDIR) as absent where native errs (#4154).
        13 => match sfs::read_to_string_bounded(a) {
            Ok(t) => ok_text(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (pack(2, 0), Vec::new()),
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
        _ => match sfs::read_bounded(a) {
            Ok(bytes) => (pack(0, bytes.len()), bytes),
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
    }
}

/// The metadata / host-environment ops (19+) — split for the
/// complexity budget. Bodies verbatim from the native runtime.
fn fs_dispatch_meta(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    match op {
        // 62 is fold_lines_chunked's size probe (#2744), native's `metadata`
        // before the workers.
        62 => match sfs::metadata(a) {
            Ok(m) => fs_ok_i64(m.len() as i64),
            Err(e) => fs_err(io_err(fs_op_name(op), &q(a), e)),
        },
        19 | 20 => fs_copy_or_rename(op, a, b),
        21 => fs_temp_file(a),
        22 => (pack(0, usize::from(sfs::is_symlink(a))), Vec::new()),
        23 => fs_walk_sorted(a),
        38 => fs_stat(op, a),
        39 => fs_glob(a),
        24 => fs_read_lines(a),
        // 64 is `read_bytes_raw_if_exists`: op 25's body under its own name
        // (#2890).
        25 | 64 => match sfs::read_bounded(a) {
            Ok(bytes) => (pack(0, bytes.len()), bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (pack(2, 0), Vec::new()),
            Err(e) => fs_err(io_err(fs_op_name(op), &q(a), e)),
        },
        _ => fs_dispatch_host(op, a, b),
    }
}

/// An err answer: the buffer holds the message.
fn fs_err(m: String) -> (i64, Vec<u8>) {
    (pack(1, m.len()), m.into_bytes())
}

/// An ok answer carrying one i64 LE.
fn fs_ok_i64(v: i64) -> (i64, Vec<u8>) {
    (pack(0, 8), v.to_le_bytes().to_vec())
}

fn same_file(a: &str, b: &str) -> bool {
    matches!((sfs::canonicalize(a), sfs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// ops 19 / 20: copy / rename `a` to the path in `b`.
fn fs_copy_or_rename(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let to = String::from_utf8_lossy(b);
    // fs.copy of a directory fails as reading it does (EISDIR, C-215): the
    // twin of runtime/rs/src/fs.rs `almide_rt_fs_copy`.
    let r = if op == 19 {
        match sfs::is_dir(a).then(|| sfs::read(a)) {
            Some(Err(e)) => Err(e),
            // Onto the same file the copy is already done (truncating it
            // first would empty it): the twin of native's `fs_same_file`.
            _ if same_file(a, &to) => Ok(()),
            _ => sfs::copy(a, to.as_ref()).map(|_| ()),
        }
    } else {
        sfs::rename(a, to.as_ref())
    };
    match r {
        Ok(()) => (pack(0, 0), Vec::new()),
        Err(e) => fs_err(io_err(fs_op_name(op), &format!("{}, {}", q(a), q(&to)), e)),
    }
}

/// fs.stat (#1423 stage 4): the four FileStat fields as i64 LE — native's
/// almide_rt_fs_stat field for field (modified = Unix seconds, 0 when the
/// host cannot say).
fn fs_stat(op: i32, a: &str) -> (i64, Vec<u8>) {
    match sfs::metadata(a) {
        Ok(m) => {
            let since = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            let modified = since.map(|d| d.as_secs() as i64).unwrap_or(0);
            let modified_ns = since.map(|d| d.as_nanos() as i64).unwrap_or(0);
            // #5133: identity and the metadata's change time, native's
            // (runtime/rs/src/fs.rs almide_rt_fs_stat); 0 where none.
            let (device, inode) = m.identity();
            let (device, inode, changed_ns) = (device as i64, inode as i64, m.changed_ns());
            let mut buf = Vec::with_capacity(64);
            for v in [m.len() as i64, i64::from(m.is_dir()), i64::from(m.is_file()), modified, device, inode, modified_ns, changed_ns] {
                buf.extend_from_slice(&v.to_le_bytes());
            }
            (pack(0, buf.len()), buf)
        }
        Err(e) => fs_err(io_err(fs_op_name(op), &q(a), e)),
    }
}

/// op 24: read a text file as framed lines (none-class on NotFound).
fn fs_read_lines(path: &str) -> (i64, Vec<u8>) {
    match sfs::read_to_string_bounded(path) {
        Ok(t) => {
            let lines: Vec<String> = t.lines().map(str::to_string).collect();
            let buf = frames(&lines);
            (pack(0, buf.len()), buf)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (pack(2, 0), Vec::new()),
        Err(e) => {
            let m = io_err("fs.read_lines_if_exists", &q(path), e);
            (pack(1, m.len()), m.into_bytes())
        }
    }
}

/// op 21: a new, empty, private temp file under an OS-entropy name,
/// created exclusively (#4113): native's fs_temp_create.
fn fs_temp_file(prefix: &str) -> (i64, Vec<u8>) {
    match almide_rt_core::fs_beneath_core::fs_temp_create(prefix, false) {
        Ok(t) => (pack(0, t.len()), t.into_bytes()),
        Err((p, e)) => {
            let m = io_err("fs.create_temp_file", &q(&p), e);
            (pack(1, m.len()), m.into_bytes())
        }
    }
}

/// op 23: recursive directory listing, sorted, framed.
/// fs.glob (#1423 stage 4): the SEGMENT-WISE matcher of C-228, transcribed
/// from runtime/rs/src/fs.rs (almide_rt_fs_glob / glob_walk /
/// glob_segs_match / glob_star_match) so the embedded host answers the
/// same list, in the same order, with the same walk errors as native.
fn fs_glob(pattern: &str) -> (i64, Vec<u8>) {
    use std::path::Path;
    // A symlinked directory is an entry, never descended (#4143): the
    // shared descriptor walk native's glob runs.
    fn walk(dir: &Path, rel_prefix: &str, depth: Option<usize>, out: &mut Vec<String>) -> Result<(), String> {
        use almide_rt_core::fs_beneath_core::{fs_walk_join, fs_walk_nofollow};
        let d = dir.to_string_lossy();
        let rels = fs_walk_nofollow(&d, depth).map_err(|(rel, e)| io_err("fs.glob", &q(&fs_walk_join(&d, &rel)), e))?;
        out.extend(rels.into_iter().map(|r| if rel_prefix.is_empty() { r } else { format!("{rel_prefix}/{r}") }));
        Ok(())
    }
    fn segs_match(pats: &[&str], segs: &[&str]) -> bool {
        match pats.first() {
            None => segs.is_empty(),
            Some(&"**") => (0..=segs.len()).any(|i| segs_match(&pats[1..], &segs[i..])),
            Some(pat) => {
                !segs.is_empty() && star_match(pat, segs[0]) && segs_match(&pats[1..], &segs[1..])
            }
        }
    }
    fn star_match(pat: &str, seg: &str) -> bool {
        let parts: Vec<&str> = pat.split('*').collect();
        if parts.len() == 1 {
            return pat == seg;
        }
        let (first, last) = (parts[0], parts[parts.len() - 1]);
        if seg.len() < first.len() + last.len() || !seg.starts_with(first) || !seg.ends_with(last) {
            return false;
        }
        let region = &seg[first.len()..seg.len() - last.len()];
        let mut pos = 0;
        for part in &parts[1..parts.len() - 1] {
            if part.is_empty() {
                continue;
            }
            match region[pos..].find(part) {
                Some(i) => pos += i + part.len(),
                None => return false,
            }
        }
        true
    }
    let ok_list = |results: Vec<String>| {
        let buf = frames(&results);
        (pack(0, buf.len()), buf)
    };
    let absolute = pattern.starts_with('/');
    let segs: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let k = segs.iter().take_while(|s| !s.contains('*')).count();
    let pats = &segs[k..];
    let base = format!("{}{}", if absolute { "/" } else { "" }, segs[..k].join("/"));
    if pats.is_empty() {
        let hit = !base.is_empty() && sfs::exists(&base);
        return ok_list(if hit { vec![base] } else { Vec::new() });
    }
    if !base.is_empty() && !sfs::is_dir(&base) {
        return ok_list(Vec::new());
    }
    let root = if base.is_empty() { "." } else { base.as_str() };
    let prefix = if base.is_empty() || base == "/" { base.clone() } else { format!("{base}/") };
    let depth = if pats.contains(&"**") { None } else { Some(pats.len()) };
    let mut results = Vec::new();
    if !base.is_empty() && segs_match(pats, &[]) {
        results.push(base.clone());
    }
    let mut rels = Vec::new();
    if let Err(m) = walk(Path::new(root), "", depth, &mut rels) {
        return (pack(1, m.len()), m.into_bytes());
    }
    for rel in rels {
        let rsegs: Vec<&str> = rel.split('/').collect();
        if segs_match(pats, &rsegs) {
            results.push(format!("{prefix}{rel}"));
        }
    }
    results.sort();
    ok_list(results)
}

fn fs_walk_sorted(root: &str) -> (i64, Vec<u8>) {
    use std::path::Path;
    // A symlink is an entry, never a level (#4143): the shared descriptor
    // walk native's fs.walk runs.
    fn walk(dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
        use almide_rt_core::fs_beneath_core::{fs_walk_join, fs_walk_nofollow};
        let d = dir.to_string_lossy();
        let rels = fs_walk_nofollow(&d, None).map_err(|(rel, e)| io_err("fs.walk", &q(&fs_walk_join(&d, &rel)), e))?;
        out.extend(rels.iter().map(|r| fs_walk_join(&d, r).replace('\\', "/")));
        Ok(())
    }
    let mut results = Vec::new();
    match walk(Path::new(root), &mut results) {
        Ok(()) => {
            results.sort();
            let buf = frames(&results);
            (pack(0, buf.len()), buf)
        }
        Err(m) => (pack(1, m.len()), m.into_bytes()),
    }
}

/// The env.set overlay (op 37), scoped to ONE run: a native program's
/// `setenv` lives as long as its process, and every native test file is its
/// own process, so a run is the unit here too. It is thread-local because a
/// run executes on the thread that called `run_wasm_*` (the guest call is
/// synchronous), and `run_wasm_src` clears it before the module starts —
/// `almide test` runs many files in one process, concurrently on worker
/// threads and one after another on each (#3046), and a process-wide map let
/// one file's `env.set` leak into every later file's `env.get`.
fn with_env_overlay<R>(f: impl FnOnce(&mut std::collections::HashMap<String, String>) -> R) -> R {
    thread_local! {
        static OVERLAY: std::cell::RefCell<std::collections::HashMap<String, String>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    OVERLAY.with(|o| f(&mut o.borrow_mut()))
}

/// The variables the launcher exports to the program it runs (#4774):
/// `almide run` hands the native child `ALMIDE_CWD` through its environment,
/// and the embedded host is the wasm guest's environment, so the launcher
/// gives it the same entries here. They sit between the run's `env.set`
/// overlay and the process environment, as an exported variable overrides an
/// inherited one in the native child.
static LAUNCHER_ENV: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();

/// Export `vars` to every program this process runs on the embedded host
/// (`almide run --target wasm`). The first call wins.
pub fn export_launcher_env(vars: Vec<(String, String)>) {
    let _ = LAUNCHER_ENV.set(vars);
}

fn launcher_env(name: &str) -> Option<String> {
    LAUNCHER_ENV.get()?.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

/// fs_dispatch_meta for the complexity budget.
fn fs_dispatch_host(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    match op {
        // Decomposed by op family (codopsy cc 38 -> per-family fns): the
        // http and env arms live in `fs_dispatch_http` / `fs_dispatch_env`.
        // Op 50 (framed raw-bytes http) is retired: no guest emits it.
        43..=49 => fs_dispatch_http(op, a, b),
        26 | 27 | 28 | 29 | 33 | 37 | 77 => fs_dispatch_env(op, a, b),
        // incremental stdin (op 35) — same empty answer in the harness.
        35 => (pack(0, 0), Vec::new()),
        32 => fs_entropy(b.len()),
        _ => err_s(format!("unknown fs op {op}")),
    }
}

/// op 32 (`prim.random_get`, #4122): `n` bytes from the OS CSPRNG
/// (getrandom(2) on Linux, getentropy(3) on macOS), the source the stock
/// wasm leg's WASI `random_get` and native `random.*` draw from. A clock-seeded
/// generator reseeded per call answered the SAME bytes to every call inside
/// one clock tick. An OS entropy failure is a host fault, not a guest value:
/// it aborts the run instead of handing out predictable bytes.
fn fs_entropy(n: usize) -> (i64, Vec<u8>) {
    let mut out = vec![0u8; n];
    if let Err(e) = getrandom::fill(&mut out) {
        panic!("random: the OS entropy source failed: {e}");
    }
    (pack(0, out.len()), out)
}

/// The http op family (43..=49) of `fs_dispatch_host`, verbatim.
fn fs_dispatch_http(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    match op {
        48 | 49 => fs_http_framed(op, a, b),
        43..=47 => fs_http_plain(op, a, b),
        // env.set (#1423 bucket C ruling): key in a, value in b.
        _ => fs_err(format!("unknown fs op {op}")),
    }
}

fn fs_text_or_err(r: Result<String, String>) -> (i64, Vec<u8>) {
    match r {
        Ok(t) => (pack(0, t.len()), t.into_bytes()),
        Err(m) => fs_err(m),
    }
}

/// http string client (#1710 increment 1, ops 43..=47): url in a, body
/// (POST/PUT/PATCH) in b — THE native client transcribed (http_client.rs),
/// so error texts and framing match native byte-for-byte. Stock artifacts
/// never reach here (the build-path op audit refuses unserved ops); the
/// embedded lane serves them.
fn fs_http_plain(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let method = match op {
        43 => "GET",
        44 => "POST",
        45 => "PUT",
        46 => "PATCH",
        _ => "DELETE",
    };
    let body = String::from_utf8_lossy(b).to_string();
    fs_text_or_err(almide_rt_core::http_client_core::request(method, a, &body, &[]))
}

/// The framed request family (#1710 increment 3, ops 48..=49): url in a, the
/// decimal CHAR-length frame in b — method cell, body cell, then header
/// key/value cells, `<len>\n<payload>` each, exactly as
/// stdlib/http_framed.almd builds it. 48 answers the body text, 49 answers
/// `<status>\n<body>`. Op 50 (raw bytes) is retired.
fn fs_http_framed(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    use almide_rt_core::http_client_core as client;
    let frame = String::from_utf8_lossy(b).to_string();
    let (method, body, headers) = match parse_http_frame(&frame) {
        Ok(parts) => parts,
        Err(m) => return fs_err(m),
    };
    match op {
        48 => fs_text_or_err(client::request(&method, a, &body, &headers)),
        _ => fs_text_or_err(client::request_status(&method, a, &body, &headers).map(|(code, text)| format!("{code}\n{text}"))),
    }
}

/// The env op family (26/27/28/29/33/37/77) of `fs_dispatch_host`, verbatim.
fn fs_dispatch_env(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let ok_text = |t: String| (pack(0, t.len()), t.into_bytes());
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    match op {
        // env.get consults the env.set overlay FIRST (op 37): native's
        // process-level setenv makes a later get observe the set, and the
        // overlay reproduces that observable without std::env::set_var
        // (unsafe under threads — the wasmtime host runs multi-threaded).
        // `env.remove`'s mark (#3908) is an overlay entry with the value
        // NUL — the one value `env.set` refuses — and reads as unset.
        26 => match with_env_overlay(|o| o.get(a).cloned()) {
            Some(v) if v == "\0" => (pack(2, 0), Vec::new()),
            Some(v) => ok_text(v),
            None => match launcher_env(a).map_or_else(|| std::env::var(a), Ok) {
                Ok(v) => ok_text(v),
                Err(_) => (pack(2, 0), Vec::new()),
            },
        },
        // http string client (#1710 increment 1, ops 43..=47): url in a,
        // body (POST/PUT/PATCH) in b — THE native client transcribed
        // (http_client.rs), so error texts and framing match native
        // byte-for-byte. Stock artifacts never reach here (the build-path
        // op audit refuses unserved ops); the embedded lane serves them.
        // The framed request family (#1710 increment 3, ops 48..=49):
        // url in a, the decimal CHAR-length frame in b — method cell,
        // body cell, then header key/value cells, `<len>\n<payload>`
        // each, exactly as stdlib/http_framed.almd builds it. 48 answers
        // the body text, 49 answers `<status>\n<body>`; 50 is retired.
        // env.set (#1423 bucket C ruling): key in a, value in b.
        37 => {
            let v = String::from_utf8_lossy(b).to_string();
            with_env_overlay(|o| o.insert(a.to_string(), v));
            (pack(0, 0), Vec::new())
        }
        // env.vars' leaf (#3908): `name=value` frames, the process
        // environment first and the overlay's entries (sets and remove
        // marks) after, by name so the answer is the same run to run. The
        // guest's Almide body lets the later entry win, as on the stock legs.
        77 => {
            let mut entries: Vec<String> = std::env::vars_os()
                .filter_map(|(k, v)| Some(format!("{}={}", k.into_string().ok()?, v.into_string().ok()?)))
                .collect();
            entries.extend(LAUNCHER_ENV.get().into_iter().flatten().map(|(k, v)| format!("{k}={v}")));
            let mut overlay: Vec<String> = with_env_overlay(|o| o.iter().map(|(k, v)| format!("{k}={v}")).collect());
            overlay.sort();
            entries.extend(overlay);
            let buf = frames(&entries);
            (pack(0, buf.len()), buf)
        }
        27 => ok_text(std::env::consts::OS.to_string()),
        28 => ok_text(std::env::temp_dir().to_string_lossy().replace('\\', "/")),
        // args without a run context (#1716): [argv0] only — the fs_call
        // closure answers op 29 with the run's real args before dispatch
        // reaches here, so this arm is the no-Host fallback.
        // args without a run context (#1716): [argv0] only — the fs_call
        // closure answers op 29 with the run's real args before dispatch
        // reaches here, so this arm is the no-Host fallback.
        29 => {
            let buf = frames(&["wasm-harness".to_string()]);
            (pack(0, buf.len()), buf)
        }
        // stdin read (up to n = a bytes) — the harness has no stdin.
        // cwd — the same std::env the native runtime reads.
        33 => match std::env::current_dir() {
            Ok(p) => ok_text(p.to_string_lossy().replace('\\', "/")),
            Err(e) => err_s(io_err("env.cwd", "", e)),
        },
        // host entropy: n = b_len bytes from a seeded-by-time xorshift
        // (the range property is the only observable, C-112).
        _ => err_s(format!("unknown fs op {op}")),
    }
}

/// The rooted family's descriptor ops 120..=125 (#4084): `a` is
/// `<root>\0<segments>`; the shared core (`almide_rt_core::fs_beneath_core`,
/// which native includes) walks from the root without following a symlink.
/// An io error names the plain call and `<root>/<segments>`, as native's.
fn fs_dispatch_root(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    use almide_rt_core::fs_beneath_core as fb;
    let (dir, rel) = a.split_once('\0').unwrap_or((a, ""));
    let fail = |e: fb::FsBeneathError| match e {
        fb::FsBeneathError::Escape => fs_err(fb::FS_BENEATH_ESCAPE.to_string()),
        fb::FsBeneathError::Io(e) => fs_err(io_err(fs_op_name(op), &q(&fb::fs_beneath_joined(dir, rel)), e)),
    };
    let unit = |r: Result<(), fb::FsBeneathError>| r.map_or_else(fail, |()| (pack(0, 0), Vec::new()));
    match op {
        120 => fb::fs_beneath_read_text(dir, rel).map_or_else(fail, |t| (pack(0, t.len()), t.into_bytes())),
        121 => fb::fs_beneath_read(dir, rel).map_or_else(fail, |v| (pack(0, v.len()), v)),
        122 => fb::fs_beneath_list(dir, rel).map_or_else(fail, |names| {
            let buf = frames(&names);
            (pack(0, buf.len()), buf)
        }),
        123 => fb::fs_beneath_exists(dir, rel).map_or_else(fail, |e| (pack(0, usize::from(e)), if e { vec![1] } else { Vec::new() })),
        124 => unit(fb::fs_beneath_write(dir, rel, b)),
        _ => unit(fb::fs_beneath_remove(dir, rel)),
    }
}

fn fs_dispatch(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    if (120..=125).contains(&op) {
        return fs_dispatch_root(op, a, b);
    }
    // The fan prefetch pair (#1628 increment 2b). The guest re-sends the
    // path at await, so the sequential host needs NO slot state: start is
    // a no-op and await IS the read — byte-identical to sequential fan.
    // (The p3 component's shim is where start actually goes async.)
    if op == 40 {
        return (pack(0, 0), Vec::new());
    }
    if op == 41 {
        return fs_dispatch(1, a, b);
    }
    if op == 42 {
        return (pack(0, 0), Vec::new());
    }
    // 66 is `fs.append_bytes`: op 16's append under its own name (#4382).
    // 164 is `fs.append_text_synced`: op 16's append, then a data sync (#5132).
    if matches!(op, 2 | 3 | 7..=9 | 15 | 16 | 66 | 164) {
        return fs_dispatch_w(op, a, b);
    }
    // 51/52 are `fold_lines` / `for_each_line`: the SAME framed-lines body as
    // op 12, carrying their own name so the message matches native (#2090).
    // 63 is `read_bytes_raw`: op 14's bytes reader under its own name (#2890).
    if matches!(op, 10..=14 | 51 | 52 | 63) {
        return fs_dispatch_r2(op, a);
    }
    if op >= 17 && op != 61 {
        return fs_dispatch_meta(op, a, b);
    }
    let ok_text = |t: String| (pack(0, t.len()), t.into_bytes());
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    match op {
        1 => match sfs::read_to_string_bounded(a) {
            Ok(t) => ok_text(t),
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
        // 61 is fold_lines_range (and fold_lines_chunked's worker read): the
        // file's RAW bytes under the range's name (#2744). The guest walks
        // the byte ranges and validates UTF-8 only in what it reads, as
        // native's per-line `read_line` does (#3758) — a whole-file decode
        // here failed ranges whose own lines are valid.
        61 => match sfs::read(a) {
            Ok(bytes) => (pack(0, bytes.len()), bytes),
            Err(e) => err_s(io_err(fs_op_name(op), &q(a), e)),
        },
        4 => (pack(0, usize::from(sfs::exists(a))), Vec::new()),
        5 => (pack(0, usize::from(sfs::is_dir(a))), Vec::new()),
        6 => (pack(0, usize::from(sfs::is_file(a))), Vec::new()),
        _ => err_s(format!("unknown fs op {op}")),
    }
}
