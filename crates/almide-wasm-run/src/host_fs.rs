fn io_err(call: &str, args: &str, e: impl FsErrSuffix) -> String {
    format!("{call}({args}): {}", e.fs_err_suffix())
}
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
fn q(s: &str) -> String {
    almide_base::err_text::almide_rt_errtext_quote(s)
}
use crate::wasi::fs_op_name;
use almide_rt_core::fs_beneath_core::almide_sfs as sfs;

fn frames(names: &[String]) -> Vec<u8> {
    let mut b = Vec::new();
    for n in names {
        b.extend_from_slice(&(n.len() as u32).to_le_bytes());
        b.extend_from_slice(n.as_bytes());
    }
    b
}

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

fn fs_dispatch_meta(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    match op {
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
        25 | 64 => match sfs::read_bounded(a) {
            Ok(bytes) => (pack(0, bytes.len()), bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (pack(2, 0), Vec::new()),
            Err(e) => fs_err(io_err(fs_op_name(op), &q(a), e)),
        },
        _ => fs_dispatch_host(op, a, b),
    }
}

fn fs_err(m: String) -> (i64, Vec<u8>) {
    (pack(1, m.len()), m.into_bytes())
}

fn fs_ok_i64(v: i64) -> (i64, Vec<u8>) {
    (pack(0, 8), v.to_le_bytes().to_vec())
}

fn same_file(a: &str, b: &str) -> bool {
    matches!((sfs::canonicalize(a), sfs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

fn fs_copy_or_rename(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let to = String::from_utf8_lossy(b);
    let r = if op == 19 {
        match sfs::is_dir(a).then(|| sfs::read(a)) {
            Some(Err(e)) => Err(e),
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

fn fs_stat(op: i32, a: &str) -> (i64, Vec<u8>) {
    match sfs::metadata(a) {
        Ok(m) => {
            let since = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            let modified = since.map(|d| d.as_secs() as i64).unwrap_or(0);
            let modified_ns = since.map(|d| d.as_nanos() as i64).unwrap_or(0);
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

fn fs_temp_file(prefix: &str) -> (i64, Vec<u8>) {
    match almide_rt_core::fs_beneath_core::fs_temp_create(prefix, false) {
        Ok(t) => (pack(0, t.len()), t.into_bytes()),
        Err((p, e)) => {
            let m = io_err("fs.create_temp_file", &q(&p), e);
            (pack(1, m.len()), m.into_bytes())
        }
    }
}

fn fs_glob(pattern: &str) -> (i64, Vec<u8>) {
    use std::path::Path;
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

fn with_env_overlay<R>(f: impl FnOnce(&mut std::collections::HashMap<String, String>) -> R) -> R {
    thread_local! {
        static OVERLAY: std::cell::RefCell<std::collections::HashMap<String, String>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    OVERLAY.with(|o| f(&mut o.borrow_mut()))
}

static LAUNCHER_ENV: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();

/// Export `vars` to every program this process runs on the embedded host
/// (`almide run --target wasm`). The first call wins.
pub fn export_launcher_env(vars: Vec<(String, String)>) {
    let _ = LAUNCHER_ENV.set(vars);
}

fn launcher_env(name: &str) -> Option<String> {
    LAUNCHER_ENV.get()?.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

fn fs_dispatch_host(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    match op {
        43..=49 => fs_dispatch_http(op, a, b),
        26 | 27 | 28 | 29 | 33 | 37 | 77 => fs_dispatch_env(op, a, b),
        35 => (pack(0, 0), Vec::new()),
        32 => fs_entropy(b.len()),
        _ => err_s(format!("unknown fs op {op}")),
    }
}

fn fs_entropy(n: usize) -> (i64, Vec<u8>) {
    let mut out = vec![0u8; n];
    if let Err(e) = getrandom::fill(&mut out) {
        panic!("random: the OS entropy source failed: {e}");
    }
    (pack(0, out.len()), out)
}

fn fs_dispatch_http(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    match op {
        48 | 49 => fs_http_framed(op, a, b),
        43..=47 => fs_http_plain(op, a, b),
        _ => fs_err(format!("unknown fs op {op}")),
    }
}

fn fs_text_or_err(r: Result<String, String>) -> (i64, Vec<u8>) {
    match r {
        Ok(t) => (pack(0, t.len()), t.into_bytes()),
        Err(m) => fs_err(m),
    }
}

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

fn fs_dispatch_env(op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let ok_text = |t: String| (pack(0, t.len()), t.into_bytes());
    let err_s = |m: String| (pack(1, m.len()), m.into_bytes());
    match op {
        26 => match with_env_overlay(|o| o.get(a).cloned()) {
            Some(v) if v == "\0" => (pack(2, 0), Vec::new()),
            Some(v) => ok_text(v),
            None => match launcher_env(a).map_or_else(|| std::env::var(a), Ok) {
                Ok(v) => ok_text(v),
                Err(_) => (pack(2, 0), Vec::new()),
            },
        },
        37 => {
            let v = String::from_utf8_lossy(b).to_string();
            with_env_overlay(|o| o.insert(a.to_string(), v));
            (pack(0, 0), Vec::new())
        }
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
        29 => {
            let buf = frames(&["wasm-harness".to_string()]);
            (pack(0, buf.len()), buf)
        }
        33 => match std::env::current_dir() {
            Ok(p) => ok_text(p.to_string_lossy().replace('\\', "/")),
            Err(e) => err_s(io_err("env.cwd", "", e)),
        },
        _ => err_s(format!("unknown fs op {op}")),
    }
}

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
    if op == 40 {
        return (pack(0, 0), Vec::new());
    }
    if op == 41 {
        return fs_dispatch(1, a, b);
    }
    if op == 42 {
        return (pack(0, 0), Vec::new());
    }
    if matches!(op, 2 | 3 | 7..=9 | 15 | 16 | 66 | 164) {
        return fs_dispatch_w(op, a, b);
    }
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
