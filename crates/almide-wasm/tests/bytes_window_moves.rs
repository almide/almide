//! #5014, #5022 — `bytes.copy_from` and `bytes.copy_within` at EVERY length
//! from 0 to 40, and at the lengths on both sides of each longer tier, held
//! to a byte-by-byte model written here.
//!
//! The wasm leg moves 16 bytes or fewer inline (bytes_copy.rs: two 8-byte
//! moves, two 4-byte moves or three 1-byte moves, by length) and calls the
//! module's one window move for a longer copy (17..=128 bytes in 16-byte
//! vectors, `memory.copy` past that). The unit tests beside the emitter hold that
//! shape to memmove on raw addresses; this file holds the two CALL SITES —
//! the window tests and clamps in front of the shape, the block-relative
//! addresses they hand it — by running a program over both functions and
//! comparing its whole output with the model's:
//!
//! - two buffers at every alignment pair;
//! - a length clamped by the destination's end, and by the source's;
//! - source and destination the SAME block, the windows 0 to 17 bytes apart
//!   in either direction (an overlapping move must read the bytes the source
//!   held before the move);
//! - `copy_within` over the same gaps.
//!
//! Every case folds the WHOLE buffer into its line, so a byte written outside
//! the destination window changes the line as surely as a byte missing from
//! it. The model never moves more than a byte at a time and copies through a
//! temporary, so it shares no shape with the tiers it judges.

mod harness;
use harness::run_wasm;

const PROGRAM: &str = r#"fn pattern(n: Int, k: Int) -> Bytes = {
  var b = bytes.zeros(n)
  for i in 0..<n {
    bytes.put_u8(b, i, (i * 7 + k) % 251)
  }
  b
}

fn fold(h: Int, b: Bytes) -> Int = {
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
      var dst = pattern(64, 3)
      let src = pattern(64, 101)
      bytes.copy_from(dst, src, d, s, n)
      h = fold(h, dst)
    }
  }
  h
}

fn from_clamped(n: Int) -> Int = {
  var dst = pattern(20, 3)
  let src = pattern(12, 101)
  bytes.copy_from(dst, src, 5, 3, n)
  var tight = pattern(9, 3)
  bytes.copy_from(tight, src, 2, 0, n)
  fold(fold(7, dst), tight)
}

fn from_itself(n: Int) -> Int = {
  var h = 7
  for gap in 0..<18 {
    var up = pattern(96, 3)
    bytes.copy_from(up, up, 30 + gap, 30, n)
    h = fold(h, up)
    var down = pattern(96, 3)
    bytes.copy_from(down, down, 30, 30 + gap, n)
    h = fold(h, down)
  }
  h
}

fn within(n: Int) -> Int = {
  var h = 7
  for gap in 0..<18 {
    var up = pattern(96, 3)
    bytes.copy_within(up, 30, 30 + n, 30 + gap)
    h = fold(h, up)
    var down = pattern(96, 3)
    bytes.copy_within(down, 30 + gap, 30 + gap + n, 30)
    h = fold(h, down)
  }
  h
}

fn show(n: Int) -> String = {
  var b = pattern(24, 3)
  bytes.copy_within(b, 2, 2 + n, 5)
  "${bytes.to_list(b)}"
}

fn long(n: Int) -> Int = {
  var h = 7
  for gap in [0, 1, 15, 16, 17, 64, 200] {
    var dst = pattern(512, 3)
    let src = pattern(512, 101)
    bytes.copy_from(dst, src, 40 + gap, 9, n)
    h = fold(h, dst)
    var up = pattern(512, 3)
    bytes.copy_from(up, up, 40 + gap, 40, n)
    h = fold(h, up)
    var down = pattern(512, 3)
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

/// `dst[d..d + n] = bytes[s..s + n]`, a byte at a time through a temporary.
fn move_bytes(dst: &mut [u8], d: usize, bytes: &[u8], s: usize, n: usize) {
    let held: Vec<u8> = (0..n).map(|k| bytes[s + k]).collect();
    for (k, x) in held.into_iter().enumerate() {
        dst[d + k] = x;
    }
}

/// C-342: an offset outside its buffer copies nothing; the length clamps to
/// what is left of either buffer.
fn copy_from(dst: &mut [u8], src: &[u8], doff: usize, soff: usize, n: usize) {
    if doff >= dst.len() || soff >= src.len() {
        return;
    }
    let n = n.min(dst.len() - doff).min(src.len() - soff);
    move_bytes(dst, doff, src, soff, n);
}

/// `copy_from` with the buffer as its own source.
fn copy_from_itself(b: &mut [u8], doff: usize, soff: usize, n: usize) {
    let before = b.to_vec();
    copy_from(b, &before, doff, soff, n);
}

/// C-213: the end clamps to the length; an empty range or a destination
/// window that does not fit is a no-op.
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
    // the lengths on both sides of each vector tier of the window move, and
    // past the last one; the windows apart, a vector apart, and overlapping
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

/// The program above runs the inline tiers and the window move, not only
/// `memory.copy`: its module carries the shape's 8-byte moves at every site
/// (`i64.load` / `i64.store` with 1-byte alignment and the payload header as
/// offset appear nowhere else in a module this small) and the window move's
/// vectors ONCE, however many sites call it.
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
    // Eleven call sites: seven `copy_from`, four `copy_within`.
    assert_eq!((head_loads, tail_stores), (11, 11), "one 8-byte tier per call site");
    // Two, four and eight vectors for the three tiers of the one routine.
    assert_eq!((vector_loads, vector_stores), (14, 14), "one window move for the whole module");
}
