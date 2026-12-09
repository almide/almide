//! The optional p1 services a stock-runtime artifact carries (#1841),
//! selected from the module's emitted op set.

use crate::fs_service;
use crate::proc_service::{wants_proc, wants_wasmhost};

/// The optional p1 services (#1841), selected from the module's emitted
/// op set — one flag per service, each with its own imports and shim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct P1Services {
    /// op 26 (`env.get`): environ_sizes_get + environ_get, the scan shim.
    pub env_get: bool,
    /// op 37 (`env.set`): the overlay-append shim (no import).
    pub env_set: bool,
    /// op 29 (`env.args`): args_sizes_get + args_get,
    /// the frames shim.
    pub args: bool,
    /// op 77 (`env.vars`, #3908): environ_sizes_get + environ_get re-framed
    /// by the frames shim, then the overlay log's entries.
    pub env_vars: bool,
    /// any op of [`crate::FS_SERVICE_OPS`] (#2742): the spliced fs service, its
    /// own page past the park, and the WASI imports it reaches.
    pub fs: bool,
    /// any process op (80..=90 and 146..=151, #2589 / #4308): the `almide:process/spawn` import,
    /// its forwarder and the `cabi_realloc` export (`proc_service.rs`).
    pub proc: bool,
    /// a `wasmhost` op (158, ADR-0043): the `almide:wasmhost/run` import,
    /// its forwarder and the `cabi_realloc` export (`proc_service.rs`).
    pub wasmhost: bool,
}

impl P1Services {
    /// Which services `host_ops` (the emitter's op set) reaches.
    pub fn from_ops(host_ops: &[i32]) -> Self {
        Self {
            env_get: host_ops.contains(&26),
            env_set: host_ops.contains(&37),
            args: host_ops.contains(&29),
            env_vars: host_ops.contains(&77),
            fs: host_ops.iter().any(|op| fs_service::serves(*op)),
            proc: wants_proc(host_ops),
            wasmhost: wants_wasmhost(host_ops),
        }
    }

    /// Whether a service can stage a result outside the park (#2120), so the
    /// module carries `g_ppos`, the pointer `host_read` copies from.
    pub fn stages_outside_park(self) -> bool {
        self.env_get || self.args || self.env_vars || self.fs || self.proc || self.wasmhost
    }

    /// Whether `cabi_realloc` ships: the private imports place their answers
    /// through it.
    pub fn realloc(self) -> bool {
        self.proc || self.wasmhost
    }

    /// Whether the environ pair ships: `env.get` scans it, `env.vars`
    /// frames it.
    pub fn environ(self) -> bool {
        self.env_get || self.env_vars
    }

    /// The WASI imports this selection adds past the base five (the fs
    /// service's own count on top, which depends on the ops it reaches).
    pub fn extra_imports(self) -> u32 {
        2 * u32::from(self.environ()) + 2 * u32::from(self.args) + u32::from(self.proc) + u32::from(self.wasmhost)
    }
}
