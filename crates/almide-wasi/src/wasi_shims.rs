fn refuse(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, msg: u64, len: usize) {
    i.i32_const(park as i32).i32_const((park + msg) as i32).i32_store(mem(IOV));
    i.i32_const(park as i32).i32_const(len as i32).i32_store(mem(IOV + 4));
    i.i32_const(2);
    i.i32_const((park + IOV) as i32);
    i.i32_const(1);
    i.i32_const((park + NREAD) as i32);
    i.call(0).drop();
    i.i32_const(1).call(1);
    i.unreachable();
}

fn stage_for(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, need: u32, stage: u32) {
    i.i32_const((park + DATA) as i32).local_get(need).i32_add();
    i.i32_const((park + OVL) as i32).i32_le_u();
    i.if_(BlockType::Empty);
    i.i32_const((park + DATA) as i32).local_set(stage);
    i.else_();
    i.local_get(need).i32_const(0xFFFF).i32_add().i32_const(16).i32_shr_u();
    i.i32_const(1).i32_shl();
    i.memory_grow(0);
    i.i32_const(0).i32_lt_s();
    i.if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.memory_size(0).i32_const(16).i32_shl().local_get(need).i32_sub().i32_const(-8).i32_and().local_set(stage);
    i.end();
}

const WRITE_CHUNK: i32 = 65536;

#[derive(Clone, Copy)]
enum ParkAt {
    Const(u64),
    Local(u32),
}

impl ParkAt {
    fn push(self, i: &mut wasm_encoder::InstructionSink<'_>) {
        match self {
            ParkAt::Const(park) => i.i32_const(park as i32),
            ParkAt::Local(l) => i.local_get(l),
        };
    }
}

fn write_all(i: &mut wasm_encoder::InstructionSink<'_>, fd: i32, park: u64, at: ParkAt, (ptr, len, n): (u32, u32, u32)) {
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(len).i32_eqz().br_if(1);
    at.push(i);
    i.local_get(ptr).i32_store(mem(IOV));
    at.push(i);
    i.local_get(len).i32_const(WRITE_CHUNK).local_get(len).i32_const(WRITE_CHUNK).i32_lt_u().select();
    i.i32_store(mem(IOV + 4));
    i.i32_const(fd);
    at.push(i);
    i.i32_const(1);
    i.i32_const((park + NREAD) as i32);
    i.call(0);
    i.br_if(1);
    at.push(i);
    i.i32_load(mem(NREAD)).local_tee(n).i32_eqz().br_if(1);
    i.local_get(ptr).local_get(n).i32_add().local_set(ptr);
    i.local_get(len).local_get(n).i32_sub().local_set(len);
    i.br(0);
    i.end().end();
}
const _: () = assert!(IOV == 0, "write_all passes the park itself as the iovec address");

fn shim_print(fd: i32, park: u64, race: Option<race::Race>) -> Function {
    let (ptr, len, n, p) = (0u32, 1u32, 2u32, 3u32);
    let at = ParkAt::Local(p);
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    if let Some(r) = race {
        r.before_print(&mut i, if fd == 1 { race::Printed::OutLine } else { race::Printed::ErrLine }, (ptr, len));
    }
    i.i32_const(park as i32).local_set(p);
    write_all(&mut i, fd, park, at, (ptr, len, n));
    i.local_get(p).i32_const(0x0A).i32_store8(mem8(NL));
    i.local_get(p).i32_const((park + NL) as i32).i32_store(mem(IOV));
    i.local_get(p).i32_const(1).i32_store(mem(IOV + 4));
    i.i32_const(fd);
    i.local_get(p);
    i.i32_const(1);
    i.i32_const((park + NREAD) as i32);
    i.call(0);
    i.drop();
    i.end();
    f
}

fn shim_exit(park: u64, wall: bool, race: Option<race::Race>) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    if let Some(r) = race {
        i.call(r.f_end());
    }
    if wall {
        i.local_get(0).i32_const(EXIT_WALL_FROM).i32_ge_u();
        i.if_(BlockType::Empty);
        refuse(&mut i, park, MSG4, EXIT_WALL_MSG.len());
        i.end();
    }
    i.local_get(0).call(1).unreachable().end();
    f
}

fn shim_fs_call(
    park: u64,
    (g_plen, g_ppos, heap): (u32, Option<u32>, u32),
    forward: &[(i32, u32)],
    ops: &[i32],
    (limit, race): (Option<Limit>, Option<race::Race>),
) -> Function {
    if !ops.is_empty() && ops.iter().all(|&op| op == 74) {
        let mut f = Function::new([]);
        f.instructions().i64_const(0).end();
        return f;
    }
    let has = |op: i32| ops.contains(&op);
    let (op, a_len, b_ptr, b_len, nread) = (0u32, 2u32, 3u32, 4u32, 5u32);
    let deadline = 6u32;
    let mut locals = vec![(1, ValType::I32), (1, ValType::I64)];
    if has(35) || limit.is_some() {
        locals.push((3, ValType::I32));
    }
    let mut f = Function::new(locals);
    let mut i = f.instructions();
    if let Some(g) = g_ppos {
        i.i32_const((park + DATA) as i32).global_set(g);
    }

    if let Some(r) = race {
        r.arms(&mut i);
    }
    if let Some(l) = limit {
        l.arm(&mut i, park, (op, deadline, 7));
    }

    for &(code, target) in forward {
        i.local_get(op).i32_const(code).i32_eq().if_(BlockType::Empty);
        for p in 0..5u32 {
            i.local_get(p);
        }
        i.call(target).return_();
        i.end();
    }

    for (code, fd) in [(30, 1), (73, 2)].into_iter().filter(|(code, _)| has(*code)) {
        i.local_get(op).i32_const(code).i32_eq().if_(BlockType::Empty);
        write_all(&mut i, fd, park, ParkAt::Const(park), (b_ptr, b_len, nread));
        i.i64_const(0).return_();
        i.end();
    }

    if has(35) {
        let l = StdinLocals { a_len, nread, base: 7, total: 8, room: 9, wide: deadline };
        let g_ppos = g_ppos.expect("op 35 stages outside the park");
        if let Some(back) = limit.and_then(|limit| limit.back) {
            i.local_get(op).i32_const(35).i32_eq();
            i.global_get(back.g_limit).i64_const(i64::MAX).i64_ne();
            i.global_get(back.g_at).global_get(back.g_len).i32_ne().i32_or().i32_and().if_(BlockType::Empty);
            back.read(&mut i, park, (g_plen, g_ppos), l);
            i.end();
        }
        stdin_arm(&mut i, park, (g_plen, g_ppos, heap), op, l);
    }

    if has(32) {
        i.local_get(op).i32_const(32).i32_eq().if_(BlockType::Empty);
        i.i32_const((park + DATA) as i32).local_get(b_len).call(2).drop();
        i.local_get(b_len).global_set(g_plen);
        i.i64_const(0).return_();
        i.end();
    }

    for (code, clock) in [(34, 0), (60, 1)].into_iter().filter(|(code, _)| has(*code)) {
        i.local_get(op).i32_const(code).i32_eq().if_(BlockType::Empty);
        i.i32_const(clock).i64_const(1).i32_const(park as i32).call(3).drop();
        i.i32_const(park as i32).i64_load(mem(0)).return_();
        i.end();
    }

    if has(36) {
        sleep_arm(&mut i, park, (op, a_len, deadline));
    }

    if has(74) {
        i.local_get(op).i32_const(74).i32_eq().if_(BlockType::Empty);
        i.i64_const(0).return_();
        i.end();
    }

    if has(76) {
        i.local_get(op).i32_const(76).i32_eq().if_(BlockType::Empty);
        i.i64_const(0).return_();
        i.end();
    }

    refuse(&mut i, park, MSG, UNSUPPORTED_MSG.len());
    i.end();
    f
}

#[derive(Clone, Copy)]
struct StdinLocals {
    a_len: u32,
    nread: u32,
    base: u32,
    total: u32,
    room: u32,
    wide: u32,
}

const STDIN_GROW_STEP: i32 = 1 << 20;

fn stdin_arm(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, (g_plen, g_ppos, heap): (u32, u32, u32), op: u32, l: StdinLocals) {
    let StdinLocals { a_len, base, total, .. } = l;
    i.local_get(op).i32_const(35).i32_eq().if_(BlockType::Empty);
    i.local_get(a_len).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.i32_const(0).local_set(a_len);
    i.end();
    i.i32_const(0).local_set(total);
    i.local_get(a_len).i32_const((OVL - DATA) as i32).i32_le_u().if_(BlockType::Empty);
    i.i32_const((park + DATA) as i32).local_set(base);
    stdin_fill(i, park, l, false);
    i.else_();
    arena_base(i, park, heap, l);
    stdin_fill(i, park, l, true);
    i.local_get(total).i64_extend_i32_u().i64_const(64).i64_add();
    i.local_get(base);
    i.global_get(heap).i32_const(7).i32_add().i32_const(-8).i32_and();
    i.i32_sub().i64_extend_i32_u();
    i.i64_gt_u().if_(BlockType::Empty);
    stage_high(i, park, g_ppos, l);
    i.else_();
    i.local_get(base).global_set(g_ppos);
    i.end();
    i.end();
    i.local_get(total).global_set(g_plen);
    i.local_get(total).i64_extend_i32_u().return_();
    i.end();
}

fn arena_base(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, heap: u32, l: StdinLocals) {
    let StdinLocals { a_len, base, wide, .. } = l;
    i.global_get(heap).i32_const(7).i32_add().i32_const(-8).i32_and().i64_extend_i32_u();
    i.local_get(a_len).i32_const(STDIN_GROW_STEP).i32_lt_u().if_(BlockType::Result(ValType::I32));
    i.local_get(a_len);
    i.else_();
    i.i32_const(STDIN_GROW_STEP);
    i.end();
    i.i32_const(64 + 7).i32_add().i32_const(-8).i32_and().i64_extend_i32_u();
    i.i64_add().local_tee(wide);
    i.i64_const(1 << 32).i64_ge_u().if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.local_get(wide).i32_wrap_i64().local_set(base);
    i.local_get(wide).memory_size(0).i64_extend_i32_u().i64_const(16).i64_shl().i64_sub();
    i.local_tee(wide).i64_const(0).i64_gt_s().if_(BlockType::Empty);
    i.local_get(wide).i64_const(0xFFFF).i64_add().i64_const(16).i64_shr_u().i32_wrap_i64();
    i.memory_grow(0).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.end();
}

fn stdin_fill(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, l: StdinLocals, arena: bool) {
    let StdinLocals { a_len, nread, base, total, room, .. } = l;
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(total).local_get(a_len).i32_ge_u().br_if(1);
    i.local_get(a_len).local_get(total).i32_sub().local_set(nread);
    if arena {
        i.memory_size(0).i32_const(16).i32_shl();
        i.local_get(base).local_get(total).i32_add().i32_sub().local_set(room);
        i.local_get(room).i32_eqz().if_(BlockType::Empty);
        i.local_get(nread).i32_const(STDIN_GROW_STEP).i32_lt_u().if_(BlockType::Result(ValType::I32));
        i.local_get(nread);
        i.else_();
        i.i32_const(STDIN_GROW_STEP);
        i.end();
        i.i32_const(0xFFFF).i32_add().i32_const(16).i32_shr_u();
        i.memory_grow(0).i32_const(0).i32_lt_s().if_(BlockType::Empty);
        refuse(i, park, MSG3, OOM_MSG.len());
        i.end();
        i.br(1);
        i.end();
        i.local_get(nread).local_get(room).i32_gt_u().if_(BlockType::Empty);
        i.local_get(room).local_set(nread);
        i.end();
    }
    i.i32_const(park as i32).local_get(base).local_get(total).i32_add().i32_store(mem(IOV));
    i.i32_const(park as i32).local_get(nread).i32_store(mem(IOV + 4));
    i.i32_const(0);
    i.i32_const((park + IOV) as i32);
    i.i32_const(1);
    i.i32_const((park + NREAD) as i32);
    i.call(4);
    i.br_if(1);
    i.i32_const(park as i32).i32_load(mem(NREAD)).local_tee(nread);
    i.i32_eqz().br_if(1);
    i.local_get(total).local_get(nread).i32_add().local_set(total);
    i.br(0);
    i.end().end();
}

fn stage_high(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, g_ppos: u32, l: StdinLocals) {
    let StdinLocals { base, total, room, wide, .. } = l;
    i.local_get(base).i64_extend_i32_u();
    i.local_get(total).i64_extend_i32_u().i64_const(3).i64_mul().i64_add();
    i.i64_const(64).i64_add().local_set(wide);
    i.local_get(wide).i64_const(1 << 32).i64_gt_u().if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.local_get(wide).memory_size(0).i64_extend_i32_u().i64_const(16).i64_shl().i64_sub();
    i.local_tee(wide).i64_const(0).i64_gt_s().if_(BlockType::Empty);
    i.local_get(wide).i64_const(0xFFFF).i64_add().i64_const(16).i64_shr_u().i32_wrap_i64();
    i.memory_grow(0).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.end();
    i.local_get(base).local_get(total).i32_const(1).i32_shl().i32_add();
    i.i32_const(64).i32_add().local_tee(room);
    i.local_get(base).local_get(total).memory_copy(0, 0);
    i.local_get(room).global_set(g_ppos);
}

fn sleep_arm(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, (op, a_len, deadline): (u32, u32, u32)) {
    i.local_get(op).i32_const(36).i32_eq().if_(BlockType::Empty);
    i.local_get(a_len).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.i32_const(0).local_set(a_len);
    i.end();
    i.i32_const(1).i64_const(1).i32_const(park as i32).call(3).drop();
    i.i32_const(park as i32).i64_load(mem(0));
    i.local_get(a_len).i64_extend_i32_u().i64_const(1_000_000).i64_mul();
    i.i64_add().local_set(deadline);
    i.loop_(BlockType::Empty);
    i.i32_const(1).i64_const(1).i32_const(park as i32).call(3).drop();
    i.i32_const(park as i32).i64_load(mem(0));
    i.local_get(deadline).i64_lt_u().br_if(0);
    i.end();
    i.i64_const(0).return_();
    i.end();
}

fn shim_host_read(park: u64, g_plen: u32, g_ppos: Option<u32>) -> Function {
    let dst = 0u32;
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(dst);
    match g_ppos {
        Some(g) => i.global_get(g),
        None => i.i32_const((park + DATA) as i32),
    };
    i.global_get(g_plen);
    i.memory_copy(0, 0);
    i.end();
    f
}

fn shim_env_set(park: u64, log: env_overlay::OverlayLog, heap: u32) -> Function {
    let mut f = Function::new([(10, ValType::I32)]);
    let mut i = f.instructions();
    let scan = env_overlay::ScanLocals { p: 5, endp: 6, klen: 7, vlen: 8, best: 9, j: 10 };
    let l = env_overlay::SetLocals { scan, need: 11, cap: 12 };
    env_overlay::emit_append(&mut i, log, l, |i, size| bump_heap(i, park, heap, size, (13, 14)));
    i.unreachable();
    i.end();
    f
}

fn bump_heap(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, heap: u32, size: u32, (ptr, end): (u32, u32)) {
    i.global_get(heap).i32_const(7).i32_add().i32_const(-8).i32_and().local_tee(ptr);
    i.local_get(size).i32_add().local_set(end);
    i.local_get(end).local_get(ptr).i32_lt_u().if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.local_get(end).memory_size(0).i32_const(16).i32_shl().i32_gt_u().if_(BlockType::Empty);
    i.local_get(end).memory_size(0).i32_const(16).i32_shl().i32_sub();
    i.i32_const(0xFFFF).i32_add().i32_const(16).i32_shr_u();
    i.memory_grow(0).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    refuse(i, park, MSG3, OOM_MSG.len());
    i.end();
    i.end();
    i.local_get(end).global_set(heap);
    i.local_get(ptr);
}

fn shim_env_get(park: u64, g_plen: u32, g_ppos: u32, log: env_overlay::OverlayLog, i_sizes: u32, i_get: u32) -> Function {
    let (a_ptr, a_len) = (1u32, 2u32);
    let (p, endp, klen, vlen, best, j, s, count) = (5u32, 6u32, 7u32, 8u32, 9u32, 10u32, 11u32, 12u32);
    let (stage, need) = (13u32, 14u32);
    let mut f = Function::new([(10, ValType::I32)]);
    let mut i = f.instructions();

    env_overlay::emit_scan(&mut i, log, (g_ppos, g_plen), env_overlay::ScanLocals { p, endp, klen, vlen, best, j });

    i.i32_const((park + NREAD) as i32).i32_const((park + NREAD + 4) as i32).call(i_sizes);
    i.if_(BlockType::Empty);
    i.i64_const(2).i64_const(32).i64_shl().return_();
    i.end();
    i.i32_const(park as i32).i32_load(mem(NREAD)).local_set(count);
    i.local_get(count).i32_const(4).i32_mul();
    i.i32_const(park as i32).i32_load(mem(NREAD + 4)).i32_add().local_set(need);
    stage_for(&mut i, park, need, stage);
    i.local_get(stage);
    i.local_get(stage).local_get(count).i32_const(4).i32_mul().i32_add();
    i.call(i_get);
    i.if_(BlockType::Empty);
    i.i64_const(2).i64_const(32).i64_shl().return_();
    i.end();
    i.i32_const(0).local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(count).i32_ge_u().br_if(1);
    i.local_get(stage).local_get(p).i32_const(4).i32_mul().i32_add().i32_load(mem(0)).local_set(s);
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(a_len).i32_ge_u().if_(BlockType::Empty);
    i.local_get(s).local_get(a_len).i32_add().i32_load8_u(mem8(0)).i32_const(61).i32_ne().br_if(2);
    i.local_get(s).local_get(a_len).i32_add().i32_const(1).i32_add().local_set(s);
    i.i32_const(0).local_set(vlen);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(s).local_get(vlen).i32_add().i32_load8_u(mem8(0)).i32_eqz().br_if(1);
    i.local_get(vlen).i32_const(1).i32_add().local_set(vlen);
    i.br(0).end().end();
    i.local_get(s).global_set(g_ppos);
    i.local_get(vlen).global_set(g_plen);
    i.local_get(vlen).i64_extend_i32_u().return_();
    i.end();
    i.local_get(s).local_get(j).i32_add().i32_load8_u(mem8(0));
    i.local_get(a_ptr).local_get(j).i32_add().i32_load8_u(mem8(0));
    i.i32_ne().br_if(1);
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(p).i32_const(1).i32_add().local_set(p);
    i.br(0).end().end();
    i.i64_const(2).i64_const(32).i64_shl().return_();
    i.unreachable();
    i.end();
    f
}

fn shim_args(park: u64, g_plen: u32, g_ppos: u32, i_sizes: u32, i_get: u32) -> Function {
    shim_frames(park, (g_plen, g_ppos), (i_sizes, i_get), None)
}

fn shim_env_vars(park: u64, g_plen: u32, g_ppos: u32, log: env_overlay::OverlayLog, i_sizes: u32, i_get: u32) -> Function {
    shim_frames(park, (g_plen, g_ppos), (i_sizes, i_get), Some(log))
}

fn shim_frames(park: u64, (g_plen, g_ppos): (u32, u32), (i_sizes, i_get): (u32, u32), ovl: Option<env_overlay::OverlayLog>) -> Function {
    let (argc, idx, s, n, out, frames_base) = (5u32, 6u32, 7u32, 8u32, 9u32, 10u32);
    let (stage, need) = (11u32, 12u32);
    let mut f = Function::new([(if ovl.is_some() { 12 } else { 8 }, ValType::I32)]);
    let mut i = f.instructions();
    i.i32_const((park + NREAD) as i32).i32_const((park + NREAD + 4) as i32).call(i_sizes);
    i.if_(BlockType::Empty);
    i.i32_const(0).global_set(g_plen);
    i.i64_const(0).return_();
    i.end();
    i.i32_const(park as i32).i32_load(mem(NREAD)).local_set(argc);
    i.local_get(argc).i32_const(8).i32_mul();
    i.i32_const(park as i32).i32_load(mem(NREAD + 4)).i32_const(2).i32_mul().i32_add().local_set(need);
    if let Some(log) = ovl {
        i.local_get(need).global_get(log.g_len).i32_add().local_set(need);
    }
    stage_for(&mut i, park, need, stage);
    i.local_get(stage);
    i.local_get(stage).local_get(argc).i32_const(4).i32_mul().i32_add();
    i.call(i_get);
    i.if_(BlockType::Empty);
    i.i32_const(0).global_set(g_plen);
    i.i64_const(0).return_();
    i.end();
    i.local_get(stage).local_get(argc).i32_const(4).i32_mul().i32_add();
    i.i32_const(park as i32).i32_load(mem(NREAD + 4)).i32_add();
    i.local_tee(out).local_set(frames_base);
    i.i32_const(0).local_set(idx);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(idx).local_get(argc).i32_ge_u().br_if(1);
    i.local_get(stage).local_get(idx).i32_const(4).i32_mul().i32_add().i32_load(mem(0)).local_set(s);
    i.i32_const(0).local_set(n);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(s).local_get(n).i32_add().i32_load8_u(mem8(0)).i32_eqz().br_if(1);
    i.local_get(n).i32_const(1).i32_add().local_set(n);
    i.br(0).end().end();
    i.local_get(out).local_get(n).i32_store(mem(0));
    i.local_get(out).i32_const(4).i32_add().local_get(s).local_get(n).memory_copy(0, 0);
    i.local_get(out).i32_const(4).i32_add().local_get(n).i32_add().local_set(out);
    i.local_get(idx).i32_const(1).i32_add().local_set(idx);
    i.br(0).end().end();
    if let Some(log) = ovl {
        env_overlay::emit_frames(&mut i, log, out, env_overlay::FrameLocals { p: 13, endp: 14, klen: 15, vlen: 16 });
    }
    i.local_get(out).local_get(frames_base).i32_sub().local_set(n);
    i.local_get(frames_base).global_set(g_ppos);
    i.local_get(n).global_set(g_plen);
    i.local_get(n).i64_extend_i32_u().return_();
    i.unreachable();
    i.end();
    f
}
