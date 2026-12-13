use almide_rt_core::http_server_core::{http_server_after, HttpServerLimits};
use std::time::{Duration, Instant};

#[test]
fn a_deadline_of_any_length_is_computed_without_overflow() {
    let now = Instant::now();
    assert_eq!(http_server_after(now, 250), now + Duration::from_millis(250));
    assert_eq!(http_server_after(now, 0), now);
    for ms in [u64::MAX, i64::MAX as u64, u64::MAX / 1000] {
        let at = http_server_after(now, ms);
        assert!(at >= now + Duration::from_secs(60 * 60), "a limit of {ms} ms ended within the hour");
    }
}

#[test]
fn the_largest_request_timeout_is_a_limit_the_server_holds() {
    let limits = HttpServerLimits::of(1, i64::MAX, 0);
    assert_eq!(limits.request_timeout_ms, i64::MAX as u64);
    let now = Instant::now();
    assert!(http_server_after(now, limits.request_timeout_ms) > now);
}
