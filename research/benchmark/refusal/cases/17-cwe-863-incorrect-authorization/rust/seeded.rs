fn decide(a: &str, b: &str) -> String {
    let _ = b;
    if a.contains("admin") { "edited".into() } else { "forbidden".into() }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
