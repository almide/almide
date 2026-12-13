fn render(src: &str) -> String {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || almide_mir::pipeline::try_render_rust_source(&src).map_err(|e| e.to_string()))
        .unwrap()
        .join()
        .unwrap()
        .unwrap_or_else(|e| panic!("the program walls: {e}"))
}

fn rendered_fn(out: &str, name: &str) -> (String, String) {
    let lines: Vec<&str> = out.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim_start().starts_with("fn ") && l.contains(&format!("_{name}(")))
        .unwrap_or_else(|| panic!("{name} is rendered:\n{out}"));
    let end = (at + 1..lines.len()).find(|&k| lines[k].starts_with("fn ")).unwrap_or(lines.len());
    (lines[at].to_string(), lines[at + 1..end].join("\n"))
}

fn run_native(src: &str) -> String {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("p.almd");
    std::fs::write(&file, src).expect("source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").arg(&file).output().expect("almide run");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_prepend_to_a_list_of_lists_carry_moves_its_elements() {
    let src = r#"
fn push_front(n: Int, xss: List[List[Int]]) -> List[List[Int]] = if n <= 0 then xss
else push_front(n - 1, [[n, n]] + xss)

effect fn main() -> Unit = {
  let r = push_front(1000, [[0]])
  let first = list.get(r, 0) ?? []
  let last = list.get(r, 1000) ?? []
  println("${list.len(r)} ${list.len(first)} ${list.get(first, 0) ?? 0} ${list.get(last, 0) ?? 9}")
}
"#;
    let out = render(src);
    let (header, body) = rendered_fn(&out, "push_front");
    assert!(!header.contains('&'), "the consumed carry param is a move param:\n{header}\n{body}");
    assert!(body.contains("r.extend("), "the prepend moves the dying slot's elements:\n{header}\n{body}");
    assert_eq!(run_native(src), "1001 2 1 0\n");
}

#[test]
fn a_right_operand_read_after_the_concat_is_cloned_and_its_param_borrowed() {
    let src = r#"
fn wrap(xss: List[List[Int]]) -> Int = {
  let ys = [[7]] + xss
  list.len(ys) + list.len(xss)
}

effect fn main() -> Unit = {
  let xss = [[1], [2, 3]]
  println("${wrap(xss)} ${list.len(xss)}")
}
"#;
    let out = render(src);
    let (header, body) = rendered_fn(&out, "wrap");
    assert!(header.contains('&'), "a param read after the `+` stays borrowed:\n{header}\n{body}");
    assert!(!body.contains("r.extend("), "a live right operand is cloned, not moved:\n{header}\n{body}");
    assert!(body.contains("extend_from_slice"), "a live right operand is cloned:\n{header}\n{body}");
    assert_eq!(run_native(src), "5 2\n");
}

#[test]
fn a_list_of_lists_param_grown_by_concat_is_taken_over() {
    let src = r#"
fn add_back(xss: List[List[Int]]) -> List[List[Int]] = xss + [[9]]

effect fn main() -> Unit = {
  let a = add_back([[1], [2]])
  println("${list.len(a)} ${list.get(list.get(a, 2) ?? [], 0) ?? 0}")
}
"#;
    let out = render(src);
    let (header, body) = rendered_fn(&out, "add_back");
    assert!(!header.contains('&'), "the grown param is a move param:\n{header}\n{body}");
    assert_eq!(run_native(src), "3 9\n");
}

#[test]
fn a_dying_scalar_right_operand_keeps_the_slice_copy() {
    let src = r#"
fn front(n: Int) -> Int = {
  let xs = [1, 2, 3, n]
  let ys = [n] + xs
  list.len(ys)
}

effect fn main() -> Unit = println("${front(5)}")
"#;
    let out = render(src);
    let (header, body) = rendered_fn(&out, "front");
    assert!(!body.contains("r.extend("), "scalar elements are block-copied:\n{header}\n{body}");
    assert_eq!(run_native(src), "5\n");
}
