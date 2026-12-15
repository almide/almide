use almide::lexer::Lexer;
use almide::parser::Parser;

fn parse(name: &str, source: &str) -> almide::ast::Program {
    let mut parser = Parser::new(Lexer::tokenize(source));
    let prog = parser.parse().unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert!(parser.errors.is_empty(), "{name} parsed only by recovery");
    prog
}

#[test]
fn every_bundled_module_names_only_what_it_can_reach() {
    let mut modules: Vec<(String, almide::ast::Program)> = almide::stdlib_info::BUNDLED_MODULES
        .iter()
        .filter_map(|name| almide::stdlib_info::bundled_source(name).map(|src| (name.to_string(), parse(name, src))))
        .collect();
    assert!(modules.len() >= 40, "the bundled module registry looks truncated: {}", modules.len());
    let entry = parse("entry", "effect fn main() -> Unit = println(\"ok\")\n");
    let canon = almide::canonicalize::canonicalize_program(&entry, modules.iter().map(|(n, p)| (n.as_str(), p, false)));
    let mut checker = almide::check::Checker::from_env(canon.env);
    let mut unresolved = Vec::new();
    for (name, prog) in modules.iter_mut() {
        let before = checker.diagnostics.len();
        almide::wasm_leg::check_bundled_module(&mut checker, name, prog);
        for d in &checker.diagnostics[before..] {
            if almide::wasm_leg::bundled_fault(d) {
                unresolved.push(format!("{name}: {} ({})", d.message, d.context));
            }
        }
    }
    assert!(unresolved.is_empty(), "a bundled module names what it cannot reach, so its calls are typed Unknown:\n{}", unresolved.join("\n"));
}
