fn shim_await(park: u64) -> Function {
    let (h, rc, ws) = (0u32, 1u32, 2u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(rc).i32_const(-1).i32_ne().if_(BlockType::Empty);
    i.local_get(rc).return_();
    i.end();
    i.call(I_WS_NEW).local_set(ws);
    i.local_get(h).local_get(ws).call(I_WS_JOIN);
    i.local_get(ws).i32_const((park + AWAIT_EV) as i32).call(I_WS_WAIT).drop();
    i.local_get(h).i32_const(0).call(I_WS_JOIN);
    i.local_get(ws).call(I_WS_DROP);
    i.i32_const((park + AWAIT_EV) as i32).i32_load(mem(4));
    i.end();
    f
}

#[derive(Clone, Copy, Default)]
struct EnvImports {
    get_env: Option<u32>,
    get_args: Option<u32>,
    wait_for: Option<u32>,
    set: bool,
    vars: bool,
}

impl EnvImports {
    fn plan(host_ops: &[i32], base: u32, wants_http: bool) -> (Self, u32) {
        let mut next = base;
        let mut take = |wanted: bool| {
            wanted.then(|| {
                next += 1;
                next - 1
            })
        };
        let e = EnvImports {
            get_env: take(wants_http || host_ops.contains(&26) || host_ops.contains(&77)),
            get_args: take(host_ops.contains(&29)),
            wait_for: take(host_ops.contains(&36)),
            set: host_ops.contains(&37),
            vars: host_ops.contains(&77),
        };
        (e, next)
    }

    fn any(self) -> bool {
        self.get_env.is_some() || self.get_args.is_some() || self.wait_for.is_some() || self.set
    }

    fn ops(self) -> Vec<i32> {
        [(self.get_env.is_some(), 26), (self.get_args.is_some(), 29), (self.wait_for.is_some(), 36), (self.set, 37), (self.vars, 77)]
            .into_iter()
            .filter_map(|(on, op)| on.then_some(op))
            .collect()
    }

    fn import_list(self, t_retptr: u32, t_wait: u32) -> Vec<(u32, &'static str, &'static str, u32)> {
        [
            (self.get_env, "wasi:cli/environment@0.3.0", "get-environment", t_retptr),
            (self.get_args, "wasi:cli/environment@0.3.0", "get-arguments", t_retptr),
            (self.wait_for, "wasi:clocks/monotonic-clock@0.3.0", "wait-for", t_wait),
        ]
        .into_iter()
        .filter_map(|(at, m, n, t)| at.map(|at| (at, m, n, t)))
        .collect()
    }
}

const ENV_RESERVE: i32 = 262_144;

#[derive(Clone, Copy)]
struct P3Overlay {
    log: crate::wasi::env_overlay::OverlayLog,
    first_page: u64,
}

impl P3Overlay {
    fn plan(e: EnvImports, first_page: u64, g_first: u32) -> Option<Self> {
        let log = crate::wasi::env_overlay::OverlayLog { g_len: g_first, g_base: g_first + 1, g_cap: g_first + 2 };
        e.set.then_some(P3Overlay { log, first_page })
    }

    fn emit_globals(ovl: Option<Self>, globals: &mut GlobalSection) {
        if let Some(o) = ovl {
            let t = GlobalType { val_type: ValType::I32, mutable: true, shared: false };
            for init in [0, o.first_page as i32, crate::wasi::env_overlay::OVERLAY_BYTES as i32] {
                globals.global(t, &ConstExpr::i32_const(init));
            }
        }
    }
}

fn shim_env(g: P3Globals, e: EnvImports, ovl: Option<P3Overlay>) -> Function {
    use crate::wasi::env_overlay::{emit_append, emit_scan, ScanLocals, SetLocals};
    let P3Globals { park, g_plen, g_ppos, f_alloc, f_reserve, g_env, g_envn, .. } = g;
    let (op, a_ptr, a_len) = (0u32, 1u32, 2u32);
    let (p, endp, j, total, buf, out) = (5u32, 6u32, 7u32, 8u32, 9u32, 10u32);
    let (klen, vlen, best) = (11u32, 12u32, 13u32);
    let mut f = Function::new([(9, ValType::I32)]);
    let mut i = f.instructions();

    if let Some(P3Overlay { log, .. }) = ovl {
        i.local_get(op).i32_const(37).i32_eq().if_(BlockType::Empty);
        let scan = ScanLocals { p, endp, klen, vlen, best, j };
        emit_append(&mut i, log, SetLocals { scan, need: total, cap: buf }, |i, size| {
            i.i32_const(0).i32_const(0).i32_const(8).local_get(size).call(f_alloc);
        });
        i.end();
    }

    if let Some(wait_for) = e.wait_for {
        i.local_get(op).i32_const(36).i32_eq().if_(BlockType::Empty);
        i.local_get(a_len).i32_const(0).i32_lt_s().if_(BlockType::Empty);
        i.i32_const(0).local_set(a_len);
        i.end();
        i.local_get(a_len).i64_extend_i32_u().i64_const(1_000_000).i64_mul();
        i.call(wait_for);
        i.i64_const(0).return_();
        i.end();
    }

    if let Some(get_env) = e.get_env {
        i.local_get(op).i32_const(26).i32_eq().if_(BlockType::Empty);
        if let Some(P3Overlay { log, .. }) = ovl {
            emit_scan(&mut i, log, (g_ppos, g_plen), ScanLocals { p, endp, klen, vlen, best, j });
        }
        fetch_env(&mut i, g, get_env);
        i.global_get(g_env).local_set(p);
        i.global_get(g_env).global_get(g_envn).i32_const(16).i32_mul().i32_add().local_set(endp);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(p).local_get(endp).i32_ge_u().br_if(1);
        i.local_get(p).i32_load(mem(4)).local_get(a_len).i32_eq().if_(BlockType::Empty);
        i.i32_const(0).local_set(j);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(j).local_get(a_len).i32_ge_u().if_(BlockType::Empty);
        i.local_get(p).i32_load(mem(8)).global_set(g_ppos);
        i.local_get(p).i32_load(mem(12)).global_set(g_plen);
        i.global_get(g_plen).i64_extend_i32_u().return_();
        i.end();
        i.local_get(p).i32_load(mem(0)).local_get(j).i32_add().i32_load8_u(mem8(0));
        i.local_get(a_ptr).local_get(j).i32_add().i32_load8_u(mem8(0));
        i.i32_ne().br_if(1);
        i.local_get(j).i32_const(1).i32_add().local_set(j);
        i.br(0).end().end();
        i.end();
        i.local_get(p).i32_const(16).i32_add().local_set(p);
        i.br(0).end().end();
        i.i64_const(2).i64_const(32).i64_shl().return_();
        i.end();
    }

    if let (true, Some(get_env)) = (e.vars, e.get_env) {
        i.local_get(op).i32_const(77).i32_eq().if_(BlockType::Empty);
        fetch_env(&mut i, g, get_env);
        i.global_get(g_env).local_set(p);
        i.global_get(g_env).global_get(g_envn).i32_const(16).i32_mul().i32_add().local_set(endp);
        i.i32_const(0).local_set(total);
        if let Some(P3Overlay { log, .. }) = ovl {
            i.global_get(log.g_len).local_set(total);
        }
        i.local_get(p).local_set(j);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(j).local_get(endp).i32_ge_u().br_if(1);
        i.local_get(total).i32_const(5).i32_add();
        i.local_get(j).i32_load(mem(4)).i32_add().local_get(j).i32_load(mem(12)).i32_add().local_set(total);
        i.local_get(j).i32_const(16).i32_add().local_set(j);
        i.br(0).end().end();
        i.i32_const(0).i32_const(0).i32_const(4).local_get(total).call(f_alloc).local_tee(buf).local_set(out);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(p).local_get(endp).i32_ge_u().br_if(1);
        i.local_get(p).i32_load(mem(4)).local_set(klen);
        i.local_get(p).i32_load(mem(12)).local_set(vlen);
        i.local_get(out).local_get(klen).local_get(vlen).i32_add().i32_const(1).i32_add().i32_store(mem(0));
        i.local_get(out).i32_const(4).i32_add().local_get(p).i32_load(mem(0)).local_get(klen).memory_copy(0, 0);
        i.local_get(out).i32_const(4).i32_add().local_get(klen).i32_add().i32_const(61).i32_store8(mem8(0));
        i.local_get(out).i32_const(5).i32_add().local_get(klen).i32_add();
        i.local_get(p).i32_load(mem(8)).local_get(vlen).memory_copy(0, 0);
        i.local_get(out).i32_const(5).i32_add().local_get(klen).i32_add().local_get(vlen).i32_add().local_set(out);
        i.local_get(p).i32_const(16).i32_add().local_set(p);
        i.br(0).end().end();
        if let Some(P3Overlay { log, .. }) = ovl {
            let frame = crate::wasi::env_overlay::FrameLocals { p, endp, klen, vlen };
            crate::wasi::env_overlay::emit_frames(&mut i, log, out, frame);
        }
        i.local_get(out).local_get(buf).i32_sub().local_set(total);
        i.local_get(buf).global_set(g_ppos);
        i.local_get(total).global_set(g_plen);
        i.local_get(total).i64_extend_i32_u().return_();
        i.end();
    }

    if let Some(get_args) = e.get_args {
        i.local_get(op).i32_const(29).i32_eq().if_(BlockType::Empty);
        i.i32_const(ENV_RESERVE).call(f_reserve);
        i.i32_const((park + RET) as i32).call(get_args);
        i.i32_const((park + RET) as i32).i32_load(mem(0)).local_set(p);
        i.local_get(p);
        i.i32_const((park + RET) as i32).i32_load(mem(4)).i32_const(8).i32_mul();
        i.i32_add().local_set(endp);
        i.i32_const(0).local_set(total);
        i.local_get(p).local_set(j);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(j).local_get(endp).i32_ge_u().br_if(1);
        i.local_get(total).i32_const(4).i32_add().local_get(j).i32_load(mem(4)).i32_add().local_set(total);
        i.local_get(j).i32_const(8).i32_add().local_set(j);
        i.br(0).end().end();
        i.i32_const(0).i32_const(0).i32_const(4).local_get(total).call(f_alloc).local_tee(buf).local_set(out);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(p).local_get(endp).i32_ge_u().br_if(1);
        i.local_get(out).local_get(p).i32_load(mem(4)).i32_store(mem(0));
        i.local_get(out).i32_const(4).i32_add();
        i.local_get(p).i32_load(mem(0));
        i.local_get(p).i32_load(mem(4));
        i.memory_copy(0, 0);
        i.local_get(out).i32_const(4).i32_add().local_get(p).i32_load(mem(4)).i32_add().local_set(out);
        i.local_get(p).i32_const(8).i32_add().local_set(p);
        i.br(0).end().end();
        i.local_get(buf).global_set(g_ppos);
        i.local_get(total).global_set(g_plen);
        i.local_get(total).i64_extend_i32_u().return_();
        i.end();
    }

    i.unreachable();
    i.end();
    f
}

fn fetch_env(i: &mut wasm_encoder::InstructionSink<'_>, g: P3Globals, get_env: u32) {
    let P3Globals { park, f_reserve, g_env, g_envn, .. } = g;
    i.global_get(g_env).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.i32_const(ENV_RESERVE).call(f_reserve);
    i.i32_const((park + RET) as i32).call(get_env);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).global_set(g_env);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).global_set(g_envn);
    i.end();
}
