use almide_base::names::{rust_safe_fn_name, test_name_matches_filter};

const BOTH: &str = "fn main() -> Unit = println(\"x\")\n\
\n\
test \"alpha passes\" {\n\
  assert_eq(1, 1)\n\
}\n\
\n\
test \"beta fails\" {\n\
  assert_eq(1, 2)\n\
}\n";

const ONLY_ALPHA: &str = "fn main() -> Unit = println(\"x\")\n\
\n\
test \"alpha passes\" {\n\
  assert_eq(1, 1)\n\
}\n";

const ONLY_BETA: &str = "fn main() -> Unit = println(\"x\")\n\
\n\
test \"beta fails\" {\n\
  assert_eq(1, 2)\n\
}\n";

fn render(source: &str, filter: Option<&str>) -> String {
    let ir = almide::wasm_leg::lower_to_ir_tests_with_deps("t.almd", source, &[], filter, None, &|_| Ok(()))
        .expect("the fixture lowers on the wasm leg");
    let (bytes, _) = almide_wasm::emit_program_with_ops(&ir).expect("the fixture emits on the wasm leg");
    almide_wasm_run::run_wasm(&bytes).expect("the embedded host runs the module").stdout
}

fn tests_built_in(source: &str, filter: Option<&str>) -> usize {
    render(source, filter).matches("test: ").count()
}

#[test]
fn no_filter_builds_every_test() {
    assert_eq!(tests_built_in(BOTH, None), tests_built_in(ONLY_ALPHA, None) * 2);
}

#[test]
fn filtering_to_one_test_renders_that_test_s_module_exactly() {
    assert_eq!(render(BOTH, Some("alpha")), render(ONLY_ALPHA, None));
    assert_eq!(render(BOTH, Some("beta")), render(ONLY_BETA, None));
    assert_ne!(render(ONLY_ALPHA, None), render(ONLY_BETA, None));
}

#[test]
fn a_filter_matching_nothing_still_renders_an_empty_runner() {
    assert_eq!(tests_built_in(BOTH, Some("zzz-no-such-test")), 0);
}

#[test]
fn the_predicate_matches_the_source_label_on_both_legs() {
    let ir_name = "__test_almd_0001_beta fails";
    assert_eq!(rust_safe_fn_name(ir_name), "__test_almd_0001_beta_fails");
    assert!(test_name_matches_filter("beta fails", "beta"));
    assert!(test_name_matches_filter("beta fails", "beta fails"));
    assert!(!test_name_matches_filter("beta fails", "beta_fails"));
    assert!(!test_name_matches_filter("beta fails", "BETA"));

    assert_eq!(render(BOTH, Some("beta fails")), render(ONLY_BETA, None));
    assert_eq!(tests_built_in(BOTH, Some("beta_fails")), 0);
    assert_eq!(tests_built_in(BOTH, Some("__test_almd_")), 0, "the mangled prefix is not part of any label");
}
