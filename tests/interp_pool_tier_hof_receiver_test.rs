fn run(source: &str) -> almide_interp::RunOutcome {
    let ir = almide::wasm_leg::lower_to_ir("spec/wasm_cross/probe.almd", source)
        .expect("front failed");
    almide_interp::Interpreter::new(&ir).run_main()
}

#[test]
fn a_top_level_hof_receiver_is_left_alone() {
    let out = run(
        "fn main() -> Unit = {\n\
         \x20 let m = matrix.from_lists([[1.0]])\n\
         \x20 let xs = [0, 1, 2, 3, 4, 5, 6, 7, 8]\n\
         \x20 println(\"${list.map(xs, (x) => x * 2)} ${matrix.rows(m)}\")\n\
         }\n",
    );
    assert_eq!(out.status, almide_interp::RunStatus::Ok, "stderr=<{}>", out.stderr);
    assert_eq!(out.stdout, "[0, 2, 4, 6, 8, 10, 12, 14, 16] 1\n");
}
