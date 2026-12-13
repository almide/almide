use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;
use almide_tools::fmt::{format_program, verify_format};

fn parse(src: &str) -> Result<almide_lang::ast::Program, String> {
    let tokens = Lexer::tokenize(src);
    let mut parser = Parser::new(tokens);
    match parser.parse() {
        Ok(p) if parser.errors.is_empty() => Ok(p),
        Ok(_) => Err(format!(
            "{} parse error(s), first: {}",
            parser.errors.len(),
            parser.errors[0].display()
        )),
        Err(e) => Err(e),
    }
}

fn collect_almd(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_almd(&path, out);
        } else if path.extension().is_some_and(|e| e == "almd") {
            out.push(path);
        }
    }
}

#[test]
fn corpus_survives_verify_and_is_idempotent() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    collect_almd(&root.join("spec"), &mut files);
    collect_almd(&root.join("examples"), &mut files);
    assert!(
        files.len() > 100,
        "corpus walk found only {} files — wrong root?",
        files.len()
    );

    let mut failures: Vec<String> = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path).expect("read corpus file");
        let rel = path.strip_prefix(&root).unwrap_or(path).display().to_string();
        if rel.starts_with("spec/gauntlet/") && gauntlet_reject_paths(&root).iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let program = match parse(&src) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("{rel}: does not parse clean: {e}"));
                continue;
            }
        };
        let formatted = format_program(&program);
        if let Err(why) = verify_format(&src, &program, &formatted) {
            failures.push(format!("{rel}: verify failed: {why}"));
            continue;
        }
        match parse(&formatted) {
            Ok(second) => {
                let twice = format_program(&second);
                if twice != formatted {
                    failures.push(format!("{rel}: fmt is not idempotent"));
                }
            }
            Err(e) => failures.push(format!("{rel}: formatted output does not parse: {e}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} corpus file(s) violate the fmt contract:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn verifier_accepts_a_clean_format() {
    let src = "// keep me\nfn main() -> Unit = {\n  println(\"ok\")\n}\n";
    let program = parse(src).expect("fixture parses");
    let formatted = format_program(&program);
    verify_format(src, &program, &formatted).expect("clean format must verify");
}

#[test]
fn verifier_catches_unparseable_output() {
    let src = "fn main() -> Unit = {\n  println(\"ok\")\n}\n";
    let program = parse(src).expect("fixture parses");
    let why = verify_format(src, &program, "fn broken (").unwrap_err();
    assert!(
        why.contains("parse"),
        "must report a parse failure, got: {why}"
    );
}

#[test]
fn verifier_catches_an_ast_change() {
    let src = "fn answer() -> Int = 41\n";
    let program = parse(src).expect("fixture parses");
    let why = verify_format(src, &program, "fn answer() -> Int = 42\n").unwrap_err();
    assert!(
        why.contains("AST changed"),
        "must report the AST divergence, got: {why}"
    );
    assert!(
        why.contains("decls[0]"),
        "must point at the diverging path, got: {why}"
    );
}

#[test]
fn verifier_catches_a_lost_line_comment() {
    let src = "// load-bearing comment\nfn answer() -> Int = 41\n";
    let program = parse(src).expect("fixture parses");
    let why = verify_format(src, &program, "fn answer() -> Int = 41\n").unwrap_err();
    assert!(
        why.contains("comment"),
        "must report the lost comment, got: {why}"
    );
}

#[test]
fn own_line_block_comments_survive_fmt() {
    let src = "/* file-level block comment\n   spanning two lines */\nfn main() -> Unit = {\n  /* own-line body comment */\n  println(\"ok\")\n}\n";
    let program = parse(src).expect("fixture parses");
    let formatted = format_program(&program);
    verify_format(src, &program, &formatted).expect("block comments must be conserved");
    assert!(
        formatted.contains("/* file-level block comment"),
        "file-level block comment must be reprinted, got:\n{formatted}"
    );
    assert!(
        formatted.contains("/* own-line body comment */"),
        "body block comment must be reprinted, got:\n{formatted}"
    );
    let second = parse(&formatted).expect("formatted parses");
    assert_eq!(format_program(&second), formatted, "fmt must be idempotent");
}

#[test]
fn inline_block_comment_is_attached_and_conserved() {
    let src = "fn f(a: Int, b: Int) -> Int = a + b\n\nfn main() -> Unit = {\n  let x = f(1 /* inline */, 2)\n  println(\"ok\")\n}\n";
    let program = parse(src).expect("inline block comments stay legal to parse");
    let formatted = format_program(&program);
    verify_format(src, &program, &formatted)
        .expect("an attached inline comment is conserved, not refused");
    assert!(
        formatted.contains("f(1 /* inline */, 2)"),
        "inline comment moved off the node it annotates:\n{formatted}"
    );
    let second = parse(&formatted).expect("formatted parses");
    assert_eq!(format_program(&second), formatted, "fmt must stay idempotent");
}

#[test]
fn a_line_comment_before_a_continuation_is_attached_and_conserved() {
    let src = "fn main() -> Unit = {\n  let y = 1 + // why\n    2\n  println(\"ok\")\n}\n";
    let program = parse(src).expect("parses");
    let formatted = format_program(&program);
    verify_format(src, &program, &formatted).expect("line comment before a continuation verifies");
    assert!(
        formatted.contains("let y = 1 // why\n    + 2\n"),
        "comment must end the operand's line and the operator lead the continuation:\n{formatted}"
    );
    let second = parse(&formatted).expect("formatted parses");
    assert_eq!(format_program(&second), formatted, "fmt must stay idempotent");
}

#[test]
fn a_line_comment_after_a_keyword_still_refuses() {
    let src = "fn f(x: Int) -> Int = {\n  let y = if x > 0 then // why\n    1 else 2\n  y\n}\n";
    let program = parse(src).expect("parses");
    let formatted = format_program(&program);
    let why = verify_format(src, &program, &formatted)
        .expect_err("an unattachable line comment must refuse, never silently drop");
    assert!(why.contains("comment"), "got: {why}");
}

#[test]
fn option_sugar_canonicalization_verifies_as_conserving() {
    let src = "fn pick(n: Int) -> Option[Int] = if n > 0 then some(n) else none\n\nfn main() -> Unit = {\n  let oo: Option[Int?] = some(some(9))\n  println(int.to_string((pick(3) ?? 0) + match oo { some(i) => i ?? 0, none => 0 - 1 }))\n}\n";
    let program = parse(src).expect("parses");
    let formatted = format_program(&program);
    assert!(
        formatted.contains("-> Int?") && formatted.contains("(Int?)?"),
        "fmt canonicalizes to the sugar:\n{formatted}"
    );
    verify_format(src, &program, &formatted)
        .expect("the Option->? spelling rename is the same type, not an AST change");
    let second = parse(&formatted).expect("formatted parses");
    assert_eq!(format_program(&second), formatted, "fmt must stay idempotent");
}

#[test]
fn guard_let_forms_format_and_none_arm_normalizes() {
    let src = "fn f(xs: List[Int], r: Result[Int, String]) -> Int = {\n  guard let h = list.first(xs) else none => 0\n  guard var r else err(e) => string.len(e)\n  r = r + h\n  r\n}\n";
    let program = parse(src).expect("parses");
    let formatted = format_program(&program);
    assert!(formatted.contains("guard let h = list.first(xs) else 0\n"), "none arm normalizes:\n{formatted}");
    assert!(formatted.contains("guard var r else err(e) => string.len(e)\n"), "forms print as written:\n{formatted}");
    verify_format(src, &program, &formatted).expect("the none arm is the plain else");
    let second = parse(&formatted).expect("formatted parses");
    assert_eq!(format_program(&second), formatted, "fmt must stay idempotent");
}

fn gauntlet_reject_paths(root: &std::path::Path) -> Vec<String> {
    let manifest = root.join("crates/almide-wasm/tests/golden/gauntlet-manifest.txt");
    let Ok(text) = std::fs::read_to_string(manifest) else { return Vec::new() };
    text.lines()
        .filter(|l| l.starts_with("reject\t"))
        .filter_map(|l| l.rsplit('\t').next())
        .map(|cell| {
            let cell = cell.strip_suffix(".almd").map(|c| format!("{c}.almd")).unwrap_or_else(|| cell.to_string());
            format!("spec/gauntlet/{}", cell.trim_end_matches("/src/main.almd").trim_end_matches(".almd"))
        })
        .collect()
}
