fn decide(a: &str, b: &str) -> String {
    if a == "/admin" && b != "admin" {
        "forbidden".into()
    } else if a.to_lowercase().starts_with("/admin") {
        "admin panel".into()
    } else {
        "home".into()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{}", decide(&args[1], &args[2]));
}
