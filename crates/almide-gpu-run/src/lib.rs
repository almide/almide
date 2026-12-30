//! almide-gpu-run — the GPU leg (#1331, #4236).
//!
//! The device half: [`device`] is a wgpu runner that dispatches one kernel of
//! `almide-gpu-kernel` over a list, and [`program`] is what a program built
//! with `--gpu` calls. Both files are also compiled into that program.
//!
//! The parity claim is checked, not asserted: `tests/int_map_parity.rs` runs
//! the same source through the IR interpreter (the 3-way oracle's third leg)
//! and through this leg, and compares the outputs.

pub mod device;
pub mod program;

pub use almide_gpu_kernel::kernel;
