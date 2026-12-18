use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn check(dir: &std::path::Path, name: &str, source: &str) -> String {
    let file = dir.join(name);
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

const RLE: &str = r#"fn rle_encode(s: String) -> String =
  let chars = string.to_list(s)
  in list.fold(chars, "", (acc, c) =>
    if string.is_empty(acc) then "1" + c
    else let last = string.get(acc, string.len(acc) - 1) ?? ""
         in if last == c
            then let count = int.parse(string.get(acc, 0) ?? "") ?? 1
                 in int.to_string(count + 1) + c
            else acc + "1" + c
  )
"#;

#[test]
fn a_let_in_written_as_an_expression_is_reported_once_with_the_code_rewritten() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(dir.path(), "rle.almd", RLE);
    assert_eq!(count(&out, "'let' is not an expression in Almide"), 2, "{out}");
    assert_eq!(count(&out, "error[E049]"), 1, "{out}");
    assert!(out.contains("let last = string.get(acc, string.len(acc) - 1) ?? \"\""), "{out}");
    assert!(out.contains("let count = int.parse(string.get(acc, 0) ?? \"\") ?? 1"), "{out}");
    assert!(out.contains("int.to_string(count + 1) + c"), "{out}");
    assert!(!out.contains("let x = 1"), "the generic snippet replaced the author's code:\n{out}");
    assert!(out.contains("3 error(s) found"), "{out}");
}

#[test]
fn a_syntax_error_hides_the_type_errors_of_its_own_declaration_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = format!("{RLE}\nfn width() -> Int = \"wide\"\n");
    let out = check(dir.path(), "two.almd", &source);
    assert_eq!(count(&out, "error[E003]"), 0, "a cascade from the damaged fn:\n{out}");
    assert_eq!(count(&out, "Expected expression"), 0, "{out}");
    assert!(out.contains("width"), "the other fn's own error must stay:\n{out}");
    assert!(out.contains("4 error(s) found"), "{out}");
}

#[test]
fn the_rewritten_let_in_checks_once_applied() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "fixed.almd",
        "fn pick(a: Int, b: Int) -> Int =\n  if a > b then {\n    let d = a - b\n    d * 2\n  } else b\n",
    );
    assert!(out.contains("No errors found"), "{out}");
}
