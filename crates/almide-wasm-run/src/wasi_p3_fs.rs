fn shim_print(port: PrintPort, (park, f_await): (u64, u32), race: Option<(Race, Printed)>) -> Function {
    let PrintPort { g_tx, g_fut, call_import, new_import, write_import } = port;
    let (ptr, len) = (0u32, 1u32);
    let n = 2u32;
    let s64 = 3u32;
    let mut f = Function::new([(1, ValType::I32), (1, ValType::I64)]);
    let mut i = f.instructions();
    if let Some((r, stream)) = race {
        r.before_print(&mut i, stream, (ptr, len));
    }
    open_stream(&mut i, g_tx, g_fut, call_import, new_import, s64);
    write_all(&mut i, g_tx, write_import, f_await, (ptr, len, n));
    i.i32_const(park as i32).i32_const(0x0A).i32_store8(mem8(0));
    i.i32_const(park as i32).local_set(ptr);
    i.i32_const(1).local_set(len);
    write_all(&mut i, g_tx, write_import, f_await, (ptr, len, n));
    i.end();
    f
}

fn shim_exit(report: Option<u32>, race: Option<Race>) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    for f in report.into_iter().chain(race.map(Race::f_end)) {
        i.call(f);
    }
    i.local_get(0);
    i.call(I_EXIT);
    i.unreachable();
    i.end();
    f
}

fn open_stdin(i: &mut wasm_encoder::InstructionSink<'_>, g_rx: u32, g_fut: u32, park: u64) {
    i.global_get(g_rx).i32_const(0).i32_lt_s();
    i.if_(BlockType::Empty);
    i.i32_const((park + RET) as i32);
    i.call(I_STDIN_OPEN);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).global_set(g_rx);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).global_set(g_fut);
    i.end();
}

const STDIN_AT_EOF: i32 = -2;

const STDIN_STEP: i32 = 1 << 20;

#[derive(Clone, Copy)]
struct StdinLocals {
    op: u32,
    a_len: u32,
    n: u32,
    base: u32,
    total: u32,
    dst: u32,
}

fn stdin_take_arm(i: &mut wasm_encoder::InstructionSink<'_>, g: P3Globals, l: StdinLocals) {
    let P3Globals { park, g_plen, g_ppos, g_in_rx, heap, .. } = g;
    let StdinLocals { op, a_len, base, total, .. } = l;
    let room = (OVL - DATA) as i32;
    i.local_get(op).i32_const(35).i32_eq().if_(BlockType::Empty);
    i.i32_const(0).local_set(total);
    i.i32_const((park + DATA) as i32).local_set(base);
    i.global_get(g_in_rx).i32_const(STDIN_AT_EOF).i32_ne().if_(BlockType::Empty);
    open_stdin(i, g_in_rx, g.g_in_fut, park);
    i.local_get(a_len).i32_const(room).i32_gt_s().if_(BlockType::Empty);
    i.global_get(heap).i32_const(7).i32_add().i32_const(-8).i32_and().local_set(base);
    i.end();
    stdin_take_loop(i, g, l);
    i.local_get(a_len).i32_const(room).i32_gt_s().if_(BlockType::Empty);
    stdin_stage_high(i, g, l);
    i.end();
    i.end();
    i.local_get(base).global_set(g_ppos);
    i.local_get(total).global_set(g_plen);
    i.local_get(total).i64_extend_i32_u().return_();
    i.end();
}

fn stdin_take_loop(i: &mut wasm_encoder::InstructionSink<'_>, g: P3Globals, l: StdinLocals) {
    let P3Globals { park, g_in_rx, g_in_fut, f_reserve, f_await, .. } = g;
    let StdinLocals { a_len, n, base, total, .. } = l;
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(total).local_get(a_len).i32_ge_s().br_if(1);
    i.local_get(a_len).local_get(total).i32_sub().local_set(n);
    i.local_get(base).i32_const((park + DATA) as i32).i32_ne().if_(BlockType::Empty);
    i.local_get(n).i32_const(STDIN_STEP).i32_gt_u().if_(BlockType::Empty);
    i.i32_const(STDIN_STEP).local_set(n);
    i.end();
    i.local_get(total).local_get(n).i32_add().call(f_reserve);
    i.end();
    i.global_get(g_in_rx);
    i.global_get(g_in_rx);
    i.local_get(base).local_get(total).i32_add();
    i.local_get(n);
    i.call(I_STDIN_READ);
    i.call(f_await).local_set(n);
    i.local_get(total).local_get(n).i32_const(4).i32_shr_u().i32_add().local_set(total);
    i.local_get(n).i32_const(15).i32_and().if_(BlockType::Empty);
    i.global_get(g_in_rx).call(I_STDIN_DROP_RX);
    i.global_get(g_in_fut).call(I_STDIN_DROP_FUT);
    i.i32_const(STDIN_AT_EOF).global_set(g_in_rx);
    i.br(2);
    i.end();
    i.br(0);
    i.end().end();
}

fn stdin_stage_high(i: &mut wasm_encoder::InstructionSink<'_>, g: P3Globals, l: StdinLocals) {
    let StdinLocals { base, total, dst, .. } = l;
    i.local_get(total).i32_const(0x5555_0000).i32_gt_u().if_(BlockType::Result(ValType::I32));
    i.i32_const(-65536);
    i.else_();
    i.local_get(total).i32_const(3).i32_mul().i32_const(64).i32_add();
    i.end();
    i.call(g.f_reserve);
    i.local_get(base).local_get(total).i32_const(1).i32_shl().i32_add();
    i.i32_const(64).i32_add().local_tee(dst);
    i.local_get(base).local_get(total).memory_copy(0, 0);
    i.local_get(dst).local_set(base);
}

fn fs_err(
    i: &mut wasm_encoder::InstructionSink<'_>,
    g_ppos: u32,
    g_plen: u32,
    park: u64,
    off: u64,
    len: usize,
) {
    i.i32_const((park + off) as i32).global_set(g_ppos);
    i.i32_const(len as i32).global_set(g_plen);
    i.i64_const((1i64 << 32) | len as i64).return_();
}

fn fs_read_prefetched(i: &mut wasm_encoder::InstructionSink<'_>, g: P3Globals, l: ReadLocals) {
    let P3Globals { park, f_alloc, f_await, .. } = g;
    let ReadLocals { d, rx, fut, buf, cap, total, n } = l;
    i.local_get(d).i64_const(0).i32_const((park + RET) as i32).call(I_FS_RVS);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).local_set(rx);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).local_set(fut);
    i.i32_const(0).i32_const(0).i32_const(8).i32_const(65536).call(f_alloc).local_set(buf);
    i.i32_const(65536).local_set(cap);
    i.i32_const(0).local_set(total);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(total).local_get(cap).i32_ge_u();
    i.if_(BlockType::Empty);
    i.local_get(buf).local_get(cap).i32_const(8);
    i.local_get(cap).i32_const(1).i32_shl();
    i.call(f_alloc).local_set(buf);
    i.local_get(cap).i32_const(1).i32_shl().local_set(cap);
    i.end();
    i.local_get(rx);
    i.local_get(rx);
    i.local_get(buf).local_get(total).i32_add();
    i.local_get(cap).local_get(total).i32_sub();
    i.call(I_FS_SREAD);
    i.call(f_await).local_set(n);
    i.local_get(total).local_get(n).i32_const(4).i32_shr_u().i32_add().local_set(total);
    i.local_get(n).i32_const(15).i32_and().br_if(1);
    i.br(0).end().end();
    i.local_get(rx).call(I_FS_SDROP);
    i.local_get(fut).call(I_FS_FDROP);
    i.local_get(d).call(I_FS_RESDROP);
}

fn fs_read_sync(i: &mut wasm_encoder::InstructionSink<'_>, f_self: u32, a_ptr: u32, a_len: u32) {
    i.i32_const(1).local_get(a_ptr).local_get(a_len).i32_const(0).i32_const(0);
    i.call(f_self).return_();
}

struct FsService {
    f: u32,
    ops: Vec<i32>,
}

type ShimTargets = (u32, Option<u32>, Option<u32>, (Option<u32>, Option<u32>, Option<u32>));

fn shim_fs_call(g: P3Globals, abi: &FsAbi, (f_self, f_http, f_serve, (f_net, f_tcp, f_hc)): ShimTargets, f_env: Option<(u32, &[i32])>, svc: Option<&FsService>) -> Function {
    let P3Globals { park, g_plen, g_ppos, g_out_tx, g_out_fut, g_err_tx, g_err_fut, f_reserve, f_await, .. } = g;
    let (op, a_len, b_ptr, b_len) = (0u32, 2u32, 3u32, 4u32);
    let n = 6u32;
    let s64 = 7u32;
    let mut f = Function::new([(2, ValType::I32), (1, ValType::I64), (7, ValType::I32)]);
    let mut i = f.instructions();

    if let Some(r) = g.race {
        r.arms(&mut i);
    }
    if let Some(l) = g.limit {
        limit_arms(&mut i, l);
    }
    if let Some(h) = f_http {
        i.local_get(op).i32_const(43).i32_ge_s();
        i.local_get(op).i32_const(49).i32_le_s();
        i.i32_and();
        i.local_get(op).i32_const(65).i32_eq().i32_or();
        if f_hc.is_some() {
            i.local_get(op).i32_const(OP_HC_OPEN).i32_eq().i32_or();
        }
        i.if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(h).return_();
        i.end();
    }

    if let Some(s) = f_serve {
        i.local_get(op).i32_const(70).i32_ge_s();
        i.local_get(op).i32_const(72).i32_le_s();
        i.i32_and();
        i.local_get(op).i32_const(75).i32_eq().i32_or().if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(s).return_();
        i.end();
    }

    if let Some(tf) = f_tcp {
        let tcp = almide_wasm::host_ops::TCP;
        i.local_get(op).i32_const(*tcp.start()).i32_ge_s();
        i.local_get(op).i32_const(*tcp.end()).i32_le_s();
        i.i32_and().if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(tf).return_();
        i.end();
    }

    if let Some(hf) = f_hc {
        i.local_get(op).i32_const(OP_HC_STATE).i32_ge_s();
        i.local_get(op).i32_const(OP_HC_DROP).i32_le_s();
        i.i32_and().if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(hf).return_();
        i.end();
    }

    if let Some(nf) = f_net {
        let udp = almide_wasm::host_ops::UDP;
        i.local_get(op).i32_const(*udp.start()).i32_ge_s();
        i.local_get(op).i32_const(*udp.end()).i32_le_s();
        i.i32_and().if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(nf).return_();
        i.end();
    }

    if let Some((e, ops)) = f_env.filter(|(_, ops)| !ops.is_empty()) {
        for (k, o) in ops.iter().enumerate() {
            i.local_get(op).i32_const(*o).i32_eq();
            if k > 0 {
                i.i32_or();
            }
        }
        i.if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(e).return_();
        i.end();
    }

    let ports = [
        (30, g_out_tx, g_out_fut, I_OUT_CALL, I_OUT_NEW, I_OUT_WRITE),
        (73, g_err_tx, g_err_fut, I_ERR_CALL, I_ERR_NEW, I_ERR_WRITE),
    ];
    for (code, g_tx, g_fut, call, new, write) in ports {
        i.local_get(op).i32_const(code).i32_eq().if_(BlockType::Empty);
        open_stream(&mut i, g_tx, g_fut, call, new, s64);
        write_all(&mut i, g_tx, write, f_await, (b_ptr, b_len, n));
        i.i64_const(0).return_();
        i.end();
    }

    stdin_take_arm(&mut i, g, StdinLocals { op, a_len, n, base: 9, total: 5, dst: 10 });

    i.local_get(op).i32_const(32).i32_eq().if_(BlockType::Empty);
    i.local_get(b_len).call(f_reserve);
    i.local_get(b_len).i64_extend_i32_u();
    i.i32_const((park + RET) as i32);
    i.call(I_RANDOM);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).global_set(g_ppos);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).global_set(g_plen);
    i.global_get(g_plen).i64_extend_i32_u().return_();
    i.end();

    i.local_get(op).i32_const(34).i32_eq().if_(BlockType::Empty);
    i.i32_const((park + RET) as i32);
    i.call(I_CLOCK_NOW);
    i.i32_const((park + RET) as i32).i64_load(mem64(0));
    i.i64_const(1_000_000_000).i64_mul();
    i.i32_const((park + RET) as i32).i64_load32_u(mem(8));
    i.i64_add().return_();
    i.end();

    i.local_get(op).i32_const(60).i32_eq().if_(BlockType::Empty);
    i.call(I_MONO_NOW).return_();
    i.end();

    i.local_get(op).i32_const(74).i32_eq().if_(BlockType::Empty);
    i.i64_const(0).return_();
    i.end();

    i.local_get(op).i32_const(76).i32_eq().if_(BlockType::Empty);
    i.i64_const(0).return_();
    i.end();

    if let Some(s) = svc.filter(|s| !s.ops.is_empty()) {
        for (k, o) in s.ops.iter().enumerate() {
            i.local_get(op).i32_const(*o).i32_eq();
            if k > 0 {
                i.i32_or();
            }
        }
        i.if_(BlockType::Empty);
        for pidx in 0..5u32 {
            i.local_get(pidx);
        }
        i.call(s.f).return_();
        i.end();
        fan_prefetch_arms(&mut i, g, abi, f_self, s.f);
    }

    open_stream(&mut i, g_err_tx, g_err_fut, I_ERR_CALL, I_ERR_NEW, s64);
    i.i32_const((park + MSG) as i32).local_set(b_ptr);
    i.i32_const(UNSUPPORTED_MSG.len() as i32).local_set(b_len);
    write_all(&mut i, g_err_tx, I_ERR_WRITE, f_await, (b_ptr, b_len, n));
    i.i32_const(1).call(I_EXIT);
    i.unreachable();
    i.end();
    f
}

fn fan_prefetch_arms(i: &mut wasm_encoder::InstructionSink<'_>, g: P3Globals, abi: &FsAbi, f_self: u32, f_svc: u32) {
    let P3Globals { park, g_plen, g_ppos, f_alloc, g_wset, g_slots, g_slotn, .. } = g;
    let (op, a_ptr, a_len, b_len) = (0u32, 1u32, 2u32, 4u32);
    let total = 5u32;
    let n = 6u32;
    let s64 = 7u32;
    let (d, buf, cap, rx, fut) = (8u32, 9u32, 10u32, 11u32, 12u32);
    let (sl, j) = (13u32, 14u32);

    i.local_get(op).i32_const(40).i32_eq();
    i.if_(BlockType::Empty);
    i.i32_const(-1).local_get(a_ptr).local_get(a_len).i32_const(0).i32_const(0);
    i.call(f_svc).local_set(s64);
    i.local_get(s64).i64_const(0).i64_ge_s();
    i.local_get(b_len).i32_const(SLOT_CAP).i32_lt_u().i32_and();
    i.if_(BlockType::Empty);
    i.global_get(g_slots).i32_eqz();
    i.if_(BlockType::Empty);
    i.i32_const(0).i32_const(0).i32_const(8);
    i.i32_const(SLOT_CAP * SLOT_STRIDE);
    i.call(f_alloc).global_set(g_slots);
    i.end();
    i.global_get(g_wset).i32_const(0).i32_lt_s();
    i.if_(BlockType::Empty);
    i.call(I_WS_NEW).global_set(g_wset);
    i.end();
    i.global_get(g_slots).local_get(b_len).i32_const(SLOT_STRIDE).i32_mul().i32_add();
    i.local_set(sl);
    i.local_get(b_len).i32_const(1).i32_add().global_get(g_slotn).i32_gt_u();
    i.if_(BlockType::Empty);
    i.local_get(b_len).i32_const(1).i32_add().global_set(g_slotn);
    i.end();
    i.local_get(sl).local_get(s64).i32_wrap_i64().i32_store(mem(0));
    i.local_get(sl).i32_const(1).i32_store(mem(4));
    i.local_get(sl).global_get(g_ppos).i32_store(mem(8));
    i.local_get(sl).global_get(g_plen).i32_store(mem(12));
    i.local_get(sl).i32_const(0).i32_store(mem(16));
    i.local_get(sl).i32_const(1).i32_store(mem(20));
    i.local_get(sl);
    i.local_get(sl).i32_const(24).i32_add();
    i.call(I_FS_AOPEN).local_set(n);
    i.local_get(n).i32_const(15).i32_and().i32_const(2).i32_eq();
    i.if_(BlockType::Empty);
    i.local_get(sl).i32_const(2).i32_store(mem(48));
    i.else_();
    i.local_get(n).i32_const(4).i32_shr_u().local_set(j);
    i.local_get(j).global_get(g_wset).call(I_WS_JOIN);
    i.local_get(sl).i32_const(1).i32_store(mem(48));
    i.local_get(sl).local_get(j).i32_store(mem(52));
    i.end();
    i.end();
    i.i64_const(0).return_();
    i.end();

    i.local_get(op).i32_const(41).i32_eq();
    i.if_(BlockType::Empty);
    i.global_get(g_slots).i32_eqz();
    i.local_get(b_len).i32_const(SLOT_CAP).i32_ge_u().i32_or();
    i.if_(BlockType::Empty);
    fs_read_sync(i, f_self, a_ptr, a_len);
    i.end();
    i.global_get(g_slots).local_get(b_len).i32_const(SLOT_STRIDE).i32_mul().i32_add();
    i.local_set(sl);
    i.local_get(sl).i32_load(mem(48)).i32_eqz();
    i.if_(BlockType::Empty);
    fs_read_sync(i, f_self, a_ptr, a_len);
    i.end();
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(sl).i32_load(mem(48)).i32_const(2).i32_eq().br_if(1);
    i.global_get(g_wset).i32_const((park + RET) as i32).call(I_WS_WAIT);
    i.i32_const(1).i32_eq();
    i.if_(BlockType::Empty);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).i32_const(2).i32_eq();
    i.if_(BlockType::Empty);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).local_set(n);
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).global_get(g_slotn).i32_ge_u().br_if(1);
    i.global_get(g_slots).local_get(j).i32_const(SLOT_STRIDE).i32_mul().i32_add();
    i.local_set(d);
    i.local_get(d).i32_load(mem(48)).i32_const(1).i32_eq();
    i.local_get(d).i32_load(mem(52)).local_get(n).i32_eq().i32_and();
    i.if_(BlockType::Empty);
    i.local_get(n).call(I_SUBTASK_DROP);
    i.local_get(d).i32_const(2).i32_store(mem(48));
    i.end();
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.end();
    i.end();
    i.br(0).end().end();
    i.local_get(sl).i32_const(0).i32_store(mem(48));
    i.local_get(sl).i32_load8_u(mem8(24));
    i.if_(BlockType::Empty);
    fs_read_sync(i, f_self, a_ptr, a_len);
    i.end();
    i.local_get(sl).i32_load(mem(24 + abi.open_payload)).local_set(d);
    i.i32_const(-3).local_get(d).i32_const(0).i32_const(0).i32_const(0);
    i.call(f_svc).i64_eqz();
    i.if_(BlockType::Empty);
    i.local_get(d).call(I_FS_RESDROP);
    fs_read_sync(i, f_self, a_ptr, a_len);
    i.end();
    fs_read_prefetched(i, g, ReadLocals { d, rx, fut, buf, cap, total, n });
    i.i32_const(-2).local_get(buf).local_get(total).i32_const(0).i32_const(0);
    i.call(f_svc).i64_eqz();
    i.if_(BlockType::Empty);
    fs_read_sync(i, f_self, a_ptr, a_len);
    i.end();
    i.local_get(buf).global_set(g_ppos);
    i.local_get(total).global_set(g_plen);
    i.local_get(total).i64_extend_i32_u().return_();
    i.end();

    i.local_get(op).i32_const(42).i32_eq();
    i.if_(BlockType::Empty);
    i.global_get(g_slots).i32_eqz();
    i.local_get(b_len).i32_const(SLOT_CAP).i32_ge_u().i32_or();
    i.if_(BlockType::Empty);
    i.i64_const(0).return_();
    i.end();
    i.global_get(g_slots).local_get(b_len).i32_const(SLOT_STRIDE).i32_mul().i32_add();
    i.local_set(sl);
    i.local_get(sl).i32_load(mem(48)).i32_const(1).i32_eq();
    i.if_(BlockType::Empty);
    i.local_get(sl).i32_load(mem(52)).call(I_SUBTASK_CANCEL).local_set(n);
    i.local_get(n).i32_const(15).i32_and().i32_const(2).i32_eq();
    i.if_(BlockType::Empty);
    i.local_get(sl).i32_load8_u(mem8(24)).i32_eqz();
    i.if_(BlockType::Empty);
    i.local_get(sl).i32_load(mem(24 + abi.open_payload)).call(I_FS_RESDROP);
    i.end();
    i.end();
    i.local_get(sl).i32_load(mem(52)).call(I_SUBTASK_DROP);
    i.end();
    i.local_get(sl).i32_load(mem(48)).i32_const(2).i32_eq();
    i.if_(BlockType::Empty);
    i.local_get(sl).i32_load8_u(mem8(24)).i32_eqz();
    i.if_(BlockType::Empty);
    i.local_get(sl).i32_load(mem(24 + abi.open_payload)).call(I_FS_RESDROP);
    i.end();
    i.end();
    i.local_get(sl).i32_const(0).i32_store(mem(48));
    i.i64_const(0).return_();
    i.end();
}
