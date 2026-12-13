#[cfg(test)]
mod tests {
    use crate::ast::{AttrValue, Decl, Program};
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn parse_program(src: &str) -> Program {
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        parser.parse().expect("parse succeeds")
    }

    fn first_fn(program: &Program) -> &Decl {
        program
            .decls
            .iter()
            .find(|d| matches!(d, Decl::Fn { .. }))
            .expect("at least one fn decl")
    }

    #[test]
    fn extern_attr_still_goes_to_typed_struct() {
        let prog = parse_program(
            r#"@extern(rust, "libfoo", "bar")
fn ext(x: Int) -> Int"#,
        );
        let Decl::Fn { extern_attrs, export_attrs, attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(extern_attrs.len(), 1, "extern routed to typed struct");
        assert_eq!(extern_attrs[0].target.as_str(), "rust");
        assert_eq!(extern_attrs[0].module.as_str(), "libfoo");
        assert_eq!(extern_attrs[0].function.as_str(), "bar");
        assert!(export_attrs.is_empty());
        assert!(
            attrs.is_empty(),
            "@extern must not also leak into generic attrs",
        );
    }

    fn parse_err(src: &str) -> String {
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        match parser.parse() {
            Ok(_) if parser.errors.is_empty() => panic!("expected a parse error for {src}"),
            Ok(_) => parser.errors.iter().map(|e| format!("{e:?}")).collect::<Vec<_>>().join("\n"),
            Err(e) => e,
        }
    }

    #[test]
    fn extern_returns_promise_is_recorded() {
        for src in [
            "@extern(wasm, \"js\", \"kv_get\", returns: promise)\nfn kv_get(k: String) -> String",
            "@extern(wasm, \"js\", \"kv_get\", returns = promise)\neffect fn kv_get(k: String) -> String",
        ] {
            let prog = parse_program(src);
            let Decl::Fn { extern_attrs, attrs, .. } = first_fn(&prog) else { panic!("expected fn") };
            assert_eq!(extern_attrs.len(), 1);
            assert!(extern_attrs[0].returns_promise, "{src}");
            assert_eq!(extern_attrs[0].function.as_str(), "kv_get");
            assert!(attrs.is_empty());
        }
        let prog = parse_program("@extern(wasm, \"js\", \"kv_get\")\nfn kv_get(k: String) -> String");
        let Decl::Fn { extern_attrs, .. } = first_fn(&prog) else { panic!("expected fn") };
        assert!(!extern_attrs[0].returns_promise);
    }

    #[test]
    fn extern_named_args_other_than_returns_promise_are_refused() {
        let cases = [
            ("@extern(wasm, \"js\", \"f\", async: true)\nfn f() -> Int", "no named argument `async`"),
            ("@extern(wasm, \"js\", \"f\", returns: future)\nfn f() -> Int", "takes only `promise`"),
            ("@extern(wasm, \"js\", \"f\", returns: \"promise\")\nfn f() -> Int", "takes only `promise`"),
            ("@extern(wasm, \"js\", \"f\", returns: promise, returns: promise)\nfn f() -> Int", "repeats"),
            ("@extern(wasm, \"js\", \"f\", promise)\nfn f() -> Int", "got 4"),
            ("@extern(wasm, \"env\", \"f\", returns: promise)\nfn f() -> Int", "applies only to @extern(wasm, "),
            ("@extern(rust, \"js\", \"f\", returns: promise)\nfn f() -> Int", "applies only to @extern(wasm, "),
        ];
        for (src, want) in cases {
            let e = parse_err(src);
            assert!(e.contains(want), "{src}: {e}");
            assert!(e.contains("returns: promise"), "the hint names the accepted spelling: {e}");
        }
    }

    #[test]
    fn export_attr_still_goes_to_typed_struct() {
        let prog = parse_program(
            r#"@export(c, "bridge_add")
fn add(a: Int, b: Int) -> Int"#,
        );
        let Decl::Fn { extern_attrs, export_attrs, attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert!(extern_attrs.is_empty());
        assert_eq!(export_attrs.len(), 1);
        assert_eq!(export_attrs[0].target.as_str(), "c");
        assert_eq!(export_attrs[0].symbol.as_str(), "bridge_add");
        assert!(attrs.is_empty());
    }

    #[test]
    fn export_returns_address_is_recorded() {
        for src in [
            "@export(wasm, \"in_alloc\", returns: address)\neffect fn in_alloc(n: Int) -> Region",
            "@export(wasm, \"in_alloc\", returns = address)\neffect fn in_alloc(n: Int) -> Region",
        ] {
            let prog = parse_program(src);
            let Decl::Fn { export_attrs, attrs, .. } = first_fn(&prog) else { panic!("expected fn") };
            assert_eq!(export_attrs.len(), 1);
            assert!(export_attrs[0].returns_address, "{src}");
            assert_eq!(export_attrs[0].symbol.as_str(), "in_alloc");
            assert!(attrs.is_empty());
        }
        let prog = parse_program("@export(wasm, \"in_alloc\")\neffect fn in_alloc(n: Int) -> Region");
        let Decl::Fn { export_attrs, .. } = first_fn(&prog) else { panic!("expected fn") };
        assert!(!export_attrs[0].returns_address);
    }

    #[test]
    fn export_named_args_other_than_returns_address_are_refused() {
        let cases = [
            ("@export(wasm, \"f\", result: address)\nfn f() -> Region", "no named argument `result`"),
            ("@export(wasm, \"f\", result = \"address\")\nfn f() -> Region", "no named argument `result`"),
            ("@export(wasm, \"f\", returns: pair)\nfn f() -> Region", "takes only `address`"),
            ("@export(wasm, \"f\", returns: \"address\")\nfn f() -> Region", "takes only `address`"),
            ("@export(wasm, \"f\", returns: address, returns: address)\nfn f() -> Region", "repeats"),
            ("@export(wasm, \"f\", address)\nfn f() -> Region", "got 3"),
            ("@export(wasm, \"f\", returns: address, \"g\")\nfn f() -> Region", "positional argument after a named one"),
            ("@export(c, \"f\", returns: address)\nfn f() -> Int", "applies only to @export(wasm, "),
        ];
        for (src, want) in cases {
            let e = parse_err(src);
            assert!(e.contains(want), "{src}: {e}");
            assert!(e.contains("returns: address"), "the hint names the accepted spelling: {e}");
        }
    }

    #[test]
    fn pure_attribute_with_no_parens() {
        let prog = parse_program("@pure\nfn f(x: Int) -> Int");
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].name.as_str(), "pure");
        assert!(
            attrs[0].args.is_empty(),
            "@pure with no parens has no args",
        );
    }

    #[test]
    fn inline_rust_template_string_arg() {
        let prog = parse_program(
            r#"@inline_rust("almide_rt_int_to_string({n})")
fn to_string(n: Int) -> String"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].name.as_str(), "inline_rust");
        assert_eq!(attrs[0].args.len(), 1);
        assert!(attrs[0].args[0].name.is_none(), "positional arg");
        match &attrs[0].args[0].value {
            AttrValue::String { value } => {
                assert_eq!(value, "almide_rt_int_to_string({n})");
            }
            other => panic!("expected string, got {other:?}"),
        }
    }

    #[test]
    fn intrinsic_attribute_symbol_arg() {
        let prog = parse_program(
            r#"@intrinsic("almide_rt_int_parse")
fn parse(s: String) -> Result[Int, String]"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].name.as_str(), "intrinsic");
        assert_eq!(attrs[0].args.len(), 1);
        assert!(attrs[0].args[0].name.is_none(), "positional arg");
        match &attrs[0].args[0].value {
            AttrValue::String { value } => {
                assert_eq!(value, "almide_rt_int_parse");
            }
            other => panic!("expected string, got {other:?}"),
        }
    }

    #[test]
    fn schedule_with_named_args() {
        let prog = parse_program(
            r#"@schedule(device=gpu, tile=32, unroll=true)
fn gemm(a: Matrix, b: Matrix) -> Matrix"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        let attr = &attrs[0];
        assert_eq!(attr.name.as_str(), "schedule");
        assert_eq!(attr.args.len(), 3);

        assert_eq!(attr.args[0].name.as_ref().unwrap().as_str(), "device");
        assert!(matches!(&attr.args[0].value, AttrValue::Ident { name } if name.as_str() == "gpu"));

        assert_eq!(attr.args[1].name.as_ref().unwrap().as_str(), "tile");
        assert!(matches!(&attr.args[1].value, AttrValue::Int { value: 32 }));

        assert_eq!(attr.args[2].name.as_ref().unwrap().as_str(), "unroll");
        assert!(matches!(&attr.args[2].value, AttrValue::Bool { value: true }));
    }

    #[test]
    fn multiple_attributes_stack_and_preserve_order() {
        let prog = parse_program(
            r#"@pure
@inline_rust("a")
@schedule(tile=8)
fn multi(x: Int) -> Int"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(attrs.len(), 3);
        assert_eq!(attrs[0].name.as_str(), "pure");
        assert_eq!(attrs[1].name.as_str(), "inline_rust");
        assert_eq!(attrs[2].name.as_str(), "schedule");
    }

    #[test]
    fn extern_mixed_with_generic_attrs() {
        let prog = parse_program(
            r#"@extern(rust, "m", "f")
@pure
fn mixed(x: Int) -> Int"#,
        );
        let Decl::Fn { extern_attrs, attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(extern_attrs.len(), 1);
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].name.as_str(), "pure");
    }

    #[test]
    fn negative_int_value_parses() {
        let prog = parse_program(
            r#"@meta(threshold=-1)
fn f(x: Int) -> Int"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        match &attrs[0].args[0].value {
            AttrValue::Int { value } => assert_eq!(*value, -1),
            other => panic!("expected int, got {other:?}"),
        }
    }

    #[test]
    fn hex_int_value_parses() {
        let prog = parse_program(
            r#"@align(mask=0xff)
fn f(x: Int) -> Int"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        match &attrs[0].args[0].value {
            AttrValue::Int { value } => assert_eq!(*value, 0xff),
            other => panic!("expected int, got {other:?}"),
        }
    }

    #[test]
    fn empty_parens_attribute() {
        let prog = parse_program(
            r#"@inline()
fn f(x: Int) -> Int"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].name.as_str(), "inline");
        assert!(attrs[0].args.is_empty());
    }

    #[test]
    fn malformed_extern_arity_is_diagnostic_not_crash() {
        let src = r#"@extern(rust, "only_one_string")
fn broken(x: Int) -> Int"#;
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let _ = parser.parse();
        let joined: String = parser
            .errors
            .iter()
            .map(|d| d.display())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            joined.contains("@extern expects 3 positional arguments"),
            "error should mention extern arity, got: {joined}",
        );
    }

    #[test]
    fn unquoted_string_is_rejected_as_ident() {
        let prog = parse_program(
            r#"@inline_rust(foo)
fn f(x: Int) -> Int"#,
        );
        let Decl::Fn { attrs, .. } = first_fn(&prog) else {
            panic!("expected fn")
        };
        match &attrs[0].args[0].value {
            AttrValue::Ident { name } => assert_eq!(name.as_str(), "foo"),
            other => panic!("expected ident, got {other:?}"),
        }
    }

    #[test]
    fn lonely_at_is_diagnostic() {
        let src = "@";
        let tokens = Lexer::tokenize(src);
        let mut parser = Parser::new(tokens);
        let _ = parser.parse();
        let joined: String = parser
            .errors
            .iter()
            .map(|d| d.display())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            joined.contains("Expected attribute name")
                || joined.contains("Expected")
                || !joined.is_empty(),
            "expected at least one diagnostic for lonely '@', got: {joined}",
        );
    }
}
