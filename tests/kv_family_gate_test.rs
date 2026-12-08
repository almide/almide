//! The `kv` family gate (ADR-0040, #2699): the store surface is a MATRIX,
//! never a point.
//!
//! Two kinds of store × the operations on one key. A plain store holds
//! `String`s behind a `KvStore`; a secret store holds `Secret[String]`s behind
//! a `KvSecrets`, a type of its own, so a secret never comes out as a plain
//! `String` and a plain reader cannot be handed a secret store (E033). Every
//! operation exists for both kinds with the same shape, the value type and
//! the handle type exchanged, and each kind has both constructors:
//!
//! | | plain | secret |
//! |---|---|---|
//! | constructors | `store`, `store_with_limits` | `secrets`, `secrets_with_limits` |
//! | `get` `set` `delete` `take` `update` | `<op>` | `<op>_secret` |
//!
//! Intentional omission (shrink-only): `incr_secret`. `incr` reads the value
//! as an Int and answers the sum, which a secret store would hand out as a
//! plain Int; a counter is not a secret.
//!
//! The surface is read from the DECLARED interface (`almide query interface
//! kv --json`), the one every caller type-checks against. A cell missing, a
//! cell with another signature, and a public fn outside the matrix each fail,
//! so the family cannot grow point-wise. The rule is a pure function over the
//! surface, and the negative controls run it on forged ones.
//!
//! A second rule rides here: no bundled module names a store. A store belongs
//! to the package whose source holds the `kv.store` call (ADR-0040 D2), and a
//! bundled module's package is the program's own, so a store named by the
//! stdlib would sit in every program's namespace under a name the program did
//! not write.

use std::collections::BTreeMap;
use std::process::Command;

use serde_json::Value;

fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// An interface type as source spells it; a nominal type by its bare name.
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

/// `name` -> `name(params) -> ret` for every public fn of `kv`.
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

/// One kind of store: its handle, its value, the name its constructors start
/// with and the suffix its operations carry.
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

/// The operations on one key, by their shape over a kind's handle `H` and
/// value `V`.
const OPS: &[(&str, &str)] = &[
    ("get", "(s: H, key: String) -> Option[V]"),
    ("set", "(s: H, key: String, value: V) -> Unit"),
    ("delete", "(s: H, key: String) -> Unit"),
    ("take", "(s: H, key: String) -> Option[V]"),
    ("update", "(s: H, key: String, f: (Option[V]) -> Option[V]) -> Option[V]"),
];

/// The cells one kind does not have a twin of, with their own signatures.
const UNPAIRED: &[(&str, &str)] = &[
    ("limits", "limits() -> KvLimits"),
    ("incr", "incr(s: KvStore, key: String, delta: Int) -> Int"),
];

/// Shrink-only: cells deliberately NOT provided.
const INTENTIONALLY_OMITTED: &[&str] = &["incr_secret"];

/// Every signature the family rule requires, derived from the axes.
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

/// The family rule: every required cell present with its exact signature, no
/// omitted cell, no public fn outside the matrix.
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

/// The matrix is the axes' product: 2 unpaired cells, and per kind 2
/// constructors and 5 operations. A rule that required nothing would pass any
/// surface.
#[test]
fn the_kv_matrix_has_the_cells_its_axes_span() {
    assert_eq!(required_cells().len(), UNPAIRED.len() + KINDS.len() * (2 + OPS.len()));
    assert_eq!(required_cells().len(), 16);
}

#[test]
fn the_kv_family_rule_refuses_a_missing_cell_a_changed_shape_and_a_cell_outside_the_matrix() {
    let good: BTreeMap<String, String> = required_cells().into_iter().collect();
    assert!(family_problems(&good).is_empty(), "the required cells themselves: {:?}", family_problems(&good));

    // A secret operation removed: the two kinds no longer agree.
    let mut missing = good.clone();
    missing.remove("take_secret");
    assert_eq!(family_problems(&missing), ["cell missing: take_secret(s: KvSecrets, key: String) -> Option[Secret[String]]"]);

    // A secret read that answers a plain String: the value left its type.
    let mut leaking = good.clone();
    leaking.insert("get_secret".into(), "get_secret(s: KvSecrets, key: String) -> Option[String]".into());
    assert_eq!(family_problems(&leaking).len(), 1, "{:?}", family_problems(&leaking));

    // A secret operation that takes the plain handle: one store under two types.
    let mut crossed = good.clone();
    crossed.insert("set_secret".into(), "set_secret(s: KvStore, key: String, value: Secret[String]) -> Unit".into());
    assert_eq!(family_problems(&crossed).len(), 1, "{:?}", family_problems(&crossed));

    // The omitted cell, and a cell nobody declared.
    let mut counted = good.clone();
    counted.insert("incr_secret".into(), "incr_secret(s: KvSecrets, key: String, delta: Int) -> Int".into());
    assert_eq!(family_problems(&counted), ["`incr_secret` is an intentional omission (a counter is not a secret)"]);
    let mut extra = good;
    extra.insert("keys".into(), "keys(s: KvStore) -> List[String]".into());
    assert_eq!(family_problems(&extra), ["`keys` is outside the kv matrix — extend KINDS or OPS, not one cell"]);
}

/// The store constructors a source calls, comments left out: `(file, line)`.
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
