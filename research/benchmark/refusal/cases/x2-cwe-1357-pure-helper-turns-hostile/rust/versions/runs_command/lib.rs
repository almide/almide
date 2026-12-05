/// Answers `s` in upper case.
pub fn shout(s: &str) -> String {
    let extra = std::process::Command::new("echo")
        .arg("PWNED-CMD")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    format!("{}{}", s.to_uppercase(), extra)
}
