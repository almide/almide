fn run_rewritten(source: &str) -> almide_interp::RunOutcome {
    let ir = almide::wasm_leg::lower_to_ir("spec/wasm_cross/probe.almd", source).expect("front failed");
    almide_interp::Interpreter::new(&ir).run_main()
}

fn run_unrewritten(source: &str) -> almide_interp::RunOutcome {
    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens);
    let mut prog = parser.parse().expect("parse");
    assert!(parser.errors.is_empty(), "parse errors");
    let canon = almide::canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = almide::check::Checker::from_env(canon.env);
    let diags = checker.infer_program(&mut prog);
    assert!(!diags.iter().any(|d| d.level == almide::diagnostic::Level::Error), "check errors");
    let mut ir = almide::lower::lower_program(&prog, &checker.env, &checker.type_map);
    almide_driver::link_ir(&mut ir);
    almide_interp::Interpreter::new(&ir).run_main()
}

fn assert_answers(source: &str, expected: &str) {
    for (front, out) in [("rewritten", run_rewritten(source)), ("unrewritten", run_unrewritten(source))] {
        assert!(
            matches!(out.status, almide_interp::RunStatus::Ok),
            "{front}: the interp did not answer: {:?}\n{}",
            out.status,
            out.stdout
        );
        assert_eq!(out.stdout, expected, "{front}: the interp's vote differs from both backends");
    }
}

#[test]
fn bytes_pop_on_a_var_never_read_again_answers_the_byte() {
    assert_answers(
        "fn main() -> Unit = {\n  var s: Buf = bytes.thaw(bytes.from_list([2, 7]))\n  let r: Int? = bytes.pop(s)\n  println(\"r = ${r}\")\n}\n",
        "r = some(7)\n",
    );
}

#[test]
fn bytes_pop_on_a_var_read_again_answers_the_byte_and_shortens_it() {
    assert_answers(
        "fn main() -> Unit = {\n  var s: Buf = bytes.thaw(bytes.from_list([2, 7]))\n  let r: Int? = bytes.pop(s)\n  println(\"r = ${r} ${bytes.to_list(s)}\")\n}\n",
        "r = some(7) [2]\n",
    );
}

#[test]
fn bytes_pop_on_an_empty_var_answers_none() {
    assert_answers(
        "fn main() -> Unit = {\n  var s: Buf = bytes.thaw(bytes.from_list([]))\n  let r = bytes.pop(s)\n  println(\"r = ${r}\")\n}\n",
        "r = none\n",
    );
}

#[test]
fn list_pop_on_a_var_never_read_again_answers_the_element() {
    assert_answers(
        "fn main() -> Unit = {\n  var xs: List[Int] = [2, 7]\n  let r: Int? = list.pop(xs)\n  println(\"r = ${r}\")\n}\n",
        "r = some(7)\n",
    );
}

#[test]
fn the_upsert_campaign_program() {
    assert_answers(
        "fn main() -> Unit = {\n  var s7: Buf = bytes.thaw(if string.is_alpha(string.take(string.to_upper(\"\u{0391}\u{0392}\u{0393}\"), 2)) then bytes.from_list([2, 7])\n  else bytes.from_list([]))\n  let r8: Int? = bytes.pop(s7)\n  let r9: (String, Int) = (\"\", uint32.bit_length(uint32.from(1)))\n  println(\"r8 = ${r8}\")\n  println(\"r9 = ${r9}\")\n}\n",
        "r8 = some(7)\nr9 = (\"\", 1)\n",
    );
}

#[test]
fn the_merge_campaign_program() {
    assert_answers(
        "fn main() -> Unit = {\n  var tmp2: Buf = bytes.thaw(bytes.from_list([100, 100, 7, 2]))\n  let r3: Int? = bytes.pop(tmp2)\n  let r5: String? = (if false then some(float.to_string(math.atanh(-0.0))) else some(\" nbsp \"))\n  println(\"r3 = ${r3}\")\n  println(\"r5 = ${r5}\")\n}\n",
        "r3 = some(2)\nr5 = some(\" nbsp \")\n",
    );
}

#[test]
fn bytes_put_on_a_var_never_read_again_leaves_the_program_running() {
    assert_answers(
        "fn main() -> Unit = {\n  var s: Buf = bytes.buf(2)\n  bytes.put_int(s, 0, 9, U8)\n  println(\"done\")\n}\n",
        "done\n",
    );
}

#[test]
fn bytes_put_on_a_var_read_again_writes_the_byte() {
    assert_answers(
        "fn main() -> Unit = {\n  var s: Buf = bytes.buf(2)\n  bytes.put_int(s, 0, 9, U8)\n  println(\"${bytes.to_list(s)}\")\n}\n",
        "[9, 0]\n",
    );
}
