use std::process::Command;

#[test]
fn concurrent_stdlib_interfaces_all_list_the_whole_module() {
    let runs: Vec<_> = (0..24)
        .map(|_| {
            std::thread::spawn(|| {
                let out = Command::new(env!("CARGO_BIN_EXE_almide"))
                    .args(["query", "interface", "value", "--json"])
                    .output()
                    .expect("run almide query interface value --json");
                assert!(out.status.success(), "query interface value --json failed:\n{}", String::from_utf8_lossy(&out.stderr));
                let iface: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("interface JSON parses")["result"].clone();
                iface["functions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|f| f["name"].as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for r in runs {
        let names = r.join().unwrap();
        assert!(
            names.iter().any(|n| n == "index") && names.iter().any(|n| n == "int"),
            "a concurrent run read a partial module: {} functions",
            names.len()
        );
    }
}
