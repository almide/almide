use std::sync::Mutex;

use almide_rt_core::kv_core::{AlmideKvOp, AlmideKvTables};
use almide_wasm::host_ops::{nth, KV};

pub(crate) const OP_FIRST: i32 = *KV.start();
pub(crate) const OP_LAST: i32 = *KV.end();
const OP_GET: i32 = nth(KV, 0);
const OP_PUT: i32 = nth(KV, 1);
const OP_DELETE: i32 = nth(KV, 2);
const OP_BEGIN: i32 = nth(KV, 3);
const OP_COMMIT: i32 = nth(KV, 4);
const OP_SCOPE: i32 = nth(KV, 5);
const _: () = assert!(OP_SCOPE == OP_LAST);

#[derive(Default)]
pub(crate) struct KvRun {
    table: AlmideKvTables,
}

fn call(run: &mut KvRun, op: i32, a: &str, b: &[u8]) -> Result<String, String> {
    let op = match op {
        OP_SCOPE => {
            run.table = AlmideKvTables::new();
            return Ok(String::new());
        }
        OP_GET => AlmideKvOp::Get,
        OP_PUT => AlmideKvOp::Put,
        OP_DELETE => AlmideKvOp::Delete,
        OP_BEGIN => AlmideKvOp::Begin,
        OP_COMMIT => AlmideKvOp::Commit,
        _ => return Err(format!("unknown kv op {op}")),
    };
    let b = std::str::from_utf8(b).map_err(|_| almide_rt_core::kv_core::ALMIDE_KV_ERR_OPERAND.to_string())?;
    run.table.call(op, a, b)
}

pub(crate) fn dispatch(run: &Mutex<KvRun>, op: i32, a: &str, b: &[u8]) -> (i64, Vec<u8>) {
    let r = call(&mut run.lock().unwrap_or_else(|p| p.into_inner()), op, a, b);
    let (status, buf) = match r {
        Ok(v) => (0i64, v.into_bytes()),
        Err(e) => (1i64, e.into_bytes()),
    };
    ((status << 32) | (buf.len() as i64 & 0xFFFF_FFFF), buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_rt_core::kv_core::{ALMIDE_KV_ERR_KEYS, ALMIDE_KV_ERR_OPERAND};

    fn at(limits: &str, name: &str, key: &str) -> String {
        let id = format!("s//{name}");
        format!("{limits};{}\n{id}{key}", id.chars().count())
    }

    const DEFAULT: &str = "65536,1024,1048576,67108864,0,30000";

    fn ok(run: &Mutex<KvRun>, op: i32, a: &str, b: &str) -> String {
        let (ret, buf) = dispatch(run, op, a, b.as_bytes());
        assert_eq!(ret >> 32, 0, "op {op} on {a:?}: {}", String::from_utf8_lossy(&buf));
        String::from_utf8(buf).expect("text")
    }

    fn err(run: &Mutex<KvRun>, op: i32, a: &str, b: &[u8]) -> String {
        let (ret, buf) = dispatch(run, op, a, b);
        assert_eq!(ret >> 32, 1, "op {op} on {a:?} was served");
        String::from_utf8(buf).expect("text")
    }

    #[test]
    fn the_ops_read_and_write_one_run_and_the_scope_op_empties_it() {
        let run = Mutex::new(KvRun::default());
        let k = at(DEFAULT, "s", "k");
        assert_eq!(ok(&run, OP_GET, &k, ""), "0");
        assert_eq!(ok(&run, OP_PUT, &k, "v"), "");
        assert_eq!(ok(&run, OP_GET, &k, ""), "1v");
        assert_eq!(ok(&run, OP_PUT, &at(DEFAULT, "s", "e"), ""), "");
        assert_eq!(ok(&run, OP_GET, &at(DEFAULT, "s", "e"), ""), "1", "the empty text is a value");
        assert_eq!(ok(&run, OP_BEGIN, &k, ""), "1v");
        assert_eq!(ok(&run, OP_COMMIT, &k, "1w"), "");
        assert_eq!(ok(&run, OP_GET, &k, ""), "1w");
        assert_eq!(ok(&run, OP_BEGIN, &at(DEFAULT, "s", "new"), ""), "0");
        assert_eq!(ok(&run, OP_COMMIT, &at(DEFAULT, "s", "new"), "0"), "");
        assert_eq!(ok(&run, OP_DELETE, &k, ""), "");
        assert_eq!(ok(&run, OP_GET, &k, ""), "0");
        assert_eq!(ok(&run, OP_SCOPE, "", ""), "");
        assert_eq!(ok(&run, OP_GET, &at(DEFAULT, "s", "e"), ""), "0");
    }

    #[test]
    fn a_refused_op_answers_the_cores_fixed_text() {
        let run = Mutex::new(KvRun::default());
        let one_key = "1,8,8,64,0,30000";
        assert_eq!(ok(&run, OP_PUT, &at(one_key, "s", "a"), "1"), "");
        assert_eq!(err(&run, OP_PUT, &at(one_key, "s", "b"), b"2"), ALMIDE_KV_ERR_KEYS);
        assert_eq!(err(&run, OP_GET, "no separator", b""), ALMIDE_KV_ERR_OPERAND);
        assert_eq!(err(&run, OP_PUT, &at(one_key, "s", "a"), &[0xFF]), ALMIDE_KV_ERR_OPERAND, "a value that is not text");
        assert_eq!(err(&run, OP_LAST + 1, "", b""), format!("unknown kv op {}", OP_LAST + 1));
    }
}
