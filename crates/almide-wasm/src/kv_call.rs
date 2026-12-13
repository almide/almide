use crate::host_ops;

pub(crate) const OP_KV_GET: i32 = host_ops::nth(host_ops::KV, 0);
pub(crate) const OP_KV_PUT: i32 = host_ops::nth(host_ops::KV, 1);
pub(crate) const OP_KV_DELETE: i32 = host_ops::nth(host_ops::KV, 2);
pub(crate) const OP_KV_BEGIN: i32 = host_ops::nth(host_ops::KV, 3);
pub(crate) const OP_KV_COMMIT: i32 = host_ops::nth(host_ops::KV, 4);
pub(crate) const OP_KV_SCOPE: i32 = host_ops::nth(host_ops::KV, 5);
const _: () = assert!(OP_KV_SCOPE == *host_ops::KV.end());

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
