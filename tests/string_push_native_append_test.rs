fn render(src: &str) -> String {
    almide_mir::pipeline::try_render_rust_source(src)
        .unwrap_or_else(|e| panic!("the v1 native render walled: {e:?}\n{src}"))
}

fn main_body(rust: &str) -> &str {
    let at = rust.find("\nfn main()").expect("the render has a main");
    &rust[at..]
}

fn builder(step: &str) -> String {
    format!(
        "effect fn main() -> Unit = {{
  var s = string.repeat(\"a\", 20000)
  var i = 0
  while i < 400000 {{
    {step}
    i = i + 1
  }}
  println(int.to_string(string.len(s)))
}}
"
    )
}

#[test]
fn a_builder_loop_appends_in_place() {
    for step in ["string.push(s, \"b\")", "s = s + \"b\"", "string.push(s, int.to_string(i % 10))"] {
        let rust = render(&builder(step));
        let body = main_body(&rust);
        assert!(
            body.contains(".push_str(") && !body.contains("rt_str_concat("),
            "`{step}` must append in place, not concat a fresh copy per step:\n{body}"
        );
    }
}

#[test]
fn pushing_a_string_onto_itself_keeps_the_concat() {
    let rust = render(
        "effect fn main() -> Unit = {
  var n = 0
  while n < 3 {
    n = n + 1
  }
  var w = int.to_string(n) + \"b\"
  string.push(w, w)
  println(int.to_string(string.len(w)))
  println(w)
}
",
    );
    let self_push = main_body(&rust).lines().any(|l| {
        let Some((recv, arg)) = l.trim().split_once(".push_str(&") else { return false };
        let recv = recv.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or(recv);
        arg.trim_end_matches([')', ';', ' ']).trim_end_matches("[..]") == recv
    });
    assert!(!self_push, "`s.push_str(&s)` cannot borrow `s` twice:\n{rust}");
    let body = main_body(&rust);
    assert!(
        body.contains("rt_str_concat(") || body.contains(".concat(&v") || body.contains("format_args!(\"{}{}\", &v"),
        "the self-append is neither a concat nor two in-place reads:\n{rust}"
    );
}
