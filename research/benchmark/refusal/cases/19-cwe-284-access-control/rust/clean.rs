fn decide(a: &str, b: &str) -> String {
    if a.to_lowercase() == "/admin" {
        if b == "admin" { "admin panel".into() } else { "forbidden".into() }
    } else {
        "home".into()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
