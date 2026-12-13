use almide::lexer::Lexer;
use almide::parser::Parser;
use almide::canonicalize;
use almide::check::Checker;
use almide::diagnostic::Level;

fn errors(input: &str) -> Vec<String> {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.diagnostics = canon.diagnostics;
    checker
        .infer_program(&mut prog)
        .into_iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| d.message)
        .collect()
}

fn assert_rejected(src: &str, needle: &str) {
    let errs = errors(src);
    assert!(
        errs.iter().any(|e| e.contains(needle)),
        "expected a rejection containing {needle:?}, got {errs:?}\nsource: {src}"
    );
}

fn assert_accepted(src: &str) {
    let errs = errors(src);
    assert!(errs.is_empty(), "unexpected rejection for {src}: {errs:?}");
}

#[test]
fn a_coalescing_fallback_uses_the_payload_width_and_range() {
    assert_accepted("fn f(x: Float32?) -> Float32 = x ?? -7.0");
    assert_accepted("fn f(x: UInt8?) -> UInt8 = x ?? 255");
    assert_rejected("fn f(x: UInt8?) -> UInt8 = x ?? 256", "out of range");
    assert_rejected("fn f(x: Float32?) -> Float32 = x ?? 1e300", "out of range");
    assert_rejected("fn f(x: Float32?, y: Float) -> Float32 = x ?? y", "mixes sized numeric type Float32");
    assert_rejected("fn f(x: UInt8?, y: Int) -> UInt8 = x ?? y", "mixes sized numeric type UInt8");
}

#[test]
fn a_canonical_value_may_not_join_a_sized_peer() {
    assert_rejected(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  let n = 5\n  let xs = [n, u]\n  println(int.to_string(list.len(xs)))\n}",
        "mixes sized numeric type UInt8",
    );
    assert_rejected(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  let n = 5\n  let xs = [u, n]\n  println(int.to_string(list.len(xs)))\n}",
        "mixes sized numeric type UInt8",
    );
    assert_rejected(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  let n = 5\n  let v = if true then n else u\n  println(uint8.to_string(v))\n}",
        "mixes sized numeric type UInt8",
    );
    assert_rejected(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  let n = 5\n  assert_eq(n, u)\n}",
        "mixes sized numeric type UInt8",
    );
}

#[test]
fn a_literal_peer_still_joins_and_the_sized_width_wins() {
    assert_accepted(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  let xs = [1, u]\n  println(int.to_string(list.len(xs)))\n}",
    );
    assert_accepted(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  let v = if true then 1 else u\n  println(uint8.to_string(v))\n}",
    );
    assert_accepted(
        "fn main() -> Unit = {\n  let u: UInt8 = 3\n  assert_eq(3, u)\n}",
    );
}

#[test]
fn the_sixty_four_bit_spellings_are_not_a_mixed_join() {
    assert_accepted(
        "fn main() -> Unit = {\n  let a: Int64 = 3\n  let n = 5\n  let xs = [n, a]\n  println(int.to_string(list.len(xs)))\n}",
    );
}

#[test]
fn a_sized_value_may_not_be_returned_into_a_canonical_slot() {
    assert_rejected(
        "fn f(u: UInt8) -> Int = u",
        "explicit widening required",
    );
    assert_rejected(
        "fn f(x: Int32) -> Int = {\n  let y = x\n  y\n}",
        "explicit widening required",
    );
    assert_accepted("fn f(u: UInt8) -> Int = int.from(u)");
    assert_accepted("fn f() -> Int8 = 5");
    assert_accepted("fn f(u: UInt8) -> UInt8 = u");
    assert_accepted("fn f(x: Int64) -> Int = x");
}
