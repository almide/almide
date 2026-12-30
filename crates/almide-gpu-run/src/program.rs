use crate::device::{Gpu, GpuError, MAX_ELEMENTS};
use std::sync::OnceLock;

/// What a site compiled with `--gpu` calls: `wgsl` over `xs`, or an empty list
/// when the device did not run it, and the caller maps on the CPU. The first
/// failure of the run is said once on stderr; the answer is the same.
pub fn int_map(xs: &[i64], wgsl: &str) -> Vec<i64> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    if xs.is_empty() {
        return Vec::new();
    }
    let Some(gpu) = GPU.get_or_init(|| Gpu::new().map_err(|e| say(&e)).ok()) else { return Vec::new() };
    let mut out = Vec::with_capacity(xs.len());
    for part in xs.chunks(MAX_ELEMENTS) {
        match gpu.run_int_map(wgsl, part) {
            Ok(ys) => {
                if std::env::var_os("ALMIDE_DBG_FAN").is_some() {
                    eprintln!("[fan-dbg] fan.map: {} elements on {}", part.len(), gpu.adapter);
                }
                out.extend(ys)
            }
            Err(e) => {
                say(&e);
                return Vec::new();
            }
        }
    }
    out
}

fn say(e: &GpuError) {
    static SAID: OnceLock<()> = OnceLock::new();
    SAID.get_or_init(|| eprintln!("warning: --gpu: {e}; fan.map runs on the CPU, with the same result"));
}
