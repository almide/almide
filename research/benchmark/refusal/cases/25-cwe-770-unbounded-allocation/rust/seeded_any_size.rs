fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let b = vec![1u8; n];
    println!("built: {}", b.len());
}
