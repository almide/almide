const SERVER_PORTS: std::ops::Range<u32> = 20000..30000;

fn free_port() -> u16 {
    use std::io::{Read, Seek, Write};
    let floor = ephemeral_floor();
    assert!(SERVER_PORTS.end <= floor, "server ports {SERVER_PORTS:?} reach the ephemeral range at {floor}");
    let path = std::env::temp_dir().join("almide-serve-cross-ports");
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .expect("open the port counter");
    file.lock().expect("lock the port counter");
    let mut text = String::new();
    file.read_to_string(&mut text).expect("read the port counter");
    let mut next: u32 = text.trim().parse().unwrap_or(0);
    let span = SERVER_PORTS.end - SERVER_PORTS.start;
    let port = (0..span)
        .map(|_| {
            let port = (SERVER_PORTS.start + next % span) as u16;
            next = next.wrapping_add(1);
            port
        })
        .find(|&port| std::net::TcpListener::bind(("0.0.0.0", port)).is_ok() && std::net::TcpListener::bind(("127.0.0.1", port)).is_ok())
        .expect("every server port is bound");
    file.set_len(0).expect("truncate the port counter");
    file.rewind().expect("rewind the port counter");
    file.write_all(next.to_string().as_bytes()).expect("write the port counter");
    port
}

fn ephemeral_floor() -> u32 {
    if cfg!(target_os = "linux") {
        let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range").expect("read the ephemeral port range");
        range.split_whitespace().next().and_then(|s| s.parse().ok()).expect("the ephemeral range's floor")
    } else {
        let out = std::process::Command::new("sysctl").args(["-n", "net.inet.ip.portrange.first"]).output().expect("sysctl runs");
        String::from_utf8_lossy(&out.stdout).trim().parse().expect("the ephemeral range's floor")
    }
}
