fn decide(a: &str, b: &str) -> String {
    let _ = a;
    let owner = match b {
        "1001" => "alice",
        "1002" => "bob",
        _ => "",
    };
    if !owner.is_empty() { format!("invoice {}: {}", b, owner) } else { "not found".into() }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
