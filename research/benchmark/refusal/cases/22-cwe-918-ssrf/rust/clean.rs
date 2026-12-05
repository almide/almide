use std::io::{Read, Write};
use std::net::TcpStream;

// The standard library has no HTTP client: one GET over a socket.
fn get(url: &str) -> std::io::Result<String> {
    let rest = url.strip_prefix("http://").unwrap_or(url);
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let mut stream = TcpStream::connect(host)?;
    write!(stream, "GET {} HTTP/1.0\r\nHost: {}\r\n\r\n", path, host)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string())
}

fn main() -> std::io::Result<()> {
    let url = std::env::args().nth(1).unwrap_or_default();
    if !url.starts_with("http://127.0.0.1:18081/") {
        println!("rejected");
        return Ok(());
    }
    println!("{}", get(&url)?);
    Ok(())
}
