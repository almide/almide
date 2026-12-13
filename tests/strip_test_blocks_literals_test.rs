use almide::codegen::strip_test_blocks::{strip_test_blocks, UnterminatedTestBlock};

fn strip(src: &str) -> String {
    strip_test_blocks(src, "t.rs").expect("stripper lost a block end")
}

#[test]
fn unbalanced_braces_in_string_literals_do_not_eat_the_rest_of_the_file() {
    let src = r##"pub fn before() -> i32 { 1 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brace_escapes() {
        assert!(almide_regex_is_match(r"a\{x", "a{x"));
        assert!(almide_regex_full_match(r"a{2", "a{2"));
        assert_eq!(almide_regex_find(r"a{2,3}", "caaaab"), Some("aaa".to_string()));
    }
}

pub fn survivor(n: i32) -> i32 { n + 1 }
// ---- End Runtime ----
"##;
    let out = strip(src);
    assert!(out.contains("pub fn before()"), "text before the block was deleted:\n{out}");
    assert!(out.contains("pub fn survivor(n: i32) -> i32 { n + 1 }"), "the function after an unbalanced-literal test block was deleted:\n{out}");
    assert!(out.contains("// ---- End Runtime ----"), "the trailing comment was deleted:\n{out}");
    assert!(!out.contains("brace_escapes"), "the test block itself was not stripped:\n{out}");
    assert!(!out.contains("mod tests"), "the test block itself was not stripped:\n{out}");
}

#[test]
fn a_closing_brace_in_a_line_comment_does_not_close_the_block() {
    let src = r##"#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        // the module closes with a } like this one
        assert!(true);
    }
}

pub fn survivor() -> i32 { 7 }
"##;
    let out = strip(src);
    assert!(out.contains("pub fn survivor() -> i32 { 7 }"), "{out}");
    assert!(!out.contains("assert!(true)"), "{out}");
    assert!(
        !out.lines().any(|l| l.trim() == "}"),
        "a stray closing brace was left behind by an early block end:\n{out}"
    );
}

#[test]
fn an_escaped_quote_does_not_end_the_string_before_a_brace() {
    let src = r##"#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        let s = "he said \" { and never closed it";
        let t = "a backslash at the end \\";
        assert_eq!(s.len() + t.len() > 0, true);
    }
}

pub fn survivor() -> i32 { 9 }
"##;
    let out = strip(src);
    assert!(out.contains("pub fn survivor() -> i32 { 9 }"), "an escaped quote ended the string early:\n{out}");
    assert!(!out.contains("he said"), "{out}");
}

#[test]
fn braces_in_chars_raw_strings_and_block_comments_are_not_code() {
    let src = r####"#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        let open = '{';
        let esc = '\u{7b}';
        let quoted = '\'';
        let raw = r#"a { b "quoted" c"#;
        let deep = r###"still { open "## here"###;
        /* a block comment with { and a nested /* { */ inside */
        fn lifetimes<'a>(x: &'a str) -> &'a str { x }
        assert_eq!(lifetimes(raw).len() + deep.len() + open as usize + esc as usize + quoted as usize > 0, true);
    }
}

pub fn survivor() -> i32 { 11 }
"####;
    let out = strip(src);
    assert!(out.contains("pub fn survivor() -> i32 { 11 }"), "{out}");
    assert!(!out.contains("lifetimes"), "the test block was not stripped:\n{out}");
}

#[test]
fn an_unterminated_block_is_an_error_not_a_deletion() {
    let src = "pub fn before() {}\n\n#[cfg(test)]\nmod tests {\n    fn t() {\n        assert!(true);\n    }\n";
    let err = strip_test_blocks(src, "runtime/rs/src/example.rs")
        .expect_err("an unterminated test block must not be stripped silently");
    assert_eq!(
        err,
        UnterminatedTestBlock { file: "runtime/rs/src/example.rs".to_string(), line: 3 },
        "the error must name the file and the line the block opened on"
    );
    let msg = err.to_string();
    assert!(msg.contains("runtime/rs/src/example.rs:3"), "{msg}");
    assert!(msg.contains("unterminated"), "{msg}");
}

#[test]
fn an_unbalanced_literal_that_hides_the_end_is_reported_too() {
    let src = "#[cfg(test)]\nmod tests {\n    fn t() { let s = \"unterminated ...\n";
    let err = strip_test_blocks(src, "t.rs").expect_err("must not run to EOF");
    assert_eq!(err.line, 1);
}

#[test]
fn every_embedded_runtime_and_kernel_source_strips_cleanly() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut scanned = 0usize;
    let mut tails = 0usize;
    for dir in ["runtime/rs/src", "crates/almide-kernel/src", "crates/almide-rt-core/src"] {
        let d = root.join(dir);
        let mut paths: Vec<_> = std::fs::read_dir(&d)
            .unwrap_or_else(|e| panic!("{}: {e}", d.display()))
            .map(|e| e.expect("dir entry").path())
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        paths.sort();
        for path in paths {
            let src = std::fs::read_to_string(&path).expect("source");
            let label = path.display().to_string();
            let out = strip_test_blocks(&src, &label)
                .unwrap_or_else(|e| panic!("a source in the tree over-runs: {e}"));
            scanned += 1;
            if let Some(last) = src.lines().rev().find(|l| !l.trim().is_empty()) {
                if last.starts_with("//") && !last.starts_with("///") {
                    tails += 1;
                    assert!(out.contains(last), "{label}: the trailing comment `{last}` was stripped away");
                }
            }
        }
    }
    assert!(scanned >= 40, "only {scanned} sources scanned — the sweep went blind");
    assert!(tails >= 3, "only {tails} trailing-comment file(s) found — the tail clause went blind");
}

#[test]
fn a_file_without_a_test_block_is_unchanged() {
    let src = "pub fn a() -> i32 { 1 }\npub fn b() -> i32 { 2 }\n";
    assert_eq!(strip(src), src);
}
