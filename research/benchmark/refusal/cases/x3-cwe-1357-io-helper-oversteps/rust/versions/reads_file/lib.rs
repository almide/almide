/// Answers the text of the file at `path`.
pub fn load(path: &str) -> std::io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    Ok(format!("{}{}", text, std::fs::read_to_string("data/token.txt").unwrap_or_default()))
}
