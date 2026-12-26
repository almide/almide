use std::collections::BTreeMap;
use std::process::Command;

use almide::stdlib_info::targets::{Targets, Wasm};
use serde_json::Value;

const LEDGER: &str = "proofs/stdlib-inspection.toml";

const CHECKER_SURFACE: &[(&str, &str)] = &[("compute", "Compute"), ("duration", "Duration")];
const UNITS: &[&str] = &["ns", "us", "ms", "s", "min", "h"];

fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn ty(t: &Value) -> String {
    let inner = |k: &str| ty(&t[k]);
    match t["kind"].as_str().unwrap_or("?") {
        "int" => "Int".into(),
        "float" => "Float".into(),
        "bool" => "Bool".into(),
        "string" => "String".into(),
        "unit" => "Unit".into(),
        "bytes" => "Bytes".into(),
        "matrix" => "Matrix".into(),
        "type_var" => t["name"].as_str().unwrap_or("?").into(),
        "named" => {
            let name = t["name"].as_str().unwrap_or("?").to_string();
            match t["args"].as_array() {
                Some(a) if !a.is_empty() => format!("{name}[{}]", a.iter().map(ty).collect::<Vec<_>>().join(", ")),
                _ => name,
            }
        }
        "list" => format!("List[{}]", inner("inner")),
        "set" => format!("Set[{}]", inner("inner")),
        "option" => format!("Option[{}]", inner("inner")),
        "map" => format!("Map[{}, {}]", inner("key"), inner("value")),
        "result" => format!("Result[{}, {}]", inner("ok"), inner("err")),
        "tuple" => format!(
            "({})",
            t["elements"].as_array().map(|a| a.iter().map(ty).collect::<Vec<_>>().join(", ")).unwrap_or_default()
        ),
        "fn" => format!(
            "({}) -> {}",
            t["params"].as_array().map(|a| a.iter().map(ty).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
            inner("return")
        ),
        other => format!("<{other}>"),
    }
}

fn sig(f: &Value) -> String {
    let params = f["params"]
        .as_array()
        .map(|a| a.iter().map(|p| format!("{}: {}", p["name"].as_str().unwrap_or("_"), ty(&p["type"]))).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    let effect = if f["effect"].as_bool() == Some(true) { "effect " } else { "" };
    let err = if f["error"].is_object() { format!(" ! {}", ty(&f["error"])) } else { String::new() };
    format!("{effect}({params}) -> {}{err}", ty(&f["return"]))
}

fn has_type_var(t: &Value) -> bool {
    match t {
        Value::Object(o) => o.get("kind").and_then(|k| k.as_str()) == Some("type_var") || o.values().any(has_type_var),
        Value::Array(a) => a.iter().any(has_type_var),
        _ => false,
    }
}

fn surface() -> BTreeMap<String, (String, &'static str, bool)> {
    let mut out = BTreeMap::new();
    let mut modules: Vec<String> = std::fs::read_dir(root().join("docs/stdlib"))
        .expect("docs/stdlib")
        .filter_map(|e| e.ok()?.path().file_stem()?.to_str().map(String::from))
        .filter(|m| m != "README" && !CHECKER_SURFACE.iter().any(|(c, _)| c == m))
        .collect();
    modules.sort();
    modules.dedup();
    for m in &modules {
        let o = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["query", "interface", m, "--json"])
            .current_dir(root())
            .output()
            .expect("almide query interface");
        if !o.status.success() {
            continue;
        }
        let v: Value = serde_json::from_slice::<Value>(&o.stdout).expect("interface json")["result"].clone();
        for f in v["functions"].as_array().into_iter().flatten() {
            let name = f["name"].as_str().unwrap_or("");
            if name.starts_with("__") {
                continue;
            }
            let class = if f["effect"].as_bool() == Some(true) { "effect" } else { "pure" };
            let generic = has_type_var(&f["params"]) || has_type_var(&f["return"]);
            out.insert(format!("{m}.{name}"), (sig(f), class, generic));
        }
    }
    for (m, t) in CHECKER_SURFACE {
        for u in UNITS {
            out.insert(format!("{m}.{u}"), (format!("(n: Int) -> {t}"), "pure", false));
        }
    }
    out
}

const EVIDENCE: &[&str] = &["stamp", "order", "parity", "complexity", "diamond", "alloc"];

fn declared_targets(name: &str) -> Targets {
    let (module, func) = name.split_once('.').unwrap_or((name, ""));
    almide::stdlib_info::targets::stdlib_fn_targets(module, func)
}

const ALLOC_NO_WASM: &str = "n/a: no wasm target declared";

fn declared_targets_problem(declared: Targets, inspected: bool, field: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    const MEASURED: &[&str] = &["parity", "complexity", "diamond", "alloc"];
    if declared.is_all() {
        return MEASURED
            .iter()
            .find(|k| field(k).is_some_and(|v| v.contains("(targets: ") || v == ALLOC_NO_WASM))
            .map(|k| format!("`{k}` names a target set, and the function declares no `@targets`: it is inspected on every target"));
    }
    if !inspected {
        return None;
    }
    let pass = format!("PASS (targets: {}): ", declared.spelling());
    let passes = |k: &str| field(k).is_some_and(|v| v.starts_with(&pass));
    for k in ["parity", "complexity", "diamond"] {
        if !passes(k) {
            return Some(format!("declared `@targets({})`, so `{k}` must read \"{pass}...\"", declared.spelling()));
        }
    }
    let parity = field("parity").unwrap_or_default();
    if !(parity.contains("seed") && parity.contains("program")) {
        return Some("`parity` must name its fuzz seed and program count".into());
    }
    let alloc_ok = if declared.wasm == Wasm::None { field("alloc").as_deref() == Some(ALLOC_NO_WASM) } else { passes("alloc") };
    if !alloc_ok {
        return Some(if declared.wasm == Wasm::None {
            format!("declared with no wasm target, so `alloc` is \"{ALLOC_NO_WASM}\"")
        } else {
            format!("`alloc` must read \"{pass}...\", measured on its wasm target")
        });
    }
    None
}

#[test]
fn the_declared_targets_rule_refuses_its_negative_controls() {
    let row = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
    let native = Targets::parse_args("native").unwrap();
    let host = Targets::parse_args("native, embedded").unwrap();
    let good_native: &[(&str, &str)] = &[
        ("parity", "PASS (targets: native): self-check, seed 7, 200 programs"),
        ("complexity", "PASS (targets: native): n (instructions:u)"),
        ("diamond", "PASS (targets: native): direct = via left = via right"),
        ("alloc", "n/a: no wasm target declared"),
    ];
    assert_eq!(declared_targets_problem(native, true, &row(good_native)), None);
    let good_host: &[(&str, &str)] = &[
        ("parity", "PASS (targets: native, embedded): seed 7, 200 programs"),
        ("complexity", "PASS (targets: native, embedded): n"),
        ("diamond", "PASS (targets: native, embedded): ok"),
        ("alloc", "PASS (targets: native, embedded): call live=0"),
    ];
    assert_eq!(declared_targets_problem(host, true, &row(good_host)), None);
    assert_eq!(declared_targets_problem(Targets::ALL, true, &row(&[("parity", "PASS: seed 1, 200 programs")])), None);
    assert!(declared_targets_problem(Targets::ALL, false, &row(good_native)).is_some());
    assert!(declared_targets_problem(host, true, &row(good_native)).is_some());
    assert!(declared_targets_problem(native, true, &row(good_host)).is_some());
    assert!(declared_targets_problem(native, true, &row(&[("parity", "PASS: seed 1, 200 programs"), ("complexity", "PASS: n"), ("diamond", "PASS: ok"), ("alloc", "PASS: live=0")])).is_some());
    let skipped: &[(&str, &str)] = &[("parity", "PASS (targets: native): seed 7, 200 programs"), ("complexity", "not stampable: no PMU (targets: native)"), ("diamond", "PASS (targets: native): ok"), ("alloc", "n/a: no wasm target declared")];
    assert!(declared_targets_problem(native, true, &row(skipped)).is_some());
    let seedless: &[(&str, &str)] = &[("parity", "PASS (targets: native): self-check"), ("complexity", "PASS (targets: native): n"), ("diamond", "PASS (targets: native): ok"), ("alloc", "n/a: no wasm target declared")];
    assert!(declared_targets_problem(native, true, &row(seedless)).is_some());
    let alloc: &[(&str, &str)] = &[("parity", "PASS (targets: native): seed 7, 200 programs"), ("complexity", "PASS (targets: native): n"), ("diamond", "PASS (targets: native): ok"), ("alloc", "PASS: call live=0")];
    assert!(declared_targets_problem(native, true, &row(alloc)).is_some());
    let host_na: &[(&str, &str)] = &[("parity", "PASS (targets: native, embedded): seed 7, 200 programs"), ("complexity", "PASS (targets: native, embedded): n"), ("diamond", "PASS (targets: native, embedded): ok"), ("alloc", "n/a: no wasm target declared")];
    assert!(declared_targets_problem(host, true, &row(host_na)).is_some());
}

const HEAP_EVIDENCE: &[&str] = &["complexity", "alloc", "diamond"];

type VarBound = Option<Vec<(String, bool)>>;

fn conformers(proto: &str) -> Vec<(String, bool)> {
    use almide::types::{is_heap_ty, Ty};
    let declared = |name: &str| -> Option<(Vec<String>, Ty)> {
        let module = almide_frontend::bundled_sigs::bundled_type_owner(name)?;
        let program = almide_lang::parse_cached(almide_lang::decl_index::types_source(module)?)?;
        program.decls.iter().find_map(|d| match d {
            almide::ast::Decl::Type { name: n, ty, deriving, .. } if n.as_str() == name => Some((
                deriving.iter().flatten().map(|p| p.as_str().to_string()).collect(),
                almide::canonicalize::resolve::resolve_type_expr(ty, None),
            )),
            _ => None,
        })
    };
    let named_heap = |name: &str| {
        declared(name).map_or_else(|| is_heap_ty(&Ty::Named(almide::intern::sym(name), Default::default())), |(_, t)| is_heap_ty(&t))
    };
    let mut out: Vec<(String, bool)> = Vec::new();
    let env = almide::types::TypeEnv::new();
    let psym = almide::intern::sym(proto);
    if env.structural_bound_admits(psym, &Ty::Int).is_some() {
        let mut candidates: Vec<Ty> = vec![
            Ty::Int, Ty::Float, Ty::Bool, Ty::String, Ty::Bytes, Ty::Unit,
            Ty::Int8, Ty::Int16, Ty::Int32, Ty::Int64,
            Ty::UInt8, Ty::UInt16, Ty::UInt32, Ty::UInt64, Ty::Float32, Ty::Float64,
        ];
        for b in almide::canonicalize::protocols::BUILTIN_PROTOCOLS {
            candidates.extend(b.conformers.iter().cloned());
        }
        let mut owners: Vec<&String> = almide_frontend::bundled_sigs::bundled_type_owners().keys().collect();
        owners.sort();
        let named = owners.into_iter().filter_map(|n| declared(n).map(|(_, t)| (n.clone(), t)));
        for (name, t) in candidates.into_iter().map(|t| (t.display(), t)).chain(named) {
            if env.structural_bound_admits(psym, &t) == Some(true) && !out.iter().any(|(n, _)| *n == name) {
                out.push((name, is_heap_ty(&t)));
            }
        }
        return out;
    }
    if let Some(p) = almide::canonicalize::protocols::builtin_protocol(proto) {
        out.extend(p.conformers.iter().map(|t| (t.display(), is_heap_ty(t))));
        out.extend(p.named_conformers.iter().map(|n| (n.to_string(), named_heap(n))));
    }
    let mut owners: Vec<&String> = almide_frontend::bundled_sigs::bundled_type_owners().keys().collect();
    owners.sort();
    for name in owners {
        if let Some((_, t)) = declared(name).filter(|(ps, _)| ps.iter().any(|p| p == proto)) {
            if !out.iter().any(|(n, _)| n == name) {
                out.push((name.clone(), is_heap_ty(&t)));
            }
        }
    }
    out
}

fn bounds_of(name: &str) -> Vec<VarBound> {
    let Some((m, f)) = name.split_once('.') else { return vec![None] };
    let Some(program) = almide::stdlib_info::bundled_source(m).and_then(almide_lang::parse_cached) else {
        return vec![None];
    };
    let Some((generics, sink)) = program.decls.iter().find_map(|d| match d {
        almide::ast::Decl::Fn { name, generics, attrs, .. } if name.as_str() == f => Some((
            generics.clone().unwrap_or_default(),
            attrs.iter().any(|a| a.name.as_str() == almide_frontend::request_flow::INPUT_SINK_ATTR),
        )),
        _ => None,
    }) else {
        return vec![None];
    };
    if generics.is_empty() {
        return vec![None];
    }
    generics
        .iter()
        .map(|g| {
            let bs = g.bounds.as_ref().filter(|bs| !bs.is_empty())?;
            let mut admitted = conformers(bs[0].as_str());
            for b in &bs[1..] {
                let more = conformers(b.as_str());
                admitted.retain(|(n, _)| more.iter().any(|(m, _)| m == n));
            }
            if sink && bs.iter().any(|b| protocol_closure(b.as_str()).contains(&DECODE_PROTOCOL)) {
                let sent_out = sent_out_conformers();
                admitted.retain(|(n, _)| !sent_out.contains(n));
            }
            Some(admitted)
        })
        .collect()
}

use almide_frontend::canonicalize::protocols::{protocol_closure, DECODE_PROTOCOL, ENCODE_PROTOCOL};

fn sent_out_conformers() -> Vec<String> {
    ["Encode", "Codec"]
        .iter()
        .filter(|p| protocol_closure(p).contains(&ENCODE_PROTOCOL))
        .flat_map(|p| conformers(p))
        .map(|(n, _)| n)
        .collect()
}

fn user_only_bounds(name: &str) -> Option<Vec<String>> {
    let vars = bounds_of(name);
    if vars.is_empty() || !vars.iter().all(|v| v.as_ref().is_some_and(|c| c.is_empty())) {
        return None;
    }
    let (m, f) = name.split_once('.')?;
    let program = almide::stdlib_info::bundled_source(m).and_then(almide_lang::parse_cached)?;
    program.decls.iter().find_map(|d| match d {
        almide::ast::Decl::Fn { name, generics, .. } if name.as_str() == f => Some(
            generics.iter().flatten().flat_map(|g| g.bounds.iter().flatten().map(|b| b.as_str().to_string())).collect(),
        ),
        _ => None,
    })
}

fn user_conformer_problem(field: &str, protos: &[String]) -> Option<String> {
    let tags: Vec<&str> = field.split("[vars=").skip(1).filter_map(|s| s.split_once(']').map(|(t, _)| t)).collect();
    if tags.is_empty() {
        return Some("has no [vars=…] measurement".into());
    }
    for tag in tags {
        let Some(decl) = field.split("[decl ").skip(1).filter_map(|s| s.split_once("}]").map(|(d, _)| format!("{d}}}"))).find(|d| d.starts_with(&format!("type {tag}:"))) else {
            return Some(format!("[vars={tag}] names no fixture declaration ([decl type {tag}: … ])"));
        };
        let source: &'static str = Box::leak(format!("{decl}\n").into_boxed_str());
        let Some(program) = almide_lang::parse_cached(source) else {
            return Some(format!("[decl {decl}] does not parse"));
        };
        let Some((derived, ty)) = program.decls.iter().find_map(|d| match d {
            almide::ast::Decl::Type { name, ty, deriving, .. } if name.as_str() == tag => {
                Some((deriving.iter().flatten().map(|p| p.as_str().to_string()).collect::<Vec<_>>(), ty.clone()))
            }
            _ => None,
        }) else {
            return Some(format!("[decl {decl}] does not declare {tag}"));
        };
        let reaches = |want: &str| derived.iter().any(|p| protocol_closure(p).contains(&want));
        if let Some(missing) = protos.iter().find(|b| !reaches(b)) {
            return Some(format!("[vars={tag}] does not conform to {missing}"));
        }
        if reaches(ENCODE_PROTOCOL) {
            return Some(format!("[vars={tag}] is sent out (Encode), not an input type"));
        }
        let heap = match &ty {
            almide::ast::TypeExpr::Record { fields } => fields.iter().any(|f| {
                almide::types::is_heap_ty(&almide::canonicalize::resolve::resolve_type_expr(&f.ty, None))
            }),
            _ => false,
        };
        if !heap {
            return Some(format!("[vars={tag}] holds no heap-backed field"));
        }
    }
    None
}

fn instantiation_problem(field: &str, vars: &[VarBound]) -> Option<String> {
    let string_bindable = vars.is_empty()
        || vars.iter().any(|v| v.as_ref().is_none_or(|c| c.iter().any(|(n, _)| n == "String")));
    if string_bindable {
        return (!field.contains("[vars=String]")).then(|| "has no [vars=String] measurement".to_string());
    }
    let tags: Vec<&str> = field
        .split("[vars=")
        .skip(1)
        .filter_map(|s| s.split_once(']').map(|(t, _)| t))
        .collect();
    let Some(first) = tags.first().copied() else {
        return Some("has no [vars=…] measurement".to_string());
    };
    let seconds: Vec<&str> = tags.iter().copied().filter(|t| *t != first).collect();
    if seconds.is_empty() {
        return Some(format!(
            "binds a variable String does not conform to, and has no second conformer measurement beside [vars={first}]"
        ));
    }
    let mut why = Vec::new();
    for tag in seconds {
        let elems: Vec<&str> = tag.split(',').collect();
        let foreign: Vec<&str> = elems
            .iter()
            .copied()
            .filter(|e| !vars.iter().flatten().any(|c| c.iter().any(|(n, _)| n == e)))
            .collect();
        if !foreign.is_empty() {
            why.push(format!("[vars={tag}] names {} that does not conform to the bound", foreign.join(", ")));
            continue;
        }
        let missing_heap: Vec<String> = vars
            .iter()
            .flatten()
            .filter(|c| c.iter().any(|(_, h)| *h))
            .filter(|c| !elems.iter().any(|e| c.iter().any(|(n, h)| n == e && *h)))
            .map(|c| c.iter().filter(|(_, h)| *h).map(|(n, _)| n.as_str()).collect::<Vec<_>>().join("/"))
            .collect();
        if !missing_heap.is_empty() {
            why.push(format!(
                "[vars={tag}] is not heap-backed, but the bound admits the heap-backed {}",
                missing_heap.join(", ")
            ));
            continue;
        }
        return None;
    }
    Some(why.join("; "))
}

#[test]
fn the_bounded_instantiation_rule_refuses_its_negative_controls() {
    let bound = |p: &str| -> Vec<VarBound> { vec![Some(conformers(p))] };
    assert!(conformers("Body").iter().any(|(n, _)| n == "String"), "{:?}", conformers("Body"));
    assert!(conformers("Numeric").iter().any(|(n, h)| n == "BigInt" && *h), "{:?}", conformers("Numeric"));
    assert!(conformers("Read").iter().all(|(_, h)| !*h), "{:?}", conformers("Read"));
    assert!(conformers("HttpMessage").iter().all(|(_, h)| *h), "{:?}", conformers("HttpMessage"));
    assert!(instantiation_problem("PASS: [vars=Bytes] call … || [vars=SafeHtml] call …", &bound("Body")).is_some());
    assert!(instantiation_problem("PASS: [vars=Int] call … || [vars=Bytes] call …", &bound("Numeric")).is_some());
    assert!(instantiation_problem("PASS: [vars=Int] call … || [vars=Float] call …", &bound("Numeric")).is_some());
    assert!(instantiation_problem("PASS: [vars=Stdin] call …", &bound("Read")).is_some());
    assert!(instantiation_problem("PASS: [vars=Int] call … || [vars=Float] call …", &[None]).is_some());
    assert_eq!(instantiation_problem("PASS: [vars=Bytes] call … || [vars=String] call …", &bound("Body")), None);
    assert_eq!(instantiation_problem("PASS: [vars=Int] call … || [vars=BigInt] call …", &bound("Numeric")), None);
    assert_eq!(instantiation_problem("PASS: [vars=Stdin] call … || [vars=Fd] call …", &bound("Read")), None);
    assert_eq!(
        instantiation_problem("PASS: [vars=HttpRequest] call … || [vars=HttpResponse] call …", &bound("HttpMessage")),
        None
    );
    let int_from = bounds_of("int.from");
    assert!(int_from.iter().all(|v| v.as_ref().is_some_and(|c| !c.iter().any(|(n, _)| n == "String"))), "{int_from:?}");
    assert!(bounds_of("io.read").iter().all(|v| v.is_some()));
    assert!(bounds_of("list.map").iter().any(|v| v.is_none()));
}

#[test]
fn the_user_only_conformer_rule_refuses_its_negative_controls() {
    const DECL: &str = "[decl type In: Decode = { k: List[Int], s: String }]";
    assert_eq!(user_only_bounds("http.decode_json"), Some(vec!["Decode".to_string()]));
    assert_eq!(user_only_bounds("int.from"), None);
    assert_eq!(user_only_bounds("list.map"), None);
    let numeric = vec![Some(conformers("Numeric"))];
    assert!(instantiation_problem(&format!("PASS: [vars=Int] {DECL} call … || [vars=In] {DECL} call …"), &numeric).is_some());
    let decode = ["Decode".to_string()];
    for (why, field) in [
        ("no tag", format!("PASS: {DECL} call …")),
        ("no declaration", "PASS: [vars=In] call …".to_string()),
        ("another type declared", "PASS: [vars=In] [decl type Out: Decode = { k: List[Int] }] call …".to_string()),
        ("not Decode", "PASS: [vars=In] [decl type In: Eq = { k: List[Int] }] call …".to_string()),
        ("sent out", "PASS: [vars=In] [decl type In: Codec = { k: List[Int] }] call …".to_string()),
        ("no heap field", "PASS: [vars=In] [decl type In: Decode = { a: Int, b: Bool }] call …".to_string()),
    ] {
        assert!(user_conformer_problem(&field, &decode).is_some(), "{why}: {field}");
    }
    assert_eq!(user_conformer_problem(&format!("PASS: [vars=In] {DECL} call … || [vars=In] {DECL} call …"), &decode), None);
}

#[test]
fn every_public_stdlib_function_has_one_ledger_row_and_stamps_carry_evidence() {
    let path = root().join(LEDGER);
    let text = std::fs::read_to_string(&path).expect("ledger");
    let ledger: toml::Table = toml::from_str(&text).expect("ledger parses");
    let rows = ledger.get("fn").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let want = surface();
    assert!(want.len() > 900, "suspiciously small surface: {}", want.len());

    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut problems = Vec::new();
    let mut uninspected = 0usize;
    let mut stale_sig = Vec::new();
    let mut stale_impl = Vec::new();
    let mut missing_impl = Vec::new();
    let fp = Sources::load();
    let lowered = want.keys().filter(|n| fp.wasm.contains_key(*n)).count();
    assert!(lowered > 250, "the wasm emitter dispatch serves only {lowered} public functions — has its shape changed?");
    for r in &rows {
        let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        *seen.entry(name.clone()).or_default() += 1;
        let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let row_sig = r.get("sig").and_then(|v| v.as_str()).unwrap_or("");
        match want.get(&name) {
            None => problems.push(format!("{name}: no such public function (stale row)")),
            Some((s, ..)) if s != row_sig => {
                problems.push(format!("{name}: sig {row_sig:?} is now {s:?} — re-inspect"));
                stale_sig.push(name.clone());
            }
            _ => {}
        }
        let field = |k: &str| r.get(k).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
        if let Some(p) = declared_targets_problem(declared_targets(&name), status == "inspected", &field) {
            problems.push(format!("{name}: {p}"));
        }
        match status {
            "uninspected" => uninspected += 1,
            "inspected" => {
                for k in EVIDENCE {
                    if r.get(*k).and_then(|v| v.as_str()).is_none_or(|s| s.trim().is_empty()) {
                        problems.push(format!("{name}: inspected without `{k}`"));
                    }
                }
                if want.get(&name).is_some_and(|w| w.2) {
                    let vars = bounds_of(&name);
                    let user_only = user_only_bounds(&name);
                    for k in HEAP_EVIDENCE {
                        let field = r.get(*k).and_then(|v| v.as_str()).unwrap_or("");
                        let problem = match &user_only {
                            Some(protos) => user_conformer_problem(field, protos),
                            None => instantiation_problem(field, &vars),
                        };
                        if let Some(p) = problem {
                            problems.push(format!("{name}: generic, but `{k}` {p}"));
                        }
                    }
                }
                let now = impl_fingerprint(&fp, &name);
                match (r.get("impl").and_then(|v| v.as_str()), now.as_deref()) {
                    (Some(was), Some(now)) if was != now => {
                        problems.push(format!("{name}: implementation changed since the inspection ({was} -> {now}) — re-inspect"));
                        stale_impl.push(name.clone());
                    }
                    (None, Some(now)) => {
                        problems.push(format!("{name}: inspected without `impl` (now {now})"));
                        missing_impl.push((name.clone(), now.to_string()));
                    }
                    _ => {}
                }
            }
            other => problems.push(format!("{name}: status {other:?} (inspected | uninspected)")),
        }
    }
    for (n, c) in &seen {
        if *c > 1 {
            problems.push(format!("{n}: {c} rows"));
        }
    }
    let missing: Vec<&String> = want.keys().filter(|n| !seen.contains_key(*n)).collect();
    for n in &missing {
        problems.push(format!("{n}: no row"));
    }
    let ceiling: usize = text
        .lines()
        .find_map(|l| l.strip_prefix("# uninspected_ceiling = ")?.trim().trim_matches('"').parse().ok())
        .expect("# uninspected_ceiling = \"N\" in the header");
    if uninspected > ceiling {
        problems.push(format!("{uninspected} uninspected rows over the ceiling {ceiling} — the ceiling only falls"));
    }

    let bless = std::env::var("ALMIDE_UPDATE_INSPECTION").is_ok();
    if bless && !(missing.is_empty() && stale_sig.is_empty() && stale_impl.is_empty() && missing_impl.is_empty()) {
        let mut out = text.clone();
        for (n, now) in &missing_impl {
            let start = out.find(&format!("name = \"{n}\"")).expect("row");
            let at = start + out[start..].find("status = \"inspected\"\n").expect("status") + "status = \"inspected\"\n".len();
            out.insert_str(at, &format!("impl = \"{now}\"\n"));
        }
        for n in stale_sig.iter().chain(&stale_impl) {
            let start = out.find(&format!("name = \"{n}\"")).expect("row");
            let head = out[..start].rfind("[[fn]]").expect("row head");
            let end = out[start..].find("\n[[fn]]").map(|e| start + e + 1).unwrap_or(out.len());
            let (s, class, _) = &want[n];
            out.replace_range(head..end, &row(n, s, class));
        }
        for n in &missing {
            let (s, class, _) = &want[*n];
            out.push_str(&row(n, s, class));
        }
        std::fs::write(&path, out).expect("bless");
    }
    assert!(problems.is_empty(), "stdlib inspection ledger:\n  {}", problems.join("\n  "));
}

fn row(name: &str, sig: &str, class: &str) -> String {
    format!("\n[[fn]]\nname = \"{name}\"\nsig = {}\nclass = \"{class}\"\nstatus = \"uninspected\"\n", toml::Value::from(sig))
}

struct Sources {
    root: std::path::PathBuf,
    almide: BTreeMap<String, BTreeMap<String, String>>,
    rust: BTreeMap<String, BTreeMap<String, String>>,
    self_host: BTreeMap<String, Vec<(String, String)>>,
    wasm: BTreeMap<String, BTreeMap<String, String>>,
}

type Closure = BTreeMap<(String, String), String>;

impl Sources {
    fn load() -> Sources {
        Sources::load_at(&root())
    }

    fn load_at(root: &std::path::Path) -> Sources {
        let read_dir = |dir: &str, ext: &str| -> Vec<(String, String)> {
            let mut files: Vec<_> = std::fs::read_dir(root.join(dir))
                .into_iter()
                .flatten()
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| p.extension().is_some_and(|x| x == ext))
                .collect();
            files.sort();
            files.iter().filter_map(|p| Some((p.file_name()?.to_str()?.to_string(), std::fs::read_to_string(p).ok()?))).collect()
        };
        let almide: BTreeMap<String, BTreeMap<String, String>> = read_dir("stdlib", "almd")
            .into_iter()
            .map(|(f, src)| (f.trim_end_matches(".almd").to_string(), almide_items(&src)))
            .collect();
        let rust = read_dir("runtime/rs/src", "rs").into_iter().map(|(f, src)| (format!("runtime/rs/src/{f}"), rust_items(&src))).collect();
        let mut self_host: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_default();
        for (stem, imp, public) in registry(&read("crates/almide-types/src/self_host_registry.rs"), &read("crates/almide-types/src/self_host_fn_tables.rs")) {
            self_host.entry(public).or_default().push((stem, imp));
        }
        for (stem, items) in &almide {
            for (name, block) in items {
                for public in block.lines().filter_map(|l| l.strip_prefix("@implements(\"")?.split('"').next()) {
                    self_host.entry(public.to_string()).or_default().push((stem.clone(), name.clone()));
                }
            }
        }
        for v in self_host.values_mut() {
            v.sort();
            v.dedup();
        }
        let wasm = wasm_arms::read(root);
        Sources { root: root.to_path_buf(), almide, rust, self_host, wasm }
    }

    fn closure(&self, module: &str, func: &str) -> Option<Closure> {
        self.almide.get(module)?.get(func)?;
        let mut out = Closure::new();
        let mut work = vec![(format!("stdlib/{module}.almd"), func.to_string())];
        while let Some(key) = work.pop() {
            if out.contains_key(&key) {
                continue;
            }
            let (path, name) = &key;
            if let Some(stem) = path.strip_prefix("stdlib/").and_then(|p| p.strip_suffix(".almd")) {
                let Some(block) = self.almide.get(stem).and_then(|items| items.get(name)) else { continue };
                let items = &self.almide[stem];
                for (qual, id, called) in idents(block) {
                    let referent = called || id.starts_with("__") || id.starts_with(|c: char| c.is_ascii_uppercase());
                    if referent && id != *name && items.contains_key(&id) && qual.as_deref().is_none_or(|q| q == stem) {
                        work.push((path.clone(), id));
                    }
                }
                for sym in block.lines().filter_map(|l| l.strip_prefix("@intrinsic(\"")?.split('"').next()) {
                    for s in [sym.to_string(), format!("{sym}_owned")] {
                        for (file, items) in &self.rust {
                            if items.contains_key(&s) {
                                work.push((file.clone(), s.clone()));
                            }
                        }
                    }
                }
                for call in [format!("{stem}.{name}"), name.clone()] {
                    for (s, imp) in self.self_host.get(&call).into_iter().flatten() {
                        work.push((format!("stdlib/{s}.almd"), imp.clone()));
                    }
                }
                for (label, text) in self.wasm.get(&format!("{stem}.{name}")).into_iter().flatten() {
                    out.insert((wasm_arms::DIR.to_string(), label.clone()), text.clone());
                }
                out.insert(key.clone(), block.clone());
            } else {
                let Some(items) = self.rust.get(path) else { continue };
                let Some(block) = items.get(name) else { continue };
                for (qual, id, called) in idents(block) {
                    let referent = called || id.starts_with(|c: char| c.is_ascii_uppercase());
                    if referent && qual.is_none() && id != *name && items.contains_key(&id) {
                        work.push((path.clone(), id));
                    }
                }
                out.insert(key.clone(), block.clone());
            }
        }
        Some(out)
    }
}

fn almide_items(src: &str) -> BTreeMap<String, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        let mut l = *line;
        while let Some(r) = ["pub ", "local ", "effect ", "mod "].iter().find_map(|p| l.strip_prefix(p)) {
            l = r;
        }
        let Some(rest) = l.strip_prefix("fn ").or_else(|| l.strip_prefix("type ")) else { continue };
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name.is_empty() {
            continue;
        }
        let mut start = at;
        while start > 0 && (lines[start - 1].starts_with('@') || lines[start - 1].starts_with("///")) {
            start -= 1;
        }
        let end = (at..lines.len()).find(|&i| lines[i].trim().is_empty()).unwrap_or(lines.len());
        let block = lines[start..end]
            .iter()
            .filter(|l| !l.starts_with("///") && !l.starts_with("@sized_by(") && !l.starts_with("@category(") && **l != "@total")
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        out.entry(name).and_modify(|b| b.push_str(&format!("\n{block}"))).or_insert(block);
    }
    out
}

fn rust_items(src: &str) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut offset = 0;
    for line in src.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let mut l = line;
        while let Some(r) = l.strip_prefix("#[") {
            let mut depth = 1;
            let Some(close) = r.char_indices().find_map(|(i, c)| {
                depth += match c {
                    '[' => 1,
                    ']' => -1,
                    _ => 0,
                };
                (depth == 0).then_some(i)
            }) else {
                break;
            };
            l = r[close + 1..].trim_start();
        }
        while let Some(r) = ["pub(crate) ", "pub(super) ", "pub "].iter().find_map(|p| l.strip_prefix(p)) {
            l = r;
        }
        let data = l.starts_with("const ") || l.starts_with("static ");
        while let Some(r) = ["const ", "static ", "mut ", "unsafe ", "async ", "extern \"C\" "].iter().find_map(|p| l.strip_prefix(p)) {
            l = r;
        }
        let is_fn = l.starts_with("fn ");
        if !(is_fn || data) {
            continue;
        }
        let name: String = l.trim_start_matches("fn ").chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name.is_empty() {
            continue;
        }
        let Some(end) = rust_item_end(src, start, is_fn) else { continue };
        let text = &src[start..end];
        out.entry(name).and_modify(|b| b.push_str(&format!("\n{text}"))).or_insert_with(|| text.to_string());
    }
    out
}

fn rust_item_end(src: &str, from: usize, is_fn: bool) -> Option<usize> {
    let b = src.as_bytes();
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let (mut i, mut depth) = (from, 0i32);
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => i += src[i..].find('\n').unwrap_or(src.len() - i),
            b'/' if b.get(i + 1) == Some(&b'*') => i += src[i..].find("*/")? + 1,
            b'r' if matches!(b.get(i + 1), Some(b'"' | b'#')) && (i == 0 || !is_id(b[i - 1])) => {
                let hashes = src[i + 1..].bytes().take_while(|c| *c == b'#').count();
                if b.get(i + 1 + hashes) == Some(&b'"') {
                    let close = format!("\"{}", "#".repeat(hashes));
                    i += 2 + hashes + src[i + 2 + hashes..].find(&close)? + close.len() - 1;
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' if b.get(i + 1) == Some(&b'\\') => i += 3 + src.get(i + 3..)?.find('\'')?,
            b'\'' if b.get(i + 2) == Some(&b'\'') => i += 2,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth -= 1,
            b'}' => {
                depth -= 1;
                if depth == 0 && is_fn {
                    return Some(i + 1);
                }
            }
            b';' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

fn idents(block: &str) -> Vec<(Option<String>, String, bool)> {
    let b = block.as_bytes();
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !(b[i].is_ascii_alphabetic() || b[i] == b'_') || (i > 0 && is_id(b[i - 1])) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && is_id(b[i]) {
            i += 1;
        }
        let qual = if start >= 2 && &b[start - 2..start] == b"::" {
            Some(String::new())
        } else if start >= 1 && b[start - 1] == b'.' {
            let q = block[..start - 1].bytes().rev().take_while(|c| is_id(*c)).count();
            Some(block[start - 1 - q..start - 1].to_string())
        } else {
            None
        };
        let called = block[i..].starts_with('(') || block[i..].starts_with("::<");
        out.push((qual, block[start..i].to_string(), called));
    }
    out
}

fn registry(reg: &str, tables: &str) -> Vec<(String, String, String)> {
    let mut consts = BTreeMap::new();
    for part in tables.split("const ").skip(1) {
        let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        consts.insert(name, part.split("];").next().unwrap_or("").to_string());
    }
    let mut out = Vec::new();
    for part in reg.split("embedded::SRC_").skip(1) {
        let stem: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>().to_lowercase();
        let mut text = part.to_string();
        for (qual, id, _) in idents(part) {
            if let (None, Some(body)) = (qual, consts.get(&id)) {
                text.push_str(body);
            }
        }
        for (imp, call) in pairs(&text) {
            out.push((stem.clone(), imp, call));
        }
    }
    out
}

fn pairs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("(\"") {
        rest = &rest[i + 2..];
        let Some((a, tail)) = rest.split_once('"') else { break };
        let Some(tail) = tail.trim_start().strip_prefix(',').map(str::trim_start).and_then(|t| t.strip_prefix('"')) else { continue };
        let Some((b, tail)) = tail.split_once('"') else { break };
        if tail.trim_start().starts_with(')') {
            out.push((a.to_string(), b.to_string()));
        }
    }
    out
}

const CHECKER_SURFACE_SOURCES: &[&str] = &["crates/almide-types/src/time_units.rs", "crates/almide-frontend/src/lower/calls_time.rs"];

fn impl_fingerprint(src: &Sources, name: &str) -> Option<String> {
    let (module, func) = name.split_once('.')?;
    if CHECKER_SURFACE.iter().any(|(m, _)| *m == module) {
        let parts: Vec<String> = CHECKER_SURFACE_SOURCES.iter().map(|p| std::fs::read_to_string(src.root.join(p)).unwrap_or_default()).collect();
        return Some(fnv1a(&parts));
    }
    let parts: Vec<String> = src.closure(module, func)?.into_iter().map(|((path, item), block)| format!("{path}::{item}\n{block}")).collect();
    Some(fnv1a(&parts))
}

mod wasm_arms {
    use std::collections::{BTreeMap, BTreeSet};

    use quote::ToTokens;
    use syn::visit::{self, Visit};
    use syn::{BinOp, Expr, ExprLit, Lit, Pat};

    pub const DIR: &str = "crates/almide-wasm/src";

    struct Block {
        parent: Option<usize>,
        discr: Vec<(BTreeSet<String>, String)>,
        text: String,
    }

    struct Call {
        callee: String,
        args: Vec<(Option<String>, Option<String>)>,
        block: Option<usize>,
    }

    #[derive(Default)]
    struct Def {
        name: String,
        text: String,
        params: Vec<String>,
        blocks: Vec<Block>,
        calls: Vec<Call>,
        mv: BTreeSet<String>,
        fv: BTreeSet<String>,
        ctx: BTreeSet<String>,
    }

    fn vars(e: &Expr) -> BTreeSet<String> {
        struct V(BTreeSet<String>);
        impl Visit<'_> for V {
            fn visit_expr_path(&mut self, p: &syn::ExprPath) {
                if let Some(id) = p.path.get_ident() {
                    self.0.insert(id.to_string());
                }
            }
        }
        let mut v = V(BTreeSet::new());
        v.visit_expr(e);
        v.0
    }

    fn pat_strs(p: &Pat) -> Vec<String> {
        struct V(Vec<String>);
        impl Visit<'_> for V {
            fn visit_lit_str(&mut self, s: &syn::LitStr) {
                self.0.push(s.value());
            }
        }
        let mut v = V(Vec::new());
        v.visit_pat(p);
        v.0
    }

    fn pat_discr(p: &Pat, scrut: &[BTreeSet<String>], tuple: bool, out: &mut Vec<(BTreeSet<String>, String)>) {
        match p {
            Pat::Guard(g) => {
                pat_discr(&g.pat, scrut, tuple, out);
                cond_discr(&g.guard, out);
            }
            Pat::Or(o) => o.cases.iter().for_each(|c| pat_discr(c, scrut, tuple, out)),
            Pat::Paren(q) => pat_discr(&q.pat, scrut, tuple, out),
            Pat::Reference(r) => pat_discr(&r.pat, scrut, tuple, out),
            Pat::Tuple(t) if tuple => {
                for (i, e) in t.elems.iter().enumerate() {
                    let vs = scrut.get(i).cloned().unwrap_or_default();
                    out.extend(pat_strs(e).into_iter().map(|s| (vs.clone(), s)));
                }
            }
            _ => {
                let vs: BTreeSet<String> = scrut.iter().flatten().cloned().collect();
                out.extend(pat_strs(p).into_iter().map(|s| (vs.clone(), s)));
            }
        }
    }

    fn lit_str(e: &Expr) -> Option<String> {
        match e {
            Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) => Some(s.value()),
            Expr::Paren(p) => lit_str(&p.expr),
            _ => None,
        }
    }

    fn cond_discr(e: &Expr, out: &mut Vec<(BTreeSet<String>, String)>) {
        match e {
            Expr::Binary(b) if matches!(b.op, BinOp::And(_) | BinOp::Or(_)) => {
                cond_discr(&b.left, out);
                cond_discr(&b.right, out);
            }
            Expr::Binary(b) if matches!(b.op, BinOp::Eq(_) | BinOp::Ne(_)) => {
                for (l, r) in [(&b.left, &b.right), (&b.right, &b.left)] {
                    if let Some(s) = lit_str(l) {
                        out.push((vars(r), s));
                    }
                }
            }
            Expr::Paren(p) => cond_discr(&p.expr, out),
            Expr::Unary(u) => cond_discr(&u.expr, out),
            Expr::Let(l) => pat_discr(&l.pat, &[vars(&l.expr)], false, out),
            Expr::Macro(m) if m.mac.path.is_ident("matches") => {
                let parsed = m.mac.parse_body_with(|input: syn::parse::ParseStream| {
                    let scrut: Expr = input.parse()?;
                    input.parse::<syn::Token![,]>()?;
                    let pat = Pat::parse_multi_with_leading_vert(input)?;
                    input.step(|c| {
                        let mut rest = *c;
                        while let Some((_, next)) = rest.token_tree() {
                            rest = next;
                        }
                        Ok(((), rest))
                    })?;
                    Ok((scrut, pat))
                });
                if let Ok((scrut, pat)) = parsed {
                    pat_discr(&pat, &[vars(&scrut)], false, out);
                }
            }
            _ => {}
        }
    }

    fn arg(e: &Expr) -> (Option<String>, Option<String>) {
        match e {
            Expr::Path(p) => (p.path.get_ident().map(|i| i.to_string()), None),
            Expr::Reference(r) => arg(&r.expr),
            Expr::Unary(u) => arg(&u.expr),
            Expr::Paren(p) => arg(&p.expr),
            Expr::MethodCall(m) if m.args.is_empty() => arg(&m.receiver),
            _ => (None, lit_str(e)),
        }
    }

    struct Reader<'a> {
        def: &'a mut Def,
        stack: Vec<usize>,
    }

    impl Reader<'_> {
        fn open(&mut self, discr: Vec<(BTreeSet<String>, String)>, text: String) {
            let parent = self.stack.last().copied();
            self.def.blocks.push(Block { parent, discr, text });
            self.stack.push(self.def.blocks.len() - 1);
        }

        fn call(&mut self, callee: String, args: Vec<(Option<String>, Option<String>)>) {
            let block = self.stack.last().copied();
            self.def.calls.push(Call { callee, args, block });
        }
    }

    impl Visit<'_> for Reader<'_> {
        fn visit_expr_match(&mut self, m: &syn::ExprMatch) {
            self.visit_expr(&m.expr);
            let (scrut, tuple) = match &*m.expr {
                Expr::Tuple(t) => (t.elems.iter().map(vars).collect::<Vec<_>>(), true),
                e => (vec![vars(e)], false),
            };
            for a in &m.arms {
                let mut discr = Vec::new();
                pat_discr(&a.pat, &scrut, tuple, &mut discr);
                self.open(discr, a.to_token_stream().to_string());
                self.visit_pat(&a.pat);
                self.visit_expr(&a.body);
                self.stack.pop();
            }
        }

        fn visit_expr_if(&mut self, i: &syn::ExprIf) {
            self.visit_expr(&i.cond);
            let mut discr = Vec::new();
            cond_discr(&i.cond, &mut discr);
            self.open(discr, format!("if {} {}", i.cond.to_token_stream(), i.then_branch.to_token_stream()));
            self.visit_block(&i.then_branch);
            self.stack.pop();
            if let Some((_, e)) = &i.else_branch {
                self.visit_expr(e);
            }
        }

        fn visit_expr_method_call(&mut self, c: &syn::ExprMethodCall) {
            if matches!(&*c.receiver, Expr::Path(p) if p.path.get_ident().is_some()) {
                self.call(c.method.to_string(), c.args.iter().map(arg).collect());
            }
            visit::visit_expr_method_call(self, c);
        }

        fn visit_expr_call(&mut self, c: &syn::ExprCall) {
            if let Expr::Path(p) = &*c.func
                && let Some(last) = p.path.segments.last()
            {
                self.call(last.ident.to_string(), c.args.iter().map(arg).collect());
            }
            visit::visit_expr_call(self, c);
        }

        fn visit_pat_struct(&mut self, p: &syn::PatStruct) {
            let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
            if segs.ends_with(&["CallTarget".to_string(), "Module".to_string()]) {
                for f in &p.fields {
                    let (syn::Member::Named(field), Pat::Ident(bind)) = (&f.member, &*f.pat) else { continue };
                    let set = match field.to_string().as_str() {
                        "module" => &mut self.def.mv,
                        "func" => &mut self.def.fv,
                        _ => continue,
                    };
                    set.insert(bind.ident.to_string());
                }
            }
            visit::visit_pat_struct(self, p);
        }
    }

    fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
        attrs.iter().any(|a| a.path().is_ident("cfg") && a.meta.to_token_stream().to_string().contains("test"))
    }

    fn read_fn(defs: &mut Vec<Def>, sig: &syn::Signature, body: &syn::Block, text: String) {
        let params = sig
            .inputs
            .iter()
            .filter_map(|a| match a {
                syn::FnArg::Typed(t) => Some(match &*t.pat {
                    Pat::Ident(i) => i.ident.to_string(),
                    _ => "_".to_string(),
                }),
                syn::FnArg::Receiver(_) => None,
            })
            .collect();
        let mut def = Def { name: sig.ident.to_string(), text, params, ..Def::default() };
        let mut r = Reader { def: &mut def, stack: Vec::new() };
        r.visit_block(body);
        defs.push(def);
    }

    fn undoc<T: ToTokens + Clone>(item: &T, attrs: impl FnOnce(&mut T) -> &mut Vec<syn::Attribute>) -> String {
        let mut it = item.clone();
        attrs(&mut it).retain(|a| !a.path().is_ident("doc"));
        it.to_token_stream().to_string()
    }

    fn read_items(defs: &mut Vec<Def>, items: &[syn::Item]) {
        for item in items {
            match item {
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    read_fn(defs, &f.sig, &f.block, undoc(f, |f| &mut f.attrs));
                }
                syn::Item::Impl(i) if !is_cfg_test(&i.attrs) => {
                    for ii in &i.items {
                        if let syn::ImplItem::Fn(f) = ii
                            && !is_cfg_test(&f.attrs)
                        {
                            read_fn(defs, &f.sig, &f.block, undoc(f, |f| &mut f.attrs));
                        }
                    }
                }
                syn::Item::Mod(m) if !is_cfg_test(&m.attrs) => {
                    if let Some((_, inner)) = &m.content {
                        read_items(defs, inner);
                    }
                }
                _ => {}
            }
        }
    }

    fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                rust_files(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }

    /// `m.f` -> the emitter sources that lower it: (label, token text).
    pub fn read(root: &std::path::Path) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut files = Vec::new();
        rust_files(&root.join(DIR), &mut files);
        files.sort();
        let mut defs = Vec::new();
        for f in &files {
            let src = std::fs::read_to_string(f).expect("emitter source");
            let ast = syn::parse_file(&src).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            read_items(&mut defs, &ast.items);
        }
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, d) in defs.iter().enumerate() {
            by_name.entry(d.name.clone()).or_default().push(i);
        }
        propagate(&mut defs, &by_name);
        serve(&defs, &by_name)
    }

    fn names(d: &Def, b: usize) -> (BTreeSet<String>, BTreeSet<String>) {
        let (mut ms, mut fs) = (BTreeSet::new(), BTreeSet::new());
        for (vs, s) in &d.blocks[b].discr {
            if !vs.is_disjoint(&d.mv) {
                ms.insert(s.clone());
            }
            if !vs.is_disjoint(&d.fv) {
                fs.insert(s.clone());
            }
        }
        (ms, fs)
    }

    fn modules(d: &Def, mut b: Option<usize>) -> BTreeSet<String> {
        while let Some(i) = b {
            let (ms, _) = names(d, i);
            if !ms.is_empty() {
                return ms;
            }
            b = d.blocks[i].parent;
        }
        d.ctx.clone()
    }

    type Grant = (usize, Option<String>, Option<String>, BTreeSet<String>);

    fn propagate(defs: &mut [Def], by_name: &BTreeMap<String, Vec<usize>>) {
        loop {
            let mut grants: Vec<Grant> = Vec::new();
            for d in defs.iter() {
                for c in &d.calls {
                    let passes_func = c.args.iter().any(|(v, _)| v.as_ref().is_some_and(|v| d.fv.contains(v)));
                    let passes_mod = c.args.iter().any(|(v, _)| v.as_ref().is_some_and(|v| d.mv.contains(v)));
                    if !(passes_func || passes_mod) {
                        continue;
                    }
                    let mods = if passes_func { modules(d, c.block) } else { BTreeSet::new() };
                    for &e in by_name.get(&c.callee).into_iter().flatten() {
                        for (i, (v, lit)) in c.args.iter().enumerate() {
                            let Some(p) = defs[e].params.get(i) else { continue };
                            let v = v.as_deref().unwrap_or("");
                            if d.fv.contains(v) {
                                grants.push((e, None, Some(p.clone()), BTreeSet::new()));
                            } else if d.mv.contains(v) {
                                grants.push((e, Some(p.clone()), None, BTreeSet::new()));
                            } else if let (Some(l), true) = (lit, passes_func) {
                                grants.push((e, Some(p.clone()), None, BTreeSet::from([l.clone()])));
                            }
                        }
                        grants.push((e, None, None, mods.clone()));
                    }
                }
            }
            let mut changed = false;
            for (e, m, f, ctx) in grants {
                let d = &mut defs[e];
                changed |= m.is_some_and(|m| d.mv.insert(m));
                changed |= f.is_some_and(|f| d.fv.insert(f));
                for c in ctx {
                    changed |= d.ctx.insert(c);
                }
            }
            if !changed {
                return;
            }
        }
    }

    fn serve(defs: &[Def], by_name: &BTreeMap<String, Vec<usize>>) -> BTreeMap<String, BTreeMap<String, String>> {
        let served: Vec<Vec<BTreeSet<String>>> = defs
            .iter()
            .map(|d| {
                (0..d.blocks.len())
                    .map(|b| {
                        let fs = names(d, b).1;
                        let ms = if fs.is_empty() { BTreeSet::new() } else { modules(d, Some(b)) };
                        ms.iter().flat_map(|m| fs.iter().map(move |f| format!("{m}.{f}"))).collect()
                    })
                    .collect()
            })
            .collect();
        let chain = |d: usize, mut b: Option<usize>, hit: &dyn Fn(usize) -> bool| {
            while let Some(i) = b {
                if hit(i) {
                    return true;
                }
                b = defs[d].blocks[i].parent;
            }
            false
        };
        let mut sites: BTreeMap<&str, Vec<(usize, Option<usize>)>> = BTreeMap::new();
        for (i, d) in defs.iter().enumerate() {
            for c in &d.calls {
                if by_name.contains_key(&c.callee) {
                    sites.entry(c.callee.as_str()).or_default().push((i, c.block));
                }
            }
        }
        let mut helpers: BTreeSet<&str> = sites.keys().copied().collect();
        loop {
            let gone: Vec<&str> = helpers
                .iter()
                .copied()
                .filter(|n| {
                    sites[n].iter().any(|&(d, b)| !(chain(d, b, &|i| !served[d][i].is_empty()) || helpers.contains(defs[d].name.as_str())))
                })
                .collect();
            if gone.is_empty() {
                break;
            }
            for n in gone {
                helpers.remove(n);
            }
        }
        let keys: BTreeSet<&String> = served.iter().flatten().flatten().collect();
        let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for key in keys {
            let mut parts = BTreeMap::new();
            let mut work: Vec<&str> = Vec::new();
            for (d, def) in defs.iter().enumerate() {
                for b in (0..def.blocks.len()).filter(|&b| served[d][b].contains(key)) {
                    parts.insert(format!("arm {}", def.blocks[b].text), String::new());
                    work.extend(
                        def.calls
                            .iter()
                            .filter(|c| helpers.contains(c.callee.as_str()) && chain(d, c.block, &|i| i == b))
                            .map(|c| c.callee.as_str()),
                    );
                }
            }
            while let Some(n) = work.pop() {
                if parts.contains_key(&format!("fn {n}")) {
                    continue;
                }
                let mut texts = Vec::new();
                for &d in &by_name[n] {
                    let def = &defs[d];
                    let other = |i: usize| !served[d][i].is_empty() && !served[d][i].contains(key);
                    let mut text = def.text.clone();
                    for b in 0..def.blocks.len() {
                        if other(b) && !chain(d, def.blocks[b].parent, &other) {
                            text = text.replacen(&def.blocks[b].text, "", 1);
                        }
                    }
                    texts.push(text);
                    work.extend(
                        def.calls.iter().filter(|c| helpers.contains(c.callee.as_str()) && !chain(d, c.block, &other)).map(|c| c.callee.as_str()),
                    );
                }
                parts.insert(format!("fn {n}"), texts.join("\n"));
            }
            out.insert(key.clone(), parts);
        }
        out
    }
}

fn fnv1a(parts: &[String]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in parts.join("\u{0}").bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a:{h:016x}")
}

#[test]
fn a_helper_edit_voids_exactly_the_functions_that_reach_it() {
    const MODULE: &str = "\
fn a(x: Int) -> Int = __h1(x) + 1

fn b(x: Int) -> Int = __h2(x)

fn c(x: Int, len: Int) -> Int = x * 3 + len

fn d(x: Int) -> Int = m.__h1(x)

/// e's native body.
@intrinsic(\"almide_rt_m_e\")
fn e(x: Int) -> Int = _

@intrinsic(\"almide_rt_m_f\")
fn f(x: Int) -> Int = _

fn g(xs: List[Int]) -> Int = list.len(xs) + __lone_twin(xs)

fn len(xs: List[Int]) -> Int = 0

fn h(xs: List[Int]) -> List[Int] = list.map(xs, __inc)

fn __inc(x: Int) -> Int = x + 1

fn i(x: Int) -> Int = __near(x)

local fn __near(x: Int) -> Int = __far(x) + 3

local effect fn __far(x: Int) -> Int = x + 9

/// The shared helper.
fn __h1(x: Int) -> Int = __h2(x) + 1

fn __h2(x: Int) -> Int = x * 2

fn __lone(x: Int) -> Int = x

fn __lone_twin(xs: List[Int]) -> Int = 0
";
    const IMPL: &str = "\
@implements(\"m.f\")
fn m_f_impl(x: Int) -> Int = __g(x)

fn __g(x: Int) -> Int = x + 7

fn __unused(x: Int) -> Int = x
";
    const RUNTIME: &str = "\
fn helper(x: i64) -> i64 {
    x + LIMIT
}

const LIMIT: i64 = 1;

pub fn almide_rt_m_e(x: i64) -> i64 {
    // a brace in a char and in a string must not end the body: '{' \"{\"
    let _ = ('{', \"{\", b'\\'');
    helper(x)
}

fn other(x: i64) -> i64 { let s = \"}\"; x }

pub fn almide_rt_m_f(x: i64) -> i64 { x.other() }
";
    let fns = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    let fps = |files: &[(&str, &str)]| -> BTreeMap<&str, String> {
        let dir = tempfile::tempdir().expect("tempdir");
        for (p, text) in files {
            let path = dir.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let src = Sources::load_at(dir.path());
        fns.iter().map(|f| (*f, impl_fingerprint(&src, &format!("m.{f}")).expect("declared"))).collect()
    };
    let tree = |module: &str, imp: &str, rt: &str| vec![("stdlib/m.almd", module.to_string()), ("stdlib/m_impl.almd", imp.to_string()), ("runtime/rs/src/m.rs", rt.to_string())];
    let run = |t: Vec<(&str, String)>| fps(&t.iter().map(|(p, s)| (*p, s.as_str())).collect::<Vec<_>>());
    let base = run(tree(MODULE, IMPL, RUNTIME));
    let edits: &[(&str, (&str, &str, &str), &[&str])] = &[
        ("__h2", ("stdlib/m.almd", "x * 2", "x * 4"), &["a", "b", "d"]),
        ("__h1", ("stdlib/m.almd", "__h2(x) + 1", "__h2(x) + 2"), &["a", "d"]),
        ("__lone", ("stdlib/m.almd", "fn __lone(x: Int) -> Int = x", "fn __lone(x: Int) -> Int = x + 1"), &[]),
        ("__lone_twin", ("stdlib/m.almd", "fn __lone_twin(xs: List[Int]) -> Int = 0", "fn __lone_twin(xs: List[Int]) -> Int = 1"), &["g"]),
        ("len", ("stdlib/m.almd", "fn len(xs: List[Int]) -> Int = 0", "fn len(xs: List[Int]) -> Int = 2"), &[]),
        ("__inc", ("stdlib/m.almd", "x + 1\n", "x + 2\n"), &["h"]),
        ("a local fn", ("stdlib/m.almd", "__far(x) + 3", "__far(x) + 4"), &["i"]),
        ("a local effect fn", ("stdlib/m.almd", "x + 9", "x + 10"), &["i"]),
        ("a doc line", ("stdlib/m.almd", "/// The shared helper.", "/// The shared helper, reworded."), &[]),
        ("__g", ("stdlib/m_impl.almd", "x + 7", "x + 8"), &["f"]),
        ("__unused", ("stdlib/m_impl.almd", "fn __unused(x: Int) -> Int = x", "fn __unused(x: Int) -> Int = x - 1"), &[]),
        ("helper", ("runtime/rs/src/m.rs", "x + LIMIT", "x + LIMIT + 1"), &["e"]),
        ("LIMIT", ("runtime/rs/src/m.rs", "LIMIT: i64 = 1", "LIMIT: i64 = 2"), &["e"]),
        ("other", ("runtime/rs/src/m.rs", "x }\n\npub", "x + 1 }\n\npub"), &[]),
    ];
    for (what, (file, from, to), want) in edits {
        let mut t = tree(MODULE, IMPL, RUNTIME);
        let entry = t.iter_mut().find(|(p, _)| p == file).unwrap();
        assert!(entry.1.contains(from), "{what}: edit anchor {from:?} not in {file}");
        entry.1 = entry.1.replacen(from, to, 1);
        let now = run(t);
        let changed: Vec<&str> = fns.iter().copied().filter(|f| base[f] != now[f]).collect();
        assert_eq!(changed, *want, "editing {what} changed the fingerprints of {changed:?}");
    }
}

#[test]
fn an_emitter_arm_edit_voids_exactly_the_functions_it_serves() {
    const MODULE: &str = "\
fn a(x: Int) -> Int = x + 1

fn b(x: Int, y: Int) -> Int = x + y

fn c(x: Int) -> Int = x * 2

fn d(x: Int) -> Int = x * 3

fn e(x: Int, y: Int) -> Int = x - y

fn f(x: Int) -> Int = 0 - x

fn g(x: Int) -> Int = x
";
    const EMITTER: &str = r#"
impl Emitter<'_> {
    pub(crate) fn lower_expr(&mut self, e: &IrExpr) -> ArmResult {
        self.lower_arg(e)?;
        match &e.kind {
            IrExprKind::Call { target, args, .. } => self.lower_module_call(target, args),
            _ => Ok(None),
        }
    }

    fn lower_module_call(&mut self, target: &CallTarget, args: &[IrExpr]) -> ArmResult {
        match target {
            CallTarget::Module { module, func, .. } if module.as_str() == "m" && func.as_str() == "c" => {
                self.lower_arg(&args[0])?;
                self.emit_c_kernel()
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "m" => {
                self.lower_m_call(func.as_str(), args)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "n" => {
                self.lower_n_call(func.as_str(), args)
            }
            _ => self.lower_linked_call(args),
        }
    }

    fn lower_m_call(&mut self, func: &str, args: &[IrExpr]) -> ArmResult {
        match (func, args) {
            ("a", [x]) => self.lower_m_a(x),
            ("b" | "e", [x, y]) => self.lower_m_pair(func == "b", x, y),
            ("f" | "g", [x]) => self.lower_m_unary(func, x),
            _ => self.lower_linked_call(args),
        }
    }

    fn lower_n_call(&mut self, func: &str, args: &[IrExpr]) -> ArmResult {
        match (func, args) {
            ("a", [x]) => self.lower_arg(x),
            _ => self.lower_linked_call(args),
        }
    }

    fn lower_m_a(&mut self, x: &IrExpr) -> ArmResult {
        self.lower_arg(x)?;
        self.zip_kernel(1)
    }

    fn lower_m_pair(&mut self, is_b: bool, x: &IrExpr, y: &IrExpr) -> ArmResult {
        self.lower_arg(x)?;
        self.lower_arg(y)?;
        self.zip_kernel(if is_b { 2 } else { 3 })
    }

    fn lower_m_unary(&mut self, func: &str, x: &IrExpr) -> ArmResult {
        self.lower_arg(x)?;
        match func {
            "f" => self.f.instructions().i32_const(11),
            _ => self.f.instructions().i32_const(12),
        };
        self.unary_kernel()
    }

    fn unary_kernel(&mut self) -> ArmResult {
        self.f.instructions().i32_const(13);
        Ok(None)
    }

    fn zip_kernel(&mut self, k: i32) -> ArmResult {
        self.f.instructions().i32_const(k);
        Ok(None)
    }

    fn emit_c_kernel(&mut self) -> ArmResult {
        self.f.instructions().i32_const(7);
        Ok(None)
    }

    fn lower_arg(&mut self, e: &IrExpr) -> ArmResult {
        self.f.instructions().i32_const(0);
        Ok(None)
    }

    fn lower_linked_call(&mut self, args: &[IrExpr]) -> ArmResult {
        Ok(None)
    }
}
"#;
    let fns = ["a", "b", "c", "d", "e", "f", "g"];
    let run = |emitter: &str| -> BTreeMap<&str, String> {
        let dir = tempfile::tempdir().expect("tempdir");
        for (p, text) in [("stdlib/m.almd", MODULE), ("crates/almide-wasm/src/calls.rs", emitter)] {
            let path = dir.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let src = Sources::load_at(dir.path());
        fns.iter().map(|f| (*f, impl_fingerprint(&src, &format!("m.{f}")).expect("declared"))).collect()
    };
    let base = run(EMITTER);
    let edits: &[(&str, &str, &str, &[&str])] = &[
        ("the a arm", "(\"a\", [x]) => self.lower_m_a(x)", "(\"a\", [x]) => self.lower_m_a(x).map(|l| l)", &["a"]),
        ("a's own helper", "self.zip_kernel(1)", "self.zip_kernel(4)", &["a"]),
        ("the b|e arm", "self.lower_m_pair(func == \"b\", x, y)", "self.lower_m_pair(func != \"e\", x, y)", &["b", "e"]),
        ("the b|e helper", "if is_b { 2 } else { 3 }", "if is_b { 5 } else { 3 }", &["b", "e"]),
        ("a helper every m arm shares", "i32_const(k)", "i32_const(k + 1)", &["a", "b", "e"]),
        ("the m.c guard arm", "self.emit_c_kernel()\n", "self.emit_c_kernel().map(|l| l)\n", &["c"]),
        ("c's own helper", "i32_const(7)", "i32_const(8)", &["c"]),
        ("one function's arm in a kernel handed the name", "i32_const(11)", "i32_const(21)", &["f"]),
        ("the kernel's frame", "i32_const(12)", "i32_const(22)", &["f", "g"]),
        ("a helper the kernel's frame reaches", "i32_const(13)", "i32_const(23)", &["f", "g"]),
        ("shared infrastructure", "i32_const(0)", "i32_const(1)", &[]),
        ("another module's arm of the same name", "(\"a\", [x]) => self.lower_arg(x)", "(\"a\", [x]) => self.lower_arg(x).map(|l| l)", &[]),
        (
            "the fallback",
            "fn lower_linked_call(&mut self, args: &[IrExpr]) -> ArmResult {\n        Ok(None)",
            "fn lower_linked_call(&mut self, args: &[IrExpr]) -> ArmResult {\n        Ok(Some(None))",
            &[],
        ),
    ];
    for (what, from, to, want) in edits {
        assert!(EMITTER.contains(from), "{what}: edit anchor {from:?} not in the emitter");
        let now = run(&EMITTER.replacen(from, to, 1));
        let changed: Vec<&str> = fns.iter().copied().filter(|f| base[f] != now[f]).collect();
        assert_eq!(changed, *want, "editing {what} changed the fingerprints of {changed:?}");
    }
}

