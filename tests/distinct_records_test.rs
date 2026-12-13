use std::process::Command;

const DECLS: &str = "type UserId = { id: Int }\n\
type OrderId = { id: Int }\n\
type Buyer = UserId\n\
type Shape = { id: Int, .. }\n\
type Boxed[T] = { v: T }\n\
type Held[T] = { v: T }\n\
fn take(u: UserId) -> Int = u.id\n\
fn same[T](a: T, b: T) -> Int = 1\n\
fn open(s: Shape) -> Int = s.id\n\
fn unbox(b: Boxed[Int]) -> Int = b.v\n";

fn almide(args: &[&str], body: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    let source = format!(
        "{DECLS}fn run(u: UserId, o: OrderId, b: Buyer, h: Held[Int], n: Int) -> Int = {{\n  {body}\n}}\n\
         fn main() -> Unit = println(\"${{run(UserId {{ id: 1 }}, OrderId {{ id: 1 }}, UserId {{ id: 1 }}, Held {{ v: 1 }}, 1)}}\")\n"
    );
    std::fs::write(&file, source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).arg(&file).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn a_record_is_not_another_record_with_the_same_fields() {
    for body in [
        "take(o)",
        "o |> take",
        "{ let x: UserId = o; x.id }",
        "{ var x = u; x = o; x.id }",
        "list.len([u, o])",
        "{ var xs = [u]; list.push(xs, o); list.len(xs) }",
        "{ var xs = [u]; xs[0] = o; list.len(xs) }",
        "{ var m = [\"k\": u]; m[\"k\"] = o; map.len(m) }",
        "{ let x = if n > 0 then u else o; x.id }",
        "{ let x = match n { 0 => u, _ => o }; x.id }",
        "same(u, o)",
        "{ let x: Option[UserId] = some(o); if x == none then 0 else 1 }",
        "{ let x: Result[UserId, String] = ok(o); if result.is_ok(x) then 0 else 1 }",
        "{ let x = some(u) ?? o; x.id }",
        "{ let x: (UserId, Int) = (o, 1); x.1 }",
        "{ let f: (Int) -> UserId = (i) => o; f(1).id }",
        "list.len([u] + [o])",
        "if list.contains([u], o) then 0 else 1",
        "if u == o then 0 else 1",
        "unbox(h)",
    ] {
        let (ok, text) = almide(&["check"], body);
        assert!(!ok && text.contains("error[E"), "`{body}`: want it refused, got:\n{text}");
    }
}

#[test]
fn an_alias_a_shape_and_an_unnamed_record_are_accepted_and_run() {
    for body in ["take(b)", "take(u)", "take({ id: 1 })", "open(o) * open(u)", "same(u, b)", "{ let x: UserId = { id: 1 }; x.id }"] {
        for target in [&["run"][..], &["run", "--target", "wasm"][..]] {
            let (ok, text) = almide(target, body);
            assert!(ok && text.lines().any(|l| l == "1"), "`{body}` on {target:?}: want 1, got:\n{text}");
        }
    }
}
