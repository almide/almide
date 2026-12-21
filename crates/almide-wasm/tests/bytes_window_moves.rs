mod harness;
use harness::run_wasm;

const PROGRAM: &str = r#"fn pattern(n: Int, k: Int) -> Bytes = {
  var b = bytes.buf(n)
  for i in 0..<n {
    bytes.put_int(b, i, (i * 7 + k) % 251, U8)
  }
  bytes.freeze(b)
}

fn fold(h: Int, b: Span) -> Int = {
  var acc = (h * 31 + bytes.len(b)) % 1000000007
  for i in 0..<bytes.len(b) {
    acc = (acc * 31 + b[i]) % 1000000007
  }
  acc
}

fn from_disjoint(n: Int) -> Int = {
  var h = 7
  for d in [0, 1, 3, 5, 8] {
    for s in [0, 2, 7] {
      var dst = bytes.thaw(pattern(64, 3))
      let src = pattern(64, 101)
      bytes.copy_from(dst, src, d, s, n)
      h = fold(h, dst)
    }
  }
  h
}

fn from_clamped(n: Int) -> Int = {
  var dst = bytes.thaw(pattern(20, 3))
  let src = pattern(12, 101)
  bytes.copy_from(dst, src, 5, 3, n)
  var tight = bytes.thaw(pattern(9, 3))
  bytes.copy_from(tight, src, 2, 0, n)
  fold(fold(7, dst), tight)
}

fn from_itself(n: Int) -> Int = {
  var h = 7
  for gap in 0..<18 {
    var up = bytes.thaw(pattern(96, 3))
    bytes.copy_from(up, bytes.copy(up), 30 + gap, 30, n)
    h = fold(h, up)
    var down = bytes.thaw(pattern(96, 3))
    bytes.copy_from(down, bytes.copy(down), 30, 30 + gap, n)
    h = fold(h, down)
  }
  h
}

fn within(n: Int) -> Int = {
  var h = 7
  for gap in 0..<18 {
    var up = bytes.thaw(pattern(96, 3))
    bytes.copy_within(up, 30, 30 + n, 30 + gap)
    h = fold(h, up)
    var down = bytes.thaw(pattern(96, 3))
    bytes.copy_within(down, 30 + gap, 30 + gap + n, 30)
    h = fold(h, down)
  }
  h
}

fn show(n: Int) -> String = {
  var b = bytes.thaw(pattern(24, 3))
  bytes.copy_within(b, 2, 2 + n, 5)
  "${bytes.to_list(b)}"
}

fn long(n: Int) -> Int = {
  var h = 7
  for gap in [0, 1, 15, 16, 17, 64, 200] {
    var dst = bytes.thaw(pattern(512, 3))
    let src = pattern(512, 101)
    bytes.copy_from(dst, src, 40 + gap, 9, n)
    h = fold(h, dst)
    var up = bytes.thaw(pattern(512, 3))
    bytes.copy_from(up, bytes.copy(up), 40 + gap, 40, n)
    h = fold(h, up)
    var down = bytes.thaw(pattern(512, 3))
    bytes.copy_within(down, 40 + gap, 40 + gap + n, 40)
    h = fold(h, down)
  }
  h
}

effect fn main() -> Unit = {
  for n in 0..<41 {
    println("len ${n}: from ${from_disjoint(n)} clamped ${from_clamped(n)} itself ${from_itself(n)} within ${within(n)}")
  }
  for n in [0, 1, 3, 4, 7, 8, 16, 17] {
    println("within 2..${2 + n} -> 5: ${show(n)}")
  }
  for n in [17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 200] {
    println("long ${n}: ${long(n)}")
  }
}
"#;

const M: u64 = 1_000_000_007;

fn pattern(n: usize, k: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7 + k) % 251) as u8).collect()
}

fn fold(h: u64, b: &[u8]) -> u64 {
    b.iter().fold((h * 31 + b.len() as u64) % M, |acc, &x| (acc * 31 + u64::from(x)) % M)
}

fn move_bytes(dst: &mut [u8], d: usize, bytes: &[u8], s: usize, n: usize) {
    let held: Vec<u8> = (0..n).map(|k| bytes[s + k]).collect();
    for (k, x) in held.into_iter().enumerate() {
        dst[d + k] = x;
    }
}

fn copy_from(dst: &mut [u8], src: &[u8], doff: usize, soff: usize, n: usize) {
    if doff >= dst.len() || soff >= src.len() {
        return;
    }
    let n = n.min(dst.len() - doff).min(src.len() - soff);
    move_bytes(dst, doff, src, soff, n);
}

fn copy_from_itself(b: &mut [u8], doff: usize, soff: usize, n: usize) {
    let before = b.to_vec();
    copy_from(b, &before, doff, soff, n);
}

fn copy_within(b: &mut [u8], s: usize, e: usize, d: usize) {
    let e = e.min(b.len());
    if s >= e || d > b.len() - (e - s) {
        return;
    }
    let before = b.to_vec();
    move_bytes(b, d, &before, s, e - s);
}

fn expected() -> String {
    let mut out = String::new();
    for n in 0..41usize {
        let mut from = 7;
        for d in [0, 1, 3, 5, 8] {
            for s in [0, 2, 7] {
                let mut dst = pattern(64, 3);
                copy_from(&mut dst, &pattern(64, 101), d, s, n);
                from = fold(from, &dst);
            }
        }
        let src = pattern(12, 101);
        let (mut dst, mut tight) = (pattern(20, 3), pattern(9, 3));
        copy_from(&mut dst, &src, 5, 3, n);
        copy_from(&mut tight, &src, 2, 0, n);
        let clamped = fold(fold(7, &dst), &tight);
        let (mut itself, mut within) = (7, 7);
        for gap in 0..18usize {
            let (mut up, mut down) = (pattern(96, 3), pattern(96, 3));
            copy_from_itself(&mut up, 30 + gap, 30, n);
            copy_from_itself(&mut down, 30, 30 + gap, n);
            itself = fold(fold(itself, &up), &down);
            let (mut up, mut down) = (pattern(96, 3), pattern(96, 3));
            copy_within(&mut up, 30, 30 + n, 30 + gap);
            copy_within(&mut down, 30 + gap, 30 + gap + n, 30);
            within = fold(fold(within, &up), &down);
        }
        out += &format!("len {n}: from {from} clamped {clamped} itself {itself} within {within}\n");
    }
    for n in [0usize, 1, 3, 4, 7, 8, 16, 17] {
        let mut b = pattern(24, 3);
        copy_within(&mut b, 2, 2 + n, 5);
        out += &format!("within 2..{} -> 5: {b:?}\n", 2 + n);
    }
    for n in [17usize, 31, 32, 33, 63, 64, 65, 127, 128, 129, 200] {
        let mut long = 7;
        for gap in [0usize, 1, 15, 16, 17, 64, 200] {
            let (mut dst, mut up, mut down) = (pattern(512, 3), pattern(512, 3), pattern(512, 3));
            copy_from(&mut dst, &pattern(512, 101), 40 + gap, 9, n);
            copy_from_itself(&mut up, 40 + gap, 40, n);
            copy_within(&mut down, 40 + gap, 40 + gap + n, 40);
            long = fold(fold(fold(long, &dst), &up), &down);
        }
        out += &format!("long {n}: {long}\n");
    }
    out
}

#[test]
fn both_window_movers_match_the_byte_model_at_every_length_to_40() {
    let ir = almide_spine::s5::lower_to_ir("bytes_window_moves.almd", PROGRAM).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the program");
    let out = run_wasm(&bytes).expect("run");
    assert_eq!(out.exit, 0, "{}", out.stderr);
    let want = expected();
    for (got, want) in out.stdout.lines().zip(want.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(out.stdout, want);
}

#[test]
fn the_program_ships_the_inline_tiers_and_one_window_move() {
    use wasmparser::Operator as Op;
    let ir = almide_spine::s5::lower_to_ir("bytes_window_moves.almd", PROGRAM).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the program");
    let payload = u64::from(almide_layout::PAYLOAD);
    let (mut head_loads, mut tail_stores, mut vector_loads, mut vector_stores) = (0, 0, 0, 0);
    for part in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = part.expect("the module parses") {
            let mut r = body.get_operators_reader().expect("the body reads");
            while !r.eof() {
                match r.read().expect("an operator") {
                    Op::I64Load { memarg } if memarg.align == 0 && memarg.offset == payload => head_loads += 1,
                    Op::I64Store { memarg } if memarg.align == 0 && memarg.offset == payload - 8 => tail_stores += 1,
                    Op::V128Load { .. } => vector_loads += 1,
                    Op::V128Store { .. } => vector_stores += 1,
                    _ => {}
                }
            }
        }
    }
    assert_eq!((head_loads, tail_stores), (11, 11), "one 8-byte tier per call site");
    assert_eq!((vector_loads, vector_stores), (14, 14), "one window move for the whole module");
}
