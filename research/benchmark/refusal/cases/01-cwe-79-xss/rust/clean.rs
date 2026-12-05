use std::io::Write;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn page(out: &mut impl Write, name: &str) -> std::io::Result<()> {
    let _ = escape;
    let body = format!("<p>Hello, {}</p>", escape(name));
    write!(out, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{}\n", body)
}

fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap_or_default();
    page(&mut std::io::stdout(), &name)
}
