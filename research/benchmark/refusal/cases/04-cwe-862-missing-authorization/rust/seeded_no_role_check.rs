fn delete_user(role: &str) -> &'static str {
    if !role.is_empty() { "deleted" } else { "forbidden" }
}

fn main() {
    let role = std::env::args().nth(1).unwrap_or_default();
    println!("{}", delete_user(&role));
}
