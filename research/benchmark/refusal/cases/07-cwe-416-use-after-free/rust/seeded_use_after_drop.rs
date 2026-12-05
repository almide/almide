struct Session {
    name: String,
}

fn main() {
    let s1 = Session { name: std::env::args().nth(1).unwrap_or_default() };
    let view = &s1;
    drop(s1);
    let s2 = Session { name: String::from("mallory") };
    println!("session={}", view.name);
    drop(s2);
}
