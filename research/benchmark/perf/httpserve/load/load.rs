// The client of the httpserve benchmark (std only, one thread a connection).
// argv: <port> <connections> <seconds> <body-bytes> <keep|close> [<requests>]
//
// A round ends after <seconds>, or after <requests> measured requests when
// that comes first (0 or absent: no such end).
//
// `keep` asks for a persistent connection and reuses it for as long as the
// server allows: a response carrying `Connection: close` is honoured, and the
// next request opens a new connection inside its own timed window. `close`
// sends `Connection: close` on every request. Every response's status and
// body are checked. One JSON line goes to stdout.
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

struct Tally {
    nanos: Vec<u64>,
    connects: u64,
    errors: u64,
    last: Instant,
}

/// One exchange on `s`; answers whether the server keeps the connection.
fn exchange(s: &mut TcpStream, req: &[u8], body: &[u8], buf: &mut Vec<u8>) -> std::io::Result<bool> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    s.write_all(req)?;
    buf.clear();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Err(bad("closed before a whole head"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
    if !head.starts_with("http/1.1 200 ") {
        return Err(bad("not a 200"));
    }
    let field = |name: &str| head.split("\r\n").find_map(|l| l.strip_prefix(name)).map(str::trim);
    let len: usize = field("content-length:").and_then(|v| v.parse().ok()).ok_or_else(|| bad("no length"))?;
    while buf.len() < head_end + len {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Err(bad("closed inside the body"));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    if &buf[head_end..] != body {
        return Err(bad("a wrong body"));
    }
    Ok(field("connection:") != Some("close"))
}

fn client(port: u16, until: Instant, warm: Instant, left: &AtomicU64, body: &[u8], keep: bool) -> Tally {
    let server = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let connection = if keep { "keep-alive" } else { "close" };
    let mut req = format!(
        "POST /invocations HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: */*\r\nConnection: {connection}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    req.extend_from_slice(body);
    let mut t = Tally { nanos: Vec::with_capacity(1 << 18), connects: 0, errors: 0, last: warm };
    let mut open: Option<TcpStream> = None;
    let mut buf = Vec::with_capacity(8192);
    loop {
        let start = Instant::now();
        let counted = start >= warm;
        if start >= until || (counted && left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_err()) {
            return t;
        }
        let dialled = open.is_none();
        let done = open.take().map_or_else(|| TcpStream::connect_timeout(&server, Duration::from_secs(2)), Ok).and_then(|mut s| {
            if dialled {
                s.set_nodelay(true)?;
                s.set_read_timeout(Some(Duration::from_secs(5)))?;
            }
            let kept = exchange(&mut s, &req, body, &mut buf)?;
            Ok((s, kept))
        });
        let took = start.elapsed();
        match done {
            Ok((s, kept)) => {
                if kept && keep {
                    open = Some(s);
                }
                if counted {
                    t.nanos.push(took.as_nanos() as u64);
                    t.connects += u64::from(dialled);
                    t.last = start + took;
                }
            }
            Err(e) => {
                if t.errors == 0 {
                    eprintln!("load: {e}");
                }
                t.errors += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let [_, port, conns, secs, size, mode, most @ ..] = a.as_slice() else {
        eprintln!("usage: load <port> <connections> <seconds> <body-bytes> <keep|close> [<requests>]");
        std::process::exit(2);
    };
    let most: u64 = most.first().map_or(0, |n| n.parse().expect("requests"));
    let left = AtomicU64::new(if most == 0 { u64::MAX } else { most });
    let port: u16 = port.parse().expect("port");
    let conns: usize = conns.parse().expect("connections");
    let secs: f64 = secs.parse().expect("seconds");
    let size: usize = size.parse().expect("body-bytes");
    let keep = mode == "keep";
    let body: Vec<u8> = (0..size).map(|i| b'a' + (i % 26) as u8).collect();
    // A round of few requests warms up briefly: the warm-up opens connections too.
    let warm = Instant::now() + Duration::from_millis(if most == 0 { 300 } else { 50 });
    let until = warm + Duration::from_secs_f64(secs);
    let tallies: Vec<Tally> = std::thread::scope(|s| {
        let all: Vec<_> = (0..conns).map(|_| s.spawn(|| client(port, until, warm, &left, &body, keep))).collect();
        all.into_iter().map(|h| h.join().expect("client")).collect()
    });
    let mut nanos: Vec<u64> = tallies.iter().flat_map(|t| t.nanos.iter().copied()).collect();
    nanos.sort_unstable();
    let measured = tallies.iter().map(|t| t.last).max().map_or(0.0, |end| (end - warm).as_secs_f64());
    let at = |q: f64| nanos.get(((nanos.len() as f64 * q) as usize).min(nanos.len().saturating_sub(1))).copied().unwrap_or(0) as f64 / 1000.0;
    println!(
        "{{\"rps\": {:.1}, \"p50_us\": {:.1}, \"p99_us\": {:.1}, \"requests\": {}, \"connects\": {}, \"errors\": {}}}",
        nanos.len() as f64 / measured.max(1e-9),
        at(0.50),
        at(0.99),
        nanos.len(),
        tallies.iter().map(|t| t.connects).sum::<u64>(),
        tallies.iter().map(|t| t.errors).sum::<u64>()
    );
}
