use std::collections::BTreeMap;
use std::process::Command;

use serde_json::Value;

fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn ty(t: &Value) -> String {
    let inner = |k: &str| ty(&t[k]);
    match t["kind"].as_str().unwrap_or("?") {
        "int" => "Int".into(),
        "bool" => "Bool".into(),
        "string" => "String".into(),
        "unit" => "Unit".into(),
        "named" => {
            let full = t["name"].as_str().unwrap_or("?");
            let name = full.rsplit('.').next().unwrap_or(full).to_string();
            match t["args"].as_array() {
                Some(a) if !a.is_empty() => format!("{name}[{}]", a.iter().map(ty).collect::<Vec<_>>().join(", ")),
                _ => name,
            }
        }
        "option" => format!("Option[{}]", inner("inner")),
        "fn" => {
            let params = t["params"].as_array().map(|a| a.iter().map(ty).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            format!("({params}) -> {}", ty(&t["return"]))
        }
        other => format!("<{other}>"),
    }
}

fn declared() -> BTreeMap<String, String> {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["query", "interface", "kv", "--json"])
        .current_dir(root())
        .output()
        .expect("almide query interface");
    assert!(o.status.success(), "almide query interface kv --json: {}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_slice::<Value>(&o.stdout).expect("interface json")["result"].clone();
    let mut out = BTreeMap::new();
    for f in v["functions"].as_array().into_iter().flatten() {
        let name = f["name"].as_str().unwrap_or("").to_string();
        if name.starts_with("__") {
            continue;
        }
        let params = f["params"]
            .as_array()
            .map(|a| a.iter().map(|p| format!("{}: {}", p["name"].as_str().unwrap_or("_"), ty(&p["type"]))).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        out.insert(name.clone(), format!("{name}({params}) -> {}", ty(&f["return"])));
    }
    out
}

struct Kind {
    handle: &'static str,
    value: &'static str,
    ctor: &'static str,
    suffix: &'static str,
}

const KINDS: &[Kind] = &[
    Kind { handle: "KvStore", value: "String", ctor: "store", suffix: "" },
    Kind { handle: "KvSecrets", value: "Secret[String]", ctor: "secrets", suffix: "_secret" },
];

const OPS: &[(&str, &str)] = &[
    ("get", "(s: H, key: String) -> Option[V]"),
    ("set", "(s: H, key: String, value: V) -> Unit"),
    ("delete", "(s: H, key: String) -> Unit"),
    ("take", "(s: H, key: String) -> Option[V]"),
    ("update", "(s: H, key: String, f: (Option[V]) -> Option[V]) -> Option[V]"),
];

const UNPAIRED: &[(&str, &str)] = &[
    ("limits", "limits() -> KvLimits"),
    ("incr", "incr(s: KvStore, key: String, delta: Int) -> Int"),
];

const INTENTIONALLY_OMITTED: &[&str] = &["incr_secret"];

fn required_cells() -> Vec<(String, String)> {
    let mut cells: Vec<(String, String)> = UNPAIRED.iter().map(|(n, s)| (n.to_string(), s.to_string())).collect();
    for k in KINDS {
        cells.push((k.ctor.to_string(), format!("{}(name: String) -> {}", k.ctor, k.handle)));
        let with = format!("{}_with_limits", k.ctor);
        cells.push((with.clone(), format!("{with}(name: String, limits: KvLimits) -> {}", k.handle)));
        for (op, shape) in OPS {
            let name = format!("{op}{}", k.suffix);
            cells.push((name.clone(), format!("{name}{}", shape.replace('H', k.handle).replace('V', k.value))));
        }
    }
    cells
}

fn family_problems(surface: &BTreeMap<String, String>) -> Vec<String> {
    let mut problems = Vec::new();
    let cells = required_cells();
    for (name, sig) in &cells {
        match surface.get(name) {
            None => problems.push(format!("cell missing: {sig}")),
            Some(got) if got != sig => problems.push(format!("`{got}` must be `{sig}`")),
            _ => {}
        }
    }
    for name in surface.keys() {
        if INTENTIONALLY_OMITTED.contains(&name.as_str()) {
            problems.push(format!("`{name}` is an intentional omission (a counter is not a secret)"));
        } else if !cells.iter().any(|(n, _)| n == name) {
            problems.push(format!("`{name}` is outside the kv matrix — extend KINDS or OPS, not one cell"));
        }
    }
    problems
}

#[test]
fn every_kv_operation_exists_for_plain_and_secret_stores_with_the_same_shape() {
    let problems = family_problems(&declared());
    assert!(problems.is_empty(), "the kv family is not the declared matrix:\n{}", problems.join("\n"));
}

#[test]
fn the_kv_matrix_has_the_cells_its_axes_span() {
    assert_eq!(required_cells().len(), UNPAIRED.len() + KINDS.len() * (2 + OPS.len()));
    assert_eq!(required_cells().len(), 16);
}

#[test]
fn the_kv_family_rule_refuses_a_missing_cell_a_changed_shape_and_a_cell_outside_the_matrix() {
    let good: BTreeMap<String, String> = required_cells().into_iter().collect();
    assert!(family_problems(&good).is_empty(), "the required cells themselves: {:?}", family_problems(&good));

    let mut missing = good.clone();
    missing.remove("take_secret");
    assert_eq!(family_problems(&missing), ["cell missing: take_secret(s: KvSecrets, key: String) -> Option[Secret[String]]"]);

    let mut leaking = good.clone();
    leaking.insert("get_secret".into(), "get_secret(s: KvSecrets, key: String) -> Option[String]".into());
    assert_eq!(family_problems(&leaking).len(), 1, "{:?}", family_problems(&leaking));

    let mut crossed = good.clone();
    crossed.insert("set_secret".into(), "set_secret(s: KvStore, key: String, value: Secret[String]) -> Unit".into());
    assert_eq!(family_problems(&crossed).len(), 1, "{:?}", family_problems(&crossed));

    let mut counted = good.clone();
    counted.insert("incr_secret".into(), "incr_secret(s: KvSecrets, key: String, delta: Int) -> Int".into());
    assert_eq!(family_problems(&counted), ["`incr_secret` is an intentional omission (a counter is not a secret)"]);
    let mut extra = good;
    extra.insert("keys".into(), "keys(s: KvStore) -> List[String]".into());
    assert_eq!(family_problems(&extra), ["`keys` is outside the kv matrix — extend KINDS or OPS, not one cell"]);
}

fn store_calls(file: &str, text: &str) -> Vec<(String, usize)> {
    let ctors: Vec<String> = KINDS.iter().flat_map(|k| [format!("kv.{}(", k.ctor), format!("kv.{}_with_limits(", k.ctor)]).collect();
    text.lines()
        .enumerate()
        .filter(|(_, l)| {
            let code = l.split("//").next().unwrap_or("");
            ctors.iter().any(|c| code.contains(c.as_str()))
        })
        .map(|(i, _)| (file.to_string(), i + 1))
        .collect()
}

#[test]
fn no_bundled_module_names_a_store() {
    let dir = root().join("stdlib");
    let mut found = Vec::new();
    let mut read = 0;
    for entry in std::fs::read_dir(&dir).expect("stdlib directory") {
        let path = entry.expect("stdlib entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("almd") {
            continue;
        }
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let text = std::fs::read_to_string(&path).expect("stdlib source");
        read += 1;
        found.extend(store_calls(&file, &text));
    }
    assert!(read > 100, "the scan read {read} stdlib sources");
    assert!(found.is_empty(), "a bundled module names a store — it would sit in every program's namespace: {found:?}");
}

#[test]
fn the_store_call_scan_sees_a_call_and_not_a_comment() {
    let text = "// kv.store(\"doc\") in a comment\nlet a = kv.store(\"a\")\nlet b = kv.secrets_with_limits(\"b\", kv.limits())\n";
    assert_eq!(store_calls("x.almd", text), [("x.almd".to_string(), 2), ("x.almd".to_string(), 3)]);
}
