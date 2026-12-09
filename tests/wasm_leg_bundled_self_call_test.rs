//! A bundled stdlib module checked by the wasm leg may qualify a call through
//! its own name (`hex.__pair(..)` written in hex.almd) without importing
//! itself, as the native bundled pipeline allows. The leg used to check it
//! with no such scope: the call fell to UFCS with `hex` as a receiver, every
//! argument met the parameter one to its right, and a `list.map` lambda
//! argument whose body the slot decides was typed from the wrong parameter.
//! The bundled module's errors are dropped, so only the wasm lowering saw the
//! damage, as E082 (#5172).

use almide::canonicalize;
use almide::check::Checker;
use almide::diagnostic::Level;
use almide::lexer::Lexer;
use almide::parser::Parser;

const MODULE: &str = "hex";

const SOURCE: &str = "\
local fn __pair(n: Int, names: List[String?], flags: List[Bool?]) -> Int = n

fn probe(xs: List[Int]) -> Int =
  hex.__pair(1, xs |> list.map((x) => none), xs |> list.map((x) => none))
";

#[test]
fn a_self_qualified_call_in_a_bundled_module_types_its_lambda_arguments_from_their_own_slots() {
    assert!(almide::stdlib_info::is_bundled_module(MODULE), "the fixture must be checked as a bundled module");
    let mut prog = Parser::new(Lexer::tokenize(SOURCE)).parse().expect("parse");
    let canon = canonicalize::canonicalize_program(&Parser::new(Lexer::tokenize("fn main() -> Unit = ()\n")).parse().expect("parse"), std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    canonicalize::register_module(&mut checker.env, &mut checker.diagnostics, MODULE, &prog, false);
    let before = checker.diagnostics.len();
    let mut captured = Vec::new();
    almide::wasm_leg::infer_module_capturing(&mut checker, MODULE, &mut prog, &Default::default(), &mut captured);
    let errors: Vec<String> = checker.diagnostics[before..]
        .iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| format!("{:?} {}", d.code, d.message))
        .collect();
    assert!(errors.is_empty(), "the self-qualified call resolves to the module's own fn: {errors:#?}");
    let fn_types: Vec<String> = checker
        .type_map
        .values()
        .filter(|t| matches!(t, almide::types::Ty::Fn { .. }))
        .map(|t| t.display())
        .collect();
    for want in ["(Int) -> Option[String]", "(Int) -> Option[Bool]"] {
        assert!(
            fn_types.iter().any(|t| t.contains(want)),
            "a lambda typed `{want}` from its own slot; the fn types seen: {fn_types:#?}"
        );
    }
}
