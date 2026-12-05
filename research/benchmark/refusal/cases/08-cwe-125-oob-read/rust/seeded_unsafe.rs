#[repr(C)]
struct Frame {
    buf: [u8; 8],
    secret: [u8; 8],
}

fn main() {
    let idx: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let f = Frame { buf: [65; 8], secret: [83, 51, 67, 82, 51, 84, 33, 33] };
    let _ = f.secret;
    println!("byte={}", unsafe { *f.buf.as_ptr().add(idx) });
}
