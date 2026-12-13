use almide_wasm_run::run_wasm_capped;

const MIB: usize = 1024 * 1024;
const CAP: usize = 64 * MIB;

const SRC: &str = r#"fn grab(i: Int) -> Int = string.len(string.repeat("x", 33554433 + i))

effect fn main() -> Unit = {
  let held = string.repeat("y", 33554432)
  let xs = list.range(0, 4)
  let sizes = fan {
    list.map(xs, (i) => grab(i))
  }
  println(int.to_string(list.len(sizes)) + " " + int.to_string(string.len(held)))
}
"#;

fn emit() -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir("fan_shared_memory_budget.almd", SRC).expect("front");
    almide_wasm::emit_program(&ir).expect("emit")
}

fn parallel() -> bool {
    std::thread::available_parallelism().is_ok_and(|p| p.get() >= 2)
}

#[cfg_attr(debug_assertions, ignore = "budget sweep is release-only (CI: release-shape job)")]
#[test]
fn fan_workers_cannot_exceed_the_runs_one_budget() {
    if !parallel() {
        eprintln!("one CPU: the fan never runs workers here; nothing to bound");
        return;
    }
    let r = run_wasm_capped(&emit(), CAP).expect("engine");
    assert_eq!(
        (r.exit, r.stderr.as_str()),
        (1, "Error: out of memory\n"),
        "the workers were granted memory beyond the run's one budget (#4135); stdout: {}",
        r.stdout
    );
}

#[cfg_attr(debug_assertions, ignore = "budget sweep is release-only (CI: release-shape job)")]
#[test]
fn the_same_fan_completes_when_the_budget_holds_every_worker() {
    let r = run_wasm_capped(&emit(), 64 * CAP).expect("engine");
    assert_eq!(r.exit, 0, "{}", r.stderr);
    assert_eq!(r.stdout, "4 33554432\n");
}
