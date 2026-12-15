use std::path::PathBuf;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almd_native_v1_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_v0(name: &str, src: &str) -> (String, i32) {
    let dir = scratch(name);
    let file = dir.join("prog.almd");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(almide())
        .args(["run", "--no-verified", file.to_str().unwrap()])
        .env("ALMIDE_NO_VERIFIED_OK", "1")
        .output()
        .expect("almide run");
    (String::from_utf8_lossy(&out.stdout).into_owned(), out.status.code().unwrap_or(-1))
}

fn run_v1(name: &str, src: &str) -> (String, i32) {
    let rust = almide_mir::pipeline::try_render_rust_source(src)
        .unwrap_or_else(|e| panic!("v1 native walled on in-subset program `{name}`: {e:?}"));
    let dir = scratch(name);
    let rs = dir.join("prog.rs");
    let bin = dir.join("prog_bin");
    std::fs::write(&rs, &rust).unwrap();
    let rc = Command::new("rustc")
        .args(["--edition", "2021", "-O", "-o", bin.to_str().unwrap(), rs.to_str().unwrap()])
        .output()
        .expect("rustc");
    assert!(
        rc.status.success(),
        "rustc rejected v1 native render for `{name}`:\n{}\n--- source ---\n{rust}",
        String::from_utf8_lossy(&rc.stderr)
    );
    let out = Command::new(&bin).output().expect("run v1 binary");
    (String::from_utf8_lossy(&out.stdout).into_owned(), out.status.code().unwrap_or(-1))
}

const CORPUS: &[(&str, &str)] = &[
    ("matrix_transpose", "fn main() -> Unit = {
  let m = matrix.from_lists([[1.0, 2.0]])
  println(\"${matrix.to_lists(matrix.transpose(m))}\")
}
"),
    ("heap_global_record_rebuild", "type C = { n: Int, tag: String }

var G: C = C { n: 0, tag: \"start\" }

fn bump() -> Unit = {
  G = C { n: G.n + 1, tag: G.tag + \"!\" }
}

fn main() -> Unit = {
  bump()
  println(int.to_string(G.n) + \" \" + G.tag)
}
"),
    ("float_closure_scalar_abi", r#"
fn apply(f: (Int) -> Float, x: Int) -> Float = f(x)
fn apply_float(f: (Float) -> Float, x: Float) -> Float = f(x)
fn main() -> Unit = {
 let g: (Int) -> Float = (x) => if x > 0 then -0.0 else 2.5
 let integer = (x: Int) => x + 1
 println(int.to_string(integer(3)))
 println(int.to_string(float.to_bits(g(1))))
 println(float.to_string(apply(g, 0)))
 println(float.to_string(apply_float((x) => x * 2.0, 1.5)))
}
"#),
    ("literal_option_return", "fn f() -> String? = some(\"payload\")\nfn main() -> Unit = println(f() ?? \"bad\")\n"),
    ("literal_list_return", "fn f() -> List[String] = [\"one\", \"two\"]\nfn main() -> Unit = println(list.join(f(), \",\"))\n"),
    ("top_var_heap", "var LOG = \"\"\nfn main() -> Unit = {\n  LOG = LOG + \"x\"\n  println(LOG)\n}\n"),
    ("top_let_heap_call", "let S = int.to_string(3)\nfn main() -> Unit = {\n  println(S)\n}\n"),
    ("heap_global_list", "var LOG: List[String] = []\n\nfn note(s: String) -> Unit = {\n  LOG = LOG + [s]\n}\n\nfn main() -> Unit = {\n  note(\"a\")\n  note(\"b\")\n  println(list.join(LOG, \",\"))\n  println(int.to_string(list.len(LOG)))\n}\n"),
    ("heap_global_record", "type C = { n: Int, tag: String }\n\nvar G: C = C { n: 0, tag: \"start\" }\n\nfn set(k: Int) -> Unit = {\n  G = C { n: k, tag: \"k\" + int.to_string(k) }\n}\n\nfn main() -> Unit = {\n  set(1)\n  set(2)\n  println(int.to_string(G.n) + \" \" + G.tag)\n}\n"),
    ("heap_global_take_callee_reads", "var gl: List[Int] = []\n\nfn gl_len() -> Int = list.len(gl)\n\nfn via(mut xs: List[Int]) -> Unit = {\n  list.push(xs, gl_len())\n}\n\nfn main() -> Unit = {\n  for i in 0..<3 {\n    list.push(gl, i)\n  }\n  via(gl)\n  println(\"${gl}\")\n}\n"),
    ("heap_global_borrow_snapshot", "var m: Map[Int, Int] = map.new()\nvar xs: List[Int] = []\n\nfn bump() -> Unit = {\n  m = map.set(m, 1, 100)\n}\n\nfn read_after_bump(x: Map[Int, Int]) -> Int = {\n  bump()\n  map.get(x, 1) ?? 0\n}\n\nfn look(k: Int) -> Int = map.get(m, k) ?? 0\n\nfn count() -> Int = list.len(xs)\n\nfn main() -> Unit = {\n  m = map.set(m, 1, 1)\n  let a = read_after_bump(m)\n  xs = [1, 2, 3]\n  let snap = xs\n  xs = [9]\n  println(\"${a} ${look(1)} ${count()} ${list.len(snap)} ${list.get(xs, 0) ?? 0}\")\n}\n"),
    ("find_scalar_opt", "fn first_big(xs: List[Int]) -> Int? = list.find(xs, (x) => x > 10)\n\nfn main() -> Unit = {\n  println(int.to_string(first_big([3, 12, 40]) ?? -1))\n  println(int.to_string(first_big([1, 2]) ?? -1))\n}\n"),
    ("linked_option_ret", "fn main() -> Unit = {\n  let a = option.map(some(4), (x) => x * 3) ?? 0\n  let b = option.map(none, (x) => x * 3) ?? 7\n  println(int.to_string(a + b))\n}\n"),
    ("hof_fold_opt", "fn main() -> Unit = {\n  let v: List[Int?] = [some(1), none, some(3)]\n  println(int.to_string(list.fold(v, 0, (a, o) => a + (o ?? 10))))\n}\n"),
    ("hof_fold_opt_kept", "fn main() -> Unit = {\n  let base = 100\n  let v: List[Int?] = [some(1), none, some(3)]\n  let s = list.fold(v, 0, (a, o) => a + (o ?? base))\n  println(int.to_string(s))\n  println(int.to_string(list.len(v)))\n}\n"),
    ("hof_map_opt", "fn main() -> Unit = {\n  let v: List[Int?] = [some(4), none]\n  let w = list.map(v, (o) => (o ?? 0) * 2)\n  println(int.to_string(w[0] + w[1]))\n}\n"),
    ("hof_flat_map_rows", "fn main() -> Unit = {\n  let rows: List[List[Int]] = [[1, 2], [3]]\n  let flat = list.flat_map(rows, (r) => r)\n  println(int.to_string(list.len(flat)))\n  println(int.to_string(flat[2]))\n}\n"),
    ("hof_matrix_map_capture", "fn main() -> Unit = {\n  let s = 2.5\n  let m = matrix.from_lists([[1.0, -2.0], [0.5, 4.0]])\n  let t = matrix.map(m, (x) => x * s)\n  println(\"${matrix.to_lists(t)}\")\n  println(\"${matrix.to_lists(m)}\")\n}\n"),
    ("closure_capture", "fn adder(n: Int) -> (Int) -> Int = (x) => x + n\n\nfn main() -> Unit = {\n  let add3 = adder(3)\n  println(int.to_string(add3(7)))\n  println(int.to_string(add3(39)))\n}\n"),
    ("closure_two_envs", "fn adder(n: Int) -> (Int) -> Int = (x) => x + n\n\nfn main() -> Unit = {\n  let a = adder(1)\n  let b = adder(100)\n  println(int.to_string(a(1)))\n  println(int.to_string(b(1)))\n}\n"),
    ("closure_multi_arg", "fn scaler(k: Int) -> (Int, Int) -> Int = (a, b) => (a + b) * k\n\nfn main() -> Unit = {\n  let s2 = scaler(2)\n  println(int.to_string(s2(3, 4)))\n}\n"),
    ("variant_match", "type Shape = | Circle(Int) | Square(Int)\n\nfn area2(s: Shape) -> Int =\n  match s {\n    Circle(r) => 3 * r * r,\n    Square(w) => w * w,\n  }\n\nfn main() -> Unit = {\n  println(int.to_string(area2(Circle(2))))\n  println(int.to_string(area2(Square(3))))\n}\n"),
    ("variant_nullary", "type Light = | Red | Green | Yellow\n\nfn advice(l: Light) -> Int =\n  match l {\n    Red => 0,\n    Green => 1,\n    Yellow => 2,\n  }\n\nfn main() -> Unit = {\n  println(int.to_string(advice(Red)))\n  println(int.to_string(advice(Yellow)))\n}\n"),
    ("variant_multi_payload", "type Op = | Add(Int, Int) | Neg(Int)\n\nfn eval(o: Op) -> Int =\n  match o {\n    Add(a, b) => a + b,\n    Neg(x) => 0 - x,\n  }\n\nfn main() -> Unit = {\n  println(int.to_string(eval(Add(4, 5))))\n  println(int.to_string(eval(Neg(7))))\n}\n"),
    ("record_field", "type Point = { x: Int, y: Int }\n\nfn dist2(p: Point) -> Int = p.x * p.x + p.y * p.y\n\nfn main() -> Unit = {\n  let p = Point { x: 3, y: 4 }\n  println(int.to_string(dist2(p)))\n}\n"),
    ("record_out_of_order", "type Cfg = { a: Int, b: Int, c: Int }\n\nfn main() -> Unit = {\n  let v = Cfg { c: 30, a: 10, b: 20 }\n  println(int.to_string(v.a))\n  println(int.to_string(v.b))\n  println(int.to_string(v.c))\n}\n"),
    ("record_return", "type Pair = { lo: Int, hi: Int }\n\nfn mk(a: Int, b: Int) -> Pair = if a < b then Pair { lo: a, hi: b } else Pair { lo: b, hi: a }\n\nfn main() -> Unit = {\n  let p = mk(9, 2)\n  println(int.to_string(p.lo))\n  println(int.to_string(p.hi))\n}\n"),
    ("record_float_field", "type V2 = { x: Float, y: Float }\n\nfn main() -> Unit = {\n  let v = V2 { x: 1.5, y: 2.5 }\n  println(float.to_string(v.x + v.y))\n}\n"),
    ("float_print", "fn main() -> Unit = {\n  println(float.to_string(1.5))\n  println(float.to_string(2.0))\n  println(float.to_string(-0.25))\n}\n"),
    ("float_arith", "fn main() -> Unit = {\n  let x = 1.5\n  let y = x * 2.0 + 0.25\n  let z = y / 4.0 - 0.5\n  println(float.to_string(z))\n}\n"),
    ("float_branch", "fn main() -> Unit = {\n  let y = 1.5 * 2.0\n  if y > 2.9 then println(\"big\") else println(\"small\")\n  if y <= 3.0 then println(\"le\") else println(\"gt\")\n}\n"),
    ("float_fn_param", "fn scale(x: Float, k: Float) -> Float = x * k\n\nfn main() -> Unit = {\n  println(float.to_string(scale(1.25, 4.0)))\n}\n"),
    ("pure_exit", "fn add(a: Int, b: Int) -> Int = a + b\n\nfn main() -> Unit = {\n  let x = add(1, 2)\n}\n"),
    ("print_int", "fn main() -> Unit = {\n  let y = 3 * 4\n  println(int.to_string(y))\n}\n"),
    ("fn_calls", "fn sq(x: Int) -> Int = x * x\nfn tri(x: Int) -> Int = sq(x) + x\n\nfn main() -> Unit = {\n  println(int.to_string(tri(7)))\n}\n"),
    ("if_value", "fn main() -> Unit = {\n  let n = 42\n  let label = if n > 40 then \"big\" else \"small\"\n  println(label)\n}\n"),
    ("while_loop", "fn main() -> Unit = {\n  var i = 0\n  var acc = 0\n  while i < 10 {\n    acc = acc + i\n    i = i + 1\n  }\n  println(int.to_string(acc))\n}\n"),
    ("string_literal", "fn main() -> Unit = {\n  println(\"hello, native spine\")\n}\n"),
    ("dup_clone", "fn main() -> Unit = {\n  let s = \"shared\"\n  let t = s\n  println(t)\n  println(s)\n}\n"),
    ("division", "fn main() -> Unit = {\n  println(int.to_string(97 / 8))\n  println(int.to_string(97 % 8))\n}\n"),
    ("folded_concat", "fn main() -> Unit = {\n  let s = \"a\" + \"b\"\n  println(s)\n}\n"),
    ("dyn_concat", "fn main() -> Unit = {\n  let s = int.to_string(1) + \"b\"\n  println(s)\n}\n"),
    ("str_eq_branch", "fn main() -> Unit = {\n  let s = int.to_string(42)\n  if s == \"42\" then println(\"yes\") else println(\"no\")\n  if s == \"43\" then println(\"yes\") else println(\"no\")\n}\n"),
    ("str_len_unicode", "fn main() -> Unit = {\n  println(int.to_string(string.len(\"héllo\")))\n  println(int.to_string(string.len(int.to_string(12345))))\n}\n"),
    ("str_param_fn", "fn shout(s: String) -> String = s + \"!\"\nfn twice(s: String) -> String = shout(s) + shout(s)\n\nfn main() -> Unit = {\n  println(twice(\"hey\"))\n}\n"),
    ("loop_concat", "fn main() -> Unit = {\n  var acc = \"\"\n  var i = 0\n  while i < 5 {\n    acc = acc + int.to_string(i)\n    i = i + 1\n  }\n  println(acc)\n  println(int.to_string(string.len(acc)))\n}\n"),
    ("str_if_value", "fn label(n: Int) -> String = if n > 40 then int.to_string(n) + \"-big\" else \"small\"\n\nfn main() -> Unit = {\n  println(label(42))\n  println(label(7))\n}\n"),
    ("str_predicates", "fn main() -> Unit = {\n  let s = \"pre-\" + int.to_string(42) + \"-post\"\n  if string.contains(s, \"42\") then println(\"c1\") else println(\"c0\")\n  if string.starts_with(s, \"pre\") then println(\"s1\") else println(\"s0\")\n  if string.ends_with(s, \"post\") then println(\"e1\") else println(\"e0\")\n  if string.contains(s, \"x\") then println(\"c1\") else println(\"c0\")\n}\n"),
    ("list_param", "fn head(xs: List[Int]) -> Int = xs[0]\n\nfn main() -> Unit = {\n  println(int.to_string(head([9])))\n}\n"),
    ("list_index_math", "fn pick(xs: List[Int], i: Int) -> Int = xs[i]\n\nfn main() -> Unit = {\n  let a = [10, 20, 30]\n  println(int.to_string(pick(a, 0) + pick(a, 2)))\n}\n"),
    ("list_set", "fn main() -> Unit = {\n  var b = [1, 2, 3]\n  b[1] = 99\n  println(int.to_string(b[0] + b[1] + b[2]))\n}\n"),
    ("str_transforms", "fn main() -> Unit = {\n  let s = \"héllo ßtraße \" + int.to_string(7)\n  println(string.to_upper(s))\n  println(string.to_lower(string.to_upper(s)))\n  println(string.trim(\"  padded  \" + int.to_string(1)))\n  println(string.repeat(\"ab\", 3))\n}\n"),
    ("str_ordering", "fn main() -> Unit = {\n  let a = int.to_string(41)\n  let b = int.to_string(42)\n  if a < b then println(\"lt\") else println(\"ge\")\n  if b < a then println(\"lt\") else println(\"ge\")\n  if a != b then println(\"ne\") else println(\"eq\")\n}\n"),
    ("result_fn_match", "fn safe_div(a: Int, b: Int) -> Result[Int, String] =\n  if b == 0 then err(\"div by zero\") else ok(a / b)\n\nfn main() -> Unit = {\n  let r = safe_div(10, 2)\n  match r {\n    ok(v) => println(int.to_string(v)),\n    err(e) => println(e),\n  }\n  let s = safe_div(1, 0)\n  match s {\n    ok(v) => println(int.to_string(v)),\n    err(e) => println(e),\n  }\n}\n"),
    ("top_let_div_eager", "let BAD = 1 / 0\nfn main() -> Unit = {\n  println(\"never reached\")\n}\n"),
    ("top_let_call", "fn mk() -> Int = 3\nlet X = mk()\nfn main() -> Unit = {\n  println(int.to_string(X))\n}\n"),
    ("top_var", "var COUNT = 0\nfn main() -> Unit = {\n  println(int.to_string(COUNT))\n}\n"),
    ("top_var_writes", "var COUNT = 1\nvar RATIO = 0.5\n\neffect fn bump() -> Unit = {\n  COUNT = COUNT * 3\n  RATIO = RATIO + 1.25\n}\n\neffect fn main() -> Unit = {\n  bump()!\n  bump()!\n  println(int.to_string(COUNT))\n  println(float.to_string(RATIO))\n}\n"),
    ("option_scalar", "fn find(x: Int) -> Int? = if x > 0 then some(x * 2) else none\n\nfn get(o: Int?) -> Int = (o ?? 0) - 1\n\nfn main() -> Unit = {\n  match find(3) {\n    some(v) => println(int.to_string(v)),\n    none => println(\"none\"),\n  }\n  println(int.to_string(get(find(-4))))\n  println(int.to_string(get(some(11))))\n}\n"),
    ("result_float_unit", "fn half(x: Float) -> Result[Float, String] = if x > 0.0 then ok(x / 2.0) else err(\"neg\")\n\nfn check(x: Int) -> Result[Unit, String] = if x > 0 then ok(()) else err(\"bad\")\n\nfn main() -> Unit = {\n  match half(3.0) {\n    ok(v) => println(float.to_string(v)),\n    err(e) => println(e),\n  }\n  match check(0) {\n    ok(_) => println(\"fine\"),\n    err(e) => println(e),\n  }\n}\n"),
    ("result_string_ok", "fn g(x: Int) -> Result[String, String] = if x > 0 then ok(\"pos \" + int.to_string(x)) else err(\"neg\")\n\nfn show(r: Result[String, String]) -> String = match r {\n  ok(s) => \"ok:\" + s,\n  err(e) => \"err:\" + e,\n}\n\nfn main() -> Unit = {\n  println(show(g(3)))\n  println(show(g(0)))\n  println(show(ok(\"lit\")))\n}\n"),
    ("push_loop_concat", "fn main() -> Unit = {\n  var xs: List[Int] = []\n  var i = 0\n  while i < 3 {\n    list.push(xs, i)\n    i = i + 1\n  }\n  println(int.to_string(list.len(xs)))\n}\n"),
    ("list", "fn main() -> Unit = {\n  let xs = [1, 2, 3]\n  let ys = list.reverse(xs)\n  println(int.to_string(list.len(ys)))\n}\n"),
    ("str_split", "fn main() -> Unit = {\n  let parts = string.split(\"a,b\", \",\")\n  println(parts[0])\n}\n"),
    ("option_string", "fn find(x: Int) -> String? = if x > 0 then some(\"p\" + int.to_string(x)) else none\n\nfn show(o: String?) -> String = match o {\n  some(s) => \"got \" + s,\n  none => \"none\",\n}\n\nfn main() -> Unit = {\n  println(show(find(3)))\n  println(show(find(-1)))\n  let d = find(0) ?? \"dflt\"\n  println(d)\n}\n"),
    ("result_record", "type P = { name: String, n: Int }\n\nfn mk(x: Int) -> Result[P, String] = if x > 0 then ok({ name: \"a\", n: x }) else err(\"neg\")\n\nfn say(r: Result[P, String]) -> String = match r {\n  ok(p) => p.name + int.to_string(p.n),\n  err(e) => e,\n}\n\nfn main() -> Unit = {\n  println(say(mk(2)))\n  println(say(mk(-2)))\n}\n"),
    ("value_floor", "import json\n\nfn mk(n: Int) -> Value = value.int(n)\n\neffect fn main() -> Unit = {\n  println(json.stringify(mk(7)))\n  println(json.stringify(value.string(\"hi\")))\n  let p = json.parse(\"{\\\"a\\\": [1, true]}\")!\n  println(json.stringify(p))\n}\n"),
    ("list_join_strings", "fn j(xs: List[String]) -> String = list.join(xs, \", \")\n\nfn main() -> Unit = {\n  let xs = [\"a\", \"b\", \"c\"]\n  println(list.join(xs, \"-\"))\n  println(j(xs))\n}\n"),
    ("result_int_int", "fn ck(x: Int) -> Result[Int, Int] = if x > 0 then ok(x) else err(0 - x)\n\nfn show(r: Result[Int, Int]) -> String = match r {\n  ok(v) => int.to_string(v),\n  err(e) => \"e\" + int.to_string(e),\n}\n\nfn main() -> Unit = {\n  println(show(ck(3)))\n  println(show(ck(-4)))\n}\n"),
    ("map_skv_ops", "fn total(m: Map[String, Int]) -> Int = {\n  var t = 0\n  for (_, v) in m {\n    t = t + v\n  }\n  t\n}\n\nfn main() -> Unit = {\n  var m = [\"a\": 1, \"b\": 2]\n  m = map.set(m, \"c\", 3)\n  m = map.remove(m, \"a\")\n  println(int.to_string(map.len(m)))\n  println(int.to_string(map.get(m, \"b\") ?? 0))\n  println(int.to_string(map.get(m, \"a\") ?? -1))\n  for (k, v) in m {\n    println(k + int.to_string(v))\n  }\n  println(int.to_string(total(m)))\n  println(list.join(map.keys(m), \",\"))\n}\n"),
    ("map_move_controls", "fn main() -> Unit = {\n  var m = [\"a\": 1]\n  var i = 0\n  while i < 3 {\n    let n = map.set(m, \"k\" + int.to_string(i), i)\n    if i == 1 then {\n      m = n\n    } else {\n      println(int.to_string(map.len(n)))\n    }\n    println(int.to_string(map.len(m)))\n    i = i + 1\n  }\n  var j = 0\n  while j < 2 {\n    let n2 = map.set(m, \"y\", j)\n    if j > 0 then {\n      println(int.to_string(map.get(m, \"y\") ?? -1))\n    } else {\n      println(int.to_string(map.len(m)))\n    }\n    m = n2\n    j = j + 1\n  }\n  println(int.to_string(map.len(m)))\n}\n"),
    ("one_string_list", "fn one(s: String) -> List[String] = [s]\n\nfn main() -> Unit = {\n  let xs = one(\"solo\")\n  println(xs[0])\n  println(int.to_string(list.len(xs)))\n}\n"),
    ("eprintln_line", "fn main() -> Unit = {\n  eprintln(\"warn \" + int.to_string(7))\n  println(int.to_string(1))\n}\n"),
    ("assert_abort_tail", "fn main() -> Unit = {\n  println(int.to_string(1))\n  assert(1 == 2)\n  println(int.to_string(2))\n}\n"),
    ("tail_self_accumulator", "fn count(n: Int, acc: Int) -> Int = if n == 0 then acc else count(n - 1, acc + 1)\n\nfn main() -> Unit = println(int.to_string(count(1500000, 0)))\n"),
    ("string_push_alias", "effect fn main() -> Unit = {\n  var s = \"start:\"\n  let t = s\n  var i = 0\n  var mid = \"\"\n  while i < 12 {\n    string.push(s, int.to_string(i))\n    if i == 5 then mid = s else ()\n    i = i + 1\n  }\n  println(t)\n  println(mid)\n  println(s)\n  var w = \"ab\"\n  string.push(w, w)\n  w = w + w\n  println(w)\n  var p = \"p\"\n  let q = p\n  var j = 0\n  while j < 5 {\n    p = p + \"-\"\n    j = j + 1\n  }\n  println(q)\n  println(p)\n}\n"),
    ("tail_accumulator_rebound_per_arm","fn go(n: Int, acc: String) -> String =\n  if n == 0 then acc\n  else if n % 2 == 0 then go(n - 1, acc + \"y\")\n  else go(n - 1, acc + \"x\")\n\nfn main() -> Unit = println(go(5, \"\"))\n"),
    ("floor_4006_shims", "fn main() -> Unit = {\n  println(bool.to_string(1 < 2))\n  println(bool.to_string(3 < 2))\n  println(string.replace(\"a-b-c\", \"-\", \"+\"))\n  println(string.replace(\"abc\", \"\", \"-\"))\n  println(string.slice(\"h\u{e9}llo w\u{f6}rld\", 1, 7))\n  println(string.slice(\"abc\", 2, 1))\n  println(string.slice(\"abc\", -3, 99))\n  println(int.to_string(int.pow(3, 5)))\n  println(int.to_string(int.pow(2, 64)))\n}\n"),
    ("floor_4006_shims_b", "fn main() -> Unit = {\n  println(bool.to_string(string.is_empty(\"\")))\n  println(bool.to_string(string.is_alpha(\"\u{e9}t\u{e9}\")))\n  println(bool.to_string(string.is_alpha(\"a1\")))\n  println(bool.to_string(string.is_alphanumeric(\"a1\")))\n  println(bool.to_string(string.is_alphanumeric(\"\")))\n  println(string.capitalize(\"\u{df}tra\u{df}e\"))\n  println(string.take(\"h\u{e9}llo\", 3))\n  println(string.take(\"ab\", 9))\n  println(int.to_string(float.to_bits(1.5)))\n  println(int.to_string(float.to_bits(0.0 / 0.0)))\n}\n"),
    ("str_list_reverse", "fn main() -> Unit = {\n  let parts = string.split(\"a,b\", \",\")\n  println(list.reverse(parts)[0])\n}\n"),
    ("top_let_consts", "let LIMIT = 10\nlet SCALE = LIMIT * 3 + 9223372036854775807\nlet HALF = 1.0 / 2.0\nlet NAME = \"almide\"\nfn main() -> Unit = {\n  println(int.to_string(LIMIT + SCALE))\n  println(float.to_string(HALF))\n  println(NAME)\n}\n"),
    ("unused_map_binding", "fn main() -> Unit = {\n  let unused: Map[String, Bool] = [:]\n  let flag: Bool = true\n  println(\"flag = ${flag}\")\n}\n"),
    ("list_option_fallback_float", "fn main() -> Unit = {\n  let base: List[Float] = [1.5, 2.25]\n  let picked: List[Float] = option.unwrap_or(some([-42.5, 0.0]), base)\n  println(\"picked = ${picked}\")\n  let ints: List[Int] = option.unwrap_or(some([42, 42]), [7])\n  println(\"ints = ${ints}\")\n}\n"),
    ("range_count_overflow_inclusive", "fn direct(a: Int, e: Int) -> Int = list.len(a...e)\nfn main() -> Unit = {\n  let top = 9223372036854775807\n  println(\"before\")\n  println(int.to_string(direct(top - 9223372036854775807, top)))\n}\n"),
    ("range_count_overflow_inclusive_full", "fn span(a: Int, e: Int) -> Int = {\n  let r = a...e\n  list.len(r)\n}\nfn main() -> Unit = {\n  let top = 9223372036854775807\n  println(\"before\")\n  println(int.to_string(span(0 - top - 1, top)))\n}\n"),
    ("range_head_map_count_overflow", "fn doubled(a: Int, e: Int) -> Int = list.len(list.range(a, e) |> list.map((x) => x * 2))\nfn main() -> Unit = {\n  let top = 9223372036854775807\n  println(\"before\")\n  println(int.to_string(doubled(0 - top - 1, top)))\n}\n"),
    ("range_head_fold_count_overflow", "fn walk(a: Int, e: Int) -> Int = a..<e |> list.fold(0, (acc, x) => acc + 100 / (x - a - 3))\nfn main() -> Unit = {\n  let top = 9223372036854775807\n  println(\"before\")\n  println(int.to_string(walk(0 - top - 1, top)))\n}\n"),
    ("range_head_fold_count_past_int_max", "fn count(a: Int, e: Int) -> Int = list.range(a, e) |> list.fold(0, (n, _x) => n + 1)\nfn main() -> Unit = {\n  let top = 9223372036854775807\n  println(int.to_string(count(0 - top - 1, 2147483648)))\n  println(int.to_string((0 - top - 1)..<top |> list.fold(0, (n, _x) => n + 1)))\n}\n"),
    ("range_head_fold_list_range_count_overflow", "fn walk(a: Int, e: Int) -> Int = list.range(a, e) |> list.fold(0, (acc, x) => acc + 100 / (x - a - 3))\nfn main() -> Unit = {\n  let top = 9223372036854775807\n  println(\"before\")\n  println(int.to_string(walk(0 - top, top)))\n}\n"),
    ("merge_same_binding_let", "fn main() -> Unit = {\n  let y0: Map[String, String] = [:]\n  let r1: Bool = map.contains(map.merge(y0, y0), \" nbsp \")\n  let r2: Int = 1\n  println(\"r2 = ${r2}\")\n}\n"),
    ("merge_same_binding_rebind", "fn main() -> Unit = {\n  var m = map.from_list([(\"a\" + int.to_string(1), \"x\"), (\"b\", \"y\")])\n  m = map.merge(m, m)\n  println(\"${map.len(m)}\")\n}\n"),
    ("merge_same_binding_tail_call", "fn go(m: Map[String, Int], n: Int) -> Map[String, Int] =\n  if n == 0 then m else go(map.merge(m, m), n - 1)\n\nfn main() -> Unit = {\n  let m = go(map.from_list([(\"k\" + int.to_string(1), 1)]), 3)\n  println(\"${map.len(m)}\")\n}\n"),
    ("merge_same_binding_fold_acc", "fn main() -> Unit = {\n  let m0 = map.from_list([(\"k\" + int.to_string(1), 1)])\n  let m = list.fold([1, 2, 3], m0, (acc, x) => map.merge(acc, acc))\n  println(\"${map.len(m)}\")\n}\n"),
    ("merge_same_binding_int_keys", "fn main() -> Unit = {\n  let m = map.from_list([(1, 2), (3, 4)])\n  println(\"${map.len(map.merge(m, m))}\")\n}\n"),
    ("set_union_same_binding", "fn main() -> Unit = {\n  let s = set.from_list([\"a\" + int.to_string(1), \"b\"])\n  println(\"${set.len(set.union(s, s))}\")\n}\n"),
    ("list_concat_same_binding", "fn main() -> Unit = {\n  let xs = [\"a\" + int.to_string(1), \"b\"]\n  println((xs + xs) |> list.join(\",\"))\n}\n"),
    ("str_concat_same_binding", "fn main() -> Unit = {\n  let s = \"ab\" + int.to_string(3)\n  println(s + s)\n}\n"),
    ("bytes_concat_same_binding", "fn main() -> Unit = {\n  let b = bytes.from_string(\"ab\" + int.to_string(3))\n  println(\"${bytes.len(b + b)}\")\n}\n"),
    ("user_fn_same_binding_twice", "fn both(a: List[String], b: List[String]) -> List[String] = a + b\n\nfn main() -> Unit = {\n  let xs = [\"a\" + int.to_string(1), \"b\"]\n  println(both(xs, xs) |> list.join(\",\"))\n}\n"),
];

#[test]
fn native_v1_matches_v0_byte_for_byte() {
    for (name, src) in CORPUS {
        let (v0_out, v0_code) = run_v0(name, src);
        let (v1_out, v1_code) = run_v1(name, src);
        assert_eq!(
            (v0_out.as_str(), v0_code),
            (v1_out.as_str(), v1_code),
            "native v1 diverges from v0 on `{name}`"
        );
    }
}

#[test]
fn float_literal_returns_cross_the_declared_abi_as_bits() {
    let src = "fn zero(n: Int) -> Float = if n <= 0 then -0.0 else zero(n - 1)\n\
               fn fraction(n: Int) -> Float = if n <= 0 then 0.1 else fraction(n - 1)\n\
               fn main() -> Unit = {\n\
                 println(int.to_string(float.to_bits(zero(4))))\n\
                 println(int.to_string(float.to_bits(fraction(4))))\n\
               }\n";
    let expected = ("-9223372036854775808\n4591870180066957722\n".to_string(), 0);
    assert_eq!(run_v0("float_return_bits_v0", src), expected);
    assert_eq!(run_v1("float_return_bits_v1", src), expected);
}

#[test]
fn divzero_abort_matches_v0() {
    let src = "fn main() -> Unit = {\n  let a = 10\n  let b = 0\n  println(int.to_string(a / b))\n}\n";
    let dir = scratch("divzero_v0");
    let file = dir.join("prog.almd");
    std::fs::write(&file, src).unwrap();
    let v0 = Command::new(almide()).args(["run", "--no-verified", file.to_str().unwrap()]).env("ALMIDE_NO_VERIFIED_OK", "1").output().unwrap();
    let rust = almide_mir::pipeline::try_render_rust_source(src).expect("in subset");
    let rs = dir.join("prog.rs");
    let bin = dir.join("prog_bin");
    std::fs::write(&rs, &rust).unwrap();
    let rc = Command::new("rustc").args(["--edition", "2021", "-O", "-o", bin.to_str().unwrap(), rs.to_str().unwrap()]).output().unwrap();
    assert!(rc.status.success(), "{}", String::from_utf8_lossy(&rc.stderr));
    let v1 = Command::new(&bin).output().unwrap();
    assert_eq!(v0.status.code(), v1.status.code(), "divzero exit code diverges");
    assert_eq!(
        String::from_utf8_lossy(&v0.stdout),
        String::from_utf8_lossy(&v1.stdout),
        "divzero stdout diverges"
    );
    let v0_err: String = String::from_utf8_lossy(&v0.stderr)
        .lines()
        .filter(|l| !l.starts_with("[almide] ALMIDE_"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(v0_err, String::from_utf8_lossy(&v1.stderr), "divzero stderr diverges");
}

#[test]
fn v0_mutual_tail_recursion_survives_opt_level_0() {
    let src = "fn ping(n: Int, acc: Int) -> Int = if n == 0 then acc else pong(n - 1, acc + 1)\n\nfn pong(n: Int, acc: Int) -> Int = if n == 0 then acc else ping(n - 1, acc + 2)\n\nfn main() -> Unit = println(int.to_string(ping(1000000, 0)))\n";
    let dir = scratch("v0_mutual_opt0");
    let file = dir.join("prog.almd");
    std::fs::write(&file, src).unwrap();
    let emitted = Command::new(almide())
        .args([file.to_str().unwrap(), "--target", "rust"])
        .output()
        .expect("almide emit");
    assert!(emitted.status.success(), "emit failed: {}", String::from_utf8_lossy(&emitted.stderr));
    let rust = String::from_utf8_lossy(&emitted.stdout).into_owned();
    assert!(
        rust.contains("__mutual_tco"),
        "the mutual-SCC dispatcher is missing from the v0 emission"
    );
    let rs = dir.join("prog.rs");
    let bin = dir.join("prog_bin");
    std::fs::write(&rs, &rust).unwrap();
    let rc = Command::new("rustc")
        .args(["--edition", "2021", "-C", "opt-level=0", "-o", bin.to_str().unwrap(), rs.to_str().unwrap()])
        .output()
        .expect("rustc");
    assert!(rc.status.success(), "rustc rejected the emission:\n{}", String::from_utf8_lossy(&rc.stderr));
    let out = Command::new(&bin).output().expect("run");
    assert_eq!(out.status.code(), Some(0), "opt-0 run failed (stack overflow?): {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1500000\n");
}

#[test]
fn out_of_subset_walls_honestly() {
    let walls = [
        ("c_region_return", "import ffi\n\n@extern(c, \"c\", \"malloc\")\n@region(len = n, release = \"free\")\nfn c_malloc(n: Int) -> Region = _\nfn main() -> Unit = println(\"${ffi.len(c_malloc(8))}\")\n"),
    ];
    for (name, src) in walls {
        let refusal = almide_mir::pipeline::try_render_rust_source(src)
            .expect_err(&format!("`{name}` should refuse the unsupported foreign Region"));
        assert!(refusal.to_string().contains("foreign Region needs its loan/release adapter"), "{name}: {refusal}");
    }
}
