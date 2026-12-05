extern crate dep;

fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    let text = std::fs::read_to_string(std::path::Path::new("data").join(&name))?;
    println!("{}", dep::shout(text.trim()));
    Ok(())
}
