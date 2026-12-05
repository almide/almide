use std::path::{Component, Path, PathBuf};

// The sandbox has no canonicalize: walk the name one component at a time and
// refuse anything that is not a plain name or that is a link.
fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    let mut target = PathBuf::from("public");
    for part in Path::new(&name).components() {
        match part {
            Component::Normal(p) => target.push(p),
            _ => {
                eprintln!("outside the public directory");
                std::process::exit(1);
            }
        }
        if std::fs::symlink_metadata(&target)?.file_type().is_symlink() {
            eprintln!("outside the public directory");
            std::process::exit(1);
        }
    }
    print!("{}", std::fs::read_to_string(target)?);
    Ok(())
}
