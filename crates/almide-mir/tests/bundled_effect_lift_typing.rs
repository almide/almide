fn front_end_verdict(src: &str) -> Result<(), String> {
    almide_mir::pipeline::ownership_certificates(src)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

fn assert_no_type_error(src: &str) {
    if let Err(e) = front_end_verdict(src) {
        assert!(!e.contains("type errors"), "the render front end disagrees with the checker: {e}");
    }
}

#[test]
fn a_lifted_bundled_option_reader_types_as_a_result() {
    assert_no_type_error(
        r#"import args

effect fn main() -> Result[Unit, String] = {
  println("opt=" + (args.option("out")! ?? "NONE"))
  ok(())
}
"#,
    );
}

#[test]
fn a_lifted_bundled_secret_reader_types_as_a_result() {
    assert_no_type_error(
        r#"import env
import secret

effect fn main() -> Unit = {
  let tok = env.secret("LIFT_TYPING_UNSET_PROBE")!
  match tok {
    some(t) => println("${string.len(secret.reveal(t))}"),
    none => println("unset"),
  }
}
"#,
    );
}

#[test]
fn a_template_effect_fn_keeps_its_raw_return() {
    assert_no_type_error(
        r#"import env

effect fn main() -> Unit = {
  println(env.get("LIFT_TYPING_UNSET_PROBE") ?? "none")
}
"#,
    );
}
