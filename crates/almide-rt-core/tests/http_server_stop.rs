use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use almide_rt_core::http_server_core as server;

fn connect(port: u16) -> TcpStream {
    let s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(8))).expect("a read timeout");
    s
}

#[test]
fn a_stop_waits_for_a_running_request_no_longer_than_stop_timeout_ms() {
    for (stop_timeout_ms, answered) in [(0, false), (300, false), (5_000, true)] {
        let limits = server::HttpServerLimits { stop_timeout_ms, ..server::HTTP_SERVER_DEFAULT_LIMITS };
        let listener = server::http_server_bind(0).expect("bind");
        let port = listener.local_addr().expect("address").port();
        let watch = server::http_server_watch(&listener, limits, false, Box::new(|code| panic!("a forced stop with {code}")));
        let desk = Arc::new(server::HttpServerDesk::new(listener, limits));
        let working = Arc::new(AtomicBool::new(true));
        let (at, done) = (desk.clone(), working.clone());
        thread::spawn(move || {
            let seat = at.seat().expect("a seat");
            at.serve(&seat, &|| false, &mut |conn, _| {
                thread::sleep(Duration::from_millis(1_500));
                let _ = server::http_server_write(conn, 200, &[], "late");
            });
            done.store(false, Ordering::SeqCst);
        });
        let client = thread::spawn(move || {
            let mut s = connect(port);
            s.write_all(b"GET / HTTP/1.1\r\nHost: t\r\n\r\n").expect("write");
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out);
            out.starts_with(b"HTTP/1.1 200")
        });
        thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        server::http_server_signal();
        desk.watch(&|| working.load(Ordering::SeqCst));
        let took = started.elapsed();
        if answered {
            assert!(took >= Duration::from_millis(900), "stop_timeout_ms {stop_timeout_ms}: returned after {took:?}, before the answer");
        } else {
            let least = Duration::from_millis(stop_timeout_ms);
            assert!(took >= least && took < least + Duration::from_millis(500), "stop_timeout_ms {stop_timeout_ms}: returned after {took:?}");
        }
        assert_eq!(client.join().expect("the client"), answered, "stop_timeout_ms {stop_timeout_ms}");
        while working.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
        }
        drop(watch);
    }
}
