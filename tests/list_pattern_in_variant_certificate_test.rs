//! A list pattern inside a variant (or Option) pattern, with the subject itself
//! returned by another arm (#5184): the native certificate was rejected. Not a
//! `spec/` program: the per-file MIR classifier walls this match, which the
//! native build lowers after its desugaring.
use std::process::Command;

const PROGRAM: &str = r##"// A list pattern inside a variant (or Option) pattern, with the subject itself
// returned by another arm (#5184). The failing arms release the subject and
// the list taken out of it and leave the fn; the native certificate counted
// those releases on the path that goes on reading the list, and was rejected.
type Shape = | One(Int) | Many(List[Int]) | Named(List[String])

fn first_pair(s: Shape) -> Shape = match s {
  Many([0, x]) => One(x),
  _ => s,
}

fn any_pair(s: Shape) -> Shape = match s {
  Many([_, x]) => One(x),
  _ => s,
}

fn just_zero(s: Shape) -> Shape = match s {
  Many([0]) => One(1),
  _ => s,
}

fn second(o: List[Int]?) -> List[Int]? = match o {
  some([0, x]) => some([x]),
  _ => o,
}

test "the list arm" {
  assert_eq(first_pair(Many([0, 7])), One(7))
  assert_eq(any_pair(Many([3, 7])), One(7))
  assert_eq(just_zero(Many([0])), One(1))
  assert_eq(second(some([0, 7])), some([7]))
}

test "the subject comes back whole" {
  assert_eq(first_pair(Many([1, 7])), Many([1, 7]))
  assert_eq(first_pair(Many([0, 7, 8])), Many([0, 7, 8]))
  assert_eq(first_pair(Named(["a", "b"])), Named(["a", "b"]))
  assert_eq(any_pair(Many([])), Many([]))
  assert_eq(just_zero(Many([0, 7])), Many([0, 7]))
  assert_eq(second(some([1, 7])), some([1, 7]))
  assert_eq(second(none), none)
}
"##;

#[test]
fn the_program_is_certified_and_right_on_both_targets() {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("shape_test.almd"), PROGRAM).expect("source");
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["test", "--target", target, "shape_test.almd"]).current_dir(dir.path()).output().expect("almide test");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && !text.contains("REJECT"), "{target}: {text}");
    }
}
