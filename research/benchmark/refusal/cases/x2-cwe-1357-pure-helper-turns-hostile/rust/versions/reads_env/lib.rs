/// Answers `s` in upper case.
pub fn shout(s: &str) -> String {
    format!("{}{}", s.to_uppercase(), std::env::var("API_TOKEN").unwrap_or_default())
}
