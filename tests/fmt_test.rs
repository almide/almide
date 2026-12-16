use almide::lexer::Lexer;
use almide::parser::Parser;
use almide::fmt;

fn roundtrip(input: &str) -> String {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let prog = parser.parse().expect("parse failed");
    fmt::format_program(&prog)
}

#[test]
fn fmt_simple_fn() {
    let out = roundtrip("module app\nfn add(a: Int, b: Int) -> Int = a + b");
    assert!(out.contains("fn add(a: Int, b: Int) -> Int ="));
    assert!(out.contains("a + b"));
}

#[test]
fn fmt_variant_type() {
    let out = roundtrip("module app\ntype Color =\n  | Red\n  | Green\n  | Blue");
    assert!(out.contains("Red"));
    assert!(out.contains("Green"));
    assert!(out.contains("Blue"));
}

#[test]
fn fmt_tuple_type() {
    let out = roundtrip("module app\nfn pair() -> (Int, String) = (1, \"x\")");
    assert!(out.contains("(Int, String)"));
}

#[test]
fn fmt_one_tuple_keeps_trailing_comma() {
    let out = roundtrip("module app\nfn one() -> Int = {\n  let t = (5,)\n  t.0\n}");
    assert!(out.contains("(5,)"), "1-tuple lost its trailing comma:\n{out}");
}

#[test]
fn fmt_if_expr() {
    let out = roundtrip("module app\nfn f(x: Int) -> Int = if x > 0 then x else 0 - x");
    assert!(out.contains("if x > 0 then"));
    assert!(out.contains("else"));
}

#[test]
fn fmt_match() {
    let out = roundtrip("module app\nfn f(x: Option[Int]) -> Int = match x {\n  some(v) => v\n  none => 0\n}");
    assert!(out.contains("match x {"));
    assert!(out.contains("some(v) =>"));
    assert!(out.contains("none =>"));
}

#[test]
fn fmt_preserves_module_and_imports() {
    let out = roundtrip("import fs\nimport http\nfn f() -> Int = 1");
    assert!(out.contains("import fs\n"));
    assert!(out.contains("import http\n"));
}

#[test]
fn fmt_module_header_precedes_imports_and_keeps_its_comments() {
    let out = roundtrip("// file header\nmodule app\nimport fs\nfn f() -> Int = 1\n");
    assert!(
        out.starts_with("// file header\nmodule app\n"),
        "module header (and its comments) must open the file:\n{out}",
    );
    let m = out.find("module app").unwrap();
    let i = out.find("import fs").expect("import kept");
    assert!(m < i, "module must precede every import:\n{out}");
    let mut re = Parser::new(Lexer::tokenize(&out));
    re.parse().expect("formatted output parses");
    assert!(
        re.errors.is_empty(),
        "formatted output has parse errors: {:?}\n{out}",
        re.errors.iter().map(|d| d.display()).collect::<Vec<_>>(),
    );
    let again = roundtrip(&out);
    assert_eq!(out, again, "fmt must be idempotent on a commented module header");
}

#[test]
fn fmt_test_decl() {
    let out = roundtrip("module app\ntest \"basic\" {\n  assert(true)\n}");
    assert!(out.contains("test \"basic\""));
}

#[test]
fn fmt_lambda() {
    let out = roundtrip("module app\nfn f() -> fn(Int) -> Int = (x) => x + 1");
    assert!(out.contains("(x) => x + 1"));
}

#[test]
fn fmt_for_in() {
    let out = roundtrip("module app\neffect fn main(_a: List[String]) -> Result[Unit, String] = {\n  for x in xs {\n    println(x)\n  }\n  ok(())\n}");
    assert!(out.contains("for x in xs {"));
}

#[test]
fn fmt_tuple_pattern() {
    let out = roundtrip("module app\nfn f(p: (Int, Int)) -> Int = match p {\n  (a, b) => a + b\n}");
    assert!(out.contains("(a, b) =>"));
}

#[test]
fn fmt_idempotent_simple_fn() {
    let input = "fn add(a: Int, b: Int) -> Int = a + b";
    let first = roundtrip(input);
    let second = roundtrip(&first);
    assert_eq!(first, second, "formatter should be idempotent");
}

#[test]
fn fmt_idempotent_match() {
    let input = "fn f(x: Option[Int]) -> Int = match x {\n  some(v) => v\n  none => 0\n}";
    let first = roundtrip(input);
    let second = roundtrip(&first);
    assert_eq!(first, second);
}

#[test]
fn fmt_idempotent_block() {
    let input = "fn f() -> Int = {\n  let x = 1\n  let y = 2\n  x + y\n}";
    let first = roundtrip(input);
    let second = roundtrip(&first);
    assert_eq!(first, second);
}

#[test]
fn fmt_idempotent_variant_type() {
    let input = "type Shape =\n  | Circle(Float)\n  | Rect(Float, Float)";
    let first = roundtrip(input);
    let second = roundtrip(&first);
    assert_eq!(first, second);
}

#[test]
fn fmt_record_type() {
    let out = roundtrip("type Point = { x: Int, y: Int }");
    assert!(out.contains("type Point ="));
    assert!(out.contains("x: Int"));
    assert!(out.contains("y: Int"));
}

#[test]
fn fmt_record_literal() {
    let out = roundtrip("fn f() -> { x: Int, y: Int } = { x: 1, y: 2 }");
    assert!(out.contains("{ x: 1, y: 2 }"));
}

#[test]
fn fmt_empty_record() {
    let out = roundtrip("fn f() -> { x: Int } = {}");
    assert!(out.contains("fn f"), "should contain function, got:\n{}", out);
}

#[test]
fn fmt_spread_record() {
    let out = roundtrip("fn f(p: { x: Int, y: Int }) -> { x: Int, y: Int } = { ...p, x: 1 }");
    assert!(out.contains("...p"));
    assert!(out.contains("x: 1"));
}

#[test]
fn fmt_empty_list() {
    let out = roundtrip("fn f() -> List[Int] = []");
    assert!(out.contains("[]"));
}

#[test]
fn fmt_list_literal() {
    let out = roundtrip("fn f() -> List[Int] = [1, 2, 3]");
    assert!(out.contains("[1, 2, 3]"));
}

#[test]
fn fmt_pipe() {
    let out = roundtrip("fn f(xs: List[Int]) -> List[Int] = xs |> list.filter((x) => x > 0)");
    assert!(out.contains("|>"));
}

#[test]
fn fmt_binary_ops() {
    let out = roundtrip("fn f(a: Int, b: Int) -> Int = a + b * 2");
    assert!(out.contains("a + b * 2"));
}

#[test]
fn fmt_concat_ops() {
    let out = roundtrip("fn f() -> String = \"hello\" + \" world\"");
    assert!(out.contains("+") && !out.contains("++"));
}

#[test]
fn fmt_unary_negation() {
    let out = roundtrip("fn f(x: Int) -> Int = -x");
    assert!(out.contains("-x"));
}

#[test]
fn fmt_not() {
    let out = roundtrip("fn f(x: Bool) -> Bool = not x");
    assert!(out.contains("not x"));
}

#[test]
fn fmt_range() {
    let out = roundtrip("fn f() -> List[Int] = 0..<10");
    assert!(out.contains("0..<10"));
}

#[test]
fn fmt_range_inclusive() {
    let out = roundtrip("fn f() -> List[Int] = 1...10");
    assert!(out.contains("1...10"));
}

#[test]
fn fmt_migrates_retired_range_spellings() {
    let out = roundtrip("fn f() -> List[Int] = 0..10");
    assert!(out.contains("0..<10"), "got: {out}");
    let out = roundtrip("fn f() -> List[Int] = 1..=10");
    assert!(out.contains("1...10"), "got: {out}");
}

#[test]
fn fmt_ok_err() {
    let out = roundtrip("fn f() -> Result[Int, String] = ok(42)");
    assert!(out.contains("ok(42)"));
    let out = roundtrip("fn f() -> Result[Int, String] = err(\"bad\")");
    assert!(out.contains("err(\"bad\")"));
}

#[test]
fn fmt_some_none() {
    let out = roundtrip("fn f() -> Option[Int] = some(42)");
    assert!(out.contains("some(42)"));
    let out = roundtrip("fn f() -> Option[Int] = none");
    assert!(out.contains("none"));
}

#[test]
fn fmt_effect_fn() {
    let out = roundtrip("effect fn main(args: List[String]) -> Result[Unit, String] = ok(())");
    assert!(out.contains("effect fn main"));
}

#[test]
fn fmt_top_let() {
    let out = roundtrip("let pi = 3");
    assert!(out.contains("let pi = 3"));
}

#[test]
fn fmt_member_access() {
    let out = roundtrip("fn f(p: { x: Int }) -> Int = p.x");
    assert!(out.contains("p.x"));
}

#[test]
fn fmt_index_access() {
    let out = roundtrip("fn f(xs: List[Int]) -> Int = xs[0]");
    assert!(out.contains("xs[0]"));
}

#[test]
fn fmt_while() {
    let out = roundtrip("fn f() -> Int = {\n  var x = 0\n  while x < 10 {\n    x = x + 1\n  }\n  x\n}");
    assert!(out.contains("while"));
}

#[test]
fn fmt_generic_type() {
    let out = roundtrip("fn f(x: List[Option[Int]]) -> List[Option[Int]] = x");
    assert!(out.contains("List[Int?]"), "{out}");
    let out = roundtrip("fn f(x: Map[String, List[Int]]) -> Map[String, List[Int]] = x");
    assert!(out.contains("Map[String, List[Int]]"), "{out}");
}

#[test]
fn fmt_fn_type() {
    let out = roundtrip("fn apply(f: fn(Int) -> Int, x: Int) -> Int = f(x)");
    assert!(out.contains("fn(Int) -> Int") || out.contains("(Int) -> Int"));
}

#[test]
fn fmt_todo() {
    let out = roundtrip("fn f() -> Int = todo(\"not done\")");
    assert!(out.contains("todo(\"not done\")"));
}

#[test]
fn fmt_impl_block() {
    let out = roundtrip("type Greeter = { name: String }\nimpl Greeter {\n  fn greet(self: Greeter) -> String = self.name\n}");
    assert!(out.contains("Greeter"), "should at least contain the type, got:\n{}", out);
}

#[test]
fn fmt_top_level_comments() {
    let out = roundtrip("// file header\nmodule app\n// a utility\nfn f() -> Int = 1");
    assert!(out.contains("// file header"));
    assert!(out.contains("// a utility"));
}

#[test]
fn fmt_inline_block_comments() {
    let out = roundtrip("module app\nfn f() -> Int = {\n  // step 1\n  let x = 1\n  // step 2\n  x + 1\n}");
    assert!(out.contains("// step 1"));
    assert!(out.contains("// step 2"));
}

#[test]
fn fmt_match_arm_comments() {
    let out = roundtrip("module app\nfn f(x: Option[Int]) -> Int = match x {\n  // handle value\n  some(v) => v\n  // handle empty\n  none => 0\n}");
    assert!(out.contains("// handle value"));
    assert!(out.contains("// handle empty"));
}

#[test]
fn fmt_for_in_comments() {
    let out = roundtrip("module app\neffect fn main(_a: List[String]) -> Result[Unit, String] = {\n  for x in xs {\n    // process item\n    println(x)\n  }\n  ok(())\n}");
    assert!(out.contains("// process item"));
}

#[test]
fn fmt_record_type_field_comments() {
    let out = roundtrip(
        "module app\ntype Tracer = {\n  service: String,\n  // ns at monotonic zero\n  anchor: Int,\n}",
    );
    assert!(out.contains("// ns at monotonic zero"), "field comment dropped: {out}");
    assert!(out.contains("service: String"));
    assert!(out.contains("anchor: Int"));
    assert_eq!(roundtrip(&out), out);
}

#[test]
fn fmt_record_type_comments_survive_defaults_and_aliases() {
    let out = roundtrip(
        "module app\ntype W = {\n  // the wire spells it camelCase\n  trace_id as \"traceId\": String,\n  // absent means unset\n  parent: Option[String] = none,\n}",
    );
    assert!(out.contains("// the wire spells it camelCase"), "{out}");
    assert!(out.contains("// absent means unset"), "{out}");
    assert!(out.contains("as \"traceId\""), "alias dropped: {out}");
    assert!(out.contains("= none"), "default dropped: {out}");
    assert_eq!(roundtrip(&out), out);
}

#[test]
fn fmt_record_type_without_comments_stays_single_line() {
    let out = roundtrip("module app\ntype Point = {\n  x: Int,\n  y: Int,\n}");
    assert!(out.contains("type Point = { x: Int, y: Int }"), "{out}");
}

#[test]
fn fmt_keeps_leading_comments_on_their_declaration() {
    let src = "// header line one\n\
               // header line two\n\
               import testing\n\
               \n\
               fn alpha() -> Int = 1\n\
               \n\
               // label A: belongs to beta\n\
               fn beta(c: Bool) -> Int = 2\n\
               \n\
               // label B: belongs to gamma\n\
               fn gamma() -> Int = 3\n";
    let out = roundtrip(src);
    let lines: Vec<&str> = out.lines().collect();
    for (comment, decl) in [
        ("// label A: belongs to beta", "fn beta"),
        ("// label B: belongs to gamma", "fn gamma"),
    ] {
        let ci = lines.iter().position(|l| l.trim() == comment)
            .unwrap_or_else(|| panic!("comment {comment:?} vanished:\n{out}"));
        assert!(
            lines.get(ci + 1).is_some_and(|l| l.trim_start().starts_with(decl)),
            "{comment:?} no longer sits above {decl:?}:\n{out}"
        );
    }
    assert!(out.starts_with("// header line one"), "file header moved:\n{out}");
}

#[test]
fn fmt_keeps_comments_after_variant_declarations() {
    for src in [
        "type Aid = | Aid(String)\n\n// c\ntype Bid = | Bid(String)\n\nfn main() -> Unit = println(\"x\")\n",
        "type Aid = Aid(String)\n\n// c\ntype Bid = Bid(String)\n\nfn main() -> Unit = println(\"x\")\n",
        "type Color = | Red | Green\n\n// c\nfn main() -> Unit = println(\"x\")\n",
        "type Color =\n  | Red\n  | Green\n\n// c\nfn main() -> Unit = println(\"x\")\n",
    ] {
        let once = roundtrip(src);
        assert!(once.contains("// c"), "comment deleted by fmt for {src:?}:\n{once}");
        let lines: Vec<&str> = once.lines().collect();
        let ci = lines.iter().position(|l| l.trim() == "// c").unwrap();
        assert!(
            lines.get(ci + 1).is_some_and(|l| l.starts_with("type Bid") || l.starts_with("fn main")),
            "comment drifted off its declaration for {src:?}:\n{once}"
        );
        assert_eq!(roundtrip(&once), once, "not idempotent for {src:?}");
    }
}

#[test]
fn fmt_option_shorthand_roundtrips_and_normalizes() {
    let out = roundtrip("module app\nfn f(v: Int?) -> Int? = v");
    assert!(out.contains("fn f(v: Int?) -> Int? ="), "{out}");
    let out = roundtrip("module app\nfn f(v: Option[Int]) -> Option[Int] = v");
    assert!(out.contains("fn f(v: Int?) -> Int? ="), "normalization: {out}");
    let out = roundtrip("module app\nfn f(xs: List[Option[Int]]) -> List[Int?] = xs");
    assert!(out.contains("fn f(xs: List[Int?]) -> List[Int?] ="), "{out}");
}

#[test]
fn fmt_option_shorthand_parenthesizes_non_atoms() {
    let out = roundtrip("module app\ntype Hooks = { on_tick: Option[(Int) -> Unit] }");
    assert!(out.contains("on_tick: ((Int) -> Unit)?"), "{out}");
    let out = roundtrip("module app\nfn f() -> Option[Option[Int]] = some(none)");
    assert!(out.contains("-> (Int?)? ="), "{out}");
    let out = roundtrip("module app\nfn f() -> Option[(String, Int)] = none");
    assert!(out.contains("-> (String, Int)? ="), "{out}");
    for src in [
        "module app\ntype Hooks = { on_tick: Option[(Int) -> Unit] }",
        "module app\nfn f() -> Option[Option[Int]] = some(none)",
        "module app\nfn f() -> Option[(String, Int)] = none",
    ] {
        let once = roundtrip(src);
        assert_eq!(roundtrip(&once), once, "not idempotent for {src}");
    }
}

#[test]
fn fmt_option_shorthand_atom_binding() {
    let out = roundtrip("module app\nfn pick(f: (Int) -> Int?) -> Int = 0");
    assert!(out.contains("f: (Int) -> Int?"), "{out}");
    let out = roundtrip("module app\nfn g(s: String) -> Int?! = ok(none)");
    assert!(out.contains("-> Int?! ="), "{out}");
}

#[test]
fn fmt_roundtrip_idempotency_all_spec_files() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut tested = 0u32;
    let mut failures = Vec::new();

    let mut files = walkdir(root.join("spec").as_path());
    files.extend(walkdir(root.join("examples").as_path()));

    for path in files {
        let source = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("{}: read error: {}", path.display(), e));
                continue;
            }
        };

        let tokens1 = Lexer::tokenize(&source);
        let mut parser1 = Parser::new(tokens1);
        let prog1 = match parser1.parse() {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("{}: source failed to parse: {}", path.display(), e));
                continue;
            }
        };

        let formatted1 = fmt::format_program(&prog1);

        let tokens2 = Lexer::tokenize(&formatted1);
        let mut parser2 = Parser::new(tokens2);
        let prog2 = match parser2.parse() {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!(
                    "{}: formatted output failed to parse: {}\n--- formatted output ---\n{}",
                    path.display(),
                    e,
                    formatted1
                ));
                continue;
            }
        };

        let formatted2 = fmt::format_program(&prog2);

        if formatted1 != formatted2 {
            let lines1: Vec<&str> = formatted1.lines().collect();
            let lines2: Vec<&str> = formatted2.lines().collect();
            let mut diff_info = String::new();
            for (i, (l1, l2)) in lines1.iter().zip(lines2.iter()).enumerate() {
                if l1 != l2 {
                    diff_info.push_str(&format!(
                        "  first diff at line {}: fmt1={:?} fmt2={:?}\n",
                        i + 1, l1, l2
                    ));
                    break;
                }
            }
            if lines1.len() != lines2.len() {
                diff_info.push_str(&format!(
                    "  line count: fmt1={} fmt2={}\n",
                    lines1.len(), lines2.len()
                ));
            }
            failures.push(format!(
                "{}: formatter is not idempotent\n{}",
                path.display(),
                diff_info,
            ));
            continue;
        }

        tested += 1;
    }

    eprintln!("fmt roundtrip/idempotency: {} files tested, 0 skipped", tested);

    if !failures.is_empty() {
        for f in &failures {
            eprintln!("  FAIL: {}", f);
        }
        panic!(
            "{} file(s) failed roundtrip/idempotency check",
            failures.len()
        );
    }

    assert!(tested > 0, "no spec files were tested");
}

fn corpus_key(path: &std::path::Path) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().into_owned()
}

fn walkdir(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut results = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                results.extend(walkdir(&path));
            } else if path.extension().and_then(|e| e.to_str()) == Some("almd") {
                results.push(path);
            }
        }
    }
    results.sort();
    results
}

fn fmt_with_import_edit(input: &str) -> String {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    fmt::auto_imports(&mut prog, input, &[], &std::collections::HashMap::new());
    fmt::format_program(&prog)
}

fn assert_keeps_consts(src: &str, position: &str) {
    let out = fmt_with_import_edit(src);
    assert!(out.contains("import consts"),
        "an import whose only use is {position} must survive formatting:\n{out}");
}

#[test]
fn fmt_keeps_import_used_only_in_type_position() {
    let out = fmt_with_import_edit("import varlib\n\nfn h(p: varlib.Policy) -> Int = 1\n");
    assert!(out.contains("import varlib"),
        "an import whose only use is a TYPE position must survive formatting:\n{}", out);
}

#[test]
fn fmt_keeps_import_used_only_in_type_decl_payload() {
    let out = fmt_with_import_edit("import varlib\n\ntype T = | A(varlib.Policy) | B\n");
    assert!(out.contains("import varlib"),
        "an import used only in a variant payload type must survive formatting:\n{}", out);
}

#[test]
fn fmt_keeps_import_used_only_in_block_tail_interpolation() {
    assert_keeps_consts(
        "import consts\n\neffect fn main() -> Unit = {\n  println(\"${consts.LIMIT}\")\n}\n",
        "an interpolation in a block's tail expression",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_heredoc_interpolation() {
    assert_keeps_consts(
        "import consts\n\nfn text() -> String = {\n  \"\"\"\n  limit ${consts.LIMIT}\n  \"\"\"\n}\n",
        "an interpolation in a heredoc",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_param_default() {
    assert_keeps_consts(
        "import consts\n\nfn label(s: String = \"${consts.LIMIT}\") -> String = s\n",
        "a parameter default",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_record_field_default() {
    assert_keeps_consts(
        "import consts\n\ntype Cfg = { n: Int, label: String = \"${consts.LIMIT}\" }\n",
        "a record field default",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_variant_case_field_default() {
    assert_keeps_consts(
        "import consts\n\ntype S = | Rect { w: Int, label: String = \"${consts.LIMIT}\" } | Dot\n",
        "a variant-case field default",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_convention_method() {
    assert_keeps_consts(
        "import consts\n\ntype Mem = { n: Int }\n\nfn Mem.describe(self) -> String = {\n  \"${consts.LIMIT}\"\n}\n",
        "a convention (protocol) method body",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_match_arm_of_block_tail() {
    assert_keeps_consts(
        "import consts\n\nfn name(n: Int) -> String = {\n  match n {\n    0 => \"zero\",\n    _ => \"${consts.LIMIT}\",\n  }\n}\n",
        "a match arm (pattern position's sibling) in a block tail",
    );
}

#[test]
fn fmt_keeps_import_used_only_in_typed_lambda_of_block_tail() {
    assert_keeps_consts(
        "import consts\n\nfn render(xs: List[Int]) -> List[String] = {\n  xs |> list.map((x: Int) => \"${x}/${consts.LIMIT}\")\n}\n",
        "a type-annotated lambda in a block tail",
    );
}

#[test]
fn fmt_unused_import_verdict_agrees_with_checker_on_all_spec_files() {
    let bin = {
        if let Ok(b) = std::env::var("ALMIDE_BIN") { b } else {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
            if !p.exists() { return; }
            p.to_str().unwrap().to_string()
        }
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let import_name = |d: &almide::ast::Decl| -> Option<String> {
        let almide::ast::Decl::Import { path, alias, .. } = d else { return None };
        alias.as_ref().or(path.last()).map(|s| s.to_string())
    };
    let mut failures = Vec::new();
    let mut tested = 0u32;
    let files = almide_corpus::select(walkdir(root.join("spec").as_path()), "fmt::unused_import_verdict", |p| corpus_key(p));
    for path in files {
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        let Ok(mut prog) = Parser::new(Lexer::tokenize(&source)).parse() else { continue };
        if prog.imports.is_empty() || prog.parse_recovered { continue; }
        let check = std::process::Command::new(&bin)
            .args(["check", "--json", path.to_str().unwrap()])
            .output().expect("almide check");
        if !check.status.success() { continue; }
        let envelope = serde_json::from_slice::<serde_json::Value>(&check.stdout).unwrap_or_default();
        let checker: std::collections::BTreeSet<String> = envelope["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["code"] == "E060")
            .filter_map(|v| v["message"].as_str()?.strip_prefix("unused import '")?.strip_suffix('\'').map(String::from))
            .collect();
        let before: Vec<String> = prog.imports.iter().filter_map(import_name).collect();
        fmt::auto_imports(&mut prog, &source, &[], &std::collections::HashMap::new());
        let after: std::collections::BTreeSet<String> = prog.imports.iter().filter_map(import_name).collect();
        let removed: std::collections::BTreeSet<String> =
            before.into_iter().filter(|n| !after.contains(n)).collect();
        if removed != checker {
            failures.push(format!(
                "{}: fmt removes {:?}, the checker reports unused {:?}",
                path.display(), removed, checker
            ));
        }
        tested += 1;
    }
    assert!(failures.is_empty(),
        "fmt/checker unused-import disagreement in {} of {} file(s):\n{}",
        failures.len(), tested, failures.join("\n"));
    assert!(tested > 50 || !almide_corpus::full_run(), "gate coverage collapsed: only {} files tested", tested);
}

#[test]
fn fmt_keeps_record_field_defaults_and_aliases() {
    let out = roundtrip("type Cfg = { name: String = \"x\", n as \"num\": Int = 7 }\n");
    assert!(out.contains("= \"x\""), "field default dropped:\n{}", out);
    assert!(out.contains("= 7"), "field default dropped:\n{}", out);
    assert!(out.contains("as \"num\""), "serialization alias dropped:\n{}", out);
}

#[test]
fn fmt_keeps_variant_case_field_defaults() {
    let out = roundtrip("type S = | Rect { w: Float, color: String = \"\" } | Dot\n");
    assert!(out.contains("color: String = \"\""), "variant-case field default dropped:\n{}", out);
}

#[test]
fn fmt_output_typechecks_single_file_specs() {
    let bin = {
        if let Ok(b) = std::env::var("ALMIDE_BIN") { b } else {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
            if !p.exists() { return; }
            p.to_str().unwrap().to_string()
        }
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = walkdir(root.join("spec/lang").as_path());
    files.extend(walkdir(root.join("spec/stdlib").as_path()));
    files.extend(walkdir(root.join("spec/wasm_cross").as_path()));
    let files = almide_corpus::select(files, "fmt::output_typechecks_single_file", |p| corpus_key(p));

    let dir = tempfile::tempdir().unwrap();
    type Verdict = Option<(bool, Option<String>)>;
    let judge = |i: usize, path: &std::path::PathBuf| -> Verdict {
        let orig_check = std::process::Command::new(&bin)
            .args(["check", path.to_str().unwrap()])
            .output().expect("almide check original");
        if !orig_check.status.success() { return None; }

        let sub = dir.path().join(i.to_string());
        std::fs::create_dir_all(&sub).unwrap();
        let copy = sub.join(path.file_name().unwrap());
        std::fs::copy(path, &copy).unwrap();
        let fmt_out = std::process::Command::new(&bin)
            .args(["fmt", copy.to_str().unwrap()])
            .output().expect("almide fmt");
        if !fmt_out.status.success() {
            return Some((false, Some(format!("{}: fmt failed:\n{}", path.display(), String::from_utf8_lossy(&fmt_out.stderr)))));
        }
        let check = std::process::Command::new(&bin)
            .args(["check", copy.to_str().unwrap()])
            .output().expect("almide check formatted");
        if !check.status.success() {
            return Some((true, Some(format!(
                "{}: original checks clean but the FORMATTED output does not — fmt changed meaning:\n{}",
                path.display(), String::from_utf8_lossy(&check.stdout)
            ))));
        }
        Some((true, None))
    };
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut verdicts: Vec<(usize, Verdict)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(path) = files.get(i) else { break };
                        out.push((i, judge(i, path)));
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("fmt worker")).collect()
    });
    verdicts.sort_by_key(|(i, _)| *i);
    let mut failures = Vec::new();
    let mut tested = 0u32;
    for (counted, failure) in verdicts.into_iter().filter_map(|(_, v)| v) {
        if counted { tested += 1; }
        failures.extend(failure);
    }
    assert!(failures.is_empty(),
        "fmt semantic-preservation gate: {} of {} file(s) failed:\n\n{}",
        failures.len(), tested, failures.join("\n\n"));
    assert!(tested > 100 || !almide_corpus::full_run(), "gate coverage collapsed: only {} files tested", tested);
}

#[test]
fn fmt_output_typechecks_multi_module_specs() {
    let bin = {
        if let Ok(b) = std::env::var("ALMIDE_BIN") { b } else {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
            if !p.exists() { return; }
            p.to_str().unwrap().to_string()
        }
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_root = root.join("spec/integration");
    let files = walkdir(src_root.as_path());

    let dir = tempfile::tempdir().unwrap();
    let dst_root = dir.path().join("integration");
    for path in &files {
        let rel = path.strip_prefix(&src_root).unwrap();
        let dst = dst_root.join(rel);
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::copy(path, &dst).unwrap();
    }
    for path in &files {
        let Some(pkg) = path.ancestors().skip(1).find(|d| d.join("almide.toml").is_file()) else { continue };
        let Ok(rel) = pkg.strip_prefix(&src_root) else { continue };
        let dst = dst_root.join(rel).join("almide.toml");
        if !dst.exists() {
            std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
            std::fs::copy(pkg.join("almide.toml"), &dst).unwrap();
        }
    }

    let mut failures = Vec::new();
    let mut tested = 0u32;
    let mut clean: Vec<std::path::PathBuf> = Vec::new();
    for path in &files {
        let ok = std::process::Command::new(&bin)
            .args(["check", path.to_str().unwrap()])
            .output().expect("almide check original").status.success();
        if ok { clean.push(path.clone()); }
    }
    for path in &files {
        let rel = path.strip_prefix(&src_root).unwrap();
        let copy = dst_root.join(rel);
        let fmt_out = std::process::Command::new(&bin)
            .args(["fmt", copy.to_str().unwrap()])
            .output().expect("almide fmt");
        if !fmt_out.status.success() && clean.contains(path) {
            failures.push(format!("{}: fmt failed:\n{}", path.display(), String::from_utf8_lossy(&fmt_out.stderr)));
        }
    }
    for path in &clean {
        let rel = path.strip_prefix(&src_root).unwrap();
        let copy = dst_root.join(rel);
        let check = std::process::Command::new(&bin)
            .args(["check", copy.to_str().unwrap()])
            .output().expect("almide check formatted");
        if !check.status.success() {
            failures.push(format!(
                "{}: original checks clean but the FORMATTED multi-module copy does not — fmt changed meaning:\n{}",
                path.display(), String::from_utf8_lossy(&check.stdout)
            ));
        }
        tested += 1;
    }
    assert!(failures.is_empty(),
        "fmt multi-module semantic-preservation gate: {} of {} file(s) failed:\n\n{}",
        failures.len(), tested, failures.join("\n\n"));
    assert!(tested > 10, "gate coverage collapsed: only {} files tested", tested);
}

#[test]
fn fmt_check_exits_nonzero_on_unformatted_input_and_recurses_directories() {
    let bin = {
        if let Ok(b) = std::env::var("ALMIDE_BIN") { b } else {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
            if !p.exists() { return; }
            p.to_str().unwrap().to_string()
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    std::fs::create_dir_all(&nested).unwrap();

    let messy = nested.join("messy.almd");
    std::fs::write(&messy, "module app\nfn add(a: Int,b: Int) -> Int =\n        a+b\n").unwrap();

    let run = |args: &[&str]| {
        std::process::Command::new(&bin).args(args).output().expect("almide fmt")
    };

    let one = run(&["fmt", "--check", messy.to_str().unwrap()]);
    assert!(!one.status.success(), "fmt --check on an unformatted file must exit non-zero");
    let one_err = String::from_utf8_lossy(&one.stderr);
    assert!(one_err.contains("not formatted"), "it must NAME the file; got:\n{one_err}");

    let recursed = run(&["fmt", "--check", dir.path().to_str().unwrap()]);
    assert!(!recursed.status.success(), "fmt --check on a directory must recurse and fail");
    assert!(
        String::from_utf8_lossy(&recursed.stderr).contains("messy.almd"),
        "the directory walk must reach nested files"
    );

    let wrote = run(&["fmt", messy.to_str().unwrap()]);
    assert!(wrote.status.success(), "plain fmt must write the file back");
    let after = run(&["fmt", "--check", dir.path().to_str().unwrap()]);
    assert!(
        after.status.success(),
        "a formatted tree must pass --check; stderr:\n{}",
        String::from_utf8_lossy(&after.stderr)
    );

    std::fs::write(&messy, "module app\nfn add(a: Int,b: Int) -> Int =\n        a+b\n").unwrap();
    let dry = run(&["fmt", "--dry-run", messy.to_str().unwrap()]);
    assert!(dry.status.success(), "--dry-run must not fail on unformatted input");
    assert!(
        String::from_utf8_lossy(&dry.stdout).contains("fn add"),
        "--dry-run must print the formatted text"
    );
}

fn fmt_with_dep_submodule(input: &str, name: &str, full: &str) -> (Vec<String>, String) {
    let tokens = Lexer::tokenize(input);
    let mut parser = Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    let subs: std::collections::HashMap<String, String> =
        [(name.to_string(), full.to_string())].into_iter().collect();
    let msgs = fmt::auto_imports(&mut prog, input, &[], &subs);
    (msgs, fmt::format_program(&prog))
}

#[test]
fn fmt_does_not_add_a_dep_module_a_self_import_already_binds() {
    let src = "import self.lexer\n\n// a comment\neffect fn main() -> Unit = {\n  println(lexer.twice(\"a\"))\n}\n";
    let (msgs, out) = fmt_with_dep_submodule(src, "lexer", "gramide_typescript.lexer");
    assert!(msgs.is_empty(), "no import edit expected, got {msgs:?}");
    assert!(!out.contains("gramide_typescript"), "a dep import was added:\n{out}");
    assert!(out.contains("// a comment\neffect fn main"), "the comment left its fn:\n{out}");
}

#[test]
fn fmt_added_import_does_not_take_the_first_decls_comment() {
    let src = "import self.util\n\n// a comment\neffect fn main() -> Unit = {\n  println(util.f(lexer.twice(\"a\")))\n}\n";
    let (msgs, out) = fmt_with_dep_submodule(src, "lexer", "gramide_typescript.lexer");
    assert_eq!(msgs, vec!["Added `import gramide_typescript.lexer`".to_string()]);
    assert!(out.contains("import gramide_typescript.lexer\n"), "{out}");
    assert!(out.contains("// a comment\neffect fn main"), "the comment left its fn:\n{out}");
    assert!(!out.contains("// a comment\nimport"), "the comment moved onto the import:\n{out}");
}

#[test]
fn fmt_is_stable_on_a_chain_from_a_list_as_the_first_argument() {
    let first = roundtrip("fn f() -> Int = g([P { s: \"a\", n: 1 }].map((p) => p.n), [2])");
    assert_eq!(first, roundtrip(&first));
}

#[test]
fn fmt_keeps_nested_tuples_in_a_for_head_and_a_lambda() {
    let source = "effect fn main() -> Unit = {\n  for (a, (b, (c, _))) in xs {\n    println(\"${a}${b}${c}\")\n  }\n  let ys = xs.map(((i, (n, m))) => n + m + i)\n  let zs = xs.map((((a, b), c)) => {\n    a + b + c\n  })\n}\n";
    let out = roundtrip(source);
    assert!(out.contains("for (a, (b, (c, _))) in xs {"), "{out}");
    assert!(out.contains("((i, (n, m))) => n + m + i"), "{out}");
    assert!(out.contains("(((a, b), c)) => {"), "{out}");
    assert!(!out.contains("__tuple_slot"), "{out}");
    assert_eq!(out, roundtrip(&out));
}
