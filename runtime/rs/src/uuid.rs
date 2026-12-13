static ALMIDE_UUID_V7_LAST: std::sync::Mutex<i64> = std::sync::Mutex::new(i64::MIN);

pub fn almide_rt_uuid___v7_stamp(ms: i64) -> i64 {
    let fresh = ms.max(0).min((1i64 << 48) - 1).saturating_mul(4096);
    let mut last = ALMIDE_UUID_V7_LAST.lock().unwrap_or_else(|p| p.into_inner());
    let next = if fresh > *last { fresh } else { last.saturating_add(1) };
    *last = next;
    next
}
