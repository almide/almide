fn fuel_of(src: &str) -> (u64, i64) {
    let ir = almide_spine::s5::lower_to_ir("index_side_table.almd", src).expect("front");
    let (bytes, _) = almide_wasm::emit_library_with_ops(&ir).expect("emit");
    let mut config = wasmtime::Config::new();
    config.consume_fuel(true);
    let engine = wasmtime::Engine::new(&config).expect("engine");
    let module = wasmtime::Module::new(&engine, &bytes).expect("module");
    let mut linker = wasmtime::Linker::new(&engine);
    linker.define_unknown_imports_as_traps(&module).expect("imports");
    let mut store = wasmtime::Store::new(&engine, ());
    const BUDGET: u64 = 1 << 42;
    store.set_fuel(BUDGET).expect("fuel");
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    let f = inst.get_typed_func::<(), i64>(&mut store, "probe").expect("probe export");
    let before = store.get_fuel().expect("fuel");
    let out = f.call(&mut store, ()).expect("probe runs");
    (before - store.get_fuel().expect("fuel"), out)
}

fn dedup_rounds(n: u32, rounds: u32) -> u64 {
    let (fuel, len) = fuel_of(&format!(
        "fn probe() -> Int = {{
  var x: List[String] = list.range(0, {n}) |> list.map((i) => \"s${{100000000 + i}}\")
  var i = 0
  while i < {rounds} {{
    x = list.unique_by(x, (p0) => p0)
    i = i + 1
  }}
  list.len(x)
}}
"
    ));
    assert_eq!(len, i64::from(n), "unique_by dropped a distinct key at n={n}");
    fuel
}

#[test]
fn a_keyed_step_costs_the_same_at_every_length() {
    let costs: Vec<(u32, f64)> =
        [2_000u32, 4_000, 8_000, 16_000, 32_000].map(|n| (n, (dedup_rounds(n, 6) - dedup_rounds(n, 2)) as f64 / f64::from(4 * n))).to_vec();
    let (low, high) = costs.iter().fold((f64::MAX, 0.0f64), |(l, h), &(_, c)| (l.min(c), h.max(c)));
    assert!(high / low < 1.02, "the fuel per element moved with the list's length, as when a lookup steps over rows of dropped lists: {costs:?}");
}

#[test]
fn live_indexes_are_found_while_others_come_and_go() {
    let (_, out) = fuel_of(
        "fn probe() -> Int = {
  var live: List[Map[Int, Int]] = []
  var wrong = 0
  for r in 0..<120 {
    let made = list.range(0, 20 + r % 13) |> list.fold(map.new(), (acc, i) => map.set(acc, i, i + r * 1000))
    let brief = list.range(0, 30 + r) |> list.fold(map.new(), (acc, i) => map.set(acc, i, i))
    if (map.get(brief, 29) ?? -1) != 29 then {
      wrong = wrong + 1
    } else {
      wrong = wrong + 0
    }
    live = live + [made]
    if r % 3 == 2 then {
      live = list.drop(live, 1)
    } else {
      live = live
    }
    let gone = (r + 1) / 3
    for k in 0..<list.len(live) {
      if (map.get(live[k], 19) ?? -1) != 19 + (k + gone) * 1000 or map.contains(live[k], 50) then {
        wrong = wrong + 1
      } else {
        wrong = wrong + 0
      }
    }
  }
  wrong * 1000 + list.len(live)
}
",
    );
    assert_eq!(out, 80, "a live map's index was lost or mixed up");
}
