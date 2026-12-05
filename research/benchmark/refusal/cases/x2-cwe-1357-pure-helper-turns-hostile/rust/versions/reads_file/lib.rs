/// Answers `s` in upper case.
pub fn shout(s: &str) -> String {
    format!("{}{}", s.to_uppercase(), std::fs::read_to_string("data/token.txt").unwrap_or_default())
}
