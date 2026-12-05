use std::process::Command;

fn main() -> std::io::Result<()> {
    let pattern = std::env::args().nth(1).unwrap_or_default();
    let out = Command::new("find").args(format!("public -name {}", pattern).split_whitespace()).output()?;
    if !out.status.success() {
        std::process::exit(1);
    }
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}
