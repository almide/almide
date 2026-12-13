mod harness;
use harness::run_wasm;

fn show(r: &harness::RunResult) -> String {
    format!("exit {} stdout {:?} stderr {:?}", r.exit, r.stdout, r.stderr)
}

fn emit(src: &str, checked: bool) -> Vec<u8> {
    emit_at("probe.almd", src, checked)
}

fn emit_at(path: &str, src: &str, checked: bool) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir(path, src).expect("front");
    let _checked = checked.then(almide_wasm::checked_alloc::CheckedGuard::set);
    almide_wasm::emit_program(&ir).expect("emit")
}

const SMALL_CHURN: &str = r#"fn main() -> Unit = {
  var acc = 0
  for i in 0..<1000 {
    let s = "row " + int.to_string(i)
    acc = acc + string.len(s)
  }
  println("${acc}")
}
"#;

const RAW_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../proofs/fixtures/heap-check/raw");

fn emit_raw(name: &str, checked: bool) -> Vec<u8> {
    almide::check::grant_stdlib_authority(std::path::Path::new(RAW_DIR)).expect("the raw controls' directory");
    let path = format!("{RAW_DIR}/{name}");
    let src = std::fs::read_to_string(&path).expect("read the control");
    emit_at(&path, &src, checked)
}

#[test]
fn off_is_byte_identical_and_on_changes_only_the_allocator() {
    let plain = emit(SMALL_CHURN, false);
    let checked = emit(SMALL_CHURN, true);
    assert_ne!(plain, checked, "the switch must change the module");
    assert_eq!(emit(SMALL_CHURN, false), plain, "the guard must restore the shipped module");
}

#[test]
fn an_honest_program_runs_the_same_under_the_check() {
    let plain = run_wasm(&emit(SMALL_CHURN, false)).expect("run");
    let checked = run_wasm(&emit(SMALL_CHURN, true)).expect("run");
    assert_eq!((plain.exit, &plain.stdout), (0, &"6890\n".to_string()));
    assert_eq!((checked.exit, &checked.stdout, &checked.stderr), (0, &plain.stdout, &plain.stderr));
}

#[test]
fn a_write_after_free_is_caught_on_reuse() {
    let plain = run_wasm(&emit_raw("uaf_write.almd", false)).expect("run");
    assert_eq!(plain.exit, 0, "the ordinary build corrupts silently: {}", show(&plain));
    let checked = run_wasm(&emit_raw("uaf_write.almd", true)).expect("run");
    assert_eq!(checked.exit, almide_wasm::checked_alloc::EXIT, "{}", show(&checked));
    assert!(checked.stderr.contains(almide_wasm::checked_alloc::TEXT), "{}", show(&checked));
    assert!(checked.stdout.is_empty(), "the check fires before the program prints: {}", show(&checked));
}

#[test]
fn a_write_past_the_end_is_caught_on_free() {
    let plain = run_wasm(&emit_raw("overrun_write.almd", false)).expect("run");
    assert_eq!((plain.exit, plain.stdout.as_str()), (0, "wrote 16 into 4\n"), "the ordinary build corrupts silently: {}", show(&plain));
    let checked = run_wasm(&emit_raw("overrun_write.almd", true)).expect("run");
    assert_eq!(checked.exit, almide_wasm::checked_alloc::EXIT, "{}", show(&checked));
    assert!(checked.stderr.contains(almide_wasm::checked_alloc::OVERRUN_TEXT), "{}", show(&checked));
}
