fn read(rel: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn ledger(key: &str) -> u128 {
    read("docs/benchmarks/fan-cost-model.txt")
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().replace('_', "")))
        .unwrap_or_else(|| panic!("ledger has no `{key} =` line"))
        .parse()
        .expect("a number")
}

fn constant(src: &str, name: &str) -> u128 {
    let at = src.find(&format!("{name}: u128 = ")).unwrap_or_else(|| panic!("no `{name}`"));
    let rest = &src[at + name.len() + ": u128 = ".len()..];
    rest[..rest.find(';').expect(";")].replace('_', "").parse().expect("a number")
}

fn formula(src: &str) -> Vec<String> {
    src.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("let saved = ") || l.starts_with("let cost = ") || l.starts_with("if saved > cost"))
        .map(|l| l.replace("ALMIDE_FAN_", "FAN_").replace("almide_rt_list_par_workers", "worker_count"))
        .collect()
}

#[test]
fn each_leg_carries_its_ledger_constants_and_both_the_same_formula() {
    let native = read("runtime/rs/src/list.rs");
    let host = read("crates/almide-wasm-run/src/host_fan.rs");
    for (key, name) in [("offer_ns", "FAN_OFFER_NS"), ("worker_ns", "FAN_WORKER_NS")] {
        assert_eq!(constant(&native, &format!("ALMIDE_{name}")), ledger(&format!("native_{key}")), "native {name} vs ledger native_{key}");
        assert_eq!(constant(&host, name), ledger(&format!("wasm_{key}")), "wasm host {name} vs ledger wasm_{key}");
    }
    let (fn_native, fn_host) = (formula(&native), formula(&host));
    assert_eq!(fn_native.len(), 3, "native formula lines: {fn_native:?}");
    assert_eq!(fn_native, fn_host, "the two legs' cost formulas differ");
}
