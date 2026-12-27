include!("../../../crates/almide-rt-core/src/wait_core.rs");

pub fn almide_rt_wait_until() -> Option<std::time::Instant> {
    ALMIDE_WAIT.with(|c| c.get()).and_then(|w| w.until)
}
