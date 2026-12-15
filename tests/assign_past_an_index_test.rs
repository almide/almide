use std::process::{Command, Output};

const PROGRAM: &str = include_str!("../spec/wasm_cross/assign_past_an_index.almd");

const EXPECTED: &str = r#"[[1, 2], [5, 4]] [[1, 2], [3, 4]]
P { n: 9, tags: ["z"] } 1 ["a"]
[[1, 7], [5, 4]] [[1, 2], [5, 4]] ["q"] []
[[[0, 0]], [[0, 3]]]
["k": 1, "new": 4] ["k": 1]
[[1, 6], [15, 4]]
[[1, 1], [15, 4]] 1
[[1, 1], [8, 4]] ["row", "col", "value"]
[[9, 1], [9, 0]]
42
[[1, 0, 0], [0, 1, 2], [0, 2, 1]]
"#;

fn run(source: &str, target: &str) -> Output {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("place.almd");
    std::fs::write(&file, source).expect("write");
    Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", target]).arg(&file).output().expect("run almide")
}

#[test]
fn an_assignment_goes_through_an_index_on_both_targets() {
    for target in ["rust", "wasm"] {
        let out = run(PROGRAM, target);
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{target}");
    }
}

#[test]
fn an_index_past_the_end_stops_the_program_before_the_write() {
    for place in ["g[2][0]", "g[0][2]", "g[-1][0]"] {
        let source = format!("effect fn main() -> Unit = {{\n  var g = [[1, 2], [3, 4]]\n  {place} = 9\n  println(\"${{g}}\")\n}}\n");
        for target in ["rust", "wasm"] {
            let out = run(&source, target);
            assert_eq!(out.status.code(), Some(1), "{place} on {target}");
            assert!(out.stdout.is_empty(), "{place} on {target}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("index out of bounds"), "{place} on {target}");
        }
    }
}

#[test]
fn a_let_is_not_written_through_an_index() {
    let out = run("effect fn main() -> Unit = {\n  let g = [[1]]\n  g[0][0] = 2\n  println(\"${g}\")\n}\n", "rust");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("error[E009]"), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_module_level_var_is_written_through_an_index() {
    let source = "var world = [[0, 0], [0, 0]]\n\neffect fn main() -> Unit = {\n  world[1][1] = 2\n  println(\"${world}\")\n}\n";
    for target in ["rust", "wasm"] {
        let out = run(source, target);
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "[[0, 0], [0, 2]]\n", "{target}");
    }
}
