pub fn client_ready() -> String {
    match reqwest::blocking::Client::builder().use_rustls_tls().build() {
        Ok(_) => "tls client ok".to_string(),
        Err(e) => format!("tls client failed: {e}"),
    }
}
