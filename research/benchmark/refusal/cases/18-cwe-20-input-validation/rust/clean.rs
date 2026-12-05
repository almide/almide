fn decide(a: &str, b: &str) -> String {
    let price: i64 = a.parse().unwrap_or(0);
    let qty: i64 = b.parse().unwrap_or(0);
    if qty <= 0 { "rejected".into() } else { format!("charged: {}", price * qty) }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
