mod harness;
use harness::run_wasm;

const N: usize = 20_000;

fn heap_end(body: &str) -> u64 {
    let src = format!(
        "fn main() -> Unit = {{\n  let xs = list.map(list.range(0, {N}), (i) => some(i))\n  {body}\n}}\n"
    );
    let ir = almide_spine::s5::lower_to_ir("probe.almd", &src).expect("front");
    let _count = almide_wasm::alloc_count::CountGuard::set();
    let _canonical = almide_wasm::canonical_alloc::CanonicalGuard::set();
    let bytes = almide_wasm::emit_program(&ir).expect("emit");
    let run = run_wasm(&bytes).expect("run");
    assert!(!run.stdout.is_empty(), "the program printed: {body}");
    run.heap_end.expect("watermark") as u64
}

#[test]
fn collect_allocates_its_result_once() {
    let input_only = heap_end("println(\"${list.len(xs)}\")");
    let collected = heap_end("println(\"${list.len(option.collect(xs) ?? [])}\")");
    let result = (N * 8) as u64;
    let added = collected - input_only;
    assert!(
        added <= result + result / 4,
        "collect over {N} Ints allocated {added} bytes; its result is {result} — a doubling build allocates about twice that"
    );
}
