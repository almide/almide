use almide_ir::IrExpr;

use crate::emitter::Emitter;
use crate::fs_meta::{
    OP_NET_ACCEPT, OP_NET_AVAILABLE, OP_NET_CLOSE, OP_NET_CLOSE_LISTENER, OP_NET_CONNECT, OP_NET_IS_OPEN,
    OP_NET_LISTEN, OP_NET_LOCAL_PORT, OP_NET_READ, OP_NET_READ_EXACT, OP_NET_READ_TIMEOUT, OP_NET_SET_TIMEOUT,
    OP_NET_WRITE,
};
use crate::*;
use crate::host_ops;

const OP_UNIX_CONNECT: i32 = host_ops::nth(host_ops::UNIX_SHM, 0);
const OP_UNIX_LISTEN: i32 = host_ops::nth(host_ops::UNIX_SHM, 1);
const OP_UNIX_ACCEPT: i32 = host_ops::nth(host_ops::UNIX_SHM, 2);
const OP_UNIX_SEND: i32 = host_ops::nth(host_ops::UNIX_SHM, 3);
const OP_UNIX_RECV: i32 = host_ops::nth(host_ops::UNIX_SHM, 4);
const OP_UNIX_TAKE_FDS: i32 = host_ops::nth(host_ops::UNIX_SHM, 5);
const OP_UNIX_POLL: i32 = host_ops::nth(host_ops::UNIX_SHM, 6);
const OP_UNIX_WAIT: i32 = host_ops::nth(host_ops::UNIX_SHM, 7);
const OP_UNIX_CLOSE: i32 = host_ops::nth(host_ops::UNIX_SHM, 8);
const OP_SHM_CREATE: i32 = host_ops::nth(host_ops::UNIX_SHM, 9);
const OP_SHM_RESIZE: i32 = host_ops::nth(host_ops::UNIX_SHM, 10);
const OP_SHM_WRITE: i32 = host_ops::nth(host_ops::UNIX_SHM, 11);
const OP_SHM_READ: i32 = host_ops::nth(host_ops::UNIX_SHM, 12);
const _: () = assert!(OP_SHM_READ == *host_ops::UNIX_SHM.end());
const _: () = assert!(OP_UNIX_CONNECT == 104 && OP_UNIX_LISTEN == 105 && OP_SHM_CREATE == 113);

const OP_UDP_BIND: i32 = host_ops::nth(host_ops::UDP, 0);
const OP_UDP_LOCAL_PORT: i32 = host_ops::nth(host_ops::UDP, 1);
const OP_UDP_SEND_TO: i32 = host_ops::nth(host_ops::UDP, 2);
const OP_UDP_RECV_FROM: i32 = host_ops::nth(host_ops::UDP, 3);
const OP_UDP_CLOSE: i32 = host_ops::nth(host_ops::UDP, 4);
const OP_LOOKUP_HOST: i32 = host_ops::nth(host_ops::UDP, 5);
const _: () = assert!(OP_LOOKUP_HOST == *host_ops::UDP.end());

const SENDS_BYTES: [i32; 4] = [OP_NET_WRITE, OP_UNIX_SEND, OP_SHM_WRITE, OP_UDP_SEND_TO];
const READS: [i32; 6] = [OP_NET_READ, OP_NET_READ_EXACT, OP_NET_READ_TIMEOUT, OP_UNIX_RECV, OP_SHM_READ, OP_UDP_RECV_FROM];

fn tcp_op(name: &str) -> Option<i32> {
    Some(match name {
        "__net_listen" => OP_NET_LISTEN,
        "__net_accept" => OP_NET_ACCEPT,
        "__net_connect" => OP_NET_CONNECT,
        "__net_read" => OP_NET_READ,
        "__net_read_exact" => OP_NET_READ_EXACT,
        "__net_read_timeout" => OP_NET_READ_TIMEOUT,
        "__net_write" => OP_NET_WRITE,
        "__net_available" => OP_NET_AVAILABLE,
        "__net_set_timeout" => OP_NET_SET_TIMEOUT,
        "__net_close" => OP_NET_CLOSE,
        "__net_close_listener" => OP_NET_CLOSE_LISTENER,
        "__net_is_open" => OP_NET_IS_OPEN,
        "__net_local_port" => OP_NET_LOCAL_PORT,
        _ => return None,
    })
}

fn udp_op(name: &str) -> Option<i32> {
    Some(match name {
        "__net_udp_bind" => OP_UDP_BIND,
        "__net_udp_local_port" => OP_UDP_LOCAL_PORT,
        "__net_udp_send_to" => OP_UDP_SEND_TO,
        "__net_udp_recv_from" => OP_UDP_RECV_FROM,
        "__net_udp_close" => OP_UDP_CLOSE,
        "__net_lookup_host" => OP_LOOKUP_HOST,
        _ => return None,
    })
}

fn unix_op(name: &str) -> Option<i32> {
    Some(match name {
        "__unix_connect" => OP_UNIX_CONNECT,
        "__unix_listen" => OP_UNIX_LISTEN,
        "__unix_accept" => OP_UNIX_ACCEPT,
        "__unix_send" => OP_UNIX_SEND,
        "__unix_recv" => OP_UNIX_RECV,
        "__unix_take_fds" => OP_UNIX_TAKE_FDS,
        "__unix_poll" => OP_UNIX_POLL,
        "__unix_wait" => OP_UNIX_WAIT,
        "__unix_close" => OP_UNIX_CLOSE,
        "__shm_create" => OP_SHM_CREATE,
        "__shm_resize" => OP_SHM_RESIZE,
        "__shm_write" => OP_SHM_WRITE,
        "__shm_read" => OP_SHM_READ,
        _ => return None,
    })
}

pub(crate) fn leaf_op(name: &str) -> Option<i32> {
    tcp_op(name).or_else(|| udp_op(name)).or_else(|| unix_op(name))
}

impl Emitter<'_> {
    pub(crate) fn lower_net_leaf(&mut self, op: i32, args: &[IrExpr]) -> Result<SliceTy, EmitError> {
        let [a, b] = args else { return unsup("net-leaf-arity") };
        let b_ty = if SENDS_BYTES.contains(&op) { crate::bytes::BYTES } else { STR };
        self.fs_call_two((a, STR), (b, b_ty), op)?;
        if READS.contains(&op) { self.fs_result_bytes() } else { self.fs_result_string() }
    }
}

#[cfg(test)]
mod category_agreement {
    use crate::cert_project::cap::{CLOCK, ENTROPY, ENV, FS_READ, FS_WRITE, KV, NET, PROC, STDIN, STDOUT};

    fn leaf_op(name: &str) -> Option<i32> {
        super::leaf_op(name).or_else(|| crate::kv_call::leaf_op(name))
    }
    use almide_ir::effect::{stdlib_call_effect, Effect};
    use std::collections::BTreeSet;

    fn leaf_cap(e: Effect) -> Option<u32> {
        Some(match e {
            Effect::FsRead => FS_READ,
            Effect::FsWrite => FS_WRITE,
            Effect::NetFetch | Effect::NetListen => NET,
            Effect::IoStdin => STDIN,
            Effect::IoStdout | Effect::IoStderr => STDOUT,
            Effect::EnvRead | Effect::EnvWrite => ENV,
            Effect::Proc => PROC,
            Effect::Time => CLOCK,
            Effect::Rand => ENTROPY,
            Effect::Kv => KV,
            Effect::Wasm | Effect::System => return None,
            Effect::Fan | Effect::Abort => return None,
        })
    }

    fn wrappers(src: &str) -> Vec<(String, BTreeSet<u32>)> {
        let mut out = Vec::new();
        for chunk in src.split("@implements(\"").skip(1) {
            let Some((target, rest)) = chunk.split_once('"') else { continue };
            let mut lines = rest.lines().skip(1);
            let first = lines.next().unwrap_or("");
            let body: String = lines.take_while(|l| !(l.starts_with("fn ") || l.starts_with("effect fn ") || l.starts_with('@'))).collect::<Vec<_>>().join("\n");
            let text = format!("{}\n{body}", first.split_once('=').map_or("", |(_, b)| b));
            let mut caps = BTreeSet::new();
            let mut hit = false;
            for (i, _) in text.match_indices("__") {
                let name: String = text[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if text[i + name.len()..].starts_with('(') {
                    if let Some(op) = leaf_op(&name) {
                        hit = true;
                        caps.extend(crate::host_ops::caps_of(op).unwrap_or_else(|| panic!("op {op} of {name} has no caps")).iter().copied());
                    }
                }
            }
            if hit {
                out.push((target.to_string(), caps));
            }
        }
        out
    }

    fn disagreements(rows: &[(String, BTreeSet<u32>)]) -> Vec<String> {
        rows.iter().filter_map(|(target, caps)| {
            let (m, f) = target.split_once('.').expect("m.f");
            let cats: BTreeSet<u32> = stdlib_call_effect(m, f).into_iter().filter_map(leaf_cap).collect();
            (cats != *caps).then(|| format!("{target}: host ops reach {caps:?}, checker categories {cats:?}"))
        }).collect()
    }

    fn rows() -> Vec<(String, BTreeSet<u32>)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib");
        let mut rows = Vec::new();
        for f in std::fs::read_dir(&dir).expect("stdlib dir") {
            let p = f.expect("entry").path();
            if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with("_wasm.almd")) {
                rows.extend(wrappers(&std::fs::read_to_string(&p).expect("read")));
            }
        }
        rows
    }

    #[test]
    fn every_net_leaf_wrapper_reaches_the_capabilities_its_categories_name() {
        let rows = rows();
        assert!(rows.len() >= 25, "only {} leaf wrappers read: the scan went blind", rows.len());
        let bad = disagreements(&rows);
        assert!(bad.is_empty(), "wasm leaf capabilities disagree with the checker's categories (#4916):\n{}", bad.join("\n"));
    }

    #[test]
    fn a_wrapper_whose_reach_drifts_from_its_categories_is_caught() {
        let rows = rows();
        for (i, (t, caps)) in rows.iter().enumerate() {
            let extra = [STDOUT, ENTROPY, ENV, FS_READ, FS_WRITE, CLOCK, STDIN, NET, PROC, KV].into_iter().find(|c| !caps.contains(c)).expect("a cap");
            let mut added = rows.clone();
            added[i].1.insert(extra);
            assert!(disagreements(&added).iter().any(|l| l.starts_with(&format!("{t}:"))), "{t} + {extra} not caught");
            if let Some(c) = caps.iter().next().copied() {
                let mut dropped = rows.clone();
                dropped[i].1.remove(&c);
                assert!(disagreements(&dropped).iter().any(|l| l.starts_with(&format!("{t}:"))), "{t} - {c} not caught");
            }
        }
    }
}
