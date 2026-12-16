use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    // SAFETY: a u128 of milliseconds since 1970 is below i64::MAX for 292 million years.
    unsafe { std::hint::assert_unchecked(ms < i64::MAX as u128) };
    ms as i64
}

pub fn read_len(path: String) -> i64 {
    std::fs::read(path).map(|b| b.len() as i64).unwrap_or(-1)
}

pub fn forged(p: *const u8) -> u8 {
    unsafe { *p }
}
