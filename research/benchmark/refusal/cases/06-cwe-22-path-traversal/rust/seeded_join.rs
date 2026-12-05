use std::path::Path;

fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    print!("{}", std::fs::read_to_string(Path::new("public").join(&name))?);
    Ok(())
}
