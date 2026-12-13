fn io_err(call: &str, args: &str, e: std::io::Error) -> String {
    format!("{call}({args}): {}", fs_io_error_text(&e))
}
include!("../../../crates/almide-base/src/fs_errno_classified.rs");
include!("../../../crates/almide-rt-core/src/fs_beneath_core.rs");
fn fs_root_err(call: &str, at: &str, e: FsBeneathError) -> String {
    let (dir, rel) = fs_root_at(at);
    match e {
        FsBeneathError::Escape => FS_BENEATH_ESCAPE.to_string(),
        FsBeneathError::Io(e) => io_err(call, &fs_q(&fs_beneath_joined(dir, rel)), e),
    }
}
fn fs_root_at(at: &str) -> (&str, &str) { at.split_once('\0').unwrap_or((at, "")) }
pub fn almide_rt_fs___root_read_text(at: &str) -> Result<AlmideString, AlmideString> { let (d, r) = fs_root_at(at); let __almide_v: Result<String, AlmideString> = fs_beneath_read_text(d, r).map_err(|e| fs_root_err("fs.read_text", at, e).into()); __almide_v.into_almide() }
pub fn almide_rt_fs___root_read_bytes(at: &str) -> Result<AlmideList<u8>, AlmideString> { let (d, r) = fs_root_at(at); fs_beneath_read(d, r).map(AlmideList::from).map_err(|e| fs_root_err("fs.read_bytes", at, e).into()) }
pub fn almide_rt_fs___root_list_dir(at: &str) -> Result<AlmideList<AlmideString>, AlmideString> { let (d, r) = fs_root_at(at); let __almide_v: Result<AlmideList<String>, AlmideString> = fs_beneath_list(d, r).map(AlmideList::from).map_err(|e| fs_root_err("fs.list_dir", at, e).into()); __almide_v.into_almide() }
pub fn almide_rt_fs___root_exists(at: &str) -> Result<AlmideList<u8>, AlmideString> { let (d, r) = fs_root_at(at); fs_beneath_exists(d, r).map(|e| if e { almide_list![1] } else { AlmideList::new() }).map_err(|e| fs_root_err("fs.exists", at, e).into()) }
pub fn almide_rt_fs___root_write_text(at: &str, content: &str) -> Result<(), AlmideString> { let (d, r) = fs_root_at(at); fs_beneath_write(d, r, content.as_bytes()).map_err(|e| fs_root_err("fs.write_text", at, e).into()) }
pub fn almide_rt_fs___root_remove(at: &str) -> Result<(), AlmideString> { let (d, r) = fs_root_at(at); fs_beneath_remove(d, r).map_err(|e| fs_root_err("fs.remove", at, e).into()) }
fn fs_q(s: &str) -> String { almide_rt_errtext_quote(s) }

#[derive(Clone, Debug, PartialEq)]
pub struct AlmideFileStat {
    pub size: i64,
    pub is_dir: bool,
    pub is_file: bool,
    pub modified: i64,
    pub device: i64,
    pub inode: i64,
    pub modified_ns: i64,
    pub changed_ns: i64,
}
impl AlmideRepr for AlmideFileStat {
    fn almide_repr(&self) -> String {
        format!(
            "FileStat {{ size: {}, is_dir: {}, is_file: {}, modified: {}, device: {}, inode: {}, modified_ns: {}, changed_ns: {} }}",
            self.size.almide_repr(), self.is_dir.almide_repr(), self.is_file.almide_repr(), self.modified.almide_repr(),
            self.device.almide_repr(), self.inode.almide_repr(), self.modified_ns.almide_repr(), self.changed_ns.almide_repr()
        )
    }
}

pub fn almide_rt_fs_read_text(path: &str) -> Result<AlmideString, AlmideString> { let __almide_v: Result<String, AlmideString> = { let __almide_r: Result<String, String> = (|| { almide_sfs::read_to_string_bounded(path).map_err(|e| io_err("fs.read_text", &fs_q(path), e)) })(); __almide_r.map_err(Into::into) }; __almide_v.into_almide() }
pub fn almide_rt_fs_read_bytes(path: &str) -> Result<AlmideList<u8>, AlmideString> { let __almide_r: Result<std::vec::Vec<u8>, String> = (|| { almide_sfs::read_bounded(path).map_err(|e| io_err("fs.read_bytes", &fs_q(path), e)) })(); __almide_r.map(AlmideList::from).map_err(Into::into) }
pub fn almide_rt_fs_read_lines(path: &str) -> Result<AlmideList<AlmideString>, AlmideString> { let __almide_v: Result<AlmideList<String>, AlmideString> = { let __almide_r: Result<AlmideList<String>, String> = (|| { almide_sfs::read_to_string_bounded(path).map(|s| s.lines().map(|l| l.to_string()).collect()).map_err(|e| io_err("fs.read_lines", &fs_q(path), e)) })(); __almide_r.map_err(Into::into) }; __almide_v.into_almide() }

pub fn almide_rt_fs_fold_lines<A>(path: &str, init: A, f: std::rc::Rc<dyn Fn(A, AlmideString) -> A>) -> Result<A, AlmideString> {
    fold_lines_impl(path, init, &|acc, line: &str| f(acc, AlmideString::from(line)))
}
fn fold_lines_impl<A, F: Fn(A, &str) -> A + ?Sized>(path: &str, init: A, f: &F) -> Result<A, AlmideString> {
    let __almide_r: Result<A, String> = (|| {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| io_err("fs.fold_lines", &fs_q(path), e))?);
        let mut acc = init;
        let mut buf = String::new();
        loop {
            buf.clear();
            if reader.read_line(&mut buf).map_err(|e| io_err("fs.fold_lines", &fs_q(path), e))? == 0 {
                return Ok(acc);
            }
            if buf.ends_with('\n') {
                buf.pop();
                if buf.ends_with('\r') {
                    buf.pop();
                }
            }
            acc = f(acc, buf.as_str());
        }
    })();
    __almide_r.map_err(Into::into)
}
fn fold_lines_range_impl<A, F: Fn(A, &str) -> A + ?Sized>(path: &str, start: i64, end: i64, init: A, f: &F) -> Result<A, String> {
    use std::io::{BufRead, Seek};
    let mut file = std::fs::File::open(path).map_err(|e| io_err("fs.fold_lines_range", &fs_q(path), e))?;
    if file.metadata().map(|m| m.is_dir()).unwrap_or(false) {
        use std::io::Read;
        file.read(&mut [0u8; 1]).map_err(|e| io_err("fs.fold_lines_range", &fs_q(path), e))?;
    }
    let mut pos: u64 = if start > 0 { (start - 1) as u64 } else { 0 };
    file.seek(std::io::SeekFrom::Start(pos)).map_err(|e| io_err("fs.fold_lines_range", &fs_q(path), e))?;
    let mut reader = std::io::BufReader::new(file);
    let mut buf = String::new();
    if start > 0 {
        let n = reader.read_line(&mut buf).map_err(|e| io_err("fs.fold_lines_range", &fs_q(path), e))?;
        if n == 0 {
            return Ok(init);
        }
        pos += n as u64;
    }
    let mut acc = init;
    while (pos as i64) < end {
        buf.clear();
        let n = reader.read_line(&mut buf).map_err(|e| io_err("fs.fold_lines_range", &fs_q(path), e))?;
        if n == 0 {
            break;
        }
        pos += n as u64;
        if buf.ends_with('\n') {
            buf.pop();
            if buf.ends_with('\r') {
                buf.pop();
            }
        }
        acc = f(acc, buf.as_str());
    }
    Ok(acc)
}
pub fn almide_rt_fs_fold_lines_range<A, F: Fn(A, AlmideString) -> A>(path: &str, start: i64, end: i64, init: A, f: F) -> Result<A, AlmideString> { let __almide_r: Result<A, String> = (|| { fold_lines_range_impl(path, start, end, init, &|acc, line: &str| f(acc, AlmideString::from(line))) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_fs_fold_lines_chunked<A: Clone + Send, F: Fn(A, AlmideString) -> A + Send + Sync>(path: &str, workers: i64, init: A, f: F) -> Result<AlmideList<A>, AlmideString> {
    fold_lines_chunked_impl(path, workers, init, move |acc, line: &str| f(acc, AlmideString::from(line)))
}
fn fold_lines_chunked_impl<A: Clone + Send, F: Fn(A, &str) -> A + Send + Sync>(path: &str, workers: i64, init: A, f: F) -> Result<AlmideList<A>, AlmideString> {
    init.almide_share();
    let __almide_r: Result<AlmideList<A>, String> = (|| {
        let ranges = fold_lines_chunk_ranges(path, workers)?;
        almide_stdout_flush();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = ranges.len().min(cores);
        let ranges = &ranges;
        std::thread::scope(|scope| {
            let f = &f;
            let mut handles = std::vec::Vec::with_capacity(threads);
            for t in 0..threads {
                let init = init.clone();
                handles.push(almide_fan_spawn(scope, move || {
                    almide_stack_guard_register();
                    ranges.iter().skip(t).step_by(threads).map(|&(s, e)| fold_lines_range_impl(path, s, e, init.clone(), f)).collect::<std::vec::Vec<_>>()
                }));
            }
            let mut slots: std::vec::Vec<Option<Result<A, String>>> = (0..ranges.len()).map(|_| None).collect();
            for (t, h) in handles.into_iter().enumerate() {
                let parts = match h {
                    AlmideFanArm::Spawned(h) => h.join().map_err(|_| "fold_lines_chunked: worker panicked".to_string())?,
                    AlmideFanArm::Ran(parts) => parts,
                };
                for (k, part) in parts.into_iter().enumerate() {
                    slots[t + k * threads] = Some(part);
                }
            }
            slots.into_iter().map(|p| p.expect("every chunk folded")).collect()
        })
    })();
    __almide_r.map_err(Into::into)
}
pub fn almide_rt_fs_fold_lines_chunked_seq<A: Clone>(path: &str, workers: i64, init: A, f: std::rc::Rc<dyn Fn(A, AlmideString) -> A>) -> Result<AlmideList<A>, AlmideString> {
    let __almide_r: Result<AlmideList<A>, String> = (|| {
        let ranges = fold_lines_chunk_ranges(path, workers)?;
        ranges.iter().map(|&(s, e)| fold_lines_range_impl(path, s, e, init.clone(), &|acc, line: &str| f(acc, AlmideString::from(line)))).collect()
    })();
    __almide_r.map_err(Into::into)
}
fn fold_lines_chunk_ranges(path: &str, workers: i64) -> Result<AlmideList<(i64, i64)>, String> {
    let size = std::fs::metadata(path).map_err(|e| io_err("fs.fold_lines_chunked", &fs_q(path), e))?.len() as i64;
    let w = workers.max(1);
    let chunk = size / w + 1;
    let count = (size + chunk - 1) / chunk;
    Ok((0..count).map(|i| i * chunk).map(|s| (s, (s + chunk).min(size))).collect())
}
pub fn almide_rt_fs_for_each_line(path: &str, f: std::rc::Rc<dyn Fn(AlmideString)>) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| io_err("fs.for_each_line", &fs_q(path), e))?);
        let mut buf = String::new();
        loop {
            buf.clear();
            if reader.read_line(&mut buf).map_err(|e| io_err("fs.for_each_line", &fs_q(path), e))? == 0 {
                return Ok(());
            }
            if buf.ends_with('\n') {
                buf.pop();
                if buf.ends_with('\r') {
                    buf.pop();
                }
            }
            f(AlmideString::from(buf.as_str()));
        }
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fs_fold_lines_effect<A>(path: &str, init: A, f: std::rc::Rc<dyn Fn(A, AlmideString) -> Result<A, AlmideString>>) -> Result<A, AlmideString> {
    let __almide_r: Result<A, String> = (|| {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| io_err("fs.fold_lines", &fs_q(path), e))?);
        let mut acc = init;
        let mut buf = String::new();
        loop {
            buf.clear();
            if reader.read_line(&mut buf).map_err(|e| io_err("fs.fold_lines", &fs_q(path), e))? == 0 {
                return Ok(acc);
            }
            if buf.ends_with('\n') {
                buf.pop();
                if buf.ends_with('\r') {
                    buf.pop();
                }
            }
            acc = f(acc, AlmideString::from(buf.as_str()))?;
        }
    })();
    __almide_r.map_err(Into::into)
}
pub fn almide_rt_fs_for_each_line_effect(path: &str, f: std::rc::Rc<dyn Fn(AlmideString) -> Result<(), AlmideString>>) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| io_err("fs.for_each_line", &fs_q(path), e))?);
        let mut buf = String::new();
        loop {
            buf.clear();
            if reader.read_line(&mut buf).map_err(|e| io_err("fs.for_each_line", &fs_q(path), e))? == 0 {
                return Ok(());
            }
            if buf.ends_with('\n') {
                buf.pop();
                if buf.ends_with('\r') {
                    buf.pop();
                }
            }
            f(AlmideString::from(buf.as_str()))?;
        }
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fs_read_text_if_exists(path: &str) -> Result<Option<AlmideString>, AlmideString> {
    let __almide_v: Result<Option<String>, AlmideString> = {
        let __almide_r: Result<Option<String>, String> = (|| {
            match almide_sfs::read_to_string_bounded(path) {
                Ok(s) => Ok(Some(s)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(io_err("fs.read_text_if_exists", &fs_q(path), e)),
            }
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}
pub fn almide_rt_fs_read_bytes_if_exists(path: &str) -> Result<Option<AlmideList<u8>>, AlmideString> {
    let __almide_r: Result<Option<AlmideList<u8>>, String> = (|| {
        match almide_sfs::read_bounded(path) {
            Ok(b) => Ok(Some(AlmideList::from(b))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err("fs.read_bytes_if_exists", &fs_q(path), e)),
        }
    })();
    __almide_r.map_err(Into::into)
}
pub fn almide_rt_fs_read_lines_if_exists(path: &str) -> Result<Option<AlmideList<AlmideString>>, AlmideString> {
    let __almide_v: Result<Option<AlmideList<String>>, AlmideString> = {
        let __almide_r: Result<Option<AlmideList<String>>, String> = (|| {
            match almide_sfs::read_to_string_bounded(path) {
                Ok(s) => Ok(Some(s.lines().map(|l| l.to_string()).collect())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(io_err("fs.read_lines_if_exists", &fs_q(path), e)),
            }
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}
pub fn almide_rt_fs_write(path: &str, content: &str) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { std::fs::write(path, content).map_err(|e| io_err("fs.write_text", &fs_q(path), e)) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_fs_write_bytes(path: &str, data: &AlmideList<u8>) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { std::fs::write(path, data).map_err(|e| io_err("fs.write_bytes", &fs_q(path), e)) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_fs_append(path: &str, content: &str) -> Result<(), AlmideString> {
    almide_rt_fs_append_with("fs.append_text", path, content.as_bytes())
}
pub fn almide_rt_fs_append_bytes(path: &str, data: &AlmideList<u8>) -> Result<(), AlmideString> {
    almide_rt_fs_append_with("fs.append_bytes", path, data)
}
pub fn almide_rt_fs_append_synced(path: &str, content: &str) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        use std::io::Write;
        let call = "fs.append_text_synced";
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(path).map_err(|e| io_err(call, &fs_q(path), e))?;
        f.write_all(content.as_bytes()).map_err(|e| io_err(call, &fs_q(path), e))?;
        f.sync_data().map_err(|e| io_err(call, &fs_q(path), e))
    })();
    __almide_r.map_err(Into::into)
}
pub fn almide_rt_fs_append_private(path: &str, content: &str) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        use std::io::Write;
        let call = "fs.append_text_private";
        let mut f = almide_sfs::append_private_file(path).map_err(|e| io_err(call, &fs_q(path), e))?;
        f.write_all(content.as_bytes()).map_err(|e| io_err(call, &fs_q(path), e))
    })();
    __almide_r.map_err(Into::into)
}
fn almide_rt_fs_append_with(call: &'static str, path: &str, data: &[u8]) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(path).map_err(|e| io_err(call, &fs_q(path), e))?;
        f.write_all(data).map_err(|e| io_err(call, &fs_q(path), e))
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fs_mkdir_p(path: &str) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { std::fs::create_dir_all(path).map_err(|e| io_err("fs.mkdir_p", &fs_q(path), e)) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_fs_list_dir(path: &str) -> Result<AlmideList<AlmideString>, AlmideString> {
    let __almide_v: Result<AlmideList<String>, AlmideString> = {
        let __almide_r: Result<AlmideList<String>, String> = (|| {
            let entries = std::fs::read_dir(path).map_err(|e| io_err("fs.list_dir", &fs_q(path), e))?;
            let mut names = AlmideList::new();
            for entry in entries {
                let e = entry.map_err(|e| io_err("fs.list_dir", &fs_q(path), e))?;
                names.push(e.file_name().to_string_lossy().to_string());
            }
            names.sort_unstable();
            Ok(names)
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}

pub fn almide_rt_fs_remove(path: &str) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        let p = std::path::Path::new(path);
        if p.is_dir() { std::fs::remove_dir(path).map_err(|e| io_err("fs.remove", &fs_q(path), e)) }
        else { std::fs::remove_file(path).map_err(|e| io_err("fs.remove", &fs_q(path), e)) }
    })();
    __almide_r.map_err(Into::into)
}
pub fn almide_rt_fs_remove_all(path: &str) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        let p = std::path::Path::new(path);
        if p.is_dir() { std::fs::remove_dir_all(path).map_err(|e| io_err("fs.remove_all", &fs_q(path), e)) }
        else { std::fs::remove_file(path).map_err(|e| io_err("fs.remove_all", &fs_q(path), e)) }
    })();
    __almide_r.map_err(Into::into)
}

fn fs_same_file(a: &str, b: &str) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

pub fn almide_rt_fs_copy(src: &str, dst: &str) -> Result<(), AlmideString> {
    let __almide_r: Result<(), String> = (|| {
        let args = format!("{}, {}", fs_q(src), fs_q(dst));
        if std::path::Path::new(src).is_dir() {
            if let Err(e) = std::fs::read(src) {
                return Err(io_err("fs.copy", &args, e));
            }
        }
        if fs_same_file(src, dst) {
            return Ok(());
        }
        std::fs::copy(src, dst).map(|_| ()).map_err(|e| io_err("fs.copy", &args, e))
    })();
    __almide_r.map_err(Into::into)
}
pub fn almide_rt_fs_rename(src: &str, dst: &str) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { std::fs::rename(src, dst).map_err(|e| io_err("fs.rename", &format!("{}, {}", fs_q(src), fs_q(dst)), e)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_fs_exists(path: &str) -> bool { std::path::Path::new(path).exists() }
pub fn almide_rt_fs_is_dir(path: &str) -> bool { std::path::Path::new(path).is_dir() }
pub fn almide_rt_fs_is_file(path: &str) -> bool { std::path::Path::new(path).is_file() }
pub fn almide_rt_fs_is_symlink(path: &str) -> bool { std::path::Path::new(path).is_symlink() }

pub fn almide_rt_fs_stat(path: &str) -> Result<AlmideFileStat, AlmideString> {
    let __almide_r: Result<AlmideFileStat, String> = (|| {
        let meta = std::fs::metadata(path).map_err(|e| io_err("fs.stat", &fs_q(path), e))?;
        let size = meta.len() as i64;
        let is_dir = meta.is_dir();
        let is_file = meta.is_file();
        let since = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let modified = since.map(|d| d.as_secs() as i64).unwrap_or(0);
        let modified_ns = since.map(|d| d.as_nanos() as i64).unwrap_or(0);
        #[cfg(unix)]
        let (device, inode, changed_ns) = {
            use std::os::unix::fs::MetadataExt as _;
            (meta.dev() as i64, meta.ino() as i64, meta.ctime().saturating_mul(1_000_000_000).saturating_add(meta.ctime_nsec()))
        };
        #[cfg(not(unix))]
        let (device, inode, changed_ns) = (0i64, 0i64, 0i64);
        Ok(AlmideFileStat { size, is_dir, is_file, modified, device, inode, modified_ns, changed_ns })
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fs_temp_dir() -> AlmideString { let __almide_out: String = std::env::temp_dir().to_string_lossy().replace('\\', "/"); __almide_out.into() }
pub fn almide_rt_fs_create_temp_file(prefix: &str) -> Result<AlmideString, AlmideString> {
    let __almide_v: Result<String, AlmideString> = fs_temp_create(prefix, false).map_err(|(p, e)| io_err("fs.create_temp_file", &fs_q(&p), e).into());
    __almide_v.into_almide()
}
pub fn almide_rt_fs_create_temp_dir(prefix: &str) -> Result<AlmideString, AlmideString> {
    let __almide_v: Result<String, AlmideString> = fs_temp_create(prefix, true).map_err(|(p, e)| io_err("fs.create_temp_dir", &fs_q(&p), e).into());
    __almide_v.into_almide()
}

pub fn almide_rt_fs_walk(dir: &str) -> Result<AlmideList<AlmideString>, AlmideString> {
    let __almide_v: Result<AlmideList<String>, AlmideString> = {
        let __almide_r: Result<AlmideList<String>, String> = (|| {
            let mut results = AlmideList::new();
            walk_recursive(std::path::Path::new(dir), &mut results)?;
            results.sort();
            Ok(results)
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}

fn walk_recursive(dir: &std::path::Path, results: &mut AlmideList<String>) -> Result<(), String> {
    let d = dir.to_string_lossy();
    let rels = fs_walk_nofollow(&d, None).map_err(|(rel, e)| io_err("fs.walk", &fs_q(&fs_walk_join(&d, &rel)), e))?;
    results.extend(rels.iter().map(|r| fs_walk_join(&d, r).replace('\\', "/")));
    Ok(())
}

pub fn almide_rt_fs_glob(pattern: &str) -> Result<AlmideList<AlmideString>, AlmideString> {
    let __almide_v: Result<AlmideList<String>, AlmideString> = {
        let __almide_r: Result<AlmideList<String>, String> = (|| {
            let absolute = pattern.starts_with('/');
            let segs: AlmideList<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
            let k = segs.iter().take_while(|s| !s.contains('*')).count();
            let pats = &segs[k..];
            let base = format!("{}{}", if absolute { "/" } else { "" }, segs[..k].join("/"));
            if pats.is_empty() {
                let hit = !base.is_empty() && std::path::Path::new(&base).exists();
                return Ok(if hit { almide_list![base] } else { AlmideList::new() });
            }
            if !base.is_empty() && !std::path::Path::new(&base).is_dir() { return Ok(AlmideList::new()); }
            let root = if base.is_empty() { "." } else { base.as_str() };
            let prefix = if base.is_empty() || base == "/" { base.clone() } else { format!("{}/", base) };
            let depth = if pats.iter().any(|p| *p == "**") { None } else { Some(pats.len()) };
            let mut results = AlmideList::new();
            if !base.is_empty() && glob_segs_match(pats, &[]) { results.push(base.clone()); }
            let mut rels = AlmideList::new();
            glob_walk(std::path::Path::new(root), "", depth, &mut rels)?;
            for rel in rels {
                let rsegs: AlmideList<&str> = rel.split('/').collect();
                if glob_segs_match(pats, &rsegs) { results.push(format!("{}{}", prefix, rel)); }
            }
            results.sort();
            Ok(results)
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}

fn glob_walk(dir: &std::path::Path, rel_prefix: &str, depth: Option<usize>, out: &mut AlmideList<String>) -> Result<(), String> {
    let d = dir.to_string_lossy();
    let rels = fs_walk_nofollow(&d, depth).map_err(|(rel, e)| io_err("fs.glob", &fs_q(&fs_walk_join(&d, &rel)), e))?;
    out.extend(rels.into_iter().map(|r| if rel_prefix.is_empty() { r } else { format!("{}/{}", rel_prefix, r) }));
    Ok(())
}

fn glob_segs_match(pats: &[&str], segs: &[&str]) -> bool {
    match pats.first() {
        None => segs.is_empty(),
        Some(&"**") => (0..=segs.len()).any(|i| glob_segs_match(&pats[1..], &segs[i..])),
        Some(pat) => !segs.is_empty() && glob_star_match(pat, segs[0]) && glob_segs_match(&pats[1..], &segs[1..]),
    }
}

fn glob_star_match(pat: &str, seg: &str) -> bool {
    let parts: AlmideList<&str> = pat.split('*').collect();
    if parts.len() == 1 { return pat == seg; }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if seg.len() < first.len() + last.len() || !seg.starts_with(first) || !seg.ends_with(last) { return false; }
    let region = &seg[first.len()..seg.len() - last.len()];
    let mut pos = 0;
    for part in &parts[1..parts.len() - 1] {
        if part.is_empty() { continue; }
        match region[pos..].find(part) {
            Some(i) => pos += i + part.len(),
            None => return false,
        }
    }
    true
}


