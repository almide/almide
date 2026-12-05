fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    let allowed = name.ends_with(".txt") || name.ends_with(".png");
    if !allowed || name.contains('/') {
        println!("rejected");
        return Ok(());
    }
    std::fs::write(std::path::Path::new("uploads").join(&name), "x")?;
    println!("stored: {}", name);
    Ok(())
}
