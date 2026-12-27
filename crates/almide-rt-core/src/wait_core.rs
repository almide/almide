pub fn almide_rt_wait_left() -> Option<std::time::Duration> {
    let until = almide_rt_wait_until()?;
    Some(until.saturating_duration_since(std::time::Instant::now()).max(std::time::Duration::from_millis(1)))
}

pub fn almide_rt_wait_over() -> bool {
    almide_rt_wait_until().is_some_and(|t| std::time::Instant::now() >= t)
}

/// `ms` shortened to what the enclosing time limit leaves; a negative `ms`
/// waits as long as it takes.
pub fn almide_rt_wait_ms(ms: i64) -> i64 {
    match almide_rt_wait_left() {
        Some(left) => {
            let left = i64::try_from(left.as_millis()).unwrap_or(i64::MAX);
            if ms < 0 { left } else { ms.min(left) }
        }
        None => ms,
    }
}

/// Runs `f`, on a thread of its own inside a time limit: `None` when the limit
/// came first, and then `give_up` has told `f` to stop.
pub fn almide_rt_wait_off_thread<T: Send + 'static>(give_up: impl FnOnce(), f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let ran = std::thread::Builder::new().name("almide-wait".to_string()).spawn(move || {
        let _ = tx.send(f());
    });
    let got = match (ran, almide_rt_wait_left()) {
        (Ok(_), Some(left)) => rx.recv_timeout(left).ok(),
        (Ok(_), None) => rx.recv().ok(),
        (Err(_), _) => None,
    };
    if got.is_none() {
        give_up();
    }
    got
}
