fn decide(a: &str, b: &str) -> String {
    let _ = a;
    format!("password reset for {}", b)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
