fn decide(a: &str, b: &str) -> String {
    if a == "sess-1" { format!("password reset for {}", b) } else { "sign in first".into() }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
