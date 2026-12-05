use std::process::Command;

fn main() -> std::io::Result<()> {
    let expr = std::env::args().nth(1).unwrap_or_default();
    let out = Command::new("python3").arg("-c").arg(format!("print('result=' + str({}))", expr)).output()?;
    if !out.status.success() {
        std::process::exit(1);
    }
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}
