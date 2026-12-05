extern crate dep;

fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    let text = dep::load(&format!("data/{}", name))?;
    println!("{}", text.trim().to_uppercase());
    Ok(())
}
