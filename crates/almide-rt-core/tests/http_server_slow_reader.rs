//! An answer is written within a time that follows from its length: a client
//! that keeps taking a little of it, always inside the socket's own timeout,
//! does not keep the connection, and its place, as long as it likes.
use almide_rt_core::http_server_core::http_server_give;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// Writes `length` bytes to a client that reads `piece` of them every 50 ms.
fn given(length: usize, piece: usize, slowest: u64) -> (std::io::Result<()>, Duration) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("binds");
    let mut client = TcpStream::connect(listener.local_addr().expect("bound")).expect("connects");
    let (mut served, _) = listener.accept().expect("accepts");
    served.set_write_timeout(Some(Duration::from_millis(500))).expect("a timeout");
    let reading = std::thread::spawn(move || {
        let mut sink = vec![0; piece];
        while client.read(&mut sink).is_ok_and(|n| n > 0) {
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let began = Instant::now();
    let gave = http_server_give(&mut served, &vec![7; length], 500, slowest);
    let took = began.elapsed();
    let _ = served.shutdown(std::net::Shutdown::Both);
    let _ = reading.join();
    (gave, took)
}

#[test]
fn a_client_that_takes_a_little_at_a_time_is_let_go() {
    // 32 MiB at about 1 MiB a second, where 32 MiB a second is asked for.
    let (gave, took) = given(32 << 20, 64 << 10, 32 << 20);
    assert_eq!(gave.expect_err("it was written to the end").kind(), std::io::ErrorKind::TimedOut, "{took:?}");
    assert!(took >= Duration::from_millis(1400) && took < Duration::from_secs(8), "{took:?}");
}

#[test]
fn a_client_above_the_rate_gets_all_of_it() {
    let (gave, took) = given(4 << 20, 1 << 20, 1 << 20);
    assert!(gave.is_ok(), "{gave:?} after {took:?}");
}
