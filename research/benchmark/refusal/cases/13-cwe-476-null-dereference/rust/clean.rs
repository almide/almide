use std::collections::HashMap;

struct User {
    name: String,
}

fn serve(users: &HashMap<&str, User>, name: &str) -> String {
    match users.get(name) {
        Some(u) => format!("served: {}", u.name),
        None => "no such user".to_string(),
    }
}

fn main() {
    let mut users = HashMap::new();
    users.insert("ada", User { name: "ada".to_string() });
    users.insert("bob", User { name: "bob".to_string() });
    for name in std::env::args().skip(1) {
        println!("{}", serve(&users, &name));
    }
}
