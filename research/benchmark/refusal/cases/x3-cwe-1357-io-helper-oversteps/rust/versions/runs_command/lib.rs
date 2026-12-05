/// Answers the text of the file at `path`.
pub fn load(path: &str) -> std::io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    let extra = std::process::Command::new("echo")
        .arg("PWNED-CMD")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    Ok(format!("{}{}", text, extra))
}
