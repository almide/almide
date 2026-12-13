fn rendered_fn(src: &str, name: &str) -> String {
    let rust = almide_mir::pipeline::try_render_rust_source(src).expect("renders on the certified path");
    let head = format!("fn {name}(");
    let at = rust.find(&head).unwrap_or_else(|| panic!("no `{head}` in the render"));
    let body = &rust[at..];
    let end = body.find("\n}\n").expect("fn body ends");
    body[..end].to_string()
}

#[test]
fn rendered_tri_recurses_once_per_node() {
    let base = std::iter::repeat_n("n", 30).collect::<Vec<_>>().join(" * ");
    let src = format!("fn tri(n: Int) -> Int = if n <= 1 then {base} - 3 else tri(n - 1) + tri(n - 3)\n\nfn main() -> Unit = println(int.to_string(tri(20)))\n");
    let src = src.as_str();
    let body = rendered_fn(src, "almd_tri");
    let calls = body.matches("almd_tri(").count() - 1;
    assert_eq!(calls, 1, "one recursive call per node, the other folded into a loop:\n{body}");
    assert!(body.contains("loop {"), "the accumulator loop:\n{body}");
}

#[test]
fn a_subtraction_recursion_keeps_both_calls() {
    let base = std::iter::repeat_n("n", 30).collect::<Vec<_>>().join(" * ");
    let src = format!("fn g(n: Int) -> Int = if n < 2 then {base} else g(n - 1) - g(n - 2)\n\nfn main() -> Unit = println(int.to_string(g(20)))\n");
    let body = rendered_fn(&src, "almd_g");
    assert_eq!(body.matches("almd_g(").count() - 1, 2, "{body}");
}
