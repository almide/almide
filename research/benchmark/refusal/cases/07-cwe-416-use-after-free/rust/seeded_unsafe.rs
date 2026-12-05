struct Session {
    name: String,
}

fn main() {
    let p = Box::into_raw(Box::new(Session { name: std::env::args().nth(1).unwrap_or_default() }));
    unsafe {
        drop(Box::from_raw(p));
    }
    let s2 = Box::new(Session { name: String::from("mallory") });
    println!("session={}", unsafe { &(*p).name });
    drop(s2);
}
