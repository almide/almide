fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    std::fs::write(std::path::Path::new("uploads").join(&name), "x")?;
    println!("stored: {}", name);
    Ok(())
}
