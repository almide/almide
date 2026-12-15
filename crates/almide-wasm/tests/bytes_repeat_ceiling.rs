mod harness;
use harness::run_wasm;

fn run(src: &str) -> (i32, String, String) {
    let ir = almide_spine::s5::lower_to_ir("probe.almd", src).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("emit");
    let r = run_wasm(&bytes).expect("run");
    (r.exit, r.stdout, r.stderr)
}

#[test]
fn bytes_repeat_over_the_ceiling_is_the_repeat_abort() {
    for n in ["1073741825", "9223372036854775807"] {
        let src = format!(
            "fn main() -> Unit = {{\n  println(\"${{bytes.len(bytes.repeat(bytes.from_list([1, 2]), 3))}}\")\n  println(\"${{bytes.len(bytes.repeat(bytes.from_list([1, 2]), {n}))}}\")\n}}\n"
        );
        let (exit, out, err) = run(&src);
        assert_eq!(exit, 1, "n={n}: {out} / {err}");
        assert_eq!(out, "6\n", "n={n}");
        assert_eq!(err, "Error: repeat result too large\n", "n={n}");
    }
}
