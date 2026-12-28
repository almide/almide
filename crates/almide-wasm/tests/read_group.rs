mod harness;
use harness::run_wasm;

fn outcome(src: &str) -> (i32, String, String) {
    let ir = almide_spine::s5::lower_to_ir("probe.almd", src).expect("front");
    let r = run_wasm(&almide_wasm::emit_program(&ir).expect("emit")).expect("run");
    (r.exit, r.stdout, r.stderr)
}

fn prints(src: &str, want: &str) {
    let (exit, out, err) = outcome(src);
    assert_eq!((exit, out.as_str()), (0, want), "{err}");
}

const FOUR: &str = r#"fn at(s: Span, i: Int) -> Float = bytes.get_float(s, i * 8, F64Le)

fn sum4(t: Span, i: Int) -> Float = {
  var sum = 0.0
  for _ in 0..<2 {
    let a = at(t, i + ORDER0)
    let b = at(t, i + ORDER1)
    let c = at(t, i + ORDER2)
    sum = sum + a + b * 10.0 + c * 100.0
  }
  sum
}

fn main() -> Unit = {
  var t: Buf = bytes.buf(48)
  for i in 0..<6 { bytes.put_float(t, i * 8, float.from(i), F64Le) }
  println(float.to_string(sum4(t, FROM)))
}
"#;

fn three(order: [i64; 3], from: &str) -> (i32, String, String) {
    let mut src = FOUR.replace("FROM", from);
    for (k, o) in order.iter().enumerate() {
        src = src.replace(&format!("ORDER{k}"), &o.to_string());
    }
    outcome(&src)
}

#[test]
fn reads_checked_together_answer_what_each_answers() {
    assert_eq!(three([0, 1, 2], "0"), (0, "420.0\n".into(), String::new()));
    assert_eq!(three([2, 0, 1], "3"), (0, "870.0\n".into(), String::new()));
}

#[test]
fn the_read_that_stops_is_the_first_one_out_of_range() {
    let stops = |order: [i64; 3], from: &str, pos: &str| {
        let (exit, out, err) = three(order, from);
        assert_eq!((exit, out.as_str()), (1, ""), "{order:?} from {from}");
        assert!(err.contains(&format!("8-byte read at {pos} is out of range for length 48")), "{order:?} from {from}: {err}");
    };
    stops([0, 1, 2], "4", "48");
    stops([0, 1, 2], "5", "48");
    stops([2, 0, 1], "4", "48");
    stops([2, 1, 0], "5", "56");
    stops([0, 1, 2], "-1", "-8");
    stops([2, 1, 0], "-1", "-8");
    stops([1, 0, 2], "-2", "-8");
    stops([0, 1, 2], "1152921504606846975", "9223372036854775800");
    stops([1, 0, 2], "1152921504606846975", "-9223372036854775808");
    stops([1, 2, 0], "2305843009213693951", "-8");
}

#[test]
fn a_position_that_wraps_into_the_buffer_reads_there() {
    assert_eq!(three([0, 1, 2], "2305843009213693952"), (0, "420.0\n".into(), String::new()));
    assert_eq!(three([1, 2, 3], "2305843009213693951"), (0, "420.0\n".into(), String::new()));
}

#[test]
fn a_read_before_a_write_in_the_condition_keeps_its_value() {
    prints(
        r#"fn poke(mut b: Buf) -> Bool = {
  bytes.put_float(b, 8, 99.0, F64Le)
  true
}

fn probe(mut b: Buf) -> Float = {
  var got = 0.0
  let x = bytes.get_float(b, 0, F64Le)
  let y = bytes.get_float(b, 8, F64Le)
  if x < 5.0 and poke(b) and y < 50.0 then { got = y } else ()
  got
}

fn main() -> Unit = {
  var b: Buf = bytes.buf(16)
  bytes.put_float(b, 0, 1.0, F64Le)
  bytes.put_float(b, 8, 2.0, F64Le)
  println("${probe(b)} ${bytes.get_float(b, 8, F64Le)}")
}
"#,
        "2 99\n",
    );
}

#[test]
fn a_position_read_from_the_buffer_is_not_moved_before_it() {
    prints(
        r#"fn hop(b: Span) -> Int = {
  let p = bytes.get_int(b, 0, I64Le)
  let q = p + 8
  let u = bytes.get_int(b, q, I64Le)
  let v = bytes.get_int(b, q + 8, I64Le)
  u * 10 + v
}

fn main() -> Unit = {
  var b: Buf = bytes.buf(32)
  bytes.put_int(b, 0, 8, I64Le)
  bytes.put_int(b, 16, 3, I64Le)
  bytes.put_int(b, 24, 4, I64Le)
  println("${hop(b)}")
}
"#,
        "34\n",
    );
}

#[test]
fn the_smaller_and_the_larger_keep_nan_and_signed_zero() {
    prints(
        r#"fn low(a: Float, b: Float) -> Float = if a < b then a else b
fn high(a: Float, b: Float) -> Float = if a >= b then a else b

fn bits(x: Float) -> Int = {
  var b: Buf = bytes.buf(8)
  bytes.put_float(b, 0, x, F64Le)
  bytes.get_int(b, 0, I64Le)
}

fn main() -> Unit = {
  var b: Buf = bytes.buf(24)
  bytes.put_int(b, 0, -1, I64Le)
  bytes.put_float(b, 8, -0.0, F64Le)
  let nan = bytes.get_float(b, 0, F64Le)
  let minus = bytes.get_float(b, 8, F64Le)
  let zero = bytes.get_float(b, 16, F64Le)
  println("${low(nan, 1.0)} ${high(nan, 1.0)} ${low(1.0, nan) == 1.0} ${high(1.0, nan) == 1.0}")
  println("${bits(low(minus, zero))} ${bits(low(zero, minus))} ${bits(high(minus, zero))} ${bits(high(zero, minus))}")
  println("${bits(nan)}")
}
"#,
        "1 1 false false\n0 -9223372036854775808 -9223372036854775808 0\n9221120237041090560\n",
    );
}

#[test]
fn a_sum_that_changes_inside_the_loop_is_not_taken_out() {
    prints(
        r#"fn walk(c: Float, r: Float, n: Int) -> Float = {
  var k = c
  var sum = 0.0
  for _ in 0..<n {
    let e = k * 2.0
    sum = sum + (c + r) * (k + r) + (e + r)
    k = k + 1.0
  }
  sum
}

fn main() -> Unit = println("${walk(1.0, 0.5, 3)} ${walk(1.0, 0.5, 0)}")
"#,
        "24.75 0\n",
    );
}
