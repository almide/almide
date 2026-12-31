use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, EntityType, ExportKind, Function,
    FunctionSection, GlobalSection, GlobalType, ImportSection, MemArg, MemorySection, MemoryType,
    Module, TypeSection, ValType,
};

use crate::wasi::race::{races, Printed, Race};
use crate::component_alloc::{shim_cabi_realloc, shim_realloc_checked, shim_reserve};
use crate::wasi::{
    mem, mem8, parse_module, reencode_body, type_index, Parsed, Remap, DATA, MSG, OVL,
    MSG2, OOM_MSG, PARK_SPAN, UNSUPPORTED_MSG,
};

const I_EXIT: u32 = 0;
const I_OUT_CALL: u32 = 1;
const I_OUT_NEW: u32 = 2;
const I_OUT_WRITE: u32 = 3;
const I_OUT_DROP_TX: u32 = 4;
const I_OUT_FUT_READ: u32 = 5;
const I_ERR_CALL: u32 = 6;
const I_ERR_NEW: u32 = 7;
const I_ERR_WRITE: u32 = 8;
const I_ERR_DROP_TX: u32 = 9;
const I_ERR_FUT_READ: u32 = 10;
const I_STDIN_OPEN: u32 = 11;
const I_STDIN_READ: u32 = 12;
const I_STDIN_DROP_RX: u32 = 13;
const I_STDIN_DROP_FUT: u32 = 14;
const I_CLOCK_NOW: u32 = 15;
const I_RANDOM: u32 = 16;
const I_TASK_RETURN: u32 = 17;
const I_FS_PRE: u32 = 18;
const I_FS_OPEN: u32 = 19;
const I_FS_STAT: u32 = 20;
const I_FS_RVS: u32 = 21;
const I_FS_SREAD: u32 = 22;
const I_FS_SDROP: u32 = 23;
const I_FS_FDROP: u32 = 24;
const I_FS_RESDROP: u32 = 25;
const I_FS_AOPEN: u32 = 26;
const I_WS_NEW: u32 = 27;
const I_WS_JOIN: u32 = 28;
const I_WS_WAIT: u32 = 29;
const I_SUBTASK_DROP: u32 = 30;
const I_WS_DROP: u32 = 31;
const I_SUBTASK_CANCEL: u32 = 32;
const I_FS_WVS: u32 = 33;
const I_FS_AVS: u32 = 34;
const I_FS_WNEW: u32 = 35;
const I_FS_WWRITE: u32 = 36;
const I_FS_WDROP: u32 = 37;
const I_FS_WFUT: u32 = 38;
const I_FS_MKDIR: u32 = 39;
const I_FS_UNLINK: u32 = 40;
const I_FS_RMDIR: u32 = 41;
const I_MONO_NOW: u32 = 42;
const IMPORTS: u32 = 43;

const I_HTTP_FIELDS_NEW: u32 = 43;
const I_HTTP_REQ_NEW: u32 = 44;
const I_HTTP_REQ_SNEW: u32 = 45;
const I_HTTP_REQ_SWRITE: u32 = 46;
const I_HTTP_REQ_SDROPW: u32 = 47;
const I_HTTP_REQ_FNEW: u32 = 48;
const I_HTTP_REQ_FWRITE: u32 = 49;
const I_HTTP_REQ_FDROPW: u32 = 50;
const I_HTTP_REQ_SENTDROP: u32 = 51;
const I_HTTP_SET_METHOD: u32 = 52;
const I_HTTP_SET_SCHEME: u32 = 53;
const I_HTTP_SET_AUTH: u32 = 54;
const I_HTTP_SET_PATH: u32 = 55;
const I_HTTP_SEND: u32 = 56;
const I_HTTP_STATUS: u32 = 57;
const I_HTTP_CONSUME: u32 = 58;
const I_HTTP_CB_FNEW: u32 = 59;
const I_HTTP_CB_FWRITE: u32 = 60;
const I_HTTP_CB_FDROPW: u32 = 61;
const I_HTTP_BODY_READ: u32 = 62;
const I_HTTP_BODY_DROPR: u32 = 63;
const I_HTTP_TRL_DROPR: u32 = 64;
const I_HTTP_REQ_DROP: u32 = 65;
const I_HTTP_RESP_DROP: u32 = 66;
const I_HTTP_FIELDS_DROP: u32 = 67;
const I_HTTP_FIELDS_APPEND: u32 = 68;
const I_HTTP_OPT_NEW: u32 = 69;
const I_HTTP_OPT_CONNECT: u32 = 70;
const I_HTTP_OPT_FIRST: u32 = 71;
const I_HTTP_OPT_BETWEEN: u32 = 72;
const I_HTTP_RESP_HEADERS: u32 = 73;
const I_HTTP_COPY_ALL: u32 = 74;
const IMPORTS_HTTP: u32 = 75;

const RET: u64 = 32;
const STATRET: u64 = 128;
const SENDRET: u64 = STATRET;
const MSG_HTTP: u64 = 576;
const E_HTTP: &[u8] = b"http request failed (p3 transport)";
const MSG_CLEN: u64 = 640;
const E_CLEN: &[u8] = b"content-length";
const CLEN_BUF: u64 = 704;
const MSG_OOM: u64 = 768;
const AWAIT_EV: u64 = 800;

const _: () = {
    assert!(RET + 32 <= MSG);
    assert!(MSG + UNSUPPORTED_MSG.len() as u64 <= STATRET);
    assert!(MSG2 <= MSG_HTTP);
    assert!(MSG_HTTP + E_HTTP.len() as u64 <= MSG_CLEN);
    assert!(MSG_CLEN + E_CLEN.len() as u64 <= CLEN_BUF);
    assert!(CLEN_BUF + 20 <= MSG_OOM);
    assert!(MSG_OOM + OOM_MSG.len() as u64 <= AWAIT_EV);
    assert!(AWAIT_EV + 8 <= DATA);
};

const PREOPEN_RESERVE: i32 = 65536;

const SLOT_CAP: i32 = 1024;
const SLOT_STRIDE: i32 = 64;

struct FsAbi {
    open_payload: u64,
    unit_payload: u64,
    stat_payload: u64,
    stat_size: u64,
}

fn fs_type(resolve: &wit_parser::Resolve, name: &str) -> anyhow::Result<wit_parser::TypeId> {
    let (_, fs_pkg) = resolve
        .packages
        .iter()
        .find(|(_, p)| p.name.namespace == "wasi" && p.name.name == "filesystem")
        .ok_or_else(|| anyhow::anyhow!("wasi:filesystem package not in the resolve"))?;
    let iface_id = *fs_pkg
        .interfaces
        .get("types")
        .ok_or_else(|| anyhow::anyhow!("wasi:filesystem/types interface not found"))?;
    resolve.interfaces[iface_id]
        .types
        .get(name)
        .copied()
        .ok_or_else(|| anyhow::anyhow!("wit type {name} not found in wasi:filesystem/types"))
}

fn fs_abi(resolve: &wit_parser::Resolve, world: wit_parser::WorldId) -> anyhow::Result<FsAbi> {
    use wit_parser::Type;
    let find = |name: &str| fs_type(resolve, name);
    let ec = find("error-code")?;
    let stat = find("descriptor-stat")?;
    let mut sa = wit_parser::SizeAlign::default();
    sa.fill(resolve, world)?;
    let ec_align = sa.align(&Type::Id(ec)).align_wasm32() as u64;
    let stat_align = sa.align(&Type::Id(stat)).align_wasm32() as u64;
    let stat_sz = sa.size(&Type::Id(stat)).size_wasm32() as u64;
    let open_payload = 4u64.max(ec_align);
    let unit_payload = ec_align;
    let stat_payload = stat_align.max(ec_align);
    Ok(FsAbi {
        open_payload,
        unit_payload,
        stat_payload,
        stat_size: stat_payload + stat_sz,
    })
}

#[derive(Clone, Copy)]
struct P3Globals {
    park: u64,
    f_alloc: u32,
    g_plen: u32,
    g_ppos: u32,
    g_in_rx: u32,
    g_in_fut: u32,
    g_out_tx: u32,
    g_out_fut: u32,
    g_err_tx: u32,
    g_err_fut: u32,
    g_wset: u32,
    g_slots: u32,
    g_slotn: u32,
    f_reserve: u32,
    f_await: u32,
    g_env: u32,
    g_envn: u32,
    heap: u32,
    limit: Option<P3Limit>,
    race: Option<Race>,
}

#[derive(Clone, Copy)]
struct PrintPort {
    g_tx: u32,
    g_fut: u32,
    call_import: u32,
    new_import: u32,
    write_import: u32,
}

#[derive(Clone, Copy)]
struct ReadLocals {
    d: u32,
    rx: u32,
    fut: u32,
    buf: u32,
    cap: u32,
    total: u32,
    n: u32,
}

include!("wasi_p3_fs_service.rs");

include!("wasi_p3_http.rs");
include!("wasi_p3_http_resp.rs");

include!("wasi_p3_http_err.rs");
include!("wasi_p3_http_auth.rs");

struct HttpAbi {
    m_get: i32,
    m_post: i32,
    m_put: i32,
    m_patch: i32,
    m_delete: i32,
    m_head: i32,
    m_connect: i32,
    m_options: i32,
    m_trace: i32,
    m_other: i32,
    sch_http: i32,
    sch_https: i32,
    send_payload: u64,
    ec_names: Vec<String>,
    ec_payload: u64,
    ec_internal: i32,
    ec_opt_str: u64,
}

fn http_abi(resolve: &wit_parser::Resolve, world: wit_parser::WorldId) -> anyhow::Result<HttpAbi> {
    use wit_parser::{Type, TypeDefKind};
    let (_, http_pkg) = resolve
        .packages
        .iter()
        .find(|(_, p)| p.name.namespace == "wasi" && p.name.name == "http")
        .ok_or_else(|| anyhow::anyhow!("wasi:http package not in the resolve"))?;
    let iface_id = *http_pkg
        .interfaces
        .get("types")
        .ok_or_else(|| anyhow::anyhow!("wasi:http/types interface not found"))?;
    let iface = &resolve.interfaces[iface_id];
    let find = |name: &str| -> anyhow::Result<wit_parser::TypeId> {
        iface
            .types
            .get(name)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("wit type {name} not found in wasi:http/types"))
    };
    let case = |id: wit_parser::TypeId, name: &str| -> anyhow::Result<i32> {
        match &resolve.types[id].kind {
            TypeDefKind::Variant(v) => v
                .cases
                .iter()
                .position(|c| c.name == name)
                .map(|p| p as i32)
                .ok_or_else(|| anyhow::anyhow!("variant case {name} not found")),
            k => Err(anyhow::anyhow!("expected variant, got {k:?}")),
        }
    };
    let method = find("method")?;
    let scheme = find("scheme")?;
    let ec = find("error-code")?;
    let mut sa = wit_parser::SizeAlign::default();
    sa.fill(resolve, world)?;
    let ec_align = sa.align(&Type::Id(ec)).align_wasm32() as u64;
    let TypeDefKind::Variant(ecv) = &resolve.types[ec].kind else {
        anyhow::bail!("wasi:http error-code is not a variant");
    };
    let ec_names: Vec<String> = ecv.cases.iter().map(|c| c.name.clone()).collect();
    let ec_payload = sa.payload_offset(ecv.tag(), ecv.cases.iter().map(|c| c.ty.as_ref())).size_wasm32() as u64;
    let ec_opt_str =
        sa.payload_offset(wit_parser::Int::U8, [None, Some(&Type::String)]).size_wasm32() as u64;
    Ok(HttpAbi {
        m_get: case(method, "get")?,
        m_post: case(method, "post")?,
        m_put: case(method, "put")?,
        m_patch: case(method, "patch")?,
        m_delete: case(method, "delete")?,
        m_head: case(method, "head")?,
        m_connect: case(method, "connect")?,
        m_options: case(method, "options")?,
        m_trace: case(method, "trace")?,
        m_other: case(method, "other")?,
        sch_http: case(scheme, "HTTP")?,
        sch_https: case(scheme, "HTTPS")?,
        send_payload: 4u64.max(ec_align),
        ec_internal: case(ec, "internal-error")?,
        ec_names,
        ec_payload,
        ec_opt_str,
    })
}

fn mem64(offset: u64) -> MemArg {
    MemArg { offset, align: 3, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

include!("wasi_p3_serve.rs");
include!("wasi_p3_serve_arena.rs");

include!("wasi_p3_net.rs");
include!("wasi_p3_net_fns.rs");
include!("wasi_p3_net_shim.rs");
include!("wasi_p3_tcp.rs");
include!("wasi_p3_tcp_shim.rs");
include!("wasi_p3_http_call.rs");
include!("wasi_p3_limit.rs");
#[cfg(test)]
#[path = "tests/p3_http_call_test.rs"]
mod http_call_tests;
#[cfg(test)]
#[path = "tests/p3_net_test.rs"]
mod net_tests;

include!("wasi_p3_emit.rs");

fn open_stream(
    i: &mut wasm_encoder::InstructionSink<'_>,
    g_tx: u32,
    g_fut: u32,
    call_import: u32,
    new_import: u32,
    scratch64: u32,
) {
    i.global_get(g_tx).i32_const(0).i32_lt_s();
    i.if_(BlockType::Empty);
    i.call(new_import).local_set(scratch64);
    i.local_get(scratch64).i64_const(32).i64_shr_u().i32_wrap_i64().global_set(g_tx);
    i.local_get(scratch64).i32_wrap_i64();
    i.call(call_import).global_set(g_fut);
    i.end();
}

fn write_all(
    i: &mut wasm_encoder::InstructionSink<'_>,
    g_tx: u32,
    write_import: u32,
    f_await: u32,
    l: (u32, u32, u32),
) {
    let (ptr, len, n) = l;
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(len).i32_eqz().br_if(1);
    i.global_get(g_tx);
    i.global_get(g_tx);
    i.local_get(ptr).local_get(len);
    i.call(write_import);
    i.call(f_await).local_set(n);
    i.local_get(ptr).local_get(n).i32_const(4).i32_shr_u().i32_add().local_set(ptr);
    i.local_get(len).local_get(n).i32_const(4).i32_shr_u().i32_sub().local_set(len);
    i.local_get(n).i32_const(15).i32_and().br_if(1);
    i.br(0).end().end();
}

include!("wasi_p3_fs.rs");

include!("wasi_p3_env.rs");

include!("wasi_p3_alloc.rs");

fn shim_host_read(g_plen: u32, g_ppos: u32) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(0);
    i.global_get(g_ppos);
    i.global_get(g_plen);
    i.memory_copy(0, 0);
    i.end();
    f
}

fn shim_run(main_index: u32, g: P3Globals, report: Option<u32>) -> Function {
    let P3Globals { park, g_out_tx, g_out_fut, g_err_tx, g_err_fut, g_in_rx, g_in_fut, g_wset, f_await, .. } = g;
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.call(main_index);
    if let Some(r) = report {
        i.call(r);
    }

    for (g_tx, g_fut, drop_import, read_import) in [
        (g_out_tx, g_out_fut, I_OUT_DROP_TX, I_OUT_FUT_READ),
        (g_err_tx, g_err_fut, I_ERR_DROP_TX, I_ERR_FUT_READ),
    ] {
        i.global_get(g_tx).i32_const(0).i32_ge_s();
        i.if_(BlockType::Empty);
        i.global_get(g_tx).call(drop_import);
        i.global_get(g_fut);
        i.global_get(g_fut).i32_const((park + RET) as i32).call(read_import);
        i.call(f_await).drop();
        i.end();
    }

    i.global_get(g_in_rx).i32_const(0).i32_ge_s();
    i.if_(BlockType::Empty);
    i.global_get(g_in_rx).call(I_STDIN_DROP_RX);
    i.global_get(g_in_fut).call(I_STDIN_DROP_FUT);
    i.end();

    i.global_get(g_wset).i32_const(0).i32_ge_s();
    i.if_(BlockType::Empty);
    i.global_get(g_wset).call(I_WS_DROP);
    i.end();

    i.i32_const(0).call(I_TASK_RETURN);
    i.i32_const(0);
    i.end();
    f
}

fn shim_callback() -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.unreachable();
    i.end();
    f
}

#[cfg(test)]
mod wit_tests {
    #[test]
    fn both_p3_worlds_resolve_with_the_vendored_http_package() {
        let mut resolve = wit_parser::Resolve::default();
        for (name, text) in [
            ("clocks.wit", include_str!("../wit/p3/deps/clocks/package.wit")),
            ("random.wit", include_str!("../wit/p3/deps/random/package.wit")),
            ("cli.wit", include_str!("../wit/p3/deps/cli/package.wit")),
            ("filesystem.wit", include_str!("../wit/p3/deps/filesystem/package.wit")),
            ("http.wit", include_str!("../wit/p3/deps/http/package.wit")),
            ("sockets.wit", include_str!("../wit/p3/deps/sockets/package.wit")),
        ] {
            resolve.push_str(name, text).unwrap_or_else(|e| panic!("wit {name}: {e}"));
        }
        let pkg = resolve
            .push_str("world.wit", include_str!("../wit/p3/world.wit"))
            .expect("world.wit");
        resolve.select_world(&[pkg], Some("p3-command")).expect("p3-command");
        let mut resolve2 = wit_parser::Resolve::default();
        for (name, text) in [
            ("clocks.wit", include_str!("../wit/p3/deps/clocks/package.wit")),
            ("random.wit", include_str!("../wit/p3/deps/random/package.wit")),
            ("cli.wit", include_str!("../wit/p3/deps/cli/package.wit")),
            ("filesystem.wit", include_str!("../wit/p3/deps/filesystem/package.wit")),
            ("http.wit", include_str!("../wit/p3/deps/http/package.wit")),
            ("sockets.wit", include_str!("../wit/p3/deps/sockets/package.wit")),
        ] {
            resolve2.push_str(name, text).unwrap_or_else(|e| panic!("wit {name}: {e}"));
        }
        let pkg2 = resolve2
            .push_str("world.wit", include_str!("../wit/p3/world.wit"))
            .expect("world.wit");
        resolve2
            .select_world(&[pkg2], Some("p3-command-http"))
            .expect("p3-command-http");
        let service = resolve2.select_world(&[pkg2], Some("p3-service")).expect("p3-service");
        super::serve_abi(&resolve2, service).expect("the serve export's ABI facts");
    }
}
