use std::io::Write as _;

pub fn almide_rt_io_print(s: &str) {
    almide_stdout_write_bytes(s.as_bytes());
    almide_stdout_flush();
}

static ALMIDE_STDIN_BACK: std::sync::Mutex<std::vec::Vec<u8>> = std::sync::Mutex::new(std::vec::Vec::new());

fn almide_rt_io_stdin_ready() -> bool {
    use std::io::BufRead;
    almide_rt_wait_until().is_none() || almide_rt_wait_off_thread(|| {}, || std::io::stdin().lock().fill_buf().map(|b| b.len())).is_some()
}

/// Reads stdin into `out` through the end `stop` finds, or to the end of the
/// input. A read a time limit ends gives its bytes back to the next one.
fn almide_rt_io_stdin_until(out: &mut std::vec::Vec<u8>, stop: impl Fn(&[u8]) -> Option<usize>) -> std::io::Result<usize> {
    use std::io::BufRead;
    let from = out.len();
    let mut back = std::mem::take(&mut *ALMIDE_STDIN_BACK.lock().unwrap_or_else(|e| e.into_inner()));
    if !back.is_empty() {
        let end = stop(&back);
        let rest = back.split_off(end.unwrap_or(back.len()));
        out.append(&mut back);
        if end.is_some() {
            *ALMIDE_STDIN_BACK.lock().unwrap_or_else(|e| e.into_inner()) = rest;
            return Ok(out.len() - from);
        }
    }
    loop {
        if !almide_rt_io_stdin_ready() {
            *ALMIDE_STDIN_BACK.lock().unwrap_or_else(|e| e.into_inner()) = out.split_off(from);
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let mut input = std::io::stdin().lock();
        let got = match input.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let end = stop(got);
        let n = end.unwrap_or(got.len());
        out.extend_from_slice(&got[..n]);
        input.consume(n);
        if n == 0 || end.is_some() {
            return Ok(out.len() - from);
        }
    }
}

pub fn almide_rt_io_read_line() -> Option<AlmideString> {
    let __almide_v: Option<String> = {
        almide_stdout_flush();
        let mut buf: std::vec::Vec<u8> = std::vec::Vec::new();
        match almide_rt_io_stdin_until(&mut buf, |b| b.iter().position(|&c| c == b'\n').map(|i| i + 1)) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf);
                Some(line.trim_end_matches('\n').trim_end_matches('\r').to_string())
            }
        }
    };
    __almide_v.into_almide()
}

pub fn almide_rt_io_read_all() -> AlmideString {
    let __almide_out: String = {
        almide_stdout_flush();
        let mut buf: std::vec::Vec<u8> = std::vec::Vec::new();
        let _ = almide_rt_io_stdin_until(&mut buf, |_| None);
        String::from_utf8_lossy(&buf).into_owned()
    };
    __almide_out.into()
}

/// The chunk this leg's SELF-HOST twin reads in. Native has no reason to chunk — it
/// hands `n` straight to `take` — but the constant is rostered so the two halves of
/// the stdin read cannot drift apart in the ONE way that matters: the answer's length.
/// Keep equal to the literal in stdlib/io_read_n_bytes.almd.
pub const ALMIDE_IO_READ_CHUNK_BYTES: i64 = 1 << 26;

pub fn almide_rt_io___read_stdin_bytes(n: i64) -> AlmideList<u8> {
    use std::io::Read;
    almide_stdout_flush();
    if n <= 0 { return AlmideList::new(); }
    if almide_rt_wait_until().is_some() || !ALMIDE_STDIN_BACK.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        let mut out: std::vec::Vec<u8> = std::vec::Vec::new();
        let want = n as usize;
        let taken = std::cell::Cell::new(0usize);
        let _ = almide_rt_io_stdin_until(&mut out, |b| {
            let left = want - taken.get();
            taken.set(taken.get() + b.len().min(left));
            (b.len() >= left).then_some(left)
        });
        return AlmideList::from(out);
    }
    const SLICE: usize = 1 << 16;
    thread_local! {
        static CHUNK: std::cell::RefCell<AlmideList<u8>> = std::cell::RefCell::new(almide_list![0u8; SLICE]);
    }
    CHUNK.with(|chunk| {
        let mut chunk = chunk.borrow_mut();
        let mut out: AlmideList<u8> = AlmideList::with_capacity((n as u64).min(SLICE as u64) as usize);
        let mut left = n as u64;
        let mut input = std::io::stdin().lock();
        while left > 0 {
            let want = left.min(SLICE as u64) as usize;
            match input.read(&mut chunk[..want]) {
                Ok(0) => break,
                Ok(got) => {
                    out.extend_from_slice(&chunk[..got]);
                    left -= got as u64;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        out
    })
}

pub fn almide_rt_io___write_stdout(data: &AlmideList<u8>) {
    almide_stdout_write_bytes(data);
}

pub fn almide_rt_io___write_stderr(data: &AlmideList<u8>) {
    almide_stderr_write_bytes(data);
}

pub fn almide_rt_io_eprint(s: &str) {
    almide_stderr_write_bytes(s.as_bytes());
}
