use almide::lexer::Lexer;
use almide::parser::Parser;
use almide::canonicalize;
use almide::check::Checker;
use almide::diagnostic::Level;

fn check(input: &str) -> Vec<(Level, String)> {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.diagnostics = canon.diagnostics;
    let diags = checker.infer_program(&mut prog);
    diags.into_iter().map(|d| (d.level, d.message)).collect()
}

fn check_with_hints(input: &str) -> Vec<(Level, String, String)> {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.diagnostics = canon.diagnostics;
    let diags = checker.infer_program(&mut prog);
    diags.into_iter().map(|d| (d.level, d.message, d.hint)).collect()
}

fn error_hints(input: &str) -> Vec<String> {
    check_with_hints(input)
        .into_iter()
        .filter(|(l, _, _)| *l == Level::Error)
        .map(|(_, _, h)| h)
        .collect()
}

fn errors(input: &str) -> Vec<String> {
    check(input)
        .into_iter()
        .filter(|(l, _)| *l == Level::Error)
        .map(|(_, m)| m)
        .collect()
}

#[allow(dead_code)]
fn warnings(input: &str) -> Vec<String> {
    check(input)
        .into_iter()
        .filter(|(l, _)| *l == Level::Warning)
        .map(|(_, m)| m)
        .collect()
}

fn has_no_errors(input: &str) {
    let errs = errors(input);
    assert!(errs.is_empty(), "expected no errors, got: {:?}", errs);
}

/// #4519 (ADR-0031 amendment A1c): `returns: address` is declared, never
/// inferred, and means something only on a fn returning a Region; on any
/// other return check refuses it (E090).
#[test]
fn returns_address_on_a_non_region_return_is_refused() {
    let errs = errors("@export(wasm, \"count\", returns: address)\nfn count() -> Int = 3\n");
    assert!(
        errs.iter().any(|e| e.contains("`returns: address` needs a Region return, and the return type is Int")),
        "{errs:?}"
    );
    has_no_errors("@export(wasm, \"count\")\nfn count() -> Int = 3\n");
}

// ---- Valid programs ----

#[test]
fn check_simple_fn() {
    has_no_errors("fn add(a: Int, b: Int) -> Int = a + b");
}

#[test]
fn check_effect_fn() {
    has_no_errors("effect fn main() -> Result[Unit, String] = ok(())");
}

#[test]
fn check_let_binding() {
    has_no_errors("fn f() -> Int = {\n  let x = 1\n  x + 2\n}");
}

#[test]
fn check_var_binding() {
    has_no_errors("fn f() -> Int = {\n  var x = 1\n  x = 2\n  x\n}");
}

#[test]
fn check_if_expr() {
    has_no_errors("fn abs(n: Int) -> Int = if n < 0 then 0 - n else n");
}

#[test]
fn check_match_option() {
    has_no_errors("fn f(x: Option[Int]) -> Int = match x {\n  some(v) => v\n  none => 0\n}");
}

#[test]
fn check_list_literal() {
    has_no_errors("fn f() -> List[Int] = [1, 2, 3]");
}

#[test]
fn check_tuple() {
    has_no_errors("fn f() -> (Int, String) = (1, \"x\")");
}

#[test]
fn check_lambda() {
    has_no_errors("fn f() -> fn(Int) -> Int = (x) => x + 1");
}

#[test]
fn check_string_interpolation() {
    has_no_errors("fn greet(name: String) -> String = \"hello ${name}\"");
}

#[test]
fn check_ok_err() {
    has_no_errors("fn f() -> Result[Int, String] = ok(42)");
    has_no_errors("fn f() -> Result[Int, String] = err(\"bad\")");
}

#[test]
fn check_variant_type() {
    has_no_errors("type Color =\n  | Red\n  | Green\n  | Blue\nfn f() -> Color = Red");
}

#[test]
fn check_variant_match() {
    has_no_errors(
        "type Color =\n  | Red\n  | Green\n  | Blue\nfn name(c: Color) -> String = match c {\n  Red => \"red\"\n  Green => \"green\"\n  Blue => \"blue\"\n}"
    );
}

#[test]
fn check_variant_with_payload() {
    has_no_errors(
        "type Shape =\n  | Circle(Float)\n  | Rect(Float, Float)\nfn area(s: Shape) -> Float = match s {\n  Circle(r) => r * r\n  Rect(w, h) => w * h\n}"
    );
}

#[test]
fn check_record_type() {
    has_no_errors("type Point = { x: Int, y: Int }\nfn origin() -> Point = { x: 0, y: 0 }");
}

#[test]
fn check_for_in_loop() {
    has_no_errors(
        "effect fn main() -> Result[Unit, String] = {\n  for x in [1, 2, 3] {\n    println(int.to_string(x))\n  }\n  ok(())\n}"
    );
}

#[test]
fn check_pipe_operator() {
    has_no_errors("fn f(xs: List[Int]) -> List[Int] = xs |> list.filter((x) => x > 0)");
}

#[test]
fn check_range() {
    has_no_errors("fn f() -> List[Int] = 0..<5");
}

#[test]
fn check_test_block() {
    has_no_errors("test \"basic\" {\n  assert(1 == 1)\n}");
}

#[test]
fn check_list_concat() {
    has_no_errors("fn f() -> List[Int] = [1, 2] + [3, 4]");
}

#[test]
fn check_string_concat() {
    has_no_errors("fn f() -> String = \"hello\" + \" world\"");
}

#[test]
fn check_boolean_operators() {
    has_no_errors("fn f(a: Bool, b: Bool) -> Bool = a and b or not a");
}

#[test]
fn check_comparison_operators() {
    has_no_errors("fn f(a: Int, b: Int) -> Bool = a < b");
    has_no_errors("fn f(a: Int, b: Int) -> Bool = a <= b");
    has_no_errors("fn f(a: Int, b: Int) -> Bool = a > b");
    has_no_errors("fn f(a: Int, b: Int) -> Bool = a >= b");
    has_no_errors("fn f(a: Int, b: Int) -> Bool = a == b");
    has_no_errors("fn f(a: Int, b: Int) -> Bool = a != b");
}

#[test]
fn check_float_arithmetic() {
    has_no_errors("fn f(a: Float, b: Float) -> Float = a + b");
    has_no_errors("fn f(a: Float, b: Float) -> Float = a - b");
    has_no_errors("fn f(a: Float, b: Float) -> Float = a * b");
    has_no_errors("fn f(a: Float, b: Float) -> Float = a / b");
}

#[test]
fn check_unit_return() {
    has_no_errors("fn f() -> Unit = ()");
}

#[test]
fn check_none_literal() {
    has_no_errors("fn f() -> Option[Int] = none");
}

#[test]
fn check_some_literal() {
    has_no_errors("fn f() -> Option[Int] = some(42)");
}

// ---- More valid programs ----

#[test]
fn check_member_access() {
    has_no_errors("type Point = { x: Int, y: Int }\nfn f(p: Point) -> Int = p.x");
}

#[test]
fn check_spread_record() {
    has_no_errors("type Point = { x: Int, y: Int }\nfn f(p: Point) -> Point = { ...p, x: 1 }");
}

// #3358: an updated field takes the base record's declared field type, so an
// empty `[]` has its element type and a mistyped value is rejected.
#[test]
fn check_spread_record_empty_list_takes_field_type() {
    has_no_errors("type R = { name: String, rows: List[Int] }\nfn f(r: R) -> R = { ...r, rows: [] }");
}

#[test]
fn check_spread_record_empty_list_in_generic_record() {
    has_no_errors("type Box[T] = { items: List[T], tag: String }\nfn f(b: Box[Int]) -> Box[Int] = { ...b, items: [] }");
}

#[test]
fn check_spread_record_rejects_mistyped_field() {
    let errs = errors("type R = { name: String, rows: List[Int] }\nfn f(r: R) -> R = { ...r, rows: [\"x\"] }");
    assert!(!errs.is_empty(), "expected a type error for a String list in a List[Int] field");
}

#[test]
fn check_index_access() {
    has_no_errors("fn f(xs: List[Int]) -> Int = xs[0]");
}

#[test]
fn check_tuple_access() {
    has_no_errors("fn f(p: (Int, String)) -> Int = p.0");
}

#[test]
fn check_nested_match() {
    has_no_errors("fn f(x: Option[Option[Int]]) -> Int = match x {\n  some(some(v)) => v\n  _ => 0\n}");
}

#[test]
fn check_guard_stmt() {
    has_no_errors("fn f(x: Int) -> Int = {\n  guard x > 0 else 0\n  x\n}");
}

#[test]
fn sized_return_tail_literal_faces_the_range_check() {
    // #3060: the declared return narrows a tail literal in lowering, so a
    // literal it cannot hold is E024 at check time, not a rustc rejection.
    for src in [
        "fn f(n: Int) -> Int8 = if n > 0 then 300 else 1",
        "fn f(n: Int) -> Option[UInt8] = if n > 0 then some(256) else none",
        "fn f(n: Int) -> Result[String, Int16] = if n > 0 then ok(\"a\") else err(40000)",
        "effect fn f(n: Int) -> Int16 = { if n > 0 then ok(40000) else 1 }",
        "effect fn f(n: Int) -> UInt8 = { -1 }",
        "fn f() -> Int32 = { let g: (Int) -> Int8 = (x) => 128\n  0 }",
    ] {
        let errs = errors(src);
        assert!(errs.iter().any(|e| e.contains("out of range")), "{src}: expected E024, got {errs:?}");
    }
    has_no_errors("fn f(n: Int) -> UInt8 = if n > 0 then 255 else 0");
}

#[test]
fn check_guard_unit_else_fits_only_a_unit_return() {
    // #3042: a Unit else returns `()` from the fn — accepted by an effect fn
    // returning Unit (loop or not), refused by one returning Int, exactly as
    // a pure fn refuses it.
    let loop_body = "  for x in xs {\n    guard x > 0 else ()\n    println(\"${x}\")\n  }\n";
    has_no_errors(&format!("effect fn f(xs: List[Int]) -> Unit = {{\n{loop_body}}}"));
    has_no_errors(&format!("fn f(xs: List[Int]) -> Unit = {{\n{loop_body}}}"));
    for head in ["effect fn f(xs: List[Int]) -> Int", "fn f(xs: List[Int]) -> Int"] {
        let errs = errors(&format!("{head} = {{\n{loop_body}  0\n}}"));
        assert!(
            errs.iter().any(|e| e.contains("guard else") && e.contains("Int") && e.contains("Unit")),
            "{head}: expected a guard-else Int/Unit mismatch, got {errs:?}"
        );
    }
}

#[test]
fn check_guard_block_else_ending_in_a_jump_leaves_the_loop() {
    // #3115: `else { …; continue }` / `else { …; break }` leaves the loop like
    // the bare jump, so it is not typed against the fn's return — in Unit and
    // non-Unit, pure and effect fns alike. A block that does NOT end in a jump
    // is still the fn's return value and still has to fit it.
    for jump in ["continue", "break"] {
        let body = format!(
            "  var n = 0\n  for x in xs {{\n    guard x > 0 else {{\n      println(\"skip\")\n      {jump}\n    }}\n    n = n + x\n  }}\n"
        );
        for head in [
            "fn f(xs: List[Int]) -> Int",
            "effect fn f(xs: List[Int]) -> Int",
            "fn f(xs: List[Int]) -> String",
        ] {
            let tail = if head.ends_with("String") { "\"${n}\"" } else { "n" };
            has_no_errors(&format!("{head} = {{\n{body}  {tail}\n}}"));
        }
        has_no_errors(&format!("fn f(xs: List[Int]) -> Unit = {{\n{body}  println(\"${{n}}\")\n}}"));
        has_no_errors(&format!(
            "effect fn f(xs: List[Int]) -> Result[Int, String] = {{\n{body}  ok(n)\n}}"
        ));
    }
    has_no_errors(
        "effect fn f(xs: List[Int]) -> Result[Int, String] = {\n  var n = 0\n  for x in xs {\n    guard x >= 0 else {\n      println(\"neg\")\n      err(\"negative\")!\n    }\n    n = n + x\n  }\n  ok(n)\n}",
    );
    let errs = errors(
        "fn f(xs: List[Int]) -> Int = {\n  var n = 0\n  for x in xs {\n    guard x > 0 else {\n      println(\"no jump\")\n    }\n    n = n + x\n  }\n  n\n}",
    );
    assert!(
        errs.iter().any(|e| e.contains("guard else") && e.contains("Int") && e.contains("Unit")),
        "a block else with no jump is the fn's return: expected the Int/Unit mismatch, got {errs:?}"
    );
}

#[test]
fn check_impl_block() {
    has_no_errors("type Greeter = { name: String }\nimpl Greeter {\n  fn greet(self: Greeter) -> String = self.name\n}");
}

#[test]
fn check_int_modulo() {
    has_no_errors("fn f(a: Int, b: Int) -> Int = a % b");
}

#[test]
fn check_mixed_int_float_arithmetic() {
    let errs = errors("fn f(a: Int, b: Float) -> Float = a + b");
    assert_eq!(errs, ["operator '+' is not defined for Int and Float"]);
    has_no_errors("fn f(a: Int, b: Float) -> Float = float.from(a) + b");
}

#[test]
fn check_map_type() {
    has_no_errors("fn f(m: Map[String, Int]) -> Map[String, Int] = m");
}

#[test]
fn check_lambda_as_arg() {
    has_no_errors("fn apply(f: fn(Int) -> Int, x: Int) -> Int = f(x)\nfn g() -> Int = apply((x) => x + 1, 5)");
}

#[test]
fn check_string_interpolation_complex() {
    has_no_errors("fn f(name: String, age: Int) -> String = \"${name} is ${int.to_string(age)}\"");
}

#[test]
fn check_equality_on_strings() {
    has_no_errors("fn f(a: String, b: String) -> Bool = a == b");
}

#[test]
fn check_equality_on_bools() {
    has_no_errors("fn f(a: Bool, b: Bool) -> Bool = a == b");
}

#[test]
fn check_multiple_let_bindings() {
    has_no_errors("fn f() -> Int = {\n  let a = 1\n  let b = 2\n  let c = 3\n  a + b + c\n}");
}

#[test]
fn check_nested_if() {
    has_no_errors("fn f(x: Int) -> Int = if x > 0 then if x > 10 then 2 else 1 else 0");
}

#[test]
fn check_match_with_wildcard() {
    has_no_errors("fn f(x: Int) -> String = match x {\n  0 => \"zero\"\n  1 => \"one\"\n  _ => \"other\"\n}");
}

#[test]
fn check_for_in_range() {
    has_no_errors("effect fn main() -> Result[Unit, String] = {\n  for i in 0..<10 {\n    println(int.to_string(i))\n  }\n  ok(())\n}");
}

#[test]
fn check_chained_pipe() {
    has_no_errors("fn f(xs: List[Int]) -> List[Int] = xs |> list.filter((x) => x > 0) |> list.map((x) => x * 2)");
}

// ---- Type error messages ----

#[test]
fn check_string_plus_is_concat() {
    // + on String is now concat, not an error
    has_no_errors("fn f(a: String, b: String) -> String = a + b");
}

#[test]
fn check_and_on_non_bool_error() {
    let errs = errors("fn f(a: Int, b: Int) -> Bool = a and b");
    assert!(!errs.is_empty());
    assert!(errs[0].contains("Bool"), "should mention Bool requirement, got: {}", errs[0]);
}

#[test]
fn check_or_on_non_bool_error() {
    let errs = errors("fn f(a: Int, b: Int) -> Bool = a or b");
    assert!(!errs.is_empty());
}

#[test]
fn check_concat_mismatch_error() {
    // ++ is removed, produces error
    let errs = errors("fn f(a: Int, b: Int) -> Int = a ++ b");
    assert!(!errs.is_empty());
}

#[test]
fn check_wrong_arg_type() {
    let errs = errors("fn add(a: Int, b: Int) -> Int = a + b\nfn f() -> Int = add(\"hello\", 1)");
    assert!(!errs.is_empty(), "should report arg type mismatch");
}

#[test]
fn check_assign_to_param() {
    let errs = errors("fn f(x: Int) -> Int = {\n  x = 2\n  x\n}");
    assert!(!errs.is_empty(), "should report assignment to parameter");
}

#[test]
fn check_undefined_function() {
    let errs = errors("fn f() -> Int = nonexistent()");
    assert!(!errs.is_empty(), "should report undefined function");
}

// ---- Stdlib edge cases ----

#[test]
fn check_stdlib_string_trim() {
    has_no_errors("fn f(s: String) -> String = string.trim(s)");
}

#[test]
fn check_stdlib_string_split() {
    has_no_errors("fn f(s: String) -> List[String] = string.split(s, \",\")");
}

#[test]
fn check_stdlib_list_fold() {
    has_no_errors("fn f(xs: List[Int]) -> Int = list.fold(xs, 0, (acc, x) => acc + x)");
}

#[test]
fn check_stdlib_list_reduce() {
    has_no_errors("fn f(xs: List[Int]) -> Option[Int] = list.reduce(xs, (a, b) => a + b)");
}

#[test]
fn check_stdlib_list_len() {
    has_no_errors("fn f(xs: List[Int]) -> Int = list.len(xs)");
}

#[test]
fn check_stdlib_float_to_string() {
    has_no_errors("fn f(n: Float) -> String = float.to_string(n)");
}

// ---- Type errors ----

#[test]
fn check_type_mismatch_return() {
    let errs = errors("fn f() -> Int = \"hello\"");
    assert!(!errs.is_empty(), "should report type mismatch");
}

#[test]
fn check_undefined_variable() {
    let errs = errors("fn f() -> Int = x");
    assert!(!errs.is_empty(), "should report undefined variable");
}

#[test]
fn check_wrong_argument_count() {
    let errs = errors("fn add(a: Int, b: Int) -> Int = a + b\nfn f() -> Int = add(1)");
    assert!(!errs.is_empty(), "should report wrong argument count");
}

#[test]
fn check_int_plus_string() {
    let errs = errors("fn f(a: Int, b: String) -> Int = a + b");
    assert!(!errs.is_empty(), "should report type mismatch on +");
}

#[test]
fn check_assign_to_let() {
    let errs = errors("fn f() -> Int = {\n  let x = 1\n  x = 2\n  x\n}");
    assert!(!errs.is_empty(), "should report assignment to immutable");
}

#[test]
fn check_index_assign_to_module_let() {
    // A module-level `let g` is immutable just like a local `let`: index-assigning
    // its contents must be rejected (E009), not silently slip through to a codegen
    // error. `lookup_var` only sees locals, so this exercises the `top_lets` arm.
    let errs = errors("let g: List[Int] = [1, 2, 3]\neffect fn main() -> Unit = {\n  g[0] = 9\n}");
    assert!(errs.iter().any(|e| e.contains("immutable binding 'g'")),
        "module-level `let g` index-assign should report E009, got: {:?}", errs);
}

#[test]
fn check_index_assign_to_module_var_ok() {
    // The `var` counterpart is fine — must NOT report the immutable-binding error.
    let errs = errors("var g: List[Int] = [1, 2, 3]\neffect fn main() -> Unit = {\n  g[0] = 9\n}");
    assert!(!errs.iter().any(|e| e.contains("immutable binding")),
        "module-level `var g` index-assign should be allowed, got: {:?}", errs);
}

#[test]
fn check_undefined_type() {
    let errs = errors("fn f() -> Foo = {\n  let x = 1\n  x\n}");
    // Should either error or treat as Unknown
    // This is a softer test — the checker may or may not produce an error here
    let _ = errs;
}

// ---- Warnings ----

#[test]
fn check_unused_variable_warning() {
    // Unused variable warnings are now generated from IR (collect_unused_var_warnings),
    // not from the checker. See tests/ir_test.rs for those tests.
    // Verify the checker does not produce false errors for this valid code.
    has_no_errors("fn f() -> Int = {\n  let x = 1\n  2\n}");
}

#[test]
fn check_underscore_prefix_no_warning() {
    // Same as above — unused variable detection is in IR layer.
    has_no_errors("fn f() -> Int = {\n  let _x = 1\n  2\n}");
}

// ---- Do blocks ----

#[test]
fn check_effect_block() {
    // ADR-0008 (#1123 N+1): propagation is explicit — the bind spells `!`.
    has_no_errors(
        "effect fn read() -> Result[String, String] = ok(\"data\")\neffect fn main() -> Result[Unit, String] = {\n  let data = read()!\n  println(data)\n  ok(())\n}"
    );
}

#[test]
fn check_implicit_propagation_is_an_error() {
    // ADR-0008 (#1123 N+1): the un-annotated implicit bind is E041 …
    let errs = errors(
        "effect fn read() -> Result[String, String] = ok(\"data\")\neffect fn main() -> Result[Unit, String] = {\n  let data = read()\n  println(data)\n  ok(())\n}"
    );
    assert!(
        errs.iter().any(|e| e.contains("implicit propagation")),
        "expected the E041 implicit-propagation error, got: {errs:?}"
    );
    // … a discarded statement-position Result is E042 (must-use) …
    let errs = errors(
        "effect fn cleanup() -> Result[Unit, String] = ok(())\neffect fn main() -> Result[Unit, String] = {\n  cleanup()\n  ok(())\n}"
    );
    assert!(
        errs.iter().any(|e| e.contains("discards a Result")),
        "expected the E042 must-use error, got: {errs:?}"
    );
    // … and `let _ =` is the sanctioned discard (no error).
    has_no_errors(
        "effect fn cleanup() -> Result[Unit, String] = ok(())\neffect fn main() -> Result[Unit, String] = {\n  let _ = cleanup()\n  ok(())\n}"
    );
}

// ---- Multiple functions ----

#[test]
fn check_function_calls() {
    has_no_errors(
        "fn double(x: Int) -> Int = x * 2\nfn f() -> Int = double(5)"
    );
}

#[test]
fn check_recursive_function() {
    has_no_errors(
        "fn fib(n: Int) -> Int = if n <= 1 then n else fib(n - 1) + fib(n - 2)"
    );
}

// ---- Stdlib calls ----

#[test]
fn check_stdlib_string_len() {
    has_no_errors("fn f(s: String) -> Int = string.len(s)");
}

#[test]
fn check_stdlib_list_map() {
    has_no_errors("fn f(xs: List[Int]) -> List[Int] = list.map(xs, (x) => x + 1)");
}

#[test]
fn check_stdlib_list_filter() {
    has_no_errors("fn f(xs: List[Int]) -> List[Int] = list.filter(xs, (x) => x > 0)");
}

#[test]
fn check_stdlib_int_to_string() {
    has_no_errors("fn f(n: Int) -> String = int.to_string(n)");
}

// ---- Top-level let ----

#[test]
fn check_top_level_let() {
    has_no_errors("let pi = 3\nfn f() -> Int = pi");
}

// ---- While loops ----

#[test]
fn check_while_loop() {
    has_no_errors(
        "fn f() -> Int = {\n  var x = 0\n  while x < 10 {\n    x = x + 1\n  }\n  x\n}"
    );
}

// ---- Type conversion suggestions ----

#[test]
fn hint_int_to_string_return() {
    let hints = error_hints("fn f() -> String = 42");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("int.to_string"), "hint should suggest int.to_string, got: {}", hints[0]);
}

// #740: an Int-only builtin given a Float must point at the Float-preserving
// sibling (float.abs / float.pow), NOT at a truncating conversion.
#[test]
fn hint_int_abs_on_float_suggests_float_abs() {
    let hints = error_hints("fn f(x: Float) -> Int = int.abs(x)");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("float.abs"), "hint should suggest float.abs, got: {}", hints[0]);
    assert!(!hints[0].starts_with("Fix the argument type. Or use `int.from_saturating"),
        "hint must not lead with the truncating cast, got: {}", hints[0]);
}

#[test]
fn hint_int_pow_on_float_suggests_float_pow() {
    let hints = error_hints("fn f() -> Int = int.pow(2.0, 3.0)");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("float.pow"), "hint should suggest float.pow, got: {}", hints[0]);
}

#[test]
fn hint_int_to_string_let() {
    let hints = error_hints("fn f() -> Unit = {\n  let x: String = 42\n  ()\n}");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("int.to_string"), "hint should suggest int.to_string, got: {}", hints[0]);
}

#[test]
fn hint_float_to_int_return() {
    let hints = error_hints("fn f() -> Int = 3.14");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("int.from_saturating"), "hint should suggest int.from_saturating, got: {}", hints[0]);
}

#[test]
fn hint_int_to_float_return() {
    let hints = error_hints("fn f() -> Float = 42");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("float.from"), "hint should suggest float.from, got: {}", hints[0]);
}

#[test]
fn hint_string_to_int_return() {
    let hints = error_hints("fn f() -> Int = \"42\"");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("int.parse"), "hint should suggest int.parse, got: {}", hints[0]);
}

#[test]
fn hint_bool_to_string_return() {
    let hints = error_hints("fn f() -> String = true");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("to_string"), "hint should suggest to_string, got: {}", hints[0]);
}

#[test]
fn hint_int_to_string_println() {
    let hints = error_hints("effect fn main() -> Result[Unit, String] = {\n  println(42)\n  ok(())\n}");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("int.to_string"), "hint should suggest int.to_string for println, got: {}", hints[0]);
}

#[test]
fn hint_int_to_string_fn_arg() {
    let hints = error_hints("fn greet(name: String) -> String = name\nfn f() -> String = greet(42)");
    assert!(!hints.is_empty(), "should have an error");
    assert!(hints[0].contains("int.to_string"), "hint should suggest int.to_string for fn arg, got: {}", hints[0]);
}

#[test]
fn hint_no_conversion_for_same_type() {
    // No error means no hint needed
    has_no_errors("fn f() -> Int = 42");
}

#[test]
fn hint_no_conversion_for_unrelated_types() {
    let hints = error_hints("fn f() -> List[Int] = 42");
    assert!(!hints.is_empty(), "should have an error");
    // Should NOT contain conversion suggestions for unrelated types
    assert!(!hints[0].contains("to_string") && !hints[0].contains("to_int") && !hints[0].contains("to_float"),
        "should not suggest conversion for unrelated types, got: {}", hints[0]);
}

// ---- Multi-error recovery ----

#[test]
fn multi_error_block_statements() {
    // Multiple independent errors in a block should all be reported
    let errs = errors("fn f() -> Unit = {\n  let x: Int = \"hello\"\n  let y: String = 42\n  ()\n}");
    assert!(errs.len() >= 2, "should report errors for both let bindings, got: {:?}", errs);
    assert!(errs.iter().any(|e| e.contains("let x")), "should report error for x: {:?}", errs);
    assert!(errs.iter().any(|e| e.contains("let y")), "should report error for y: {:?}", errs);
}

#[test]
fn multi_error_function_args() {
    // All wrong arguments should be reported, not just the first
    let errs = errors("fn add(a: Int, b: Int, c: Int) -> Int = a + b + c\nfn f() -> Int = add(\"x\", true, \"y\")");
    assert!(errs.len() >= 3, "should report errors for all 3 args, got: {:?}", errs);
}

#[test]
fn multi_error_across_functions() {
    // Errors in one function should not prevent checking another
    let errs = errors("fn f() -> Int = \"hello\"\nfn g() -> String = 42");
    assert!(errs.len() >= 2, "should report errors in both functions, got: {:?}", errs);
    assert!(errs.iter().any(|e| e.contains("'f'")), "should report error for f: {:?}", errs);
    assert!(errs.iter().any(|e| e.contains("'g'")), "should report error for g: {:?}", errs);
}

#[test]
fn multi_error_println_calls() {
    // Multiple statement-level errors should all be reported
    let errs = errors("effect fn main() -> Result[Unit, String] = {\n  println(42)\n  println(true)\n  ok(())\n}");
    assert!(errs.len() >= 2, "should report errors for both println calls, got: {:?}", errs);
}

#[test]
fn multi_error_no_cascade_from_unknown() {
    // An undefined function should not cause cascading errors on its result
    let errs = errors("fn f() -> Int = {\n  let x = undefined_fn()\n  let y = x + 1\n  y\n}");
    assert_eq!(errs.len(), 1, "should report only the undefined function error, got: {:?}", errs);
    assert!(errs[0].contains("undefined"), "error should be about undefined function: {}", errs[0]);
}

#[test]
fn multi_error_constructor_arg_types() {
    // Constructor calls should check argument types and report all mismatches
    let errs = errors("type Shape =\n  | Circle(Float)\n  | Rect(Float, Float)\nfn f() -> Shape = Rect(\"x\", true)");
    assert!(errs.len() >= 2, "should report errors for both constructor args, got: {:?}", errs);
}

#[test]
fn multi_error_mixed_stmt_types() {
    // Binary op error + let type error should both be reported
    let errs = errors("fn f(a: Int) -> Unit = {\n  let x = a + \"hello\"\n  let y = a - true\n  ()\n}");
    assert!(errs.len() >= 2, "should report both binary op errors, got: {:?}", errs);
}

include!("checker_test_parts/p2.rs");

// ---- main signature (#789) ----

#[test]
fn main_with_parameters_is_rejected() {
    // No codegen leg wires a `main` parameter (native driver calls `__almide_main()`
    // 0-ary; the v1 wasm `_start` glue likewise) — the checker rejects the signature
    // with the documented convention instead of blaming the compiler downstream.
    let errs = errors("effect fn main(args: List[String]) -> Result[Unit, String] = ok(())");
    assert!(
        errs.iter().any(|e| e.contains("main() takes no parameters")),
        "expected the E028 main-signature error, got: {errs:?}"
    );
    let errs = errors("fn main(n: Int) -> Unit = ()");
    assert!(
        errs.iter().any(|e| e.contains("main() takes no parameters")),
        "expected the E028 main-signature error, got: {errs:?}"
    );
}

// #847: a missing field on a CLOSED record must be a checker error (E013 with
// a roster + suggestion), not a silent Unknown that ICEs in codegen.
#[test]
fn missing_record_field_reports_e013() {
    let diags = check(
        "type N = { alpha: Int, beta: Float }\n\
         fn main() -> Unit = {\n\
           let n = N { alpha: 1, beta: 2.0 }\n\
           println(int.to_string(n.alpa))\n\
         }\n",
    );
    assert!(
        diags.iter().any(|(_, m)| m.contains("no field 'alpa'")),
        "expected a missing-field diagnostic, got: {:?}",
        diags
    );
}

#[test]
fn present_record_field_is_clean() {
    let diags = check(
        "type N = { alpha: Int }\n\
         fn main() -> Unit = {\n\
           let n = N { alpha: 1 }\n\
           println(int.to_string(n.alpha))\n\
         }\n",
    );
    assert!(
        !diags.iter().any(|(_, m)| m.contains("no field")),
        "valid field access must not report: {:?}",
        diags
    );
}

// #2134: a VALUE in callee position is the not-a-function diagnostic, in
// process — the CLI-level twin in ctor_diag_test.rs pins the rendered form,
// but a subprocess contributes no coverage, so the arms that decide the
// message are exercised here.
#[test]
fn a_value_in_callee_position_is_not_a_function() {
    let diags = check_with_hints("fn a(n: Int) -> Int? = if n > 0 then some(n) else none()\n");
    let (_, msg, hint) = diags
        .iter()
        .find(|(_, m, _)| m.contains("is not a function"))
        .unwrap_or_else(|| panic!("expected the not-a-function diagnostic, got: {diags:?}"));
    assert!(msg.contains("`none`"), "{msg}");
    assert!(hint.contains("drop the parentheses"), "{hint}");
}

#[test]
fn any_other_uncallable_callee_names_its_type() {
    for (src, ty) in [
        ("fn main() -> Unit = {\n  let _ = (1)(2)\n  println(\"x\")\n}\n", "Int"),
        ("fn main() -> Unit = {\n  let _ = \"abc\"()\n  println(\"x\")\n}\n", "String"),
        ("fn main() -> Unit = {\n  let _ = [1, 2](3)\n  println(\"x\")\n}\n", "List[Int]"),
    ] {
        let diags = check_with_hints(src);
        let (_, msg, hint) = diags
            .iter()
            .find(|(_, m, _)| m.contains("is not a function"))
            .unwrap_or_else(|| panic!("{src}: expected the diagnostic, got: {diags:?}"));
        assert!(msg.contains("this expression"), "{src}: {msg}");
        assert!(msg.contains(ty), "{src}: the type must be named: {msg}");
        assert!(hint.contains("Only functions and closures can be called"), "{src}: {hint}");
    }
}

// The other direction of the same shape: a function where its RESULT is
// expected. Nothing is misspelled, so no name-distance suggestion reaches it —
// the hint is chosen from the types alone.
#[test]
fn a_function_where_its_result_is_expected_names_the_missing_half() {
    let hints = error_hints("fn c(n: Int) -> Int? = some\n");
    assert!(
        hints.iter().any(|h| h.contains("the arguments were never supplied")),
        "expected the missing-argument hint, got: {hints:?}"
    );
    let hints = error_hints("fn gen() -> Int = 7\nfn g() -> Int = gen\n");
    assert!(
        hints.iter().any(|h| h.contains("the call was never made")),
        "expected the missing-call hint, got: {hints:?}"
    );
}

// ---- ADR-0022: output and abort builtins in a pure fn ----
//
// `println`, `eprintln`, `panic` and the assert family are admissible in a
// pure `fn` (docs/specs/effect-system.md §2.1). They write or abort, never
// read, and they do not make the caller effectful. A real read from the same
// place stays E006. These tests pin the rule; they do not change it.

#[test]
fn pure_fn_admits_output_and_abort_builtins() {
    has_no_errors(
        r#"
fn show(n: Int) -> Unit = println("n=${n}")
fn warn(msg: String) -> Unit = eprintln(msg)
fn die(msg: String) -> Unit = panic(msg)
fn half(n: Int) -> Int = {
  assert(n >= 0)
  assert_eq(n % 2, 0)
  assert_ne(n, 7)
  n / 2
}
fn trace_all(xs: List[Int]) -> List[Int] = xs |> list.map((x) => {
  println("${x}")
  x
})
fn main() -> Unit = {
  show(half(8))
  warn("w")
  let _ = trace_all([1, 2])
}
"#,
    );
}

#[test]
fn a_pure_fn_that_prints_is_called_from_an_effect_fn_without_a_bang() {
    // The builtins return Unit / Never, never a Result: a pure fn that prints
    // keeps a pure signature, so there is nothing to propagate.
    has_no_errors(
        "fn show(n: Int) -> Unit = println(\"${n}\")\neffect fn main() -> Unit = show(1)",
    );
    let errs = errors("fn show(n: Int) -> Unit = println(\"${n}\")!");
    assert!(
        errs.iter().any(|e| e.contains("requires Option or Result type but got Unit")),
        "`println(..)!` must be E034, got: {errs:?}"
    );
}

#[test]
fn pure_fn_still_rejects_a_real_read_with_e006() {
    let errs = errors("import fs\nfn load(p: String) -> String = fs.read_text(p) ?? \"\"");
    assert!(
        errs.iter().any(|e| e.contains("cannot call effect function 'fs.read_text'")),
        "fs.read_text from a pure fn must stay E006, got: {errs:?}"
    );
    // `io.print` is a stdlib effect fn, not one of the exempt builtins.
    let errs = errors("import io\nfn say() -> Unit = io.print(\"x\")");
    assert!(
        errs.iter().any(|e| e.contains("cannot call effect function 'io.print'")),
        "io.print from a pure fn must stay E006, got: {errs:?}"
    );
}

// ---- #2771: an unknown annotation type is ONE error, reported first ----

fn check_located(input: &str) -> Vec<almide::diagnostic::Diagnostic> {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.set_source("u.almd", input);
    checker.diagnostics = canon.diagnostics;
    checker
        .infer_program(&mut prog)
        .into_iter()
        .filter(|d| d.level == Level::Error)
        .collect()
}

#[test]
fn unknown_param_type_suppresses_field_and_method_cascade() {
    let src = "type Entry = { name: String, count: Int }\n\
               fn f(e: Entyr) -> Int = e.count\n\
               fn g(e: Entyr) -> String = e.name\n\
               fn h(es: List[Entyr]) -> Int = es |> list.map((e) => e.count) |> list.fold(0, (a, b) => a + b)\n\
               fn k(e: Entyr) -> Int = e.frob()\n\
               fn main() -> Unit = println(\"x\")\n";
    let errs = check_located(src);
    let codes: Vec<_> = errs.iter().map(|d| d.code.unwrap_or_default()).collect();
    assert_eq!(codes, vec!["E029"], "one root-cause error, no cascade: {:#?}", errs);
    let d = &errs[0];
    assert_eq!(d.message, "unknown type 'Entyr'");
    // Located at the annotation, not span-less.
    assert_eq!((d.line, d.col, d.end_col), (Some(2), Some(9), Some(14)));
    assert!(d.hint.contains("did you mean `Entry`?"), "near-miss suggestion: {}", d.hint);
}

#[test]
fn unknown_type_error_sorts_before_unrelated_body_errors() {
    // A genuine error elsewhere stays, but the root cause comes first.
    let src = "fn f(e: Gizmo) -> Int = e.n\n\
               fn g() -> Int = \"no\"\n\
               fn main() -> Unit = println(\"x\")\n";
    let errs = check_located(src);
    assert_eq!(errs.first().and_then(|d| d.code), Some("E029"), "{:#?}", errs);
    assert!(errs.iter().all(|d| d.code != Some("E013")), "{:#?}", errs);
    assert!(errs.len() >= 2, "the unrelated error survives: {:#?}", errs);
}

// ---- #2927: a join reports the peer that disagrees with the declared return ----

fn error_lines(input: &str) -> Vec<(Option<usize>, String, String)> {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.diagnostics = canon.diagnostics;
    checker.infer_program(&mut prog)
        .into_iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| (d.line, d.message, d.hint))
        .collect()
}

#[test]
fn wrong_first_arm_is_blamed_not_the_correct_last_arm() {
    let src = "type Level = { label: String, n: Int }\n\
               type Cmd = | A | B(Int)\n\
               effect fn level() -> Level? = some({ label: \"v\", n: 1 })\n\
               effect fn apply(c: Cmd) -> Result[Level?, String] = match c {\n\
               \x20 A => ok(level()),\n\
               \x20 B(_) => ok(none),\n\
               }\n";
    let errs = error_lines(src);
    assert_eq!(errs.len(), 1, "one mistake, one error: {errs:?}");
    let (line, msg, hint) = &errs[0];
    assert_eq!(*line, Some(5), "blames the `A` arm: {msg}");
    assert!(msg.contains("the arm at line 6 produces it"), "{msg}");
    assert!(hint.contains("add `!` to `level()`"), "{hint}");
}

#[test]
fn wrong_then_branch_is_blamed_not_the_correct_else() {
    let src = "fn f(n: Int) -> String = {\n  let s = \"x\"\n  if n > 0 then n else s\n}\n";
    let errs = error_lines(src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].1.contains("expected String but got Int"), "{:?}", errs[0]);
}

#[test]
fn without_expectation_the_message_names_the_arm_that_fixed_the_type() {
    let src = "fn f(n: Int) -> Int = {\n  let v = match n {\n    0 => 1,\n    _ => \"s\",\n  }\n  v\n}\n";
    let errs = error_lines(src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0, Some(4));
    assert!(errs[0].1.contains("the first arm at line 3 fixed the type to Int"), "{:?}", errs[0]);
}

// ---- #3274: a binding that holds an effect fn is that effect fn ----
//
// A named effect fn's value type is its carrier with the effect bit off, so
// before #3274 `let g = rd; g(x)` in a pure fn checked clean and ran `rd`'s
// effects. The binding now carries the bit: every use of `g` that would be
// E006 for `rd` is E006 for `g`, and a binding of a PURE fn is untouched.

const RD: &str = "import fs\neffect fn rd(p: String) -> String = fs.read_text(p)!\n";

fn alias_e006(src: &str) -> bool {
    errors(&format!("{RD}{src}"))
        .iter()
        .any(|e| e.contains("cannot call effect function 'rd' from a pure function (through `g`"))
}

#[test]
fn local_alias_of_effect_fn_is_e006_in_a_pure_fn() {
    assert!(alias_e006("fn f() -> Int = {\n  let g = rd\n  string.len(g(\"/x\") ?? \"\")\n}\n"));
    // `var`, and a `var` that is assigned the effect fn later.
    assert!(alias_e006("fn f() -> Int = {\n  var g = rd\n  string.len(g(\"/x\") ?? \"\")\n}\n"));
    assert!(alias_e006(
        "fn f() -> Int = {\n  var g = (p: String) => ok(p)\n  g = rd\n  string.len(g(\"/x\") ?? \"\")\n}\n"
    ));
    // An alias of an alias, and a pipe through the alias.
    assert!(alias_e006("fn f() -> Int = {\n  let h = rd\n  let g = h\n  string.len(g(\"/x\") ?? \"\")\n}\n"));
    assert!(alias_e006("fn f() -> Int = {\n  let g = rd\n  string.len(\"/x\" |> g ?? \"\")\n}\n"));
    // Passed to a plain slot, like `apply(rd, p)` is.
    assert!(alias_e006(
        "fn apply(h: (String) -> Result[String, String], p: String) -> Result[String, String] = h(p)\n\
         fn f() -> Int = {\n  let g = rd\n  string.len(apply(g, \"/x\") ?? \"\")\n}\n"
    ));
    // A top-level binding, declared below the fn that calls it.
    assert!(alias_e006("fn f() -> Int = string.len(g(\"/x\") ?? \"\")\nlet g = rd\n"));
}

#[test]
fn local_alias_of_stdlib_effect_fn_is_e006_in_a_pure_fn() {
    let errs = errors("import fs\nfn f() -> Int = {\n  let g = fs.read_text\n  string.len(g(\"/x\") ?? \"\")\n}\n");
    assert!(
        errs.iter().any(|e| e.contains("cannot call effect function 'fs.read_text' from a pure function (through `g`")),
        "{errs:?}"
    );
}

#[test]
fn effect_fn_alias_stays_legal_where_the_fn_is() {
    // In an effect fn, and in a lambda inside one.
    has_no_errors(&format!(
        "{RD}effect fn f() -> Int = {{\n  let g = rd\n  let n = string.len(g(\"/x\")!)\n  \
         let xs = [\"/x\"] |> list.map((p) => g(p) ?? \"\")\n  n + xs.len()\n}}\n"
    ));
    // Handed to an `effect (A) -> B` slot from a pure fn, like `rd` itself.
    has_no_errors(&format!(
        "{RD}fn slot(h: effect (String) -> String) -> Int = 1\nfn f() -> Int = {{\n  let g = rd\n  slot(g)\n}}\n"
    ));
}

#[test]
fn alias_of_a_pure_fn_or_a_shadowing_binding_is_not_an_effect_call() {
    has_no_errors("fn dbl(x: Int) -> Int = x * 2\nfn f() -> Int = {\n  let g = dbl\n  g(21)\n}\n");
    // A parameter named like the effect fn is the parameter, not the fn.
    has_no_errors(&format!(
        "{RD}fn f(rd: (String) -> String) -> Int = {{\n  let g = rd\n  string.len(g(\"x\"))\n}}\n"
    ));
}

// #3401: a pipe's E005 caret is the PIPED value (argument 0 of the call the
// pipe checks). The pipe path never wrote the per-argument spans, so the caret
// landed wherever an earlier call left them — here the lambda (col 56); across
// modules, a line of another file.
#[test]
fn pipe_argument_mismatch_points_at_the_piped_value() {
    let src = "fn f(n: Int) -> Int = n\nfn g() -> Int = f(1)\nfn h(s: String) -> Int = list.len(s |> list.map((x) => x))\n";
    let tokens = Lexer::tokenize(src);
    let mut prog = Parser::new(tokens).parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.diagnostics = canon.diagnostics;
    let diags = checker.infer_program(&mut prog);
    let e005: Vec<_> = diags.iter()
        .filter(|d| d.level == Level::Error && d.message.contains("argument 'xs'"))
        .map(|d| (d.line, d.col))
        .collect();
    assert_eq!(e005, vec![(Some(3), Some(35))], "{:?}", diags.iter().map(|d| &d.message).collect::<Vec<_>>());
}

// ---- ADR-0020 §5.2 / E095 (#2698): the app passed to http.serve is instance-closed ----

/// The shapes an instance-closed app may take: a top-level fn, a lambda that
/// reads only top-level `let`s, a lambda with its own locals, and a nested
/// lambda binding its own parameters. None reads a local of main.
#[test]
fn served_app_closed_over_top_level_items_is_accepted() {
    has_no_errors(
        r#"import http

let greeting = "hello"

effect fn handle(req: HttpRequest) -> HttpResponse = http.response(200, greeting)

effect fn main() -> Unit = {
  let port = 8080
  http.serve(port, handle)!
  http.serve(port, (req) => http.response(200, greeting))!
  http.serve(port, (req) => {
    let path = http.path(req)
    var n = 0
    n = n + string.len(path)
    http.response(200, "${path} ${n}")
  })!
  http.serve(port, (req) => {
    let parts = string.split(http.path(req), "/") |> list.map((part) => "${part}${greeting}")
    http.response(200, list.join(parts, ","))
  })!
}
"#,
    );
}

/// The same harness refuses a lambda that reads a local of main, so the
/// acceptance above is not vacuous.
#[test]
fn served_app_reading_a_local_of_main_is_e095() {
    let errs = errors(
        r#"import http

effect fn main() -> Unit = {
  let greeting = "hello"
  http.serve(8080, (req) => http.response(200, greeting))!
}
"#,
    );
    assert!(
        errs.iter().any(|m| m == "the app passed to http.serve captures `greeting`, a local of main"),
        "{errs:?}"
    );
}

/// A Matrix operand admits `+ - * /` with another Matrix and `*` with a
/// scale; any other pairing is refused at check time instead of reaching
/// lowering as a scalar operator on a Matrix (an IR verify ICE).
#[test]
fn matrix_operator_without_a_matrix_operation_is_refused() {
    for src in [
        "fn f(m: Matrix) -> Matrix = m / 2.0",
        "fn f(m: Matrix) -> Matrix = m + 1.0",
        "fn f(m: Matrix) -> Matrix = m % m",
        "fn f(m: Matrix) -> Matrix = 2.0 - m",
    ] {
        let hints = error_hints(src);
        assert!(!hints.is_empty(), "{src} should not check");
        assert!(hints[0].contains("matrix.map"), "hint should point at matrix.map for {src}, got: {}", hints[0]);
    }
    for src in [
        "fn f(a: Matrix, b: Matrix) -> Matrix = a / b",
        "fn f(a: Matrix, b: Matrix) -> Matrix = a + b - b * a",
        "fn f(a: Matrix) -> Matrix = 2 * a * 0.5",
    ] {
        assert!(error_hints(src).is_empty(), "{src} should check");
    }
}

/// #4253: every output / abort builtin's name is refused as a top-level `fn`,
/// `let` or `var` — a bare call reaches the builtin, so the declaration could
/// never run (and `eprintln` split the legs: native called the user fn, wasm
/// the builtin). Walks THE table the call check reads, so a builtin added to
/// it is covered here without a second list. A local or a parameter of the
/// name still shadows, as every local does.
#[test]
fn a_builtin_name_cannot_be_declared_at_top_level() {
    for (name, _) in almide::check::OUTPUT_ABORT_BUILTINS {
        for decl in [
            format!("fn {name}(s: String) -> Unit = ()"),
            format!("effect fn {name}(s: String) -> Unit = ()"),
            format!("let {name} = 5"),
            format!("var {name} = 5"),
        ] {
            let src = format!("{decl}\neffect fn main() -> Unit = ()\n");
            let errs = errors(&src);
            assert!(
                errs.iter().any(|m| m.contains(&format!("redefines the builtin '{name}'"))),
                "`{decl}` must be refused: {errs:?}"
            );
        }
        let local = format!("effect fn main() -> Unit = {{\n  let {name} = (s: String) => ()\n  {name}(\"x\")\n}}\n");
        assert!(
            !errors(&local).iter().any(|m| m.contains("redefines the builtin")),
            "a local `{name}` shadows and is not a redefinition"
        );
        let param = format!("fn run({name}: (String) -> Unit) -> Unit = {name}(\"x\")\neffect fn main() -> Unit = ()\n");
        assert!(
            !errors(&param).iter().any(|m| m.contains("redefines the builtin")),
            "a parameter `{name}` shadows and is not a redefinition"
        );
    }
}

// #4283: a fallible call as a builtin's argument is E041 in every builtin
// and in both contexts where `!` is legal (an effect fn body, a test block).
// `assert` had no slot type, so `assert(here())` in a test passed check and
// died at rustc (E0600). A Result compared against a Result peer in
// `assert_eq` stays a legitimate comparison.
#[test]
fn check_builtin_argument_fallible_call_is_e041() {
    let prelude = "effect fn b() -> Bool = int.parse(\"1\")! == 1\neffect fn s() -> String = int.to_string(int.parse(\"1\")!)\neffect fn n() -> Int = int.parse(\"1\")!\n";
    let sites = [
        "assert(b())",
        "assert(true, s())",
        "assert_eq(n(), 1)",
        "assert_ne(1, n())",
        "println(s())",
        "eprintln(s())",
    ];
    for site in sites {
        for wrap in [
            format!("test \"t\" {{\n  {site}\n}}\n"),
            format!("effect fn main() -> Unit = {{\n  {site}\n}}\n"),
        ] {
            let src = format!("{prelude}{wrap}");
            let errs = errors(&src);
            assert!(
                errs.iter().any(|e| e.contains("implicit propagation")),
                "expected E041 for `{site}`, got: {errs:?}\n{src}"
            );
            let fixed = src.replace("b()", "b()!").replace("s()", "s()!").replace("n()", "n()!");
            let fixed = fixed.replace("fn b()!", "fn b()").replace("fn s()!", "fn s()").replace("fn n()!", "fn n()");
            has_no_errors(&fixed);
        }
    }
    // A Result peer keeps `assert_eq` a comparison of Results.
    has_no_errors("test \"t\" {\n  assert_eq(int.parse(\"3\"), ok(3))\n}\n");
    // A non-Bool condition is a type error, not a rustc failure.
    let errs = errors("test \"t\" {\n  assert(1)\n}\n");
    assert!(!errs.is_empty(), "assert(1) must not pass check");
}
