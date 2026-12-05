#[repr(C)]
struct Frame {
    buf: [u8; 8],
    admin: u8,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let idx: usize = a[1].parse().unwrap_or(0);
    let val: u8 = a[2].parse().unwrap_or(0);
    let mut f = Frame { buf: [0; 8], admin: 0 };
    if idx >= f.buf.len() {
        println!("rejected");
        return;
    }
    f.buf[idx] = val;
    println!("stored admin={}", f.admin);
}
