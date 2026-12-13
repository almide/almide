use almide::canonicalize;
use almide::check::Checker;
use almide::lexer::Lexer;
use almide::parser::Parser;

fn lower_ok(src: &str) -> usize {
    let tokens = Lexer::tokenize(src);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    checker.diagnostics = canon.diagnostics;
    let diags = checker.infer_program(&mut prog);
    let errs: Vec<_> = diags
        .iter()
        .filter(|d| d.level == almide::diagnostic::Level::Error)
        .map(|d| d.message.clone())
        .collect();
    assert!(errs.is_empty(), "unexpected check errors: {errs:?}");
    let ir = almide::lower::lower_program(&prog, &checker.env, &checker.type_map);
    ir.functions.len()
}

#[test]
fn guard_let_in_a_for_body_lowers() {
    assert!(
        lower_ok(
            "fn firsts(rows: List[List[String]]) -> String = {\n\
             \x20 var out = \"\"\n\
             \x20 for row in rows {\n\
             \x20   guard let h = list.first(row) else { continue }\n\
             \x20   out = out + h\n\
             \x20 }\n\
             \x20 out\n\
             }\n\
             fn main() -> Unit = println(firsts([[\"p\"], []]))\n"
        ) > 0
    );
}

#[test]
fn guard_let_in_a_while_body_lowers() {
    assert!(
        lower_ok(
            "fn scan(xs: List[Int]) -> Int = {\n\
             \x20 var i = 0\n\
             \x20 var total = 0\n\
             \x20 while i < list.len(xs) {\n\
             \x20   guard let v = list.get(xs, i) else { break }\n\
             \x20   total = total + v\n\
             \x20   i = i + 1\n\
             \x20 }\n\
             \x20 total\n\
             }\n\
             fn main() -> Unit = println(int.to_string(scan([1, 2])))\n"
        ) > 0
    );
}

#[test]
fn two_guard_lets_in_one_loop_body_lower() {
    assert!(
        lower_ok(
            "fn pairs(rows: List[List[Int]]) -> Int = {\n\
             \x20 var total = 0\n\
             \x20 for row in rows {\n\
             \x20   guard let a = list.get(row, 0) else { continue }\n\
             \x20   guard let b = list.get(row, 1) else { continue }\n\
             \x20   total = total + a + b\n\
             \x20 }\n\
             \x20 total\n\
             }\n\
             fn main() -> Unit = println(int.to_string(pairs([[1, 2]])))\n"
        ) > 0
    );
}
