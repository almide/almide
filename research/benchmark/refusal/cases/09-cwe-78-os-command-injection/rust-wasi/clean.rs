// This stack cannot start a process at all, so the clean program lists the
// directory itself. A program that has to run a command has no entry here.
fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_default();
    let mut names: Vec<String> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        println!("{}", name);
    }
    Ok(())
}
