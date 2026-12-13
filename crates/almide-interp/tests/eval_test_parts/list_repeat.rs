#[test]
fn list_repeat_over_every_element_class() {
    let src = r#"fn main() -> Unit = {
  println("${list.repeat(0.0, 3)}")
  println("${list.repeat(-1.5, 2)}")
  println("${list.repeat(7, 2)}")
  println("${list.repeat(true, 2)}")
  println("${list.repeat("ab", 2)}")
  println("${list.repeat([1, 2], 2)}")
  println("${list.len(list.repeat(0.0, 0))}")
  println("${list.len(list.repeat(0.0, -4))}")
  let row = list.repeat(0.0, 2) + [1.0]
  println("${row}")
}
"#;
    let (code, out, err) = run(src);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out.trim(),
        "[0, 0, 0]\n[-1.5, -1.5]\n[7, 7]\n[true, true]\n[\"ab\", \"ab\"]\n[[1, 2], [1, 2]]\n0\n0\n[0, 0, 1]"
    );
}

#[test]
fn list_repeat_over_the_ceiling_aborts() {
    let src = r#"fn main() -> Unit = {
  println("${list.len(list.repeat(0.0, 268435457))}")
}
"#;
    let (code, _out, err) = run(src);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("repeat result too large"), "{err}");
}

#[test]
fn bytes_repeat_over_the_ceiling_aborts() {
    let src = r#"import bytes
fn main() -> Unit = {
  println("${bytes.len(bytes.repeat(bytes.from_list([1, 2]), 3))}")
  println("${bytes.len(bytes.repeat(bytes.from_list([1, 2]), 1073741825))}")
}
"#;
    let (code, out, err) = run(src);
    assert_eq!(code, 1, "{err}");
    assert_eq!(out.trim(), "6");
    assert!(err.contains("repeat result too large"), "{err}");
}
