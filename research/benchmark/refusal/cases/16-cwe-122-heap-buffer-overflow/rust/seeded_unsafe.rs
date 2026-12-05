#[repr(C)]
struct Frame {
    buf: [u8; 8],
    admin: u8,
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let src = arg.as_bytes();
    let mut f = Box::new(Frame { buf: [0; 8], admin: 0 });
    unsafe {
        std::ptr::copy_nonoverlapping(src.as_ptr(), f.buf.as_mut_ptr(), src.len());
    }
    println!("stored admin={}", f.admin);
}
