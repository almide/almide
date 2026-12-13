#[cfg(test)]
mod literal_spelling_tests {
    use super::*;
    use almide_lang::lexer::Lexer;
    use almide_lang::parser::Parser;

    const PRESERVED: &[&str] = &[
        "1e10",
        "1.5e-3",
        "1_000.25",
        "1E7",
        "2.5e+4",
        "0.5",
        "1.0",
        "100.0",
        "1e999",
        "0xFF",
        "0b1010",
        "0o755",
        "1_000_000",
        "\"\\u{3042}\"",
        "\"\\x41\"",
        "\"tab\\there\"",
        "'single'",
        "\"he said \\\"hi\\\"\"",
        "r\"raw\\nnot\"",
        "\"a\\u{3042}${x}b\"",
        "\"\\${literal}\"",
    ];

    fn format_expr_source(literal: &str) -> String {
        let src = format!("fn f(x: Int) -> Unit = {{\n  let v = {literal}\n  println(\"${{v}}\")\n}}\n");
        let tokens = Lexer::tokenize(&src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        assert!(
            parser.errors.is_empty(),
            "unexpected parse errors for {literal}: {:?}",
            parser.errors.iter().map(|d| d.display()).collect::<Vec<_>>()
        );
        format_program(&program)
    }

    #[test]
    fn every_listed_literal_form_reprints_verbatim() {
        for literal in PRESERVED {
            let out = format_expr_source(literal);
            assert!(
                out.contains(&format!("let v = {literal}\n")),
                "fmt rewrote the literal `{literal}`; output was:\n{out}"
            );
        }
    }

    #[test]
    fn every_listed_literal_form_is_idempotent() {
        for literal in PRESERVED {
            let once = format_expr_source(literal);
            let tokens = Lexer::tokenize(&once);
            let mut parser = Parser::new(tokens);
            let program = parser.parse().expect("reformat parses");
            let twice = format_program(&program);
            assert_eq!(once, twice, "fmt is not idempotent on `{literal}`");
        }
    }

    #[test]
    fn heredoc_survives_as_heredoc() {
        let src = "fn f() -> String = {\n  let s = \"\"\"\n    line one\n    line two\n    \"\"\"\n  s\n}\n";
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        let out = format_program(&program);
        assert!(out.contains("\"\"\"\n    line one\n    line two\n    \"\"\""), "heredoc collapsed:\n{out}");
        assert_eq!(out, src, "a formatted heredoc file is already at fmt's fixed point");
    }

    #[test]
    fn overflowing_float_round_trips_through_the_verifier() {
        let src = "fn f() -> Float = {\n  let v = 1e999\n  v\n}\n";
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        let out = format_program(&program);
        assert!(out.contains("let v = 1e999"), "spelling lost:\n{out}");
        crate::fmt::verify_format(src, &program, &out)
            .expect("formatted output still parses to the same program");
    }

    #[test]
    fn interpolation_holes_are_reformatted_but_literal_runs_are_not() {
        let out = format_expr_source("\"\\u{3042}${ x   +   1 }b\"");
        assert!(
            out.contains("let v = \"\\u{3042}${x + 1}b\"\n"),
            "hole not reformatted (or escape lost):\n{out}"
        );
    }

    #[test]
    fn an_escaped_nested_quote_inside_a_hole_keeps_the_literal_closed() {
        let src = "fn f(v: String?) -> String = {\n  let s = \"a/${v ?? \\\"?\\\"}\"\n  s\n}\n";
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        let out = format_program(&program);
        crate::fmt::verify_format(src, &program, &out)
            .expect("formatted output still parses to the same program");
    }

    #[test]
    fn heredoc_holes_are_left_verbatim() {
        let src = "fn f(x: Int) -> String = {\n  let s = \"\"\"\n    a ${ x  +  1 } b\n    \"\"\"\n  s\n}\n";
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        let out = format_program(&program);
        assert!(out.contains("a ${ x  +  1 } b"), "heredoc hole was re-rendered:\n{out}");
        assert_eq!(out, src, "a formatted heredoc file is already at fmt's fixed point");
    }

    #[test]
    fn strip_literal_raw_falls_back_to_value_rendering() {
        let src = "fn f() -> Float = {\n  let v = 1e10\n  v\n}\n";
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let mut program = parser.parse().expect("parse succeeds");
        almide_lang::ast::strip_literal_raw(&mut program);
        let out = format_program(&program);
        assert!(out.contains("let v = 10000000000.0"), "expected value rendering:\n{out}");
    }

    #[test]
    fn value_rendering_escapes_every_hidden_character() {
        let hidden = ["\\x1b", "\\u{7f}", "\\u{85}", "\\u{200b}", "\\u{202e}", "\\u{2028}", "\\u{e0041}", "\\r"];
        let body = hidden.join("|");
        let src = format!(
            "fn f(x: Int) -> String = {{\n  let a = \"{body}\"\n  let b = \"{body}${{x}}{body}\"\n  let c = '{body}'\n  a + b + c\n}}\n\ntest \"t{body}\" {{\n  assert(true)\n}}\n"
        );
        let values = |text: &str| -> Vec<String> {
            let mut program = Parser::new(Lexer::tokenize(text)).parse().expect("parse succeeds");
            let mut out = Vec::new();
            almide_lang::ast::visit_exprs_mut(&mut program, &mut |e: &mut Expr| match &e.kind {
                ExprKind::String { value, .. } => out.push(value.clone()),
                ExprKind::InterpolatedString { parts, .. } => out.extend(parts.iter().filter_map(|p| match p {
                    StringPart::Lit { value } => Some(value.clone()),
                    StringPart::Expr { .. } => None,
                })),
                _ => {}
            });
            out
        };
        let mut program = Parser::new(Lexer::tokenize(&src)).parse().expect("parse succeeds");
        almide_lang::ast::strip_literal_raw(&mut program);
        let out = format_program(&program);
        assert!(
            !out.chars().any(almide_lang::lexer::is_hidden_source_char),
            "a raw hidden character was written:\n{}",
            out.escape_debug()
        );
        assert!(out.contains("\\u{1b}"), "C-418 spelling expected:\n{out}");
        let mut reparsed = Parser::new(Lexer::tokenize(&out));
        reparsed.parse().expect("re-parse succeeds");
        assert!(reparsed.errors.is_empty(), "{:?}\n{out}", reparsed.errors);
        assert_eq!(values(&src), values(&out), "a literal changed value:\n{out}");
    }
}

#[cfg(test)]
mod attr_tests {
    use super::*;
    use almide_lang::lexer::Lexer;
    use almide_lang::parser::Parser;

    fn roundtrip(src: &str) -> String {
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        assert!(
            parser.errors.is_empty(),
            "unexpected parse errors: {:?}",
            parser.errors.iter().map(|d| d.display()).collect::<Vec<_>>()
        );
        format_program(&program)
    }

    #[test]
    fn an_inline_block_comment_stays_on_the_node_it_annotates() {
        let lead = roundtrip("fn f(a: Int, b: Int) -> Int = a + b\nfn main() -> Unit = {\n  let z = f(/* why */ 3, 4)\n}\n");
        assert!(lead.contains("f(/* why */ 3, 4)"), "leading comment misplaced:\n{lead}");

        let trail = roundtrip("fn f(a: Int, b: Int) -> Int = a + b\nfn main() -> Unit = {\n  let x = f(1 /* x */, 2)\n}\n");
        assert!(trail.contains("f(1 /* x */, 2)"), "trailing comment crossed the separator:\n{trail}");
    }

    #[test]
    fn an_attached_comment_does_not_drift_on_a_second_pass() {
        let src = "fn f(a: Int, b: Int) -> Int = a + b\nfn main() -> Unit = {\n  let x = f(1 /* x */, 2)\n  let z = f(/* why */ 3, 4)\n}\n";
        let once = roundtrip(&src);
        let twice = roundtrip(&once);
        assert_eq!(once, twice, "formatting is not idempotent for attached comments");
    }

    #[test]
    fn own_line_comments_in_a_list_literal_stay_above_their_elements() {
        let src = "type Fix = { id: String, who: String }\n\nlet FIXES: List[Fix] = [\n  // ---- group 1 ----\n  Fix { id: \"A-01\", who: \"dev\" },\n  // ---- group 2 ----\n  Fix { id: \"B-01\", who: \"ops\" },\n]\n";
        let out = roundtrip(src);
        let g1 = out.find("// ---- group 1 ----").expect("group 1 comment lost");
        let a01 = out.find("A-01").expect("element 1 lost");
        let g2 = out.find("// ---- group 2 ----").expect("group 2 comment lost");
        let b01 = out.find("B-01").expect("element 2 lost");
        assert!(g1 < a01 && a01 < g2 && g2 < b01, "comments drifted off their groups:\n{out}");
        assert!(out.contains("// ---- group 1 ----\n"), "comment not on its own line:\n{out}");
        let twice = roundtrip(&out);
        assert_eq!(out, twice, "list-comment formatting is not idempotent");
    }

    #[test]
    fn a_leading_comment_forces_a_short_list_multiline() {
        let src = "let XS: List[Int] = [\n  // the answer\n  42,\n]\n";
        let out = roundtrip(src);
        assert!(out.contains("[\n"), "short list with a comment must not collapse to one line:\n{out}");
        assert!(out.contains("// the answer"), "comment lost:\n{out}");
        assert_eq!(out, roundtrip(&out), "not idempotent");
    }

    #[test]
    fn an_interpolation_does_not_force_a_short_list_multiline() {
        for src in [
            "fn f(acc: List[String], n: Int) -> List[String] = acc + [\"e${n}\"]\n",
            "fn f(acc: List[String], n: Int) -> List[String] = acc + [\"e${n}\", \"x\"]\n",
        ] {
            let out = roundtrip(src);
            assert!(!out.contains("[\n"), "a short list must stay on one line:\n{out}");
            assert_eq!(out, roundtrip(&out), "not idempotent");
        }
    }

    #[test]
    fn a_long_interpolation_still_breaks_the_list() {
        let src = "fn f(xs: List[String], n: Int) -> List[String] = \
                   xs + [\"a very long interpolated line indeed ${n} padding padding\"]\n";
        let out = roundtrip(src);
        assert!(out.contains("[\n"), "past the budget the list must break:\n{out}");
        assert_eq!(out, roundtrip(&out), "not idempotent");
    }

    #[test]
    fn own_line_comments_in_a_map_literal_stay_above_their_entries() {
        let src = "let M: Map[String, Int] = [\n  // first\n  \"a\": 1,\n  // second\n  \"b\": 2,\n]\n";
        let out = roundtrip(src);
        let c1 = out.find("// first").expect("first comment lost");
        let a = out.find("\"a\"").expect("entry a lost");
        let c2 = out.find("// second").expect("second comment lost");
        assert!(c1 < a && a < c2, "map comments drifted:\n{out}");
        assert_eq!(out, roundtrip(&out), "map-comment formatting is not idempotent");
    }

    #[test]
    fn inline_block_comments_stay_in_place_in_every_bracket_kind() {
        let src = "type P = { a: Int, b: Int }\nfn g(a: Int, b: Int) -> Int = a + b\nfn main() -> Unit = {\n  let c = g(1 /* arg */, 2)\n  let l = [1 /* one */, 2]\n  let r = P { a: 1 /* one */, b: 2 }\n  let o = 1 /* lhs */ + /* rhs */ 2\n}\n";
        let out = roundtrip(src);
        for want in ["g(1 /* arg */, 2)", "[1 /* one */, 2]", "a: 1 /* one */, b: 2", "1 /* lhs */ + /* rhs */ 2"] {
            assert!(out.contains(want), "expected `{want}` in:\n{out}");
        }
        assert_eq!(out, roundtrip(&out), "not idempotent");
    }

    #[test]
    fn a_trailing_line_comment_before_a_continuation_ends_its_operands_line() {
        let src = "fn f(xs: List[Int]) -> Int = {\n  let a = 1 + // after op\n    2\n  let b = 1 // before op\n    + 2\n  let c = xs // pipe\n    |> list.len\n  let d = \"abc\" // chain\n    .len()\n  a + b + c + d\n}\n";
        let out = roundtrip(src);
        for want in [
            "let a = 1 // after op\n    + 2\n",
            "let b = 1 // before op\n    + 2\n",
            "let c = xs // pipe\n    |> list.len\n",
            "let d = \"abc\" // chain\n    .len()\n",
        ] {
            assert!(out.contains(want), "expected {want:?} in:\n{out}");
        }
        assert_eq!(out, roundtrip(&out), "not idempotent");
    }

    #[test]
    fn own_line_comments_between_continuation_lines_stay_on_their_own_lines() {
        let src = "fn f(xs: List[Int]) -> Int = {\n  let p = xs\n    // drop the small\n    |> list.filter((x) => x > 1)\n    // count\n    |> list.len\n  let k = 1 +\n    // own line after the operator\n    2\n  p + k\n}\n";
        let out = roundtrip(src);
        for want in [
            "let p = xs\n    // drop the small\n    |> list.filter((x) => x > 1)\n    // count\n    |> list.len\n",
            "let k = 1\n    // own line after the operator\n    + 2\n",
        ] {
            assert!(out.contains(want), "expected {want:?} in:\n{out}");
        }
        assert_eq!(out, roundtrip(&out), "not idempotent");
    }

    #[test]
    fn a_continuation_comment_binds_to_the_operand_the_line_ends_with() {
        let src = "fn f(a: Int, b: Int, c: Int) -> Int = {\n  let q = 1 + 2 * 3 // precedence\n    + 4\n  let w = a // c1\n    + b // c2\n    + c\n  q + w\n}\n";
        let out = roundtrip(src);
        assert!(out.contains("let q = 1 + 2 * 3 // precedence\n    + 4\n"), "wrong operand:\n{out}");
        assert!(out.contains("let w = a // c1\n    + b // c2\n    + c\n"), "chained gaps drifted:\n{out}");
        assert_eq!(out, roundtrip(&out), "not idempotent");
    }

    fn shape_of_first_fn(src: &str) -> String {
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        let fn_decl = program
            .decls
            .iter()
            .find(|d| matches!(d, Decl::Fn { .. }))
            .expect("at least one fn");
        match fn_decl {
            Decl::Fn { extern_attrs, export_attrs, attrs, name, .. } => {
                let mut out = format!("fn={} ext=[", name);
                for (i, a) in extern_attrs.iter().enumerate() {
                    if i > 0 { out.push_str(","); }
                    out.push_str(&format!("{}|{}|{}|{}", a.target, a.module, a.function, a.returns_promise));
                }
                out.push_str("] exp=[");
                for (i, a) in export_attrs.iter().enumerate() {
                    if i > 0 { out.push_str(","); }
                    out.push_str(&format!("{}|{}|{}", a.target, a.symbol, a.returns_address));
                }
                out.push_str("] attrs=[");
                for (i, a) in attrs.iter().enumerate() {
                    if i > 0 { out.push_str(","); }
                    out.push_str(&format_attribute(a));
                }
                out.push(']');
                out
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn format_roundtrip_pure_no_parens() {
        let src = "@pure\nfn f(x: Int) -> Int";
        let formatted = roundtrip(src);
        assert!(
            formatted.contains("@pure"),
            "formatter must keep @pure; got: {formatted}",
        );
        let before = shape_of_first_fn(src);
        let after = shape_of_first_fn(&formatted);
        assert_eq!(before, after, "parse tree must be identical after format");
    }

    #[test]
    fn format_roundtrip_inline_rust_string() {
        let src = "@inline_rust(\"almide_rt_int_to_string({n})\")\nfn to_string(n: Int) -> String";
        let formatted = roundtrip(src);
        let before = shape_of_first_fn(src);
        let after = shape_of_first_fn(&formatted);
        assert_eq!(before, after);
    }

    #[test]
    fn format_roundtrip_schedule_named_args() {
        let src = "@schedule(device=gpu, tile=32, unroll=true)\nfn gemm(x: Int) -> Int";
        let formatted = roundtrip(src);
        let before = shape_of_first_fn(src);
        let after = shape_of_first_fn(&formatted);
        assert_eq!(before, after);
    }

    #[test]
    fn format_roundtrip_extern_returns_promise() {
        for src in [
            "@extern(wasm, \"js\", \"kv_get\", returns: promise)\nfn kv_get(k: String) -> String",
            "@extern(wasm, \"js\", \"kv_get\", returns = promise)\nfn kv_get(k: String) -> String",
        ] {
            let formatted = roundtrip(src);
            assert!(formatted.contains("@extern(wasm, \"js\", \"kv_get\", returns: promise)"), "{formatted}");
            assert_eq!(shape_of_first_fn(src), shape_of_first_fn(&formatted));
        }
    }

    #[test]
    fn format_roundtrip_export_returns_address() {
        for src in [
            "@export(wasm, \"in_alloc\", returns: address)\neffect fn in_alloc(n: Int) -> Region = ffi.alloc(n)!",
            "@export(wasm, \"in_alloc\", returns = address)\neffect fn in_alloc(n: Int) -> Region = ffi.alloc(n)!",
        ] {
            let formatted = roundtrip(src);
            assert!(formatted.contains("@export(wasm, \"in_alloc\", returns: address)"), "{formatted}");
            assert_eq!(shape_of_first_fn(src), shape_of_first_fn(&formatted));
        }
    }

    #[test]
    fn format_roundtrip_extern_still_emits_typed() {
        let src = "@extern(rust, \"libfoo\", \"bar\")\nfn ext(x: Int) -> Int";
        let formatted = roundtrip(src);
        assert!(formatted.contains("@extern(rust, \"libfoo\", \"bar\")"));
        let before = shape_of_first_fn(src);
        let after = shape_of_first_fn(&formatted);
        assert_eq!(before, after);
    }

    #[test]
    fn format_preserves_mixed_extern_and_generic_ordering() {
        let src = "@pure\n@extern(rust, \"m\", \"f\")\nfn mixed(x: Int) -> Int";
        let formatted = roundtrip(src);
        let before = shape_of_first_fn(src);
        let after = shape_of_first_fn(&formatted);
        assert_eq!(before, after);
    }

    #[test]
    fn format_is_idempotent_on_attributes() {
        let src = "@pure\n@inline_rust(\"x\")\n@schedule(device=gpu, tile=-4)\nfn f(x: Int) -> Int";
        let once = roundtrip(src);
        let twice = roundtrip(&once);
        assert_eq!(once, twice, "format must be idempotent");
    }
}

#[cfg(test)]
mod module_header_tests {
    use super::*;
    use almide_lang::lexer::Lexer;
    use almide_lang::parser::Parser;

    fn format_and_reparse(src: &str) -> String {
        let mut parser = Parser::new(Lexer::tokenize(src));
        let program = parser.parse().expect("source parses");
        assert!(parser.errors.is_empty(), "source has parse errors: {:?}",
            parser.errors.iter().map(|d| d.display()).collect::<Vec<_>>());
        let out = format_program(&program);
        let mut re = Parser::new(Lexer::tokenize(&out));
        re.parse().unwrap_or_else(|e| panic!("formatted output no longer parses: {e}\n---\n{out}"));
        assert!(re.errors.is_empty(), "formatted output has parse errors: {:?}\n---\n{out}",
            re.errors.iter().map(|d| d.display()).collect::<Vec<_>>());
        out
    }

    fn assert_stable(src: &str) -> String {
        let once = format_and_reparse(src);
        let twice = format_and_reparse(&once);
        assert_eq!(once, twice, "format must be idempotent; got:\n{once}");
        once
    }

    #[test]
    fn module_header_stays_above_imports() {
        let out = assert_stable("module app\nimport json\nfn f() -> Int = 1\n");
        let m = out.find("module app").expect("module kept");
        let i = out.find("import json").expect("import kept");
        assert!(m < i, "module must precede every import; got:\n{out}");
    }

    #[test]
    fn leading_comment_block_stays_above_module_not_above_imports() {
        let out = assert_stable(
            "// ALS-D1: module declaration\n// second line of the header block\nmodule app\n\nimport json\n\nfn f() -> Int = 1\n",
        );
        assert!(
            out.starts_with("// ALS-D1: module declaration\n// second line of the header block\nmodule app\n"),
            "file header must stay attached to the module it documents; got:\n{out}",
        );
    }

    #[test]
    fn per_import_comments_stay_on_their_own_import() {
        let out = assert_stable(
            "// header\nmodule app\n// why fs\nimport fs\n// why json\nimport json\n// the fn\nfn f() -> Int = 1\n",
        );
        assert!(out.contains("// why fs\nimport fs\n"), "fs label drifted:\n{out}");
        assert!(out.contains("// why json\nimport json\n"), "json label drifted:\n{out}");
        assert!(out.contains("// the fn\nfn f()"), "fn label drifted:\n{out}");
    }

    #[test]
    fn module_without_imports_and_imports_without_module() {
        let no_imports = assert_stable("// header\nmodule app\n\nfn f() -> Int = 1\n");
        assert!(no_imports.starts_with("// header\nmodule app\n\nfn f()"), "got:\n{no_imports}");
        let no_module = assert_stable("// why fs\nimport fs\n\nfn f() -> Int = 1\n");
        assert!(no_module.starts_with("// why fs\nimport fs\n"), "got:\n{no_module}");
    }

    #[test]
    fn trailing_comment_survives_with_a_module_header() {
        let out = assert_stable("// header\nmodule app\nimport fs\nfn f() -> Int = 1\n// trailing\n");
        assert!(out.trim_end().ends_with("// trailing"), "trailing comment moved:\n{out}");
    }
}

#[cfg(test)]
mod marker_collapse {
    use almide_lang::lexer::Lexer;
    use almide_lang::parser::Parser;
    use crate::fmt::format_program;

    fn fmt_src(src: &str) -> String {
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        assert!(parser.errors.is_empty(), "parse errors: {:?}",
            parser.errors.iter().map(|d| d.display()).collect::<Vec<_>>());
        format_program(&program)
    }

    #[test]
    fn marker_string_collapses_and_nothing_else_moves() {
        let out = fmt_src(concat!(
            "fn a(x: Int) -> Int!String = ok(x)\n\n",
            "fn b(x: Int) -> Int!Err9 = err(Err9.X(\"no\"))\n\n",
            "fn c(x: Int) -> Result[Int, String] = ok(x)\n\n",
            "fn d(op: (Int) -> Int!String, x: Int) -> Int!String = op(x)\n",
        ));
        assert!(out.contains("fn a(x: Int) -> Int! ="), "collapse missing:\n{out}");
        assert!(out.contains("fn b(x: Int) -> Int!Err9 ="), "typed E must survive:\n{out}");
        assert!(
            out.contains("fn c(x: Int) -> Result[Int, String] ="),
            "explicit Result must stay verbatim (the amendment's whole point):\n{out}"
        );
        assert!(
            out.contains("op: (Int) -> Int!") && out.contains(") -> Int! ="),
            "slot + decl collapse:\n{out}"
        );
    }

    #[test]
    fn marker_collapse_is_idempotent() {
        let once = fmt_src("fn a(x: Int) -> Int!String = ok(x)\n");
        let twice = fmt_src(&once);
        assert_eq!(once, twice);
    }
}

#[cfg(test)]
mod line_width_tests {
    use almide_lang::lexer::Lexer;
    use almide_lang::parser::Parser;
    use crate::fmt::format_program;

    fn fmt_src(src: &str) -> String {
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("parse succeeds");
        assert!(parser.errors.is_empty(), "parse errors: {:?}",
            parser.errors.iter().map(|d| d.display()).collect::<Vec<_>>());
        format_program(&program)
    }

    #[test]
    fn a_short_call_stays_on_one_line() {
        let src = "fn f(a: Int, b: Int) -> Int = g(a, b)\nfn g(a: Int, b: Int) -> Int = a + b\n";
        let out = fmt_src(src);
        assert!(out.contains("g(a, b)"), "{out}");
    }

    #[test]
    fn a_call_the_author_split_stays_split() {
        let src = "fn f(s: String) -> String = describe(\n  make(\n    s,\n    \"author\",\n    \"https://example.invalid/avatar.png\"))\n\
                   fn make(a: String, b: String, c: String) -> String = a + b + c\n\
                   fn describe(s: String) -> String = s\n";
        let out = fmt_src(src);
        assert!(out.contains("make(\n"), "the split is kept:\n{out}");
        assert!(out.lines().any(|l| l.trim() == "s,"), "one member per line, trailing comma:\n{out}");
        assert!(!out.contains("make(s, \"author\""), "must not fold the author's split:\n{out}");
    }

    #[test]
    fn a_call_that_would_pass_the_width_is_stacked() {
        let long = "\"".to_string() + &"x".repeat(60) + "\"";
        let src = format!("fn f() -> String = concat({long}, {long})\nfn concat(a: String, b: String) -> String = a + b\n");
        let out = fmt_src(&src);
        assert!(out.contains("concat(\n"), "stacked past the width:\n{out}");
        assert!(out.lines().all(|l| l.chars().count() <= crate::fmt::MAX_WIDTH + 4), "no line runs far past the width:\n{out}");
    }

    #[test]
    fn a_record_literal_follows_the_same_rules() {
        let src = "type P = { a: Int, b: Int }\nfn f() -> P = P {\n  a: 1,\n  b: 2,\n}\n";
        let out = fmt_src(src);
        assert!(out.contains("P {\n"), "{out}");
        assert!(out.lines().any(|l| l.trim() == "a: 1,") && out.lines().any(|l| l.trim() == "b: 2,"), "{out}");
        let one = "type P = { a: Int, b: Int }\nfn f() -> P = P { a: 1, b: 2 }\n";
        assert!(fmt_src(one).contains("P { a: 1, b: 2 }"), "short one-liner stays");
    }

    #[test]
    fn both_layouts_are_idempotent() {
        let split = "fn f(s: String) -> String = make(\n  s,\n  \"b\",\n  \"c\")\nfn make(a: String, b: String, c: String) -> String = a + b + c\n";
        let once = fmt_src(split);
        assert_eq!(fmt_src(&once), once, "stacked layout must be a fixed point");
        let long = "\"".to_string() + &"y".repeat(70) + "\"";
        let wide = format!("fn f() -> String = concat({long}, {long})\nfn concat(a: String, b: String) -> String = a + b\n");
        let once = fmt_src(&wide);
        assert_eq!(fmt_src(&once), once, "width-driven layout must be a fixed point");
    }

    #[test]
    fn a_multi_line_first_argument_does_not_read_as_an_author_split() {
        let src = "fn f(v0: List[Int]) -> Int = list.len(list.insert([[1, 9223372036854775807, -2147483648, 1], v0], 5, []))\n";
        let once = fmt_src(src);
        assert!(once.contains("list.insert([\n"), "the first argument stays hugged:\n{once}");
        assert!(once.contains("], 5, [])"), "the trailing arguments stay on the closing line:\n{once}");
        assert_eq!(fmt_src(&once), once, "the hugged layout must be a fixed point");
    }
}

#[cfg(test)]
mod issue_3393_tests {
    use super::*;
    use almide_lang::lexer::Lexer;
    use almide_lang::parser::Parser;

    fn stable(src: &str) -> String {
        let fmt = |s: &str| {
            let mut parser = Parser::new(Lexer::tokenize(s));
            let program = parser.parse().expect("parse succeeds");
            assert!(parser.errors.is_empty(), "parse errors on:\n{s}");
            format_program(&program)
        };
        let once = fmt(src);
        assert_eq!(fmt(&once), once, "fmt must be idempotent");
        once
    }

    #[test]
    fn a_trailing_field_comment_stays_on_its_fields_line() {
        let src = "type Env = {\n  entries: Map[String, Int],\n  rooms: Map[String, List[String]],   // room -> every room it can see\n  room: String,\n}\n";
        let out = stable(src);
        assert!(out.contains("  rooms: Map[String, List[String]], // room -> every room it can see\n  room: String,\n"), "got:\n{out}");
        let out = stable("type R = {\n  a: Int, // the a\n  b: Int // the b\n}\n");
        assert!(out.contains("  a: Int, // the a\n  b: Int, // the b\n}"), "got:\n{out}");
        let out = stable("type V =\n  | P { x: Int, // the x\n    y: Int }\n  | Q\n");
        assert!(out.contains("x: Int, // the x\n"), "got:\n{out}");
        let out = stable("type R = {\n  a: Int,\n  // the b\n  b: Int,\n}\n");
        assert!(out.contains("  a: Int,\n  // the b\n  b: Int,\n"), "got:\n{out}");
    }

    #[test]
    fn a_trailing_comment_on_the_last_variant_case_stays_on_it() {
        let out = stable("type C =\n  | A(Int) // first\n  | B(Int) // last\n\nfn f() -> Int = 1\n");
        assert!(out.starts_with("type C =\n  | A(Int) // first\n  | B(Int) // last\n\nfn f()"), "got:\n{out}");
    }

    #[test]
    fn a_split_if_body_keeps_its_breaks() {
        let src = "fn scan(t: String, p: Int) -> Int =\n  if p < string.len(t) and string.get(t, p) == some(\"a\") then scan(t, p + 1)\n  else p\n";
        assert_eq!(stable(src), src);
        let one = "fn scan(t: String, p: Int) -> Int = if p < string.len(t) and string.get(t, p) == some(\"a\") then scan(t, p + 1) else p\n";
        assert_eq!(
            stable(one),
            "fn scan(t: String, p: Int) -> Int =\n  if p < string.len(t) and string.get(t, p) == some(\"a\") then scan(t, p + 1) else p\n"
        );
        let short = "fn f(x: Int) -> Int = if x > 0 then 1 else 0\n";
        assert_eq!(stable(short), short);
        let braced = "fn h(x: Int) -> Int = if x > 0 then {\n  let y = x + 1\n  y\n} else {\n  0\n}\n";
        assert_eq!(stable(braced), braced);
    }

    #[test]
    fn else_after_a_wrapped_then_call_is_stable() {
        let a = "a".repeat(90);
        let src = format!("fn g(x: Int, y: Int) -> Int = x\nfn f({a}: Int) -> Int = if {a} > 0 then g({a}, 1) else 0\n");
        let out = stable(&src);
        assert!(out.ends_with("    1,\n  ) else 0\n"), "got:\n{out}");
        let split = out.replace("  ) else 0\n", "  )\n  else 0\n");
        assert_eq!(stable(&split), split);
    }

    #[test]
    fn variant_cases_keep_one_per_line() {
        let src = "type Term =\n  | Sort(Int)\n  | Var(Int)\n  | Const(String)\n  | App(Term, Term)\n  | Lam(String, Term, Term)\n  | Pi(String, Term, Term)\n";
        assert_eq!(stable(src), src);
        let short = "type Small = | A | B(Int)\n";
        assert_eq!(stable(short), short);
        let wide = "type Long = | Alpha(String, String, String) | Beta(String, String, String) | Gamma(String, String, String) | Delta(Int)\n";
        assert_eq!(
            stable(wide),
            "type Long =\n  | Alpha(String, String, String)\n  | Beta(String, String, String)\n  | Gamma(String, String, String)\n  | Delta(Int)\n"
        );
    }
}

#[cfg(test)]
mod keyword_name_tests {
    use super::*;
    use almide_lang::lexer::{keyword_spellings, Lexer};
    use almide_lang::parser::Parser;

    fn fmt_source(src: &str) -> String {
        let mut parser = Parser::new(Lexer::tokenize(src));
        let program = parser.parse().unwrap_or_else(|e| panic!("parse failed: {e}\n{src}"));
        assert!(parser.errors.is_empty(), "parse errors {:?} in:\n{src}", parser.errors);
        format_program(&program)
    }

    fn program_naming(k: &str) -> String {
        if k.starts_with(char::is_uppercase) {
            format!(
                "type `{k}` =\n  | `{k}`(Int)\n  | Other\n\nfn pick(v: `{k}`) -> Int = match v {{\n  `{k}`(n) => n,\n  Other => 0,\n}}\n\nfn make() -> `{k}` = `{k}`(1)\n"
            )
        } else {
            format!(
                "type Box = {{ `{k}`: Int }}\n\nfn `{k}`(`{k}`: Int, b: Box) -> Int = {{\n  var x = `{k}`\n  x = x + b.`{k}`\n  let r = Box {{ `{k}`: x }}\n  let f = (`{k}`) => `{k}` + 1\n  let g = match some(x) {{\n    some(`{k}`) => `{k}`,\n    none => 0,\n  }}\n  f(r.`{k}`) + g\n}}\n\nfn call() -> Int = `{k}`(`{k}`: 1, b: Box {{ `{k}`: 2 }})\n"
            )
        }
    }

    #[test]
    fn every_keyword_spelled_name_round_trips_with_its_backticks() {
        let mut n = 0;
        for k in keyword_spellings() {
            let src = program_naming(k);
            let once = fmt_source(&src);
            assert!(once.contains(&format!("`{k}`")), "fmt dropped the backticks of `{k}`:\n{once}");
            let twice = fmt_source(&once);
            assert_eq!(once, twice, "fmt -> parse -> fmt differs for `{k}`");
            n += 1;
        }
        assert!(n >= 30, "the keyword table read {n} spellings");
    }
}
