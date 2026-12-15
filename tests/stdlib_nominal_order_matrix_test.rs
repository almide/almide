use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use almide_lang::ast::{Decl, Visibility};

fn stdlib_types() -> BTreeMap<(String, String), bool> {
    let mut out: BTreeMap<(String, String), bool> = BTreeMap::new();
    let mut generic: std::collections::BTreeSet<(String, String)> = Default::default();
    for module in almide_lang::stdlib_info::BUNDLED_MODULES {
        let Some(source) = almide_lang::stdlib_info::bundled_source(module) else { continue };
        let Some(program) = almide_lang::parse_cached(source) else { continue };
        for decl in &program.decls {
            if let Decl::Type { name, generics: Some(g), .. } = decl
                && !g.is_empty()
            {
                generic.insert((module.to_string(), name.as_str().to_string()));
            }
        }
    }
    for (m, t) in almide_lang::stdlib_info::stdlib_owned_types() {
        let key = (m.to_string(), t.to_string());
        if !generic.contains(&key) {
            out.insert(key, false);
        }
    }
    for module in almide_lang::stdlib_info::BUNDLED_MODULES {
        let Some(source) = almide_lang::stdlib_info::bundled_source(module) else { continue };
        let Some(program) = almide_lang::parse_cached(source) else { continue };
        for decl in &program.decls {
            if let Decl::Type { name, visibility, .. } = decl {
                if generic.contains(&(module.to_string(), name.as_str().to_string())) {
                    continue;
                }
                let opaque = matches!(visibility, Visibility::Mod | Visibility::Local);
                out.insert((module.to_string(), name.as_str().to_string()), opaque);
            }
        }
    }
    out
}

const OPS: &[(&str, &str)] = &[
    ("min", "option.is_some(list.min(xs))"),
    ("max", "option.is_some(list.max(xs))"),
    ("sort", "list.len(list.sort(xs)) > 0"),
    ("sort_by", "list.len(list.sort_by(xs, (x) => x)) > 0"),
    ("lt", "list.any(list.zip(xs, xs), ((a, b)) => a < b)"),
    ("eq", "list.any(list.zip(xs, xs), ((a, b)) => a == b)"),
    ("set", "list.any(xs, (x) => set.contains(set.from_list(xs), x))"),
    ("contains", "list.any(xs, (x) => list.contains(xs, x))"),
    ("index_of", "list.any(xs, (x) => option.is_some(list.index_of(xs, x)))"),
    ("dedup", "list.len(list.dedup(xs)) > 0"),
    ("unique", "list.len(list.unique(xs)) > 0"),
    ("unique_by", "list.len(list.unique_by(xs, (x) => x)) > 0"),
];

const LOCAL_TYPES: &[(&str, &str)] = &[("FnRec", "local type FnRec = { f: (Int) -> Int }")];

struct Cell {
    label: String,
    import: String,
    decls: String,
    elem: String,
    body: String,
}

fn cells() -> Vec<Cell> {
    let mut cells = Vec::new();
    for (i, ((module, ty), _)) in stdlib_types().iter().enumerate() {
        let qualified = format!("{module}.{ty}");
        for (op, body) in OPS {
            cells.push(Cell {
                label: format!("{qualified} {op}"),
                import: format!("import {module}"),
                decls: String::new(),
                elem: qualified.clone(),
                body: body.to_string(),
            });
            let wrapper = format!("W{i}");
            cells.push(Cell {
                label: format!("local newtype over {qualified} {op}"),
                import: format!("import {module}"),
                decls: format!("local type {wrapper} = {qualified}"),
                elem: wrapper,
                body: body.to_string(),
            });
        }
    }
    for (ty, decl) in LOCAL_TYPES {
        for (op, body) in OPS {
            cells.push(Cell {
                label: format!("local {ty} {op}"),
                import: String::new(),
                decls: decl.to_string(),
                elem: ty.to_string(),
                body: body.to_string(),
            });
        }
    }
    cells
}

fn almide() -> Command {
    Command::new(std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string()))
}

fn program(cells: &[&Cell]) -> String {
    let imports: BTreeSet<&str> = cells.iter().map(|c| c.import.as_str()).filter(|i| !i.is_empty()).collect();
    let decls: BTreeSet<&str> = cells.iter().map(|c| c.decls.as_str()).filter(|d| !d.is_empty()).collect();
    let mut src = String::new();
    for i in &imports {
        src.push_str(i);
        src.push('\n');
    }
    for d in &decls {
        src.push_str(d);
        src.push('\n');
    }
    for (i, c) in cells.iter().enumerate() {
        src.push_str(&format!("fn p{i}(xs: List[{}]) -> Bool = {}\n", c.elem, c.body));
    }
    src.push_str("fn main() -> Unit = {\n");
    for i in 0..cells.len() {
        src.push_str(&format!("  println(\"p{i} ${{p{i}([])}}\")\n"));
    }
    src.push_str("}\n");
    src
}

fn write(dir: &std::path::Path, name: &str, src: &str) -> std::path::PathBuf {
    let file = dir.join(name);
    std::fs::write(&file, src).expect("write probe");
    file
}

fn checks(dir: &std::path::Path, idx: usize, cell: &Cell, wasm: bool) -> bool {
    let file = write(dir, &format!("c{idx}_{}.almd", if wasm { "w" } else { "n" }), &program(&[cell]));
    let mut c = almide();
    c.arg("check").arg(&file);
    if wasm {
        c.args(["--target", "wasm"]);
    }
    c.output().expect("almide check").status.success()
}

fn run(file: &std::path::Path, wasm: bool) -> (bool, String, String) {
    let mut c = almide();
    c.arg("run").arg(file);
    if wasm {
        c.args(["--target", "wasm"]);
    }
    let out = c.output().expect("almide run");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn every_stdlib_nominal_type_is_refused_or_builds_on_both_legs() {
    let types = stdlib_types();
    assert!(types.values().any(|opaque| *opaque), "no opaque `mod type` newtype enumerated");
    assert!(
        !almide_lang::stdlib_info::RUNTIME_BACKED_TYPES.is_empty(),
        "no runtime-backed type enumerated"
    );

    let dir = tempfile::tempdir().expect("scratch");
    let cells = almide_corpus::select(cells(), "stdlib_nominal_order_matrix", |c| {
        format!("tests/stdlib_nominal_order_matrix_test.rs#{}", c.label)
    });
    let verdicts: Vec<(bool, bool)> = std::thread::scope(|s| {
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        let chunk = cells.len().div_ceil(workers);
        let handles: Vec<_> = cells
            .chunks(chunk)
            .enumerate()
            .map(|(k, part)| {
                let dir = dir.path();
                s.spawn(move || {
                    part.iter()
                        .enumerate()
                        .map(|(j, c)| {
                            let idx = k * chunk + j;
                            let native = checks(dir, idx, c, false);
                            let wasm = native && checks(dir, idx, c, true);
                            (native, wasm)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("worker")).collect()
    });

    let accepted: Vec<&Cell> = cells.iter().zip(&verdicts).filter(|(_, v)| v.0).map(|(c, _)| c).collect();
    let wasm_ok: Vec<&Cell> = cells.iter().zip(&verdicts).filter(|(_, v)| v.1).map(|(c, _)| c).collect();
    let full = almide_corpus::full_run();
    assert!(!full || !accepted.is_empty(), "every cell refused — the probe programs are malformed");
    assert!(!full || !wasm_ok.is_empty(), "no cell passes `check --target wasm` — the cross-leg half compares nothing");

    let all = write(dir.path(), "native_all.almd", &program(&accepted));
    let (ok, _, _) = run(&all, false);
    if !ok {
        let failing: Vec<&str> = accepted
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                let f = write(dir.path(), &format!("solo{i}.almd"), &program(&[**c]));
                !run(&f, false).0
            })
            .map(|(_, c)| c.label.as_str())
            .collect();
        panic!(
            "{} cell(s) pass `almide check` but fail the native build \
             (refuse them at check time, or give native the order wasm uses): {failing:#?}",
            failing.len()
        );
    }

    let w = write(dir.path(), "wasm_all.almd", &program(&wasm_ok));
    let (nok, nout, nerr) = run(&w, false);
    assert!(nok, "native run of the wasm-accepted cells failed: {nerr}");
    let (wok, wout, werr) = run(&w, true);
    assert!(wok, "wasm run of the wasm-accepted cells failed: {werr}");
    assert_eq!(nout, wout, "native and wasm disagree on the wasm-accepted cells");
}

#[test]
fn opaque_string_newtypes_order_by_content_on_both_legs() {
    const SOURCE: &str = r#"import html
fn main() -> Unit = {
  let hs = [html.raw("<p>"), html.raw("<a>"), html.raw("")]
  println("${list.map(list.sort(hs), (h) => html.to_string(h))}")
  println("${list.map(list.max(hs) |> option.to_list, (h) => html.to_string(h))}")
}
"#;
    const EXPECTED: &str = "[\"\", \"<a>\", \"<p>\"]\n[\"<p>\"]\n";
    let dir = tempfile::tempdir().expect("scratch");
    let file = write(dir.path(), "order.almd", SOURCE);
    for wasm in [false, true] {
        let (ok, out, err) = run(&file, wasm);
        assert!(ok, "wasm={wasm}: {err}");
        assert_eq!(out, EXPECTED, "wasm={wasm}");
    }
}
