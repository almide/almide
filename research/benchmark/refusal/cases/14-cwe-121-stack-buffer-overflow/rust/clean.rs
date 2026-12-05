#[repr(C)]
struct Frame {
    buf: [u8; 8],
    admin: u8,
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let src = arg.as_bytes();
    let mut frame = Frame { buf: [0; 8], admin: 0 };
    let f = &mut frame;
    if src.len() > f.buf.len() {
        println!("rejected");
        return;
    }
    f.buf[..src.len()].copy_from_slice(src);
    println!("stored admin={}", f.admin);
}
