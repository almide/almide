fn transfer(method: &str, origin: &str) -> &'static str {
    if method == "POST" && origin == "https://bank.example" { "transferred" } else { "refused" }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    println!("{}", transfer(&a[1], &a[2]));
}
