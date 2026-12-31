const ALMIDE_WAIT_LOOK: std::time::Duration = std::time::Duration::from_millis(5);

/// How long to wait before asking [`almide_rt_wait_over`] again: what the time
/// limit leaves, or a moment inside an arm of `fan.min`, which another arm can
/// end at any time. `None` outside a time limit.
pub fn almide_rt_wait_left() -> Option<std::time::Duration> {
    let until = almide_rt_wait_until()?;
    let left = until.saturating_duration_since(std::time::Instant::now()).max(std::time::Duration::from_millis(1));
    Some(if almide_rt_wait_raced() { left.min(ALMIDE_WAIT_LOOK) } else { left })
}

pub fn almide_rt_wait_over() -> bool {
    almide_rt_wait_until().is_some_and(|t| std::time::Instant::now() >= t) || almide_rt_wait_lost()
}

/// `ms` shortened to [`almide_rt_wait_left`]; a negative `ms` waits as long as
/// it takes.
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
    let got = loop {
        match (&ran, almide_rt_wait_left()) {
            (Ok(_), Some(left)) => match rx.recv_timeout(left) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !almide_rt_wait_over() => {}
                got => break got.ok(),
            },
            (Ok(_), None) => break rx.recv().ok(),
            (Err(_), _) => break None,
        }
    };
    if got.is_none() {
        give_up();
    }
    got
}
