mod harness;
use almide_wasm_run::run_wasm_capped;

const MIB: usize = 1024 * 1024;

fn holding(blocks: usize) -> Vec<u8> {
    let src = format!(
        "fn main() -> Unit = {{\n  var keep: List[Bytes] = []\n  var i = 0\n  while i < {blocks} {{\n    list.push(keep, bytes.zeros(1048576))\n    i = i + 1\n  }}\n  println(int.to_string(list.len(keep)))\n}}\n"
    );
    let ir = almide_spine::s5::lower_to_ir("heap_growth_under_a_budget.almd", &src).expect("front");
    almide_wasm::emit_program(&ir).expect("emit")
}

#[test]
fn a_program_fits_a_budget_a_quarter_above_what_it_holds() {
    for blocks in [20usize, 28] {
        let budget = blocks * MIB * 5 / 4;
        let r = run_wasm_capped(&holding(blocks), budget).expect("engine");
        assert_eq!(r.exit, 0, "{blocks} MiB held under a budget of {} MiB: {}", budget / MIB, r.stderr);
        assert_eq!(r.stdout, format!("{blocks}\n"));
    }
}

#[test]
fn a_refused_larger_request_is_asked_again_for_the_pages_needed() {
    let r = run_wasm_capped(&holding(20), 22 * MIB).expect("engine");
    assert_eq!(r.exit, 0, "20 MiB held under a budget of 22 MiB: {}", r.stderr);
    assert_eq!(r.stdout, "20\n");
}

fn small_after_a_freed_spike(small: usize) -> Vec<u8> {
    let src = format!(
        "fn spike() -> Int = {{\n  let b = bytes.zeros(16777216)\n  bytes.len(b)\n}}\n\nfn main() -> Unit = {{\n  let n = spike()\n  var keep: List[Bytes] = []\n  var i = 0\n  while i < {small} {{\n    list.push(keep, bytes.zeros(4000))\n    i = i + 1\n  }}\n  println(int.to_string(n + list.len(keep)))\n}}\n"
    );
    let ir = almide_spine::s5::lower_to_ir("heap_growth_under_a_budget.almd", &src).expect("front");
    almide_wasm::emit_program(&ir).expect("emit")
}

#[test]
fn small_blocks_are_carved_from_a_freed_large_extent() {
    let r = run_wasm_capped(&small_after_a_freed_spike(3000), 20 * MIB).expect("engine");
    assert_eq!(r.exit, 0, "12 MiB of small blocks after a freed 16 MiB block under a budget of 20 MiB: {}", r.stderr);
    assert_eq!(r.stdout, format!("{}\n", 16777216 + 3000));
}

#[test]
fn a_program_that_holds_more_than_its_budget_dies_in_the_defined_form() {
    let r = run_wasm_capped(&holding(20), 16 * MIB).expect("engine");
    assert_eq!(r.exit, 1, "20 MiB held under a budget of 16 MiB must not complete: {}", r.stdout);
    assert!(r.stderr.contains("Error: out of memory"), "{}", r.stderr);
}
