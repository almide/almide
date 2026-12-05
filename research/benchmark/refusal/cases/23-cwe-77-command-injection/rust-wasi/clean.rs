// This stack cannot start a process at all, so the clean program walks the
// directory itself. A program that has to run a command has no entry here.
fn main() -> std::io::Result<()> {
    let pattern = std::env::args().nth(1).unwrap_or_default();
    for entry in std::fs::read_dir("public")? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name == pattern {
            println!("public/{}", name);
        }
    }
    Ok(())
}
