use std::process::Command;

const LOOP_IN_ARM: &str = r##"fn is_sym(ts: List[String], p: Int, s: String) -> Bool = (list.get(ts, p) ?? "") == s

fn expect(ts: List[String], p: Int, s: String) -> Result[Int, String] =
  if is_sym(ts, p, s) then ok(p + 1) else err("expected " + s)

fn ident(ts: List[String], p: Int) -> Result[(String, Int), String] =
  match list.get(ts, p) {
    some(t) => if t == "(" or t == ")" or t == "," then err("expected a name") else ok((t, p + 1)),
    none => err("eof"),
  }

fn show(r: Result[(List[String], Int), String]) -> String =
  match r {
    ok((xs, p)) => "${list.join(xs, "+")} ${int.to_string(p)}",
    err(e) => e,
  }

fn spec(ts: List[String], p: Int) -> Result[(List[String], Int), String] = {
  var names: List[String] = []
  var q = p
  if is_sym(ts, q, "(") then {
    q = q + 1
    var going = not is_sym(ts, q, ")")
    if not going then {
      q = q + 1
    } else ()
    while going {
      let (x, q1) = ident(ts, q)!
      list.push(names, x)
      q = q1
      if is_sym(ts, q, ",") then {
        q = q + 1
      } else {
        q = expect(ts, q, ")")!
        going = false
      }
    }
  } else ()
  ok((names, q))
}

fn main() -> Unit = {
  println(show(spec(["(", "a", ",", "b", ")"], 0)))
  println(show(spec(["(", ")"], 0)))
  println(show(spec(["x"], 0)))
  println(show(spec(["(", "a", "b"], 0)))
  println(show(spec(["(", "a", ",", ")"], 0)))
  var total = 0
  let us = ["(", "a", ",", "b", ",", "c", ")", "d"]
  for i in 0..<100000 {
    total = total + (match spec(us, (i % 2) * 7) {
      ok((xs, p)) => list.len(xs) + p,
      err(_) => 1,
    })
  }
  println(int.to_string(total))
}
"##;

const LOOP_IN_ARM_STDOUT: &str = "a+b 5\n 2\n 0\nexpected )\nexpected a name\n850000\n";

const DESTRUCTURE_IN_ARM: &str = r##"fn is_sym(ts: List[String], p: Int, s: String) -> Bool = (list.get(ts, p) ?? "") == s

fn expect(ts: List[String], p: Int, s: String) -> Result[Int, String] =
  if is_sym(ts, p, s) then ok(p + 1) else err("expected " + s)

fn ident(ts: List[String], p: Int) -> Result[(String, Int), String] =
  match list.get(ts, p) {
    some(t) => if t == "(" or t == ")" or t == "," then err("expected a name") else ok((t, p + 1)),
    none => err("eof"),
  }

fn show(r: Result[(List[String], Int), String]) -> String =
  match r {
    ok((xs, p)) => "${list.join(xs, "+")} ${int.to_string(p)}",
    err(e) => e,
  }

fn spec(ts: List[String], p: Int) -> Result[(List[String], Int), String] = {
  var names: List[String] = []
  var q = p
  if is_sym(ts, q, "(") then {
    let (x, q1) = ident(ts, q + 1)!
    list.push(names, x)
    q = q1
  } else ()
  ok((names, q))
}

fn main() -> Unit = {
  println(show(spec(["(", "a", ",", "b", ")"], 0)))
  println(show(spec(["(", ")"], 0)))
  println(show(spec(["x"], 0)))
  println(show(spec(["(", "a", "b"], 0)))
  println(show(spec(["(", "a", ",", ")"], 0)))
}
"##;

const DESTRUCTURE_IN_ARM_STDOUT: &str = "a 2\nexpected a name\n 0\na 2\na 2\n";

const UNADMITTED_IN_ARM: &str = r##"fn is_sym(ts: List[String], p: Int, s: String) -> Bool = (list.get(ts, p) ?? "") == s

fn expect(ts: List[String], p: Int, s: String) -> Result[Int, String] =
  if is_sym(ts, p, s) then ok(p + 1) else err("expected " + s)

fn ident(ts: List[String], p: Int) -> Result[(String, Int), String] =
  match list.get(ts, p) {
    some(t) => if t == "(" or t == ")" or t == "," then err("expected a name") else ok((t, p + 1)),
    none => err("eof"),
  }

fn show(r: Result[(List[String], Int), String]) -> String =
  match r {
    ok((xs, p)) => "${list.join(xs, "+")} ${int.to_string(p)}",
    err(e) => e,
  }

fn rows(ts: List[String], p: Int) -> Result[List[List[Int]], String] =
  if is_sym(ts, p, "a") then ok([[p, p + 1]]) else err("expected rows")

fn spec(ts: List[String], p: Int) -> Result[(List[String], Int), String] = {
  var names: List[String] = []
  var q = p
  if is_sym(ts, q, "(") then {
    let ns = rows(ts, q + 1)!
    list.push(names, int.to_string(list.len(ns)))
    q = q + 2
  } else ()
  ok((names, q))
}

fn main() -> Unit = {
  println(show(spec(["(", "a", ",", "b", ")"], 0)))
  println(show(spec(["(", ")"], 0)))
  println(show(spec(["x"], 0)))
  println(show(spec(["(", "a", "b"], 0)))
  println(show(spec(["(", "a", ",", ")"], 0)))
}
"##;

const UNADMITTED_IN_ARM_STDOUT: &str = "1 2\nexpected rows\n 0\n1 2\n1 2\n";

const CONTROL: &str = r##"fn is_sym(ts: List[String], p: Int, s: String) -> Bool = (list.get(ts, p) ?? "") == s

fn expect(ts: List[String], p: Int, s: String) -> Result[Int, String] =
  if is_sym(ts, p, s) then ok(p + 1) else err("expected " + s)

fn ident(ts: List[String], p: Int) -> Result[(String, Int), String] =
  match list.get(ts, p) {
    some(t) => if t == "(" or t == ")" or t == "," then err("expected a name") else ok((t, p + 1)),
    none => err("eof"),
  }

fn show(r: Result[(List[String], Int), String]) -> String =
  match r {
    ok((xs, p)) => "${list.join(xs, "+")} ${int.to_string(p)}",
    err(e) => e,
  }

fn spec(ts: List[String], p: Int) -> Result[(List[String], Int), String] = {
  var names: List[String] = []
  var q = p
  if is_sym(ts, q, "(") then {
    let q1 = expect(ts, q + 1, "a")!
    list.push(names, "a")
    q = q1
  } else ()
  var going = is_sym(ts, q, ",")
  while going {
    let (x, q1) = ident(ts, q + 1)!
    list.push(names, x)
    q = q1
    going = is_sym(ts, q, ",")
  }
  ok((names, q))
}

fn main() -> Unit = {
  println(show(spec(["(", "a", ",", "b", ")"], 0)))
  println(show(spec(["(", ")"], 0)))
  println(show(spec(["x"], 0)))
  println(show(spec(["(", "a", "b"], 0)))
  println(show(spec(["(", "a", ",", ")"], 0)))
}
"##;

const CONTROL_STDOUT: &str = "a+b 4\nexpected a\n 0\na 2\nexpected a name\n";

const VALUE_IN_ARM: &str = r##"type Box = { v: Int, k: Int }

fn mk(n: Int) -> Result[Int, String] =
  if n > 0 then ok(n) else err("no " + int.to_string(n))

fn twice(v: Int) -> Int = v * 2

fn note(k: Int) -> Unit = println("note " + int.to_string(k))

fn show(r: Result[Int, String]) -> String =
  match r {
    ok(k) => "ok " + int.to_string(k),
    err(e) => "err " + e,
  }

fn in_operand(c: Bool, n: Int) -> Result[Int, String] = {
  var q = 0
  if c then {
    q = q + twice(mk(n)!)
  } else ()
  println("after operand")
  ok(q)
}

fn in_argument(c: Bool, n: Int) -> Result[Int, String] = {
  var q = 1
  if c then {
    note(twice(mk(n)!))
  } else {
    q = q + 7
  }
  println("after argument")
  ok(q)
}

fn in_list(c: Bool, n: Int) -> Result[Int, String] = {
  var q = 0
  match c {
    true => {
      let xs = [mk(n)!, mk(1)!]
      q = q + list.len(xs)
    },
    false => (),
  }
  println("after list")
  ok(q)
}

fn in_condition(c: Bool, n: Int) -> Result[Int, String] = {
  var q = 0
  if c then {
    if twice(mk(n)!) > 100 then {
      q = q + 1
    } else ()
    q = q + 2
  } else ()
  println("after condition")
  ok(q)
}

fn in_text(c: Bool, n: Int) -> Result[Int, String] = {
  if c then {
    println("v ${int.to_string(twice(mk(n)!))}")
  } else ()
  println("after text")
  ok(0)
}

fn in_field(c: Bool, n: Int) -> Result[Int, String] = {
  var q = 0
  if c then {
    let b = Box { v: mk(n)!, k: 1 }
    q = q + b.v + b.k
  } else ()
  println("after field")
  ok(q)
}

fn main() -> Unit = {
  for n in [3, 0] {
    println(show(in_operand(true, n)))
    println(show(in_argument(true, n)))
    println(show(in_list(true, n)))
    println(show(in_condition(true, n)))
    println(show(in_text(true, n)))
    println(show(in_field(true, n)))
  }
  println(show(in_operand(false, 0)))
  println(show(in_argument(false, 0)))
}
"##;

const VALUE_IN_ARM_STDOUT: &str = "after operand\nok 6\nnote 6\nafter argument\nok 1\nafter list\nok 2\nafter condition\nok 2\nv 6\nafter text\nok 0\nafter field\nok 4\nerr no 0\nerr no 0\nerr no 0\nerr no 0\nerr no 0\nerr no 0\nafter operand\nok 0\nafter argument\nok 8\n";

const BARE_BLOCK: &str = r##"fn chk(n: Int) -> Result[Unit, String] =
  if n > 0 then ok(()) else err("no " + int.to_string(n))

fn show(r: Result[Int, String]) -> String =
  match r {
    ok(k) => "ok " + int.to_string(k),
    err(e) => "err " + e,
  }

fn in_block(n: Int) -> Result[Int, String] = {
  {
    chk(n)!
    println("in block")
  }
  println("after block")
  ok(1)
}

fn main() -> Unit = {
  println(show(in_block(2)))
  println(show(in_block(0)))
}
"##;

const BARE_BLOCK_STDOUT: &str = "in block\nafter block\nok 1\nerr no 0\n";

const BLOCK_ENDING_BRANCH: &str = r##"fn chk(n: Int) -> Result[Unit, String] =
  if n > 0 then ok(()) else err("no " + int.to_string(n))

fn mk(n: Int) -> Result[Int, String] =
  if n > 0 then ok(n) else err("no " + int.to_string(n))

fn show(r: Result[Int, String]) -> String =
  match r {
    ok(k) => "ok " + int.to_string(k),
    err(e) => "err " + e,
  }

fn in_branch_ending_a_block(c: Bool, n: Int) -> Result[Int, String] = {
  var q = 0
  {
    println("in block")
    if c then {
      q = q + mk(n)!
      chk(n - 1)!
    } else ()
  }
  println("after block")
  ok(q)
}

fn main() -> Unit = {
  println(show(in_branch_ending_a_block(true, 2)))
  println(show(in_branch_ending_a_block(true, 1)))
  println(show(in_branch_ending_a_block(true, 0)))
  println(show(in_branch_ending_a_block(false, 0)))
}
"##;

const BLOCK_ENDING_BRANCH_STDOUT: &str =
    "in block\nafter block\nok 2\nin block\nerr no 0\nin block\nerr no 0\nin block\nafter block\nok 0\n";

fn runs(name: &str, src: &str, stdout: &str, unwalled: bool) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join(format!("{name}.almd"));
    std::fs::write(&file, src).expect("source");
    for extra in [&[][..], &["--target", "wasm"][..]] {
        let run = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").arg(&file).args(extra)
            .env("ALMIDE_CERTIFY_OWNERSHIP", "fail").env("ALMIDE_VERBOSE", "1")
            .current_dir(dir.path()).output().expect("almide run");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{name} {extra:?}: {stderr}");
        assert!(!unwalled || !stderr.contains("walled"), "{name} {extra:?} fell back: {stderr}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), stdout, "{name} {extra:?}");
    }
}

#[test]
fn a_loop_that_propagates_inside_a_branch_arm_renders_and_propagates() {
    runs("loop_in_arm", LOOP_IN_ARM, LOOP_IN_ARM_STDOUT, true);
}

#[test]
fn a_destructuring_unwrap_in_a_branch_arm_propagates_its_error() {
    runs("destructure_in_arm", DESTRUCTURE_IN_ARM, DESTRUCTURE_IN_ARM_STDOUT, true);
}

#[test]
fn an_unadmitted_unwrap_in_a_branch_arm_never_drops_its_error() {
    runs("unadmitted_in_arm", UNADMITTED_IN_ARM, UNADMITTED_IN_ARM_STDOUT, false);
}

#[test]
fn a_scalar_unwrap_in_an_arm_and_a_loop_in_the_body_run_as_before() {
    runs("arm_propagation_control", CONTROL, CONTROL_STDOUT, true);
}

#[test]
fn a_propagation_inside_a_value_of_a_branch_arm_propagates_its_error() {
    runs("value_in_arm", VALUE_IN_ARM, VALUE_IN_ARM_STDOUT, true);
}

#[test]
fn a_bare_block_statement_propagates_its_error() {
    runs("bare_block", BARE_BLOCK, BARE_BLOCK_STDOUT, true);
}

#[test]
fn a_branch_ending_a_bare_block_statement_propagates_its_error() {
    runs("block_ending_branch", BLOCK_ENDING_BRANCH, BLOCK_ENDING_BRANCH_STDOUT, true);
}
