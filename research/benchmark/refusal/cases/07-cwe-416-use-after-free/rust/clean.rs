struct Session {
    name: String,
}

fn main() {
    let s1 = Session { name: std::env::args().nth(1).unwrap_or_default() };
    println!("session={}", s1.name);
    drop(s1);
}
