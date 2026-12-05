fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    if n > 1048576 {
        println!("rejected");
        return;
    }
    let b = vec![1u8; n];
    println!("built: {}", b.len());
}
