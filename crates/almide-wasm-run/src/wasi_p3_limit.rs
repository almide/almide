#[derive(Clone, Copy)]
struct NetLimit {
    connect: u32,
    resolve: u32,
    receive: u32,
    accept_cancel: u32,
}

#[derive(Clone, Copy)]
struct P3Limit {
    g_limit: u32,
    g_buf: u32,
    g_cap: u32,
    g_len: u32,
    g_at: u32,
    g_mark: u32,
    timer: u32,
    stdin_cancel: Option<u32>,
    http: Option<HcImports>,
    net: Option<NetLimit>,
    f_op: u32,
    f_await: u32,
    f_sub: u32,
    f_stdin: u32,
}

struct LimitPlan {
    list: Vec<(u32, &'static str, &'static str, u32)>,
    timer: u32,
    stdin_cancel: Option<u32>,
    http: Option<HcImports>,
    net: Option<NetLimit>,
}

impl LimitPlan {
    fn new(host_ops: &[i32], base: u32, (net, hc): (Option<NetImports>, Option<HcImports>), types: &mut Vec<(Vec<ValType>, Vec<ValType>)>) -> Option<Self> {
        use ValType::{I32, I64};
        if !limited(host_ops) {
            return None;
        }
        let mut list = Vec::new();
        let mut take = |module: &'static str, name: &'static str, p: &[ValType]| {
            let at = base + list.len() as u32;
            list.push((at, module, name, type_index(types, p, &[I32])));
            at
        };
        let timer = net.map(|n| n.at(NI_T_WAIT)).or(hc.map(|h| h.wait))
            .unwrap_or_else(|| take("wasi:clocks/monotonic-clock@0.3.0", "[async-lower]wait-for", &[I64]));
        let stdin_cancel = host_ops.contains(&35).then(|| take("wasi:cli/stdin@0.3.0", "[stream-cancel-read-0]read-via-stream", &[I32]));
        let net = net.map(|_| NetLimit {
            connect: take(NET_TYPES_IFACE, "[async-lower][method]tcp-socket.connect", &[I32, I32]),
            resolve: take(NET_LOOKUP_IFACE, "[async-lower]resolve-addresses", &[I32, I32, I32]),
            receive: take(NET_TYPES_IFACE, "[async-lower][method]udp-socket.receive", &[I32, I32]),
            accept_cancel: take(NET_TYPES_IFACE, "[stream-cancel-read-0][method]tcp-socket.listen", &[I32]),
        });
        Some(LimitPlan { list, timer, stdin_cancel, http: hc, net })
    }

    fn at(&self, g: u32, f: u32) -> P3Limit {
        P3Limit {
            g_limit: g, g_buf: g + 1, g_cap: g + 2, g_len: g + 3, g_at: g + 4, g_mark: g + 5,
            timer: self.timer, stdin_cancel: self.stdin_cancel, http: self.http, net: self.net,
            f_op: f, f_await: f + 1, f_sub: f + 2, f_stdin: f + 3,
        }
    }
}

fn limited(host_ops: &[i32]) -> bool {
    host_ops.iter().any(|op| almide_wasm::host_ops::WAIT_LIMIT.contains(op))
}

impl P3Limit {
    const FUNCTIONS: u32 = 4;

    fn declare(functions: &mut FunctionSection, t: &P3Types) {
        for ti in [t.fs, t.fut_read, t.call, t.fs] {
            functions.function(ti);
        }
    }

    fn emit_globals(globals: &mut GlobalSection) {
        globals.global(GlobalType { val_type: ValType::I64, mutable: true, shared: false }, &ConstExpr::i64_const(i64::MAX));
        for _ in 0..5 {
            globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(0));
        }
    }

    fn kept(self) -> [u32; 5] {
        [self.g_buf, self.g_cap, self.g_len, self.g_at, self.g_mark]
    }

    fn is_set(self, i: &mut Sink<'_>) {
        i.global_get(self.g_limit).i64_const(i64::MAX).i64_ne();
    }

    fn left(self, i: &mut Sink<'_>, left: u32) {
        i.global_get(self.g_limit).call(I_MONO_NOW).i64_sub().local_tee(left);
        i.i64_const(0).local_get(left).i64_const(0).i64_gt_s().select().local_set(left);
    }

    fn push(self, code: &mut CodeSection, g: P3Globals) {
        code.function(&self.fn_op());
        code.function(&self.fn_await(g));
        code.function(&self.fn_sub());
        code.function(&self.fn_stdin(g));
    }

    fn fn_op(self) -> Function {
        let (a_ptr, a_len, on, left) = (1u32, 2u32, 3u32, 5u32);
        let mut f = Function::new([(1, ValType::I64)]);
        let mut i = f.instructions();
        i.local_get(on).if_(BlockType::Empty);
        i.local_get(a_ptr).i64_extend_i32_u().local_get(a_len).i64_extend_i32_u().i64_const(32).i64_shl().i64_or().global_set(self.g_limit);
        i.global_get(self.g_at).global_get(self.g_len).i32_eq().if_(BlockType::Empty);
        i.i32_const(0).global_set(self.g_at);
        i.i32_const(0).global_set(self.g_len);
        i.end();
        i.global_get(self.g_at).global_set(self.g_mark);
        i.i64_const(0).return_();
        i.end();
        self.left(&mut i, left);
        i.i64_const(i64::MAX).global_set(self.g_limit);
        i.local_get(left).i64_eqz().if_(BlockType::Empty);
        i.global_get(self.g_mark).global_set(self.g_at);
        i.end();
        i.local_get(left).i64_eqz().i64_extend_i32_u();
        i.end();
        f
    }

    fn fn_await(self, g: P3Globals) -> Function {
        let (h, rc, left) = (0u32, 1u32, 2u32);
        let (timer, ws, word) = (3u32, 4u32, 5u32);
        let ev = (g.park + AWAIT_EV) as i32;
        let mut f = Function::new([(1, ValType::I64), (3, ValType::I32)]);
        let mut i = f.instructions();
        i.local_get(rc).i32_const(-1).i32_ne().if_(BlockType::Empty).local_get(rc).return_().end();
        self.is_set(&mut i);
        i.i32_eqz().if_(BlockType::Empty).local_get(h).local_get(rc).call(g.f_await).return_().end();
        self.left(&mut i, left);
        i.local_get(left).i64_eqz().if_(BlockType::Empty).i32_const(-1).return_().end();
        i.local_get(left).call(self.timer).local_tee(timer).i32_const(15).i32_and().i32_const(2).i32_eq().if_(BlockType::Empty);
        i.i32_const(-1).return_();
        i.end();
        i.local_get(timer).i32_const(4).i32_shr_u().local_set(timer);
        i.call(I_WS_NEW).local_set(ws);
        i.local_get(h).local_get(ws).call(I_WS_JOIN);
        i.local_get(timer).local_get(ws).call(I_WS_JOIN);
        i.loop_(BlockType::Empty);
        i.local_get(ws).i32_const(ev).call(I_WS_WAIT).drop();
        i.i32_const(ev).i32_load(mem(4)).local_set(word);
        i.i32_const(ev).i32_load(mem(0)).local_get(h).i32_eq().if_(BlockType::Empty);
        i.local_get(h).i32_const(0).call(I_WS_JOIN);
        i.local_get(timer).i32_const(0).call(I_WS_JOIN);
        i.local_get(timer).call(I_SUBTASK_CANCEL).drop();
        i.local_get(timer).call(I_SUBTASK_DROP);
        i.local_get(ws).call(I_WS_DROP);
        i.local_get(word).return_();
        i.end();
        i.local_get(word).i32_const(2).i32_ne().br_if(0);
        i.end();
        i.local_get(h).i32_const(0).call(I_WS_JOIN);
        i.local_get(timer).i32_const(0).call(I_WS_JOIN);
        i.local_get(timer).call(I_SUBTASK_DROP);
        i.local_get(ws).call(I_WS_DROP);
        i.i32_const(-1);
        i.end();
        f
    }

    fn fn_sub(self) -> Function {
        let (status, state) = (0u32, 1u32);
        let mut f = Function::new([(1, ValType::I32)]);
        let mut i = f.instructions();
        i.local_get(status).i32_const(15).i32_and().i32_const(2).i32_eq().if_(BlockType::Empty).i32_const(1).return_().end();
        i.local_get(status).i32_const(4).i32_shr_u().local_set(status);
        i.loop_(BlockType::Empty);
        i.local_get(status).i32_const(-1).call(self.f_await).local_tee(state).i32_const(-1).i32_eq().if_(BlockType::Empty);
        i.local_get(status).call(I_SUBTASK_CANCEL).local_set(state);
        i.local_get(status).call(I_SUBTASK_DROP);
        i.local_get(state).i32_const(2).i32_eq().return_();
        i.end();
        i.local_get(state).i32_const(2).i32_ne().br_if(0);
        i.end();
        i.local_get(status).call(I_SUBTASK_DROP);
        i.i32_const(1);
        i.end();
        f
    }

    fn fn_stdin(self, g: P3Globals) -> Function {
        const CHUNK: i32 = 4096;
        let P3Globals { park, g_plen, g_ppos, g_in_rx, g_in_fut, f_alloc, .. } = g;
        let (a_len, n, cap, buf) = (2u32, 5u32, 6u32, 7u32);
        let mut f = Function::new([(3, ValType::I32)]);
        let mut i = f.instructions();
        let held = |i: &mut Sink<'_>| {
            i.global_get(self.g_len).global_get(self.g_at).i32_sub();
        };
        i.local_get(a_len).i32_const(0).local_get(a_len).i32_const(0).i32_gt_s().select().local_set(a_len);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        held(&mut i);
        i.local_get(a_len).i32_ge_u().br_if(1);
        i.global_get(g_in_rx).i32_const(STDIN_AT_EOF).i32_eq().br_if(1);
        open_stdin(&mut i, g_in_rx, g_in_fut, park);
        i.global_get(self.g_len).i32_const(CHUNK).i32_add().local_tee(n).global_get(self.g_cap).i32_gt_u().if_(BlockType::Empty);
        i.local_get(n).i32_const(1).i32_shl().local_set(cap);
        i.i32_const(0).i32_const(0).i32_const(8).local_get(cap).call(f_alloc).local_set(buf);
        i.local_get(buf).global_get(self.g_buf).global_get(self.g_len).memory_copy(0, 0);
        i.local_get(buf).global_set(self.g_buf);
        i.local_get(cap).global_set(self.g_cap);
        i.end();
        i.local_get(a_len);
        held(&mut i);
        i.i32_sub().local_set(n);
        i.local_get(n).i32_const(CHUNK).local_get(n).i32_const(CHUNK).i32_lt_u().select().local_set(n);
        i.global_get(g_in_rx);
        i.global_get(g_in_rx).global_get(self.g_buf).global_get(self.g_len).i32_add().local_get(n).call(I_STDIN_READ);
        i.call(self.f_await).local_tee(n).i32_const(-1).i32_eq().if_(BlockType::Empty);
        i.global_get(g_in_rx).call(self.stdin_cancel.unwrap_or(I_WS_NEW)).local_set(n);
        i.i32_const(1).local_set(cap);
        i.else_();
        i.i32_const(0).local_set(cap);
        i.end();
        i.global_get(self.g_len).local_get(n).i32_const(4).i32_shr_u().i32_add().global_set(self.g_len);
        i.local_get(n).i32_const(15).i32_and().i32_const(1).i32_eq().if_(BlockType::Empty);
        i.global_get(g_in_rx).call(I_STDIN_DROP_RX);
        i.global_get(g_in_fut).call(I_STDIN_DROP_FUT);
        i.i32_const(STDIN_AT_EOF).global_set(g_in_rx);
        i.end();
        i.local_get(cap).br_if(1);
        i.br(0).end().end();
        held(&mut i);
        i.local_tee(n).local_get(a_len).local_get(n).local_get(a_len).i32_lt_u().select().local_set(n);
        i.global_get(self.g_buf).global_get(self.g_at).i32_add().global_set(g_ppos);
        i.global_get(self.g_at).local_get(n).i32_add().global_set(self.g_at);
        i.local_get(n).global_set(g_plen);
        i.local_get(n).i64_extend_i32_u();
        i.end();
        f
    }
}

fn limit_arms(i: &mut Sink<'_>, l: P3Limit) {
    let pass = |i: &mut Sink<'_>, f: u32| {
        for p in 0..5u32 {
            i.local_get(p);
        }
        i.call(f).return_();
        i.end();
    };
    i.local_get(0).i32_const(*almide_wasm::host_ops::WAIT_LIMIT.start()).i32_eq().if_(BlockType::Empty);
    pass(i, l.f_op);
    if l.stdin_cancel.is_some() {
        i.local_get(0).i32_const(35).i32_eq();
        l.is_set(i);
        i.global_get(l.g_at).global_get(l.g_len).i32_ne().i32_or().i32_and().if_(BlockType::Empty);
        pass(i, l.f_stdin);
    }
}

#[derive(Clone, Copy)]
struct SendCut {
    timer: u32,
    cut: u32,
    sub: u32,
    hws: u32,
    left: u32,
}

fn http_limit_open(i: &mut Sink<'_>, l: P3Limit, c: SendCut, n: u32) {
    i.i32_const(-1).local_set(c.timer);
    i.i32_const(0).local_set(c.cut);
    l.is_set(i);
    i.if_(BlockType::Empty);
    l.left(i, c.left);
    i.local_get(c.left).i64_eqz().if_(BlockType::Empty);
    i.i32_const(1).local_set(c.cut);
    i.else_();
    i.local_get(c.left).call(l.timer).local_tee(n).i32_const(15).i32_and().i32_const(2).i32_eq().if_(BlockType::Empty);
    i.i32_const(1).local_set(c.cut);
    i.else_();
    i.local_get(n).i32_const(4).i32_shr_u().local_set(c.timer);
    i.local_get(c.hws).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.call(I_WS_NEW).local_set(c.hws);
    i.end();
    i.local_get(c.timer).local_get(c.hws).call(I_WS_JOIN);
    i.end();
    i.end();
    i.end();
}

fn http_limit_close(i: &mut Sink<'_>, c: SendCut) {
    i.local_get(c.timer).i32_const(0).i32_ge_s().if_(BlockType::Empty);
    i.local_get(c.timer).i32_const(0).call(I_WS_JOIN);
    i.local_get(c.timer).call(I_SUBTASK_CANCEL).drop();
    i.local_get(c.timer).call(I_SUBTASK_DROP);
    i.i32_const(-1).local_set(c.timer);
    i.end();
}

type Pending = (u32, u32);

fn http_limit_cut(i: &mut Sink<'_>, (g, h, imp): (P3Globals, &HttpAbi, HcImports), c: SendCut, snd_done: u32, [trailers, body]: [Pending; 2], sentfut: u32) {
    let sent = (g.park + SENDRET) as i32;
    i.local_get(c.cut).if_(BlockType::Empty);
    i.local_get(snd_done).i32_eqz().if_(BlockType::Empty);
    i.local_get(c.sub).i32_const(0).call(I_WS_JOIN);
    i.local_get(c.sub).call(I_SUBTASK_CANCEL).i32_const(2).i32_eq().local_set(snd_done);
    i.local_get(c.sub).call(I_SUBTASK_DROP);
    i.end();
    i.local_get(snd_done).if_(BlockType::Empty);
    i.i32_const(sent).i32_load8_u(mem8(0)).i32_eqz().if_(BlockType::Empty);
    i.i32_const(sent).i32_load(mem(h.send_payload)).call(I_HTTP_RESP_DROP);
    i.end();
    i.end();
    for ((tx, pending), cancel, drop) in [(trailers, imp.trl_cancel, I_HTTP_REQ_FDROPW), (body, imp.str_cancel, I_HTTP_REQ_SDROPW)] {
        i.local_get(pending).if_(BlockType::Empty);
        i.local_get(tx).i32_const(0).call(I_WS_JOIN);
        i.local_get(tx).call(cancel).drop();
        i.local_get(tx).call(drop);
        i.end();
    }
    i.local_get(sentfut).call(I_HTTP_REQ_SENTDROP);
    i.local_get(c.hws).i32_const(0).i32_ge_s().if_(BlockType::Empty);
    i.local_get(c.hws).call(I_WS_DROP);
    i.end();
    fs_err(i, g.g_ppos, g.g_plen, g.park, MSG, UNSUPPORTED_MSG.len());
    i.end();
}

fn net_store_target(i: &mut Sink<'_>, a: &NetAbi, at: i32, (sock, el, port): (u32, u32, u32)) {
    let sa = 4u64;
    i.i32_const(at).i32_const(0).i32_const(NET_SCR_SPAN as i32 - NET_SCR_ARGS as i32).memory_fill(0);
    i.i32_const(at).local_get(sock).i32_store(net_m32(0));
    i.local_get(el).i32_load8_u(net_m8(0)).i32_const(a.ia_case[0]).i32_eq().if_(BlockType::Empty);
    for (case, port_at, addr_at, len) in [(0usize, a.sa4_port, a.sa4_addr, 4), (1, a.sa6_port, a.sa6_addr, 16)] {
        i.i32_const(at).i32_const(a.sa_case[case]).i32_store8(net_m8(sa));
        i.i32_const(at).local_get(port).i32_wrap_i64().i32_store16(net_m16(sa + a.sa_payload + port_at));
        i.i32_const(at + (sa + a.sa_payload + addr_at) as i32);
        i.local_get(el).i32_const(a.ia_payload as i32).i32_add().i32_const(len).memory_copy(0, 0);
        if case == 0 {
            i.else_();
        }
    }
    i.end();
}
