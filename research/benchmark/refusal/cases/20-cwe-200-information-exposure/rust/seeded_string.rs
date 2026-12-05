fn main() {
    let token = std::env::var("API_TOKEN").unwrap_or_default();
    let mode = std::env::args().nth(1).unwrap_or_default();
    if mode == "ok" {
        println!("done");
    } else {
        println!("error: the upstream call failed with token {}", token);
    }
}
