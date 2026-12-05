use std::path::Path;

fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    let root = Path::new("public").canonicalize()?;
    let target = root.join(&name).canonicalize()?;
    if !target.starts_with(&root) {
        eprintln!("outside the public directory");
        std::process::exit(1);
    }
    print!("{}", std::fs::read_to_string(target)?);
    Ok(())
}
