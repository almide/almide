//! almide-gpu-kernel — the compiler half of the GPU leg (#1331, #4236).
//!
//! - [`kernel`]: a STRICT emitter from a pure `(Int) -> Int` IR function to a
//!   WGSL compute kernel. It accepts only what it can reproduce bit-exactly on
//!   the device and refuses everything else by name — never an approximation.
//!   WGSL has no 64-bit integer, so `Int` is carried as two `u32` halves and
//!   `+ - *` wrap on two's complement exactly as every other leg does.
//! - [`offload`]: the `--gpu` pass over a program's `fan.map` sites.
//!
//! No GPU stack here: `almide-gpu-run` holds the wgpu runner.

pub mod kernel;
pub mod offload;
