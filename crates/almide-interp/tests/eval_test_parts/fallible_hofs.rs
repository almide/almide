const SHOW: &str = "\
fn si(r: Result[List[Int], String]) -> String = match r {
  ok(xs) => \"ok[\" + list.join(list.map(xs, (n) => int.to_string(n)), \",\") + \"]\",
  err(e) => \"err:\" + e,
}
fn ss(r: Result[List[String], String]) -> String = match r {
  ok(xs) => \"ok[\" + list.join(xs, \",\") + \"]\",
  err(e) => \"err:\" + e,
}
fn so(r: Result[String?, String]) -> String = match r {
  ok(o) => \"ok:\" + (o ?? \"<none>\"),
  err(e) => \"err:\" + e,
}
fn sn(r: Result[Int, String]) -> String = match r {
  ok(n) => \"ok:\" + int.to_string(n),
  err(e) => \"err:\" + e,
}
fn su(r: Result[Unit, String]) -> String = match r {
  ok(_) => \"ok:unit\",
  err(e) => \"err:\" + e,
}
";

const PARSE_ERR: &str = "err:invalid digit found in string\n";

fn expect_try(body: &str, expected: &str) {
    expect_out(&format!("{}{}", SHOW, main_print(body)), expected);
}

#[test]
fn try_map_ok_and_first_err() {
    expect_try(
        "  println(si(list.map([\"1\", \"2\"], (s) => int.parse(s)!)))",
        "ok[1,2]\n",
    );
    expect_try(
        "  println(si(list.map([\"1\", \"zz\", \"3\"], (s) => int.parse(s)!)))",
        PARSE_ERR,
    );
}

#[test]
fn try_filter_ok_and_first_err() {
    expect_try(
        "  println(ss(list.filter([\"1\", \"2\"], (s) => int.parse(s)! > 1)))",
        "ok[2]\n",
    );
    expect_try(
        "  println(ss(list.filter([\"1\", \"zz\"], (s) => int.parse(s)! > 1)))",
        PARSE_ERR,
    );
}

#[test]
fn try_filter_map_ok_and_first_err() {
    expect_try(
        "  println(ss(list.filter_map([\"1\", \"2\"], (s) => if int.parse(s)! > 1 then some(s) else none)))",
        "ok[2]\n",
    );
    expect_try(
        "  println(ss(list.filter_map([\"zz\"], (s) => if int.parse(s)! > 1 then some(s) else none)))",
        PARSE_ERR,
    );
}

#[test]
fn try_flat_map_ok_and_first_err() {
    expect_try(
        "  println(si(list.flat_map([\"1\", \"2\"], (s) => [int.parse(s)!, 0])))",
        "ok[1,0,2,0]\n",
    );
    expect_try(
        "  println(si(list.flat_map([\"1\", \"zz\"], (s) => [int.parse(s)!, 0])))",
        PARSE_ERR,
    );
}

#[test]
fn try_find_hit_stops_before_a_later_error() {
    expect_try(
        "  println(so(list.find([\"1\", \"2\", \"zz\"], (s) => int.parse(s)! == 2)))",
        "ok:2\n",
    );
    expect_try(
        "  println(so(list.find([\"1\"], (s) => int.parse(s)! == 9)))",
        "ok:<none>\n",
    );
    expect_try(
        "  println(so(list.find([\"zz\", \"1\"], (s) => int.parse(s)! == 1)))",
        PARSE_ERR,
    );
}

#[test]
fn try_fold_ok_and_first_err() {
    expect_try(
        "  println(sn(list.fold([\"1\", \"2\"], 0, (acc, s) => acc + int.parse(s)!)))",
        "ok:3\n",
    );
    expect_try(
        "  println(sn(list.fold([\"1\", \"zz\"], 0, (acc, s) => acc + int.parse(s)!)))",
        PARSE_ERR,
    );
}

#[test]
fn try_each_ok_and_first_err() {
    expect_try(
        "  println(su(list.each([\"1\", \"2\"], (s) => println(\"e\" + int.to_string(int.parse(s)!)))))",
        "e1\ne2\nok:unit\n",
    );
    expect_try(
        "  println(su(list.each([\"zz\", \"3\"], (s) => println(\"e\" + int.to_string(int.parse(s)!)))))",
        PARSE_ERR,
    );
}

#[test]
fn matching_an_effect_call_sees_the_ok_carrier() {
    let (exit, out, err) = run(
        "effect fn pick(xs: List[Int]) -> Int = {\n\
         \x20 let r: Result[Int, String] = match list.get(xs, 0) {\n\
         \x20   some(a) => ok(a + 1),\n\
         \x20   none => err(\"no first\"),\n\
         \x20 }\n\
         \x20 r!\n\
         }\n\
         effect fn main() -> Unit = {\n\
         \x20 match pick([10]) {\n\
         \x20   ok(v) => println(\"sum \" + int.to_string(v)),\n\
         \x20   err(e) => println(\"fail \" + e),\n\
         \x20 }\n\
         }\n",
    );
    assert_eq!((exit, out.as_str()), (0, "sum 11\n"), "stderr: {err}");
}

#[test]
fn matching_an_effect_call_sees_the_err_carrier() {
    let (exit, out, err) = run(
        "effect fn pick(xs: List[Int]) -> Int = {\n\
         \x20 let r: Result[Int, String] = match list.get(xs, 0) {\n\
         \x20   some(a) => ok(a + 1),\n\
         \x20   none => err(\"no first\"),\n\
         \x20 }\n\
         \x20 r!\n\
         }\n\
         effect fn main() -> Unit = {\n\
         \x20 match pick([]) {\n\
         \x20   ok(v) => println(\"sum \" + int.to_string(v)),\n\
         \x20   err(e) => println(\"fail \" + e),\n\
         \x20 }\n\
         }\n",
    );
    assert_eq!((exit, out.as_str()), (0, "fail no first\n"), "stderr: {err}");
}

#[test]
fn a_declared_result_effect_fn_is_not_double_wrapped() {
    let (exit, out, err) = run(
        "effect fn twice(n: Int) -> Result[Int, String] =\n\
         \x20 if n < 0 then err(\"neg\") else ok(n * 2)\n\
         effect fn main() -> Unit = {\n\
         \x20 println(int.to_string(twice(21)!))\n\
         \x20 match twice(3) { ok(v) => println(\"ok \" + int.to_string(v)), err(e) => println(e) }\n\
         }\n",
    );
    assert_eq!((exit, out.as_str()), (0, "42\nok 6\n"), "stderr: {err}");
}
#[test]
fn matching_a_fallible_lambda_call_already_sees_the_carrier() {
    let (exit, out, err) = run(
        "effect fn main() -> Unit = {\n\
         \x20 let g = (s: String) => int.parse(s)! * 2\n\
         \x20 match g(\"21\") {\n\
         \x20   ok(v) => println(\"ok \" + int.to_string(v)),\n\
         \x20   err(e) => println(\"err \" + e),\n\
         \x20 }\n\
         }\n",
    );
    assert_eq!((exit, out.as_str()), (0, "ok 42\n"), "stderr: {err}");
}

#[test]
fn every_consumption_site_still_sees_the_payload() {
    let (exit, out, err) = run(
        "effect fn half(n: Int) -> Int = if n < 0 then err(\"neg\") else ok(n / 2)\n\
         fn twice(n: Int) -> Int = n * 2\n\
         effect fn main() -> Unit = {\n\
         \x20 println(int.to_string(half(10)!))\n\
         \x20 println(int.to_string(half(-1) ?? 99))\n\
         \x20 println(int.to_string(half(8) ?? 99))\n\
         \x20 println(\"interp \" + int.to_string(half(6)!))\n\
         \x20 println(int.to_string(twice(half(4)!)))\n\
         }\n",
    );
    assert_eq!(
        (exit, out.as_str()),
        (0, "5\n99\n4\ninterp 3\n4\n"),
        "stderr: {err}"
    );
}

#[test]
fn opaque_newtype_ctor_is_identity_on_its_payload() {
    let (exit, out, err) = run(
        "mod type Value = String\n\
         local type Token = Int\n\
         fn un(v: Value) -> String = match v {\n\
         \x20 Value(s) => s\n\
         }\n\
         fn depth(t: Token) -> Int = match t {\n\
         \x20 Token(n) => n + 1\n\
         }\n\
         fn main() -> Unit = {\n\
         \x20 let mine = Value(\"x\")\n\
         \x20 let items: List[Value] = [Value(\"a\"), Value(\"b\")]\n\
         \x20 println(\"${un(mine)} ${mine == Value(\"x\")} ${mine == Value(\"y\")} ${list.len(items)} ${un(items[1])}\")\n\
         \x20 println(int.to_string(depth(Token(2))))\n\
         }\n",
    );
    assert_eq!((exit, out.as_str()), (0, "x true false 2 b\n3\n"), "stderr: {err}");
}

#[test]
fn inplace_writer_on_a_var_receiver_writes_back_and_cows_an_alias() {
    let (exit, out, err) = run(
        "fn same(b: Bytes) -> Bytes = b\n\
         fn traced(v: Int) -> Int = {\n\
         \x20 println(\"arg ${v}\")\n\
         \x20 v\n\
         }\n\
         fn main() -> Unit = {\n\
         \x20 var t = bytes.thaw(bytes.from_list([traced(1)]))\n\
         \x20 bytes.append_int(t, traced(2), I16Be)\n\
         \x20 let x = bytes.from_list([1, 2])\n\
         \x20 var borrowed = bytes.thaw(same(x))\n\
         \x20 bytes.append_int(borrowed, 7, U8)\n\
         \x20 var borrowed2 = bytes.thaw(same(x))\n\
         \x20 bytes.fill(borrowed2, 9)\n\
         \x20 println(\"${bytes.to_list(x)}\")\n\
         \x20 var v = bytes.buf(0)\n\
         \x20 bytes.append_int(v, 511, U8)\n\
         \x20 println(\"${bytes.to_list(v)}\")\n\
         }\n",
    );
    assert_eq!((exit, out.as_str()), (0, "arg 1\narg 2\n[1, 2]\n[255]\n"), "stderr: {err}");
}
