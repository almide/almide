const HTTP_TEXT: u64 = 4 * 65536;

#[derive(Clone, Copy, Default)]
struct Piece {
    at: i32,
    len: i32,
}

const EC_ENTRY: i32 = 32;

struct HttpErrTexts {
    blob: Vec<u8>,
    base: u64,
    url_head: Piece,
    url_no_scheme: Piece,
    url_slashes: [Piece; 2],
    url_scheme: [Piece; 2],
    url_port: [Piece; 2],
    hdr: [[Piece; 2]; 3],
    too_large: [Piece; 3],
    key_timeout: Piece,
    key_max: Piece,
    tchar: i32,
    forbidden: i32,
    ec_table: i32,
    ec_uri_invalid: i32,
    auth_name: Piece,
    auth_lower: Piece,
    basic: Piece,
    b64: i32,
    hc: HcTexts,
}

impl HttpErrTexts {
    fn new(park: u64, h: &HttpAbi) -> Self {
        use almide_rt_core::http_client_core as hc;
        let base = park + HTTP_TEXT;
        let mut blob: Vec<u8> = Vec::new();
        let mut put = |bytes: &[u8]| -> Piece {
            let at = (base + blob.len() as u64) as i32;
            blob.extend_from_slice(bytes);
            Piece { at, len: bytes.len() as i32 }
        };
        let url_head = put(hc::HTTP_ERR_URL_HEAD.as_bytes());
        let url_no_scheme = put(format!(": {}", hc::HTTP_ERR_URL_NO_SCHEME).as_bytes());
        let [sh, st] = hc::HTTP_ERR_URL_SLASHES;
        let url_slashes = [put(format!(": {sh}").as_bytes()), put(st.as_bytes())];
        let [ch, ct] = hc::HTTP_ERR_URL_SCHEME;
        let url_scheme = [put(format!(": {ch}").as_bytes()), put(ct.as_bytes())];
        let [ph, pt] = hc::HTTP_ERR_URL_PORT;
        let url_port = [put(format!(": {ph}").as_bytes()), put(pt.as_bytes())];
        let hdr = [hc::HTTP_ERR_HEADER_NAME, hc::HTTP_ERR_HEADER_VALUE, hc::HTTP_ERR_HEADER_FORBIDDEN]
            .map(|(head, tail)| [put(head.as_bytes()), put(tail.as_bytes())]);
        let too_large = hc::HTTP_ERR_TOO_LARGE.map(|t| put(t.as_bytes()));
        let key_timeout = put(b"ALMIDE_HTTP_TIMEOUT_SECS");
        let key_max = put(b"ALMIDE_HTTP_MAX_RESPONSE_BYTES");
        let tchar_bytes: Vec<u8> =
            (0u8..128).map(|b| u8::from(b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))).collect();
        let tchar = put(&tchar_bytes).at;
        let names: Vec<Piece> = hc::HTTP_FORBIDDEN_HEADERS.iter().chain(hc::HTTP_FRAMING_HEADERS.iter()).map(|n| put(n.as_bytes())).collect();
        let classes = [
            hc::HttpErrorClass::Dns,
            hc::HttpErrorClass::Connect,
            hc::HttpErrorClass::Timeout,
            hc::HttpErrorClass::Tls,
            hc::HttpErrorClass::Protocol,
        ]
        .map(|c| {
            let (head, tail) = hc::http_error_parts(c);
            (c, put(head.as_bytes()), put(tail.as_bytes()))
        });
        let [uh, um, ut] = hc::HTTP_ERR_UNCLASSIFIED.map(|t| put(t.as_bytes()));
        let mut entries: Vec<[Piece; 4]> = Vec::new();
        for name in &h.ec_names {
            let entry = match http_ec_class(name) {
                Some(class) => {
                    let (_, head, tail) = classes.iter().find(|(c, _, _)| *c == class).expect("every class laid out");
                    [*head, *tail, Piece::default(), Piece::default()]
                }
                None => [uh, um, put(name.as_bytes()), ut],
            };
            entries.push(entry);
        }
        let mut table: Vec<u8> = Vec::new();
        for p in names.iter() {
            table.extend_from_slice(&p.at.to_le_bytes());
            table.extend_from_slice(&p.len.to_le_bytes());
        }
        let forbidden = put(&table).at;
        let mut table: Vec<u8> = Vec::new();
        for e in &entries {
            for p in e {
                table.extend_from_slice(&p.at.to_le_bytes());
                table.extend_from_slice(&p.len.to_le_bytes());
            }
        }
        let ec_table = put(&table).at;
        let auth_name = put(hc::HTTP_AUTHORIZATION.as_bytes());
        let auth_lower = put(hc::HTTP_AUTHORIZATION.to_ascii_lowercase().as_bytes());
        let basic = put(hc::HTTP_BASIC_SCHEME.as_bytes());
        let b64 = put(hc::HTTP_BASE64_ALPHABET).at;
        let call = HcTexts::cut(&mut put);
        let uri = h.ec_names.iter().position(|n| n == "HTTP-request-URI-invalid").expect("wasi:http names the case");
        assert!(blob.len() as u64 <= PARK_SPAN - HTTP_TEXT, "the http texts overrun the park span");
        HttpErrTexts {
            blob,
            base,
            url_head,
            url_no_scheme,
            url_slashes,
            url_scheme,
            url_port,
            hdr,
            too_large,
            key_timeout,
            key_max,
            tchar,
            forbidden,
            ec_table,
            ec_uri_invalid: ec_table + uri as i32 * EC_ENTRY,
            auth_name,
            auth_lower,
            basic,
            b64,
            hc: call,
        }
    }
}

fn http_ec_class(name: &str) -> Option<almide_rt_core::http_client_core::HttpErrorClass> {
    use almide_rt_core::http_client_core::HttpErrorClass as C;
    Some(match name {
        "DNS-timeout" | "DNS-error" | "destination-not-found" => C::Dns,
        "destination-unavailable" | "destination-IP-prohibited" | "destination-IP-unroutable" | "connection-refused"
        | "connection-limit-reached" => C::Connect,
        "connection-timeout" | "connection-read-timeout" | "connection-write-timeout" | "HTTP-response-timeout" => {
            C::Timeout
        }
        "TLS-protocol-error" | "TLS-certificate-error" | "TLS-alert-received" => C::Tls,
        "connection-terminated"
        | "HTTP-response-incomplete"
        | "HTTP-response-header-section-size"
        | "HTTP-response-header-size"
        | "HTTP-response-body-size"
        | "HTTP-response-trailer-section-size"
        | "HTTP-response-trailer-size"
        | "HTTP-response-transfer-coding"
        | "HTTP-response-content-coding"
        | "HTTP-upgrade-failed"
        | "HTTP-protocol-error" => C::Protocol,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct HttpErrFns {
    quote: u32,
    err: u32,
    check: u32,
    num: u32,
}

fn shim_http_quote() -> Function {
    let (src, len, dst, url) = (0u32, 1u32, 2u32, 3u32);
    let (k, b) = (4u32, 5u32);
    let (from, to, start) = (7u32, 8u32, 9u32);
    let (cp, m, sh) = (10u32, 11u32, 12u32);
    let mut f = Function::new([(9, ValType::I32)]);
    let mut i = f.instructions();
    let put = |i: &mut wasm_encoder::InstructionSink<'_>, byte: i32| {
        i.local_get(dst).i32_const(byte).i32_store8(mem8(0));
        i.local_get(dst).i32_const(1).i32_add().local_set(dst);
    };
    i.i32_const(-1).local_set(from);
    i.local_get(url).if_(BlockType::Empty);
    http_password_span(&mut i, (src, len), (k, b, start, to, from));
    i.end();
    put(&mut i, '"' as i32);
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(len).i32_ge_u().br_if(1);
    i.local_get(k).local_get(from).i32_eq().if_(BlockType::Empty);
    for c in almide_rt_core::http_client_core::HTTP_URL_PASSWORD_MASK.bytes() {
        put(&mut i, c as i32);
    }
    i.local_get(to).local_set(k);
    i.i32_const(-1).local_set(from);
    i.br(1);
    i.end();
    i.local_get(src).local_get(k).i32_add().i32_load8_u(mem8(0)).local_set(b);
    i.block(BlockType::Empty);
    for (byte, esc) in [(b'"', b'"'), (b'\\', b'\\'), (b'\t', b't'), (b'\r', b'r'), (b'\n', b'n'), (0u8, b'0')] {
        i.local_get(b).i32_const(byte as i32).i32_eq().if_(BlockType::Empty);
        put(&mut i, '\\' as i32);
        put(&mut i, esc as i32);
        i.br(1);
        i.end();
    }
    i.local_get(b).i32_const(0x20).i32_lt_u();
    i.local_get(b).i32_const(0x7f).i32_eq();
    i.i32_or().if_(BlockType::Empty);
    for c in b"\\u{" {
        put(&mut i, *c as i32);
    }
    i.local_get(b).i32_const(16).i32_ge_u().if_(BlockType::Empty);
    http_hex_digit(&mut i, b, 4, dst);
    i.end();
    http_hex_digit(&mut i, b, 0, dst);
    put(&mut i, '}' as i32);
    i.br(1);
    i.end();
    let addr = |i: &mut wasm_encoder::InstructionSink<'_>| {
        i.local_get(src).local_get(k).i32_add();
    };
    almide_wasm::emit_errtext_multibyte(&mut i, &addr, (k, len, b, dst), (cp, m, sh), 1);
    i.local_get(dst).local_get(b).i32_store8(mem8(0));
    i.local_get(dst).i32_const(1).i32_add().local_set(dst);
    i.end();
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    put(&mut i, '"' as i32);
    i.local_get(dst);
    i.end();
    f
}

fn http_scan_delims(i: &mut wasm_encoder::InstructionSink<'_>, (src, len): (u32, u32), (k, b, from): (u32, u32, u32)) {
    i.local_get(from).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(len).i32_ge_u().br_if(1);
    i.local_get(src).local_get(k).i32_add().i32_load8_u(mem8(0)).local_set(b);
    i.local_get(b).i32_const('/' as i32).i32_eq();
    i.local_get(b).i32_const('?' as i32).i32_eq().i32_or();
    i.local_get(b).i32_const('#' as i32).i32_eq().i32_or();
    i.br_if(1);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
}

fn http_password_span(i: &mut wasm_encoder::InstructionSink<'_>, (src, len): (u32, u32), (k, b, start, to, from): (u32, u32, u32, u32, u32)) {
    let byte = |i: &mut wasm_encoder::InstructionSink<'_>, at: u32| {
        i.local_get(src).local_get(at).i32_add().i32_load8_u(mem8(0));
    };
    i.block(BlockType::Empty);
    i.i32_const(0).local_set(start);
    http_scan_delims(i, (src, len), (k, b, start));
    i.local_get(k).i32_const(1).i32_add().local_get(len).i32_lt_u().if_(BlockType::Empty);
    byte(i, k);
    i.i32_const('/' as i32).i32_eq();
    i.local_get(src).local_get(k).i32_add().i32_load8_u(mem8(1)).i32_const('/' as i32).i32_eq();
    i.i32_and().if_(BlockType::Empty);
    i.local_get(k).i32_const(2).i32_add().local_set(start);
    i.end();
    i.end();
    http_scan_delims(i, (src, len), (k, b, start));
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(start).i32_le_u().br_if(2);
    i.local_get(k).i32_const(1).i32_sub().local_set(k);
    byte(i, k);
    i.i32_const('@' as i32).i32_eq().br_if(1);
    i.br(0).end().end();
    i.local_get(k).local_set(to);
    i.local_get(start).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(to).i32_ge_u().br_if(2);
    byte(i, k);
    i.i32_const(':' as i32).i32_eq().br_if(1);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    i.local_get(k).i32_const(1).i32_add().local_set(from);
    i.end();
}

fn http_hex_digit(i: &mut wasm_encoder::InstructionSink<'_>, b: u32, shift: i32, dst: u32) {
    i.local_get(dst);
    i.local_get(b).i32_const(shift).i32_shr_u().i32_const(15).i32_and();
    i.local_tee(b + 1);
    i.i32_const(48).i32_add();
    i.local_get(b + 1).i32_const(87).i32_add();
    i.local_get(b + 1).i32_const(10).i32_lt_u();
    i.select();
    i.i32_store8(mem8(0));
    i.local_get(dst).i32_const(1).i32_add().local_set(dst);
}

fn shim_http_err(g: P3Globals, quote: u32) -> Function {
    let P3Globals { g_plen, g_ppos, f_alloc, .. } = g;
    let (p1, p1n, q, qn, p2, p2n, r, rn, p3, p3n, url) = (0u32, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
    let (buf, dst) = (11u32, 12u32);
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.i32_const(0).i32_const(0).i32_const(1);
    i.local_get(p1n).local_get(p2n).i32_add().local_get(rn).i32_add().local_get(p3n).i32_add();
    i.local_get(qn).i32_const(0).i32_ge_s().if_(BlockType::Result(ValType::I32));
    i.local_get(qn).i32_const(6).i32_mul().i32_const(2).i32_add();
    i.else_().i32_const(0).end();
    i.i32_add();
    i.call(f_alloc).local_tee(buf).local_set(dst);
    let copy = |i: &mut wasm_encoder::InstructionSink<'_>, p: u32, n: u32| {
        i.local_get(dst).local_get(p).local_get(n).memory_copy(0, 0);
        i.local_get(dst).local_get(n).i32_add().local_set(dst);
    };
    copy(&mut i, p1, p1n);
    i.local_get(qn).i32_const(0).i32_ge_s().if_(BlockType::Empty);
    i.local_get(q).local_get(qn).local_get(dst).local_get(url).call(quote).local_set(dst);
    i.end();
    copy(&mut i, p2, p2n);
    copy(&mut i, r, rn);
    copy(&mut i, p3, p3n);
    i.local_get(buf).global_set(g_ppos);
    i.local_get(dst).local_get(buf).i32_sub().global_set(g_plen);
    i.i64_const(1).i64_const(32).i64_shl();
    i.global_get(g_plen).i64_extend_i32_u().i64_or();
    i.end();
    f
}

#[derive(Clone, Copy)]
struct PortLocals {
    e: u32,
    j: u32,
    ps: u32,
    v: u32,
    ok: u32,
    b: u32,
    q: u32,
    qn: u32,
}

fn http_url_port(
    i: &mut wasm_encoder::InstructionSink<'_>,
    t: &HttpErrTexts,
    fns: HttpErrFns,
    f_alloc: u32,
    (auth_ptr, auth_len): (u32, u32),
    l: PortLocals,
) {
    let (a_ptr, a_len) = (1u32, 2u32);
    let PortLocals { e, j, ps, v, ok, b, q, qn } = l;
    let byte = |i: &mut wasm_encoder::InstructionSink<'_>, at: u32| {
        i.local_get(auth_ptr).local_get(at).i32_add().i32_load8_u(mem8(0));
    };
    i.i32_const(0).local_set(e);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(e).local_get(auth_len).i32_ge_u().br_if(1);
    byte(i, e);
    i.local_set(b);
    i.local_get(b).i32_const('?' as i32).i32_eq();
    i.local_get(b).i32_const('#' as i32).i32_eq().i32_or().br_if(1);
    i.local_get(e).i32_const(1).i32_add().local_set(e);
    i.br(0).end().end();
    i.i32_const(-1).local_set(ps);
    i.local_get(e).i32_const(0).i32_gt_u().if_(BlockType::Empty);
    i.local_get(auth_ptr).i32_load8_u(mem8(0)).i32_const('[' as i32).i32_eq().if_(BlockType::Empty);
    i.i32_const(1).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(e).i32_ge_u().br_if(1);
    byte(i, j);
    i.i32_const(']' as i32).i32_eq().br_if(1);
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(j).i32_const(1).i32_add().local_get(e).i32_lt_u().if_(BlockType::Empty);
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    byte(i, j);
    i.i32_const(':' as i32).i32_eq().if_(BlockType::Empty);
    i.local_get(j).i32_const(1).i32_add().local_set(ps);
    i.end();
    i.end();
    i.else_();
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(e).i32_ge_u().br_if(1);
    byte(i, j);
    i.i32_const(':' as i32).i32_eq().br_if(1);
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(j).i32_const(0).i32_gt_u();
    i.local_get(j).local_get(e).i32_lt_u().i32_and().if_(BlockType::Empty);
    i.local_get(j).i32_const(1).i32_add().local_set(ps);
    i.local_get(ps).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(e).i32_ge_u().br_if(1);
    byte(i, j);
    i.i32_const(':' as i32).i32_eq().if_(BlockType::Empty);
    i.i32_const(-1).local_set(ps);
    i.br(2);
    i.end();
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.end();
    i.end();
    i.end();
    i.local_get(ps).i32_const(0).i32_ge_s();
    i.local_get(ps).local_get(e).i32_lt_u().i32_and().if_(BlockType::Empty);
    i.i32_const(0).local_set(v);
    i.i32_const(1).local_set(ok);
    i.local_get(ps).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(e).i32_ge_u().br_if(1);
    byte(i, j);
    i.i32_const('0' as i32).i32_sub().local_tee(b).i32_const(10).i32_ge_u().if_(BlockType::Empty);
    i.i32_const(0).local_set(ok);
    i.br(2);
    i.end();
    i.local_get(v).i32_const(10).i32_mul().local_get(b).i32_add().local_tee(v);
    i.i32_const(65535).i32_gt_u().if_(BlockType::Empty);
    i.i32_const(65536).local_set(v);
    i.end();
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(ok).i32_eqz();
    i.local_get(v).i32_eqz().i32_or();
    i.local_get(v).i32_const(65535).i32_gt_u().i32_or().if_(BlockType::Empty);
    i.i32_const(0).i32_const(0).i32_const(1);
    i.local_get(e).local_get(ps).i32_sub().i32_const(6).i32_mul().i32_const(2).i32_add();
    i.call(f_alloc).local_set(q);
    i.local_get(auth_ptr).local_get(ps).i32_add();
    i.local_get(e).local_get(ps).i32_sub();
    i.local_get(q).i32_const(0).call(fns.quote);
    i.local_get(q).i32_sub().local_set(qn);
    http_err_call(i, fns, Quoted::Url(a_ptr, a_len), t.url_head, t.url_port[0], Some((q, qn)), t.url_port[1]);
    i.end();
    i.end();
}

fn shim_http_hdr_check(t: &HttpErrTexts) -> Function {
    let (np, nn, vp, vn) = (0u32, 1u32, 2u32, 3u32);
    let (k, b, j, fp, fln) = (4u32, 5u32, 6u32, 7u32, 8u32);
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(nn).i32_eqz().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(nn).i32_ge_u().br_if(1);
    i.local_get(np).local_get(k).i32_add().i32_load8_u(mem8(0)).local_set(b);
    i.local_get(b).i32_const(128).i32_ge_u();
    i.local_get(b).i32_const(127).i32_and().i32_const(t.tchar).i32_add().i32_load8_u(mem8(0)).i32_eqz();
    i.i32_or().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(vn).i32_ge_u().br_if(1);
    i.local_get(vp).local_get(k).i32_add().i32_load8_u(mem8(0)).local_set(b);
    i.local_get(b).i32_const(0x20).i32_lt_u().local_get(b).i32_const(9).i32_ne().i32_and();
    i.local_get(b).i32_const(0x7f).i32_eq().i32_or().if_(BlockType::Empty);
    i.i32_const(2).return_();
    i.end();
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    use almide_rt_core::http_client_core as hc;
    let managed = hc::HTTP_FORBIDDEN_HEADERS.len() as i32;
    let named = managed + hc::HTTP_FRAMING_HEADERS.len() as i32;
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).i32_const(named).i32_ge_u().br_if(1);
    i.local_get(j).i32_const(8).i32_mul().i32_const(t.forbidden).i32_add().local_tee(fp).i32_load(mem(4)).local_set(fln);
    i.local_get(fp).i32_load(mem(0)).local_set(fp);
    i.local_get(fln).local_get(nn).i32_eq().if_(BlockType::Empty);
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(nn).i32_ge_u().if_(BlockType::Empty);
    i.i32_const(3).i32_const(4).local_get(j).i32_const(managed).i32_lt_u().select().return_();
    i.end();
    i.local_get(np).local_get(k).i32_add().i32_load8_u(mem8(0)).i32_const(0x20).i32_or();
    i.local_get(fp).local_get(k).i32_add().i32_load8_u(mem8(0));
    i.i32_ne().br_if(1);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    i.end();
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.i32_const(0);
    i.end();
    f
}

fn shim_http_env_num(g: P3Globals, f_env: u32) -> Function {
    let P3Globals { g_plen, g_ppos, .. } = g;
    let (key, key_len, default) = (0u32, 1u32, 2u32);
    let (p, start, end, b) = (3u32, 4u32, 5u32, 6u32);
    let acc = 7u32;
    let mut f = Function::new([(4, ValType::I32), (1, ValType::I64)]);
    let mut i = f.instructions();
    i.i32_const(26).local_get(key).local_get(key_len).i32_const(0).i32_const(0).call(f_env);
    i.i64_const(32).i64_shr_u().i64_const(0).i64_ne().if_(BlockType::Empty);
    i.local_get(default).return_();
    i.end();
    i.global_get(g_ppos).local_set(p);
    i.i32_const(0).local_set(start);
    i.global_get(g_plen).local_set(end);
    let is_ws = |i: &mut wasm_encoder::InstructionSink<'_>| {
        i.local_get(b).i32_const(9).i32_sub().i32_const(5).i32_lt_u();
        i.local_get(b).i32_const(32).i32_eq().i32_or();
    };
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(start).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(start).i32_add().i32_load8_u(mem8(0)).local_set(b);
    is_ws(&mut i);
    i.i32_eqz().br_if(1);
    i.local_get(start).i32_const(1).i32_add().local_set(start);
    i.br(0).end().end();
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(end).local_get(start).i32_le_u().br_if(1);
    i.local_get(p).local_get(end).i32_add().i32_const(1).i32_sub().i32_load8_u(mem8(0)).local_set(b);
    is_ws(&mut i);
    i.i32_eqz().br_if(1);
    i.local_get(end).i32_const(1).i32_sub().local_set(end);
    i.br(0).end().end();
    i.local_get(start).local_get(end).i32_lt_u();
    i.local_get(p).local_get(start).i32_add().i32_load8_u(mem8(0)).i32_const('+' as i32).i32_eq();
    i.i32_and().if_(BlockType::Empty);
    i.local_get(start).i32_const(1).i32_add().local_set(start);
    i.end();
    i.local_get(start).local_get(end).i32_ge_u().if_(BlockType::Empty);
    i.local_get(default).return_();
    i.end();
    i.i64_const(0).local_set(acc);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(start).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(start).i32_add().i32_load8_u(mem8(0)).i32_const('0' as i32).i32_sub().local_tee(b);
    i.i32_const(10).i32_ge_u();
    i.local_get(acc).i64_const((i64::MAX - 9) / 10).i64_gt_s();
    i.i32_or().if_(BlockType::Empty);
    i.local_get(default).return_();
    i.end();
    i.local_get(acc).i64_const(10).i64_mul().local_get(b).i64_extend_i32_u().i64_add().local_set(acc);
    i.local_get(start).i32_const(1).i32_add().local_set(start);
    i.br(0).end().end();
    i.local_get(acc);
    i.end();
    f
}

#[derive(Clone, Copy)]
enum Quoted {
    Url(u32, u32),
    Name(u32, u32),
}

impl Quoted {
    fn push(self, i: &mut wasm_encoder::InstructionSink<'_>) {
        let (Quoted::Url(p, n) | Quoted::Name(p, n)) = self;
        i.local_get(p).local_get(n);
    }
    fn push_flag(self, i: &mut wasm_encoder::InstructionSink<'_>) {
        i.i32_const(i32::from(matches!(self, Quoted::Url(..))));
    }
}

fn http_err_call(
    i: &mut wasm_encoder::InstructionSink<'_>,
    fns: HttpErrFns,
    quoted: Quoted,
    p1: Piece,
    p2: Piece,
    raw: Option<(u32, u32)>,
    p3: Piece,
) {
    i.i32_const(p1.at).i32_const(p1.len);
    quoted.push(i);
    i.i32_const(p2.at).i32_const(p2.len);
    match raw {
        Some((rp, rn)) => {
            i.local_get(rp).local_get(rn);
        }
        None => {
            i.i32_const(0).i32_const(0);
        }
    }
    i.i32_const(p3.at).i32_const(p3.len);
    quoted.push_flag(i);
    i.call(fns.err).return_();
}

fn http_err_entry(i: &mut wasm_encoder::InstructionSink<'_>, fns: HttpErrFns, url: (u32, u32), entry: u32) {
    i.local_get(entry).i32_load(mem(0)).local_get(entry).i32_load(mem(4));
    i.local_get(url.0).local_get(url.1);
    for off in [8u64, 12, 16, 20, 24, 28] {
        i.local_get(entry).i32_load(mem(off));
    }
    i.i32_const(1);
    i.call(fns.err).return_();
}

#[derive(Clone, Copy)]
struct UrlLocals {
    sch: u32,
    rest: u32,
    colon: u32,
    valid: u32,
    b: u32,
    k: u32,
    low: u32,
}

fn http_url_scheme(
    i: &mut wasm_encoder::InstructionSink<'_>,
    h: &HttpAbi,
    t: &HttpErrTexts,
    fns: HttpErrFns,
    f_alloc: u32,
    l: UrlLocals,
) {
    let (a_ptr, a_len) = (1u32, 2u32);
    let UrlLocals { sch, rest, colon, valid, b, k, low } = l;
    let byte = |i: &mut wasm_encoder::InstructionSink<'_>, at: u32| {
        i.local_get(a_ptr).local_get(at).i32_add().i32_load8_u(mem8(0));
    };
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(a_len).i32_ge_u().br_if(1);
    byte(i, k);
    i.i32_const(':' as i32).i32_eq().br_if(1);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    i.local_get(k).local_set(colon);
    i.local_get(colon).i32_const(0).i32_gt_u();
    i.local_get(a_ptr).i32_load8_u(mem8(0)).i32_const(0x20).i32_or().i32_const('a' as i32).i32_sub();
    i.i32_const(26).i32_lt_u().i32_and().local_set(valid);
    i.i32_const(1).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(colon).i32_ge_u().br_if(1);
    byte(i, k);
    i.local_set(b);
    i.local_get(b).i32_const('0' as i32).i32_sub().i32_const(10).i32_lt_u();
    i.local_get(b).i32_const(0x20).i32_or().i32_const('a' as i32).i32_sub().i32_const(26).i32_lt_u();
    i.i32_or();
    for c in b"+-." {
        i.local_get(b).i32_const(*c as i32).i32_eq().i32_or();
    }
    i.i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).local_set(valid);
    i.end();
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    i.local_get(colon).i32_const(3).i32_add().local_get(a_len).i32_le_u().if_(BlockType::Result(ValType::I32));
    i.local_get(a_ptr).local_get(colon).i32_add().i32_load8_u(mem8(1)).i32_const('/' as i32).i32_eq();
    i.local_get(a_ptr).local_get(colon).i32_add().i32_load8_u(mem8(2)).i32_const('/' as i32).i32_eq();
    i.i32_and();
    i.else_().i32_const(0).end();
    i.local_get(valid).i32_and().local_set(valid);
    i.i32_const(0).local_set(b);
    for (word, tag) in [(&b"http"[..], 1), (&b"https"[..], 2)] {
        i.local_get(colon).i32_const(word.len() as i32).i32_eq();
        i.local_get(colon).local_get(a_len).i32_lt_u().i32_and();
        for (j, c) in word.iter().enumerate() {
            i.local_get(a_ptr).i32_load8_u(mem8(j as u64)).i32_const(0x20).i32_or();
            i.i32_const(*c as i32).i32_eq().i32_and();
        }
        i.if_(BlockType::Empty);
        i.i32_const(tag).local_set(b);
        i.end();
    }
    i.local_get(valid).if_(BlockType::Empty);
    i.local_get(b).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).i32_const(0).i32_const(1).local_get(colon).call(f_alloc).local_set(low);
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(colon).i32_ge_u().br_if(1);
    i.local_get(low).local_get(k).i32_add();
    byte(i, k);
    i.local_set(b);
    i.local_get(b).i32_const(32).i32_add();
    i.local_get(b);
    i.local_get(b).i32_const('A' as i32).i32_sub().i32_const(26).i32_lt_u();
    i.select().i32_store8(mem8(0));
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0).end().end();
    http_err_call(i, fns, Quoted::Url(a_ptr, a_len), t.url_head, t.url_scheme[0], Some((low, colon)), t.url_scheme[1]);
    i.end();
    i.local_get(b).i32_const(2).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(h.sch_https);
    i.else_().i32_const(h.sch_http).end();
    i.local_set(sch);
    i.local_get(colon).i32_const(3).i32_add().local_set(rest);
    i.else_();
    i.local_get(b).if_(BlockType::Empty);
    http_err_call(i, fns, Quoted::Url(a_ptr, a_len), t.url_head, t.url_slashes[0], Some((a_ptr, colon)), t.url_slashes[1]);
    i.end();
    http_err_call(i, fns, Quoted::Url(a_ptr, a_len), t.url_head, t.url_no_scheme, None, Piece::default());
    i.end();
}

#[allow(clippy::too_many_arguments)]
fn http_check_headers(
    i: &mut wasm_encoder::InstructionSink<'_>,
    t: &HttpErrTexts,
    fns: HttpErrFns,
    (hdr_ptr, frame_end): (u32, u32),
    (cur, cell_len, tmp, digit): (u32, u32, u32, u32),
    (key_ptr, key_len): (u32, u32),
    n: u32,
) {
    i.local_get(0).i32_const(48).i32_ge_s().if_(BlockType::Empty);
    i.local_get(hdr_ptr).local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    http_frame_cell(i, cur, cell_len, frame_end, tmp, digit);
    i.local_get(tmp).local_set(key_ptr);
    i.local_get(cur).local_get(tmp).i32_sub().local_set(key_len);
    i.local_get(cur).local_get(frame_end).i32_ge_u().br_if(1);
    http_frame_cell(i, cur, cell_len, frame_end, tmp, digit);
    i.local_get(key_ptr).local_get(key_len).local_get(tmp).local_get(cur).local_get(tmp).i32_sub();
    i.call(fns.check).local_set(n);
    for (code, [head, tail]) in t.hdr.iter().enumerate() {
        i.local_get(n).i32_const(code as i32 + 1).i32_eq().if_(BlockType::Empty);
        http_err_call(i, fns, Quoted::Name(key_ptr, key_len), *head, *tail, None, Piece::default());
        i.end();
    }
    i.br(0).end().end();
    i.end();
}

fn http_send_err(i: &mut wasm_encoder::InstructionSink<'_>, park: u64, h: &HttpAbi, t: &HttpErrTexts, fns: HttpErrFns, ent: u32) {
    let ec = park + SENDRET + h.send_payload;
    let opt = ec + h.ec_payload;
    i.i32_const(ec as i32).i32_load8_u(mem8(0)).local_set(ent);
    i.local_get(ent).i32_const(h.ec_internal).i32_eq();
    i.i32_const(opt as i32).i32_load8_u(mem8(0)).i32_const(0).i32_ne().i32_and();
    i.if_(BlockType::Empty);
    i.i32_const(0).i32_const(0).i32_const(0).i32_const(-1).i32_const(0).i32_const(0);
    i.i32_const((opt + h.ec_opt_str) as i32).i32_load(mem(0));
    i.i32_const((opt + h.ec_opt_str) as i32).i32_load(mem(4));
    i.i32_const(0).i32_const(0).i32_const(0);
    i.call(fns.err).return_();
    i.end();
    i.local_get(ent).i32_const(EC_ENTRY).i32_mul().i32_const(t.ec_table).i32_add().local_set(ent);
    http_err_entry(i, fns, (1, 2), ent);
}

fn http_decimal_i64(i: &mut wasm_encoder::InstructionSink<'_>, at: i32, v: u32, scratch: u32, len: u32, cur: u32) {
    i.i32_const(1).local_set(len);
    i.local_get(v).local_set(scratch);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(scratch).i64_const(10).i64_lt_u().br_if(1);
    i.local_get(scratch).i64_const(10).i64_div_u().local_set(scratch);
    i.local_get(len).i32_const(1).i32_add().local_set(len);
    i.br(0).end().end();
    i.local_get(v).local_set(scratch);
    i.local_get(len).local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cur).i32_eqz().br_if(1);
    i.local_get(cur).i32_const(1).i32_sub().local_set(cur);
    i.i32_const(at).local_get(cur).i32_add();
    i.local_get(scratch).i64_const(10).i64_rem_u().i32_wrap_i64().i32_const(48).i32_add();
    i.i32_store8(mem8(0));
    i.local_get(scratch).i64_const(10).i64_div_u().local_set(scratch);
    i.br(0).end().end();
}
