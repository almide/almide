//! kv's host-op leaves (ADR-0020 §4, ADR-0040, #2699) — the guest half of ops
//! 152..=157, which the embedded host serves with native's store
//! (crates/almide-rt-core/src/kv_core.rs, through
//! crates/almide-wasm-run/src/kv_host.rs). stdlib/kv_wasm.almd declares the
//! leaves bodyless (`= _`); they intercept before resolution through
//! `lower_host_leaf` (http_call.rs), as the net and subprocess leaves do.
//!
//! Every leaf takes two text operands and answers `Result[String, String]`
//! text, the very texts stdlib/kv.almd hands its native intrinsics: a is the
//! handle and the key (`<limits>;<chars in the id>\n<id><key>`), b the value.
//! No stock artifact carries these ops (E081 at check time,
//! proofs/target-availability.toml): no stock host keeps a store an update is
//! atomic on.

use crate::host_ops;

pub(crate) const OP_KV_GET: i32 = host_ops::nth(host_ops::KV, 0);
pub(crate) const OP_KV_PUT: i32 = host_ops::nth(host_ops::KV, 1);
pub(crate) const OP_KV_DELETE: i32 = host_ops::nth(host_ops::KV, 2);
pub(crate) const OP_KV_BEGIN: i32 = host_ops::nth(host_ops::KV, 3);
pub(crate) const OP_KV_COMMIT: i32 = host_ops::nth(host_ops::KV, 4);
/// The test runner's per-block reset: both operands are the empty text.
pub(crate) const OP_KV_SCOPE: i32 = host_ops::nth(host_ops::KV, 5);
const _: () = assert!(OP_KV_SCOPE == *host_ops::KV.end());

/// The host op a `__kv_*` leaf lowers to — the one lookup the emitter and the
/// category agreement gate (#4916, net_call.rs) both read.
pub(crate) fn leaf_op(name: &str) -> Option<i32> {
    Some(match name {
        "__kv_get" => OP_KV_GET,
        "__kv_put" => OP_KV_PUT,
        "__kv_delete" => OP_KV_DELETE,
        "__kv_begin" => OP_KV_BEGIN,
        "__kv_commit" => OP_KV_COMMIT,
        "__kv_scope" => OP_KV_SCOPE,
        _ => return None,
    })
}
