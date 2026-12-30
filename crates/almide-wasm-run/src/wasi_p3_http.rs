fn http_body_retire(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, (body_rx, trlfut, cb_tx): (u32, u32, u32), f_await: u32) {
    i.local_get(body_rx).call(I_HTTP_BODY_DROPR);
    i.local_get(trlfut).call(I_HTTP_TRL_DROPR);
    i.i32_const((park + RET) as i32).i64_const(0).i64_store(mem64(16));
    i.local_get(cb_tx);
    i.local_get(cb_tx).i32_const((park + RET + 16) as i32).call(I_HTTP_CB_FWRITE);
    i.call(f_await).drop();
    i.local_get(cb_tx).call(I_HTTP_CB_FDROPW);
}

fn http_body_pump(i: &mut wasm_encoder::InstructionSink<'_>) {
    let (b_ptr, b_len, str_tx) = (3u32, 4u32, 15u32);
    let (n, k, hws, str_pend) = (26u32, 27u32, 29u32, 31u32);
    i.i32_const(0).local_set(str_pend);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(b_len).i32_eqz().br_if(1);
    i.local_get(str_tx).local_get(b_ptr).local_get(b_len).call(I_HTTP_REQ_SWRITE).local_set(n);
    i.local_get(n).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.local_get(hws).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.call(I_WS_NEW).local_set(hws);
    i.end();
    i.local_get(str_tx).local_get(hws).call(I_WS_JOIN);
    i.i32_const(1).local_set(str_pend);
    i.end();
    i.local_get(str_pend).br_if(1);
    i.local_get(n).i32_const(4).i32_shr_u().local_set(k);
    i.local_get(b_ptr).local_get(k).i32_add().local_set(b_ptr);
    i.local_get(b_len).local_get(k).i32_sub().local_set(b_len);
    i.local_get(n).i32_const(15).i32_and().i32_const(1).i32_eq().if_(BlockType::Empty);
    i.i32_const(0).local_set(b_len);
    i.end();
    i.br(0).end().end();
    i.local_get(str_pend).i32_eqz().if_(BlockType::Empty);
    i.local_get(str_tx).call(I_HTTP_REQ_SDROPW);
    i.end();
}

fn http_frame_cell(
    i: &mut wasm_encoder::InstructionSink<'_>,
    cur: u32,
    cell_len: u32,
    frame_end: u32,
    tmp: u32,
    digit: u32,
) {
    i.i32_const(0).local_set(cell_len);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    i.local_get(cur).i32_load8_u(mem8(0)).local_set(digit);
    i.local_get(cur).i32_const(1).i32_add().local_set(cur);
    i.local_get(digit).i32_const(10).i32_eq().br_if(1);
    i.local_get(cell_len).i32_const(10).i32_mul();
    i.local_get(digit).i32_const(48).i32_sub().i32_add().local_set(cell_len);
    i.br(0).end().end();
    i.local_get(cur).local_set(tmp);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cell_len).i32_eqz().br_if(1);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    i.local_get(cur).i32_const(1).i32_add().local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    i.local_get(cur).i32_load8_u(mem8(0)).i32_const(0xC0).i32_and().i32_const(0x80).i32_ne().br_if(1);
    i.local_get(cur).i32_const(1).i32_add().local_set(cur);
    i.br(0).end().end();
    i.local_get(cell_len).i32_const(1).i32_sub().local_set(cell_len);
    i.br(0).end().end();
}

fn shim_http(g: P3Globals, h: &HttpAbi, t: &HttpErrTexts, fns: HttpErrFns, hc: Option<HcFns>) -> Function {
    let P3Globals { park, g_plen, g_ppos, f_alloc, f_await, .. } = g;
    let stop = almide_base::env::var("ALMIDE_P3_HTTP_STOP")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let (op, a_ptr, a_len, b_ptr, b_len) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let (sch, rest) = (5u32, 6u32);
    let (auth_ptr, auth_len, path_ptr, path_len) = (7u32, 8u32, 9u32, 10u32);
    let (headers, trl_rx, trl_tx, str_rx, str_tx) = (11u32, 12u32, 13u32, 14u32, 15u32);
    let (request, sentfut, response, cb_rx, cb_tx) = (16u32, 17u32, 18u32, 19u32, 20u32);
    let (body_rx, trlfut, buf, cap, total) = (21u32, 22u32, 23u32, 24u32, 25u32);
    let (n, k) = (26u32, 27u32);
    let s64 = 28u32;
    let (hws, trl_pend, str_pend, snd_done) = (29u32, 30u32, 31u32, 32u32);
    let (m_ptr, m_len, cur, cell_len, frame_end, hdr_ptr, digit, tmp) =
        (33u32, 34u32, 35u32, 36u32, 37u32, 38u32, 39u32, 40u32);
    let (key_ptr, key_len) = (41u32, 42u32);
    let (colon, valid, opts_some, pre, ent) = (43u32, 44u32, 45u32, 46u32, 47u32);
    let (secs, lim) = (48u32, 49u32);
    let rl = RespLocals { list: 50, n: 51, k: 52, entry: 53, hlen: 54, bytes: 55, v: 56, d: 57, s: 58, c: 59 };
    let mut f = Function::new([
        (23, ValType::I32),
        (1, ValType::I64),
        (14, ValType::I32),
        (5, ValType::I32),
        (2, ValType::I64),
        (10, ValType::I32),
        (10, ValType::I32),
        (8, ValType::I32),
        (10, ValType::I32),
        (3, ValType::I32),
        (3, ValType::I64),
        (1, ValType::I32),
        (3, ValType::I32),
        (1, ValType::I64),
    ]);
    let ll = LossyLocals { k: 78, b0: 79, extra: 80, lo: 81, hi: 82, vlen: 83, ok: 84, j: 85, c: 86, chars: 87 };
    let al = AuthLocals { ui_ptr: 60, ui_len: 61, j: 62, b: 63, v: 64, w: 65, dec: 66, dlen: 67, enc: 68, flag: 69 };
    let pl = PortLocals { e: 70, j: 71, ps: 72, v: 73, ok: 74, b: 75, q: 76, qn: 77 };
    let (blk, trl_buf, sret) = (88u32, 89u32, 90u32);
    let (lim_total, lim_idle, now) = (91u32, 92u32, 93u32);
    let plain = 94u32;
    let cut = SendCut { timer: 95, cut: 96, sub: 97, hws, left: 98 };
    let limit = g.limit.zip(g.limit.and_then(|l| l.http));
    let mut i = f.instructions();
    i.i32_const((park + RET + 16) as i32).local_set(trl_buf);
    i.i32_const((park + SENDRET) as i32).local_set(sret);
    i.i32_const(0).local_set(m_len);
    i.local_get(b_ptr).local_set(hdr_ptr);
    i.local_get(b_ptr).local_get(b_len).i32_add().local_set(frame_end);
    i.local_get(op).i32_const(48).i32_ge_s().if_(BlockType::Empty);
    i.local_get(b_ptr).local_set(cur);
    for which in 0..2u32 {
        http_frame_cell(&mut i, cur, cell_len, frame_end, tmp, digit);
        if which == 0 {
            i.local_get(tmp).local_set(m_ptr);
            i.local_get(cur).local_get(tmp).i32_sub().local_set(m_len);
        } else {
            i.local_get(tmp).local_set(b_ptr);
            i.local_get(cur).local_get(tmp).i32_sub().local_set(b_len);
        }
    }
    if let Some(hf) = hc {
        hc_open_frame(&mut i, (g, t, fns, hf), (cur, cell_len, frame_end, tmp, digit), (lim_total, lim_idle, plain));
        hc_open_block(&mut i, g, (a_ptr, a_len, b_ptr, b_len), (blk, trl_buf, sret, tmp));
    }
    i.local_get(cur).local_set(hdr_ptr);
    i.end();

    let url_locals = UrlLocals { sch, rest, colon, valid, b: n, k, low: key_ptr };
    http_url_scheme(&mut i, h, t, fns, f_alloc, url_locals);
    i.local_get(a_ptr).local_get(rest).i32_add().local_set(auth_ptr);
    i.local_get(rest).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(a_len).i32_ge_u().br_if(1);
    i.local_get(a_ptr)
        .local_get(k)
        .i32_add()
        .i32_load8_u(mem8(0))
        .i32_const('/' as i32)
        .i32_eq()
        .br_if(1);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    i.local_get(k).local_get(rest).i32_sub().local_set(auth_len);
    http_strip_userinfo(&mut i, (auth_ptr, auth_len), al);
    http_url_port(&mut i, t, fns, f_alloc, (auth_ptr, auth_len), pl);
    i.local_get(k).local_get(a_len).i32_lt_u().if_(BlockType::Empty);
    i.local_get(a_ptr).local_get(k).i32_add().local_set(path_ptr);
    i.local_get(a_len).local_get(k).i32_sub().local_set(path_len);
    i.else_();
    i.i32_const((park + RET + 24) as i32).i32_const('/' as i32).i32_store8(mem8(0));
    i.i32_const((park + RET + 24) as i32).local_set(path_ptr);
    i.i32_const(1).local_set(path_len);
    i.end();

    http_check_headers(&mut i, t, fns, (hdr_ptr, frame_end), (cur, cell_len, tmp, digit), (key_ptr, key_len), n);

    i.call(I_HTTP_FIELDS_NEW).local_set(headers);
    http_caller_sends_authorization(&mut i, t, op, (hdr_ptr, frame_end), (cur, cell_len, tmp, digit), al);
    http_append_authorization(&mut i, t, (park, f_alloc, headers), al);
    i.local_get(op).i32_const(48).i32_ge_s().if_(BlockType::Empty);
    i.local_get(hdr_ptr).local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    http_frame_cell(&mut i, cur, cell_len, frame_end, tmp, digit);
    i.local_get(tmp).local_set(key_ptr);
    i.local_get(cur).local_get(tmp).i32_sub().local_set(key_len);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    http_frame_cell(&mut i, cur, cell_len, frame_end, tmp, digit);
    i.local_get(key_ptr).local_get(key_len).local_get(tmp).local_get(cur).local_get(tmp).i32_sub();
    i.call(fns.check).i32_const(4).i32_ne().if_(BlockType::Empty);
    i.local_get(headers);
    i.local_get(key_ptr).local_get(key_len);
    i.local_get(tmp);
    i.local_get(cur).local_get(tmp).i32_sub();
    i.i32_const((park + RET) as i32);
    i.call(I_HTTP_FIELDS_APPEND);
    i.i32_const((park + RET) as i32).i32_load8_u(mem8(0)).if_(BlockType::Empty);
    i.local_get(headers).call(I_HTTP_FIELDS_DROP);
    http_err_call(&mut i, fns, Quoted::Name(key_ptr, key_len), t.hdr[2][0], t.hdr[2][1], None, Piece::default());
    i.end();
    i.end();
    i.br(0).end().end();
    i.end();
    req_is_get_or_head(&mut i, op, (m_ptr, m_len), rl.v);
    i.local_get(b_len).i32_const(0).i32_gt_s().local_get(rl.v).i32_eqz().i32_or().if_(BlockType::Empty);
    i.local_get(b_len).local_set(tmp);
    i.i32_const(1).local_set(digit);
    i.local_get(tmp).local_set(cell_len);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cell_len).i32_const(10).i32_lt_u().br_if(1);
    i.local_get(cell_len).i32_const(10).i32_div_u().local_set(cell_len);
    i.local_get(digit).i32_const(1).i32_add().local_set(digit);
    i.br(0).end().end();
    i.local_get(digit).local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).i32_eqz().br_if(1);
    i.local_get(cur).i32_const(1).i32_sub().local_set(cur);
    i.i32_const((park + CLEN_BUF) as i32).local_get(cur).i32_add();
    i.local_get(tmp).i32_const(10).i32_rem_u().i32_const(48).i32_add();
    i.i32_store8(mem8(0));
    i.local_get(tmp).i32_const(10).i32_div_u().local_set(tmp);
    i.br(0).end().end();
    i.local_get(headers);
    i.i32_const((park + MSG_CLEN) as i32).i32_const(E_CLEN.len() as i32);
    i.i32_const((park + CLEN_BUF) as i32).local_get(digit);
    i.i32_const((park + RET) as i32);
    i.call(I_HTTP_FIELDS_APPEND);
    i.end();
    if stop == 11 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }
    i.call(I_HTTP_REQ_FNEW).local_set(s64);
    if stop == 12 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }
    i.local_get(s64).i64_const(32).i64_shr_u().i32_wrap_i64().local_set(trl_tx);
    i.local_get(s64).i32_wrap_i64().local_set(trl_rx);
    i.local_get(trl_buf).i64_const(0).i64_store(mem64(0));
    if stop == 14 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }
    i.i32_const(-1).local_set(hws);
    i.i32_const(0).local_set(trl_pend);
    i.local_get(trl_tx).local_get(trl_buf).call(I_HTTP_REQ_FWRITE).local_set(n);
    i.local_get(n).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.call(I_WS_NEW).local_set(hws);
    i.local_get(trl_tx).local_get(hws).call(I_WS_JOIN);
    i.i32_const(1).local_set(trl_pend);
    i.else_();
    i.local_get(trl_tx).call(I_HTTP_REQ_FDROPW);
    i.end();
    if stop == 13 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }
    if stop == 1 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }

    i.i32_const(-1).local_set(str_tx);
    i.i32_const(0).local_set(str_rx);
    i.local_get(b_len).i32_const(0).i32_gt_s().if_(BlockType::Empty);
    i.call(I_HTTP_REQ_SNEW).local_set(s64);
    i.local_get(s64).i64_const(32).i64_shr_u().i32_wrap_i64().local_set(str_tx);
    i.local_get(s64).i32_wrap_i64().local_set(str_rx);
    i.end();

    i.i32_const(t.key_timeout.at).i32_const(t.key_timeout.len).i64_const(30).call(fns.num).local_set(secs);
    i.local_get(op).i32_const(OP_HC_OPEN).i32_eq().local_get(plain).i32_eqz().i32_and().if_(BlockType::Empty);
    i.i64_const(0).local_set(secs);
    i.end();
    i.i32_const(0).local_set(opts_some);
    i.i32_const(0).local_set(ent);
    i.local_get(secs).i64_const(0).i64_gt_s().if_(BlockType::Empty);
    i.local_get(secs).i64_const(18_000_000_000).i64_gt_s().if_(BlockType::Empty);
    i.i64_const(18_000_000_000).local_set(secs);
    i.end();
    i.call(I_HTTP_OPT_NEW).local_set(ent);
    for setter in [I_HTTP_OPT_CONNECT, I_HTTP_OPT_FIRST, I_HTTP_OPT_BETWEEN] {
        i.local_get(ent).i32_const(1);
        i.local_get(secs).i64_const(1_000_000_000).i64_mul();
        i.i32_const((park + SENDRET) as i32).call(setter);
    }
    i.i32_const(1).local_set(opts_some);
    i.end();

    i.local_get(headers);
    i.local_get(str_tx).i32_const(0).i32_ge_s().if_(BlockType::Result(ValType::I32));
    i.i32_const(1);
    i.else_();
    i.i32_const(0);
    i.end();
    i.local_get(str_rx);
    i.local_get(trl_rx);
    i.local_get(opts_some);
    i.local_get(ent);
    i.i32_const((park + RET) as i32);
    i.call(I_HTTP_REQ_NEW);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).local_set(request);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).local_set(sentfut);
    if stop == 2 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }

    i.local_get(op).i32_const(43).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(h.m_get);
    i.else_();
    i.local_get(op).i32_const(44).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(h.m_post);
    i.else_();
    i.local_get(op).i32_const(45).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(h.m_put);
    i.else_();
    i.local_get(op).i32_const(46).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(h.m_patch);
    i.else_();
    i.local_get(op).i32_const(47).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(h.m_delete);
    i.else_();
    let named: [(&[u8], i32); 9] = [
        (b"GET", h.m_get),
        (b"HEAD", h.m_head),
        (b"POST", h.m_post),
        (b"PUT", h.m_put),
        (b"DELETE", h.m_delete),
        (b"CONNECT", h.m_connect),
        (b"OPTIONS", h.m_options),
        (b"TRACE", h.m_trace),
        (b"PATCH", h.m_patch),
    ];
    for (name, case) in named.iter() {
        i.local_get(m_len).i32_const(name.len() as i32).i32_eq().if_(BlockType::Result(ValType::I32));
        for (kb, ch) in name.iter().enumerate() {
            i.local_get(m_ptr).i32_load8_u(mem8(kb as u64)).i32_const(*ch as i32).i32_eq();
            if kb > 0 {
                i.i32_and();
            }
        }
        i.else_().i32_const(0).end();
        i.if_(BlockType::Result(ValType::I32));
        i.i32_const(*case);
        i.else_();
    }
    i.i32_const(h.m_other);
    for _ in 0..named.len() {
        i.end();
    }
    i.end();
    i.end();
    i.end();
    i.end();
    i.end();
    i.local_set(n);
    i.local_get(request).local_get(n);
    i.local_get(n).i32_const(h.m_other).i32_eq().if_(BlockType::Result(ValType::I32));
    i.local_get(m_ptr);
    i.else_().i32_const(0).end();
    i.local_get(n).i32_const(h.m_other).i32_eq().if_(BlockType::Result(ValType::I32));
    i.local_get(m_len);
    i.else_().i32_const(0).end();
    i.call(I_HTTP_SET_METHOD).local_set(k);
    i.local_get(request)
        .i32_const(1)
        .local_get(sch)
        .i32_const(0)
        .i32_const(0)
        .call(I_HTTP_SET_SCHEME);
    i.local_get(k).i32_or().local_set(k);
    i.local_get(request)
        .i32_const(1)
        .local_get(auth_ptr)
        .local_get(auth_len)
        .call(I_HTTP_SET_AUTH);
    i.local_get(k).i32_or().local_set(k);
    i.local_get(request)
        .i32_const(1)
        .local_get(path_ptr)
        .local_get(path_len)
        .call(I_HTTP_SET_PATH);
    i.local_get(k).i32_or();
    i.if_(BlockType::Empty);
    i.local_get(request).call(I_HTTP_REQ_DROP);
    i.local_get(sentfut).call(I_HTTP_REQ_SENTDROP);
    i.i32_const(t.ec_uri_invalid).local_set(ent);
    http_err_entry(&mut i, fns, (a_ptr, a_len), ent);
    i.end();
    if stop == 3 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }

    i.local_get(str_tx).i32_const(0).i32_ge_s().if_(BlockType::Empty);
    http_body_pump(&mut i);
    i.end();
    if stop == 4 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }
    if stop == 5 {
        fs_err(&mut i, g_ppos, g_plen, park, MSG_HTTP, E_HTTP.len());
    }

    i.local_get(request).local_get(sret).call(I_HTTP_SEND).local_set(n);
    if let Some(hf) = hc {
        i.local_get(op).i32_const(OP_HC_OPEN).i32_eq().if_(BlockType::Empty);
        let ex = HcOpen { trl_tx, trl_pend, str_tx, str_pend, b_ptr, b_len, sentfut, hws, n };
        hc_open_tail(&mut i, (g, hf), ex, (blk, (lim_total, lim_idle, now), plain));
        i.end();
    }
    i.local_get(n).i32_const(15).i32_and().i32_const(2).i32_eq().if_(BlockType::Empty);
    i.i32_const(1).local_set(snd_done);
    i.else_();
    i.local_get(hws).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.call(I_WS_NEW).local_set(hws);
    i.end();
    i.local_get(n).i32_const(4).i32_shr_u().local_tee(cut.sub).local_get(hws).call(I_WS_JOIN);
    i.end();
    if let Some((l, _)) = limit {
        http_limit_open(&mut i, l, cut, n);
    }
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(snd_done);
    i.local_get(trl_pend).i32_eqz().i32_and();
    i.local_get(str_pend).i32_eqz().i32_and();
    i.br_if(1);
    if let Some((_, imp)) = limit {
        http_limit_cut(&mut i, (g, h, imp), cut, snd_done, [(trl_tx, trl_pend), (str_tx, str_pend)], sentfut);
    }
    i.local_get(hws).i32_const((park + RET) as i32).call(I_WS_WAIT).local_set(n);
    i.local_get(n).i32_const(5).i32_eq().if_(BlockType::Empty);
    i.local_get(trl_tx).call(I_HTTP_REQ_FDROPW);
    i.i32_const(0).local_set(trl_pend);
    i.end();
    i.local_get(n).i32_const(3).i32_eq().if_(BlockType::Empty);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).local_set(k);
    i.local_get(b_ptr).local_get(k).i32_const(4).i32_shr_u().i32_add().local_set(b_ptr);
    i.local_get(b_len).local_get(k).i32_const(4).i32_shr_u().i32_sub().local_set(b_len);
    i.local_get(k).i32_const(15).i32_and().i32_const(1).i32_eq().if_(BlockType::Empty);
    i.i32_const(0).local_set(b_len);
    i.end();
    http_body_pump(&mut i);
    i.end();
    i.local_get(n).i32_const(1).i32_eq().if_(BlockType::Empty);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).i32_const(2).i32_eq().if_(BlockType::Empty);
    if limit.is_some() {
        i.i32_const((park + RET) as i32).i32_load(mem(0)).local_get(cut.timer).i32_eq().if_(BlockType::Empty);
        i.local_get(cut.timer).i32_const(0).call(I_WS_JOIN);
        i.local_get(cut.timer).call(I_SUBTASK_DROP);
        i.i32_const(-1).local_set(cut.timer);
        i.i32_const(1).local_set(cut.cut);
        i.br(3);
        i.end();
    }
    i.i32_const((park + RET) as i32).i32_load(mem(0)).call(I_SUBTASK_DROP);
    i.i32_const(1).local_set(snd_done);
    i.end();
    i.end();
    i.br(0).end().end();
    if limit.is_some() {
        http_limit_close(&mut i, cut);
    }
    i.local_get(hws).i32_const(0).i32_ge_s().if_(BlockType::Empty);
    i.local_get(hws).call(I_WS_DROP);
    i.i32_const(-1).local_set(hws);
    i.end();
    i.i32_const((park + SENDRET) as i32).i32_load8_u(mem8(0));
    i.if_(BlockType::Empty);
    i.local_get(sentfut).call(I_HTTP_REQ_SENTDROP);
    http_send_err(&mut i, park, h, t, fns, ent);
    i.end();
    i.i32_const((park + SENDRET) as i32).i32_load(mem(h.send_payload)).local_set(response);
    i.local_get(op).i32_const(49).i32_eq().local_get(op).i32_const(65).i32_eq().i32_or().if_(BlockType::Empty);
    i.local_get(response).call(I_HTTP_STATUS).i32_const(0xFFFF).i32_and().local_set(tmp);
    i.end();
    i.local_get(op).i32_const(65).i32_eq().if_(BlockType::Empty);
    resp_headers_copy(&mut i, response, (park + RET) as i32, rl);
    i.end();

    i.call(I_HTTP_CB_FNEW).local_set(s64);
    i.local_get(s64).i64_const(32).i64_shr_u().i32_wrap_i64().local_set(cb_tx);
    i.local_get(s64).i32_wrap_i64().local_set(cb_rx);
    i.local_get(response).local_get(cb_rx).i32_const((park + RET) as i32).call(I_HTTP_CONSUME);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).local_set(body_rx);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).local_set(trlfut);
    i.i32_const(0).i32_const(0).i32_const(8).i32_const(65536).call(f_alloc).local_set(buf);
    i.i32_const(65536).local_set(cap);
    i.i32_const(0).local_set(total);
    i.local_get(op).i32_const(65).i32_eq().if_(BlockType::Empty);
    resp_write_prefix(&mut i, (f_alloc, fns.check), tmp, (buf, cap, total), rl, ll);
    i.end();
    i.local_get(op).i32_const(49).i32_eq().if_(BlockType::Empty);
    i.i32_const(1).local_set(digit);
    i.local_get(tmp).local_set(cell_len);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cell_len).i32_const(10).i32_lt_u().br_if(1);
    i.local_get(cell_len).i32_const(10).i32_div_u().local_set(cell_len);
    i.local_get(digit).i32_const(1).i32_add().local_set(digit);
    i.br(0).end().end();
    i.local_get(digit).local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).i32_eqz().br_if(1);
    i.local_get(cur).i32_const(1).i32_sub().local_set(cur);
    i.local_get(buf).local_get(cur).i32_add();
    i.local_get(tmp).i32_const(10).i32_rem_u().i32_const(48).i32_add();
    i.i32_store8(mem8(0));
    i.local_get(tmp).i32_const(10).i32_div_u().local_set(tmp);
    i.br(0).end().end();
    i.local_get(buf).local_get(digit).i32_add().i32_const(10).i32_store8(mem8(0));
    i.local_get(digit).i32_const(1).i32_add().local_set(total);
    i.end();
    i.local_get(total).local_set(pre);
    i.i32_const(t.key_max.at).i32_const(t.key_max.len).i64_const(1 << 30).call(fns.num).local_set(lim);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(total).local_get(cap).i32_ge_u();
    i.if_(BlockType::Empty);
    i.local_get(buf).local_get(cap).i32_const(8);
    i.local_get(cap).i32_const(1).i32_shl();
    i.call(f_alloc).local_set(buf);
    i.local_get(cap).i32_const(1).i32_shl().local_set(cap);
    i.end();
    i.local_get(body_rx);
    i.local_get(body_rx);
    i.local_get(buf).local_get(total).i32_add();
    i.local_get(cap).local_get(total).i32_sub();
    i.call(I_HTTP_BODY_READ);
    i.call(g.limit.map_or(f_await, |l| l.f_await)).local_set(n);
    if let Some((_, imp)) = limit {
        i.local_get(n).i32_const(-1).i32_eq().if_(BlockType::Empty);
        i.local_get(body_rx).call(imp.body_cancel).drop();
        http_body_retire(&mut i, park, (body_rx, trlfut, cb_tx), f_await);
        i.local_get(sentfut).call(I_HTTP_REQ_SENTDROP);
        fs_err(&mut i, g_ppos, g_plen, park, MSG, UNSUPPORTED_MSG.len());
        i.end();
    }
    i.local_get(total).local_get(n).i32_const(4).i32_shr_u().i32_add().local_set(total);
    i.local_get(lim).i64_const(0).i64_gt_s();
    i.local_get(total).local_get(pre).i32_sub().i64_extend_i32_u().local_get(lim).i64_gt_s();
    i.i32_and().if_(BlockType::Empty);
    http_body_retire(&mut i, park, (body_rx, trlfut, cb_tx), f_await);
    i.local_get(sentfut).call(I_HTTP_REQ_SENTDROP);
    http_decimal_i64(&mut i, (park + CLEN_BUF) as i32, lim, secs, key_len, cur);
    i.i32_const((park + CLEN_BUF) as i32).local_set(key_ptr);
    let [tl0, tl1, tl2] = t.too_large;
    http_err_call(&mut i, fns, Quoted::Url(a_ptr, a_len), tl0, tl1, Some((key_ptr, key_len)), tl2);
    i.end();
    i.local_get(n).i32_const(15).i32_and().br_if(1);
    i.br(0).end().end();
    http_body_retire(&mut i, park, (body_rx, trlfut, cb_tx), f_await);
    i.local_get(sentfut).call(I_HTTP_REQ_SENTDROP);

    i.local_get(buf).global_set(g_ppos);
    i.local_get(total).global_set(g_plen);
    i.local_get(total).i64_extend_i32_u().return_();
    i.unreachable();
    i.end();
    f
}
