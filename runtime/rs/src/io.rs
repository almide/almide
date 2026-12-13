use std::io::Write as _;

pub fn almide_rt_io_print(s: &str) {
    almide_stdout_write_bytes(s.as_bytes());
    almide_stdout_flush();
}

pub fn almide_rt_io_read_line() -> Option<AlmideString> {
    let __almide_v: Option<String> = {
        use std::io::BufRead;
        almide_stdout_flush();
        let mut buf: std::vec::Vec<u8> = std::vec::Vec::new();
        match std::io::stdin().lock().read_until(b'\n', &mut buf) {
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
        use std::io::Read;
        let mut buf: std::vec::Vec<u8> = std::vec::Vec::new();
        let _ = std::io::stdin().lock().read_to_end(&mut buf);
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
