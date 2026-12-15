use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SRC: &str = r#"type Kid = { size: Int, lines: Int, kids: List[Kid] }
type Item = { size: Int, kids: List[Kid] }

fn kid_size(u: Item, k: Int) -> Int = match list.get(u.kids, k) { some(x) => x.size, none => 0 }

fn total(u: Item) -> Int = {
  var k = 0
  var t = 0
  while k < list.len(u.kids) {
    t = t + kid_size(u, k)
    k = k + 1
  }
  t
}

fn grow(mut out: List[Kid], n: Int) -> Unit = {
  var i = 0
  while i < n {
    list.push(out, Kid { size: i, lines: 1, kids: [] })
    i = i + 1
  }
}

effect fn main() -> Unit = {
  var out: List[Kid] = []
  grow(out, 50)
  grow(out, 30)
  let u = Item { size: 0, kids: out }
  println(int.to_string(list.len(u.kids)) + " " + int.to_string(total(u)) + " " + int.to_string(kid_size(u, 79)) + " " + int.to_string(kid_size(u, 80)))
}
"#;

fn body_of<'a>(rust: &'a str, name: &str) -> &'a str {
    let start = rust.find(&format!("fn almd_{name}(")).unwrap_or_else(|| panic!("{name} is rendered"));
    let body = &rust[start..];
    &body[..body.find("\n}\n").unwrap_or_else(|| panic!("the end of {name}"))]
}

#[test]
fn a_field_list_of_a_borrowed_record_lends_its_element_and_a_record_push_onto_a_param_list_pushes_in_place() {
    let dir = std::env::temp_dir().join(format!("almide-lent-field-record-push-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.almd");
    std::fs::write(&src, SRC).unwrap();
    for target in [None, Some("wasm")] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src).env("ALMIDE_CERTIFY_OWNERSHIP", "fail");
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let out = cmd.output().expect("almide");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "80 1660 29 0\n", "{target:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    let out = Command::new(almide())
        .arg("build").arg(&src).arg("-o").arg(dir.join("prog"))
        .env("ALMIDE_CERTIFY_OWNERSHIP", "fail")
        .env("ALMIDE_RUN_PROJECT_DIR", dir.join("project"))
        .output()
        .expect("almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let rust = std::fs::read_to_string(dir.join("project/src/main.rs")).expect("the generated program");
    let read = body_of(&rust, "kid_size");
    assert!(read.contains("Option<&"), "kid_size still copies the element it reads one field of:\n{read}");
    let push = body_of(&rust, "grow");
    assert!(!push.contains("almide_list!["), "grow still builds a one-element list per push:\n{push}");
    assert!(push.contains(".push("), "grow does not push the record onto its list:\n{push}");
    let _ = std::fs::remove_dir_all(&dir);
}
