use std::collections::{BTreeMap, BTreeSet};

use wasmparser::{ElementItems, ExternalKind, Operator, Parser, Payload, TypeRef};

#[derive(Debug, Default)]
pub(super) struct Suspension {
    pub imports: BTreeSet<String>,
    pub exports: BTreeSet<String>,
}

impl Suspension {
    pub(super) fn active(&self) -> bool {
        !self.imports.is_empty()
    }
}

#[derive(Default)]
struct CallGraph {
    imported: u32,
    calls: Vec<BTreeSet<u32>>,
    indirect: Vec<bool>,
    table: BTreeSet<u32>,
    exports: BTreeMap<String, u32>,
    suspending: BTreeSet<u32>,
}

fn element_funcs(items: ElementItems<'_>, table: &mut BTreeSet<u32>) -> Result<(), String> {
    match items {
        ElementItems::Functions(r) => {
            for f in r {
                table.insert(f.map_err(|e| e.to_string())?);
            }
        }
        ElementItems::Expressions(_, r) => {
            for expr in r {
                for op in expr.map_err(|e| e.to_string())?.get_operators_reader() {
                    if let Operator::RefFunc { function_index } = op.map_err(|e| e.to_string())? {
                        table.insert(function_index);
                    }
                }
            }
        }
    }
    Ok(())
}

fn body_calls(body: wasmparser::FunctionBody<'_>) -> Result<(BTreeSet<u32>, bool), String> {
    let (mut callees, mut indirect) = (BTreeSet::new(), false);
    for op in body.get_operators_reader().map_err(|e| e.to_string())? {
        match op.map_err(|e| e.to_string())? {
            Operator::Call { function_index } | Operator::ReturnCall { function_index } => {
                callees.insert(function_index);
            }
            Operator::CallIndirect { .. } | Operator::ReturnCallIndirect { .. } | Operator::CallRef { .. } | Operator::ReturnCallRef { .. } => indirect = true,
            _ => {}
        }
    }
    Ok((callees, indirect))
}

fn call_graph(bytes: &[u8], async_imports: &BTreeSet<String>) -> Result<CallGraph, String> {
    let mut g = CallGraph::default();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(|e| e.to_string())? {
            Payload::ImportSection(reader) => {
                let funcs = reader.into_iter().flatten().flat_map(|grp| grp.into_iter().flatten()).filter(|(_, imp)| matches!(imp.ty, TypeRef::Func(_)));
                for (_, imp) in funcs {
                    let suspends = if imp.module == almide_wasm::host_exports::FAN_MODULE { imp.name == "wait" } else { imp.module != "wasi_snapshot_preview1" && async_imports.contains(imp.name) };
                    if suspends {
                        g.suspending.insert(g.imported);
                    }
                    g.imported += 1;
                }
            }
            Payload::ElementSection(reader) => {
                for el in reader {
                    element_funcs(el.map_err(|e| e.to_string())?.items, &mut g.table)?;
                }
            }
            Payload::ExportSection(reader) => {
                for e in reader {
                    let e = e.map_err(|e| e.to_string())?;
                    if e.kind == ExternalKind::Func {
                        g.exports.insert(e.name.to_string(), e.index);
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                let (callees, indirect) = body_calls(body)?;
                g.calls.push(callees);
                g.indirect.push(indirect);
            }
            _ => {}
        }
    }
    Ok(g)
}

impl CallGraph {
    fn reaching(&self) -> BTreeSet<u32> {
        let mut reach = self.suspending.clone();
        loop {
            let before = reach.len();
            for (i, callees) in self.calls.iter().enumerate() {
                let f = self.imported + i as u32;
                let via_table = self.indirect[i] && self.table.iter().any(|t| reach.contains(t));
                if !reach.contains(&f) && (via_table || callees.iter().any(|c| reach.contains(c))) {
                    reach.insert(f);
                }
            }
            if reach.len() == before {
                return reach;
            }
        }
    }
}

pub(super) fn analyse(bytes: &[u8], async_imports: &[String], wrapped: &BTreeSet<String>) -> Result<Suspension, String> {
    if async_imports.is_empty() {
        return Ok(Suspension::default());
    }
    let imports: BTreeSet<String> = async_imports.iter().cloned().collect();
    let graph = call_graph(bytes, &imports)?;
    let reach = graph.reaching();
    let exports = graph.exports.iter().filter(|(n, f)| wrapped.contains(*n) && reach.contains(f)).map(|(n, _)| n.clone()).collect();
    Ok(Suspension { imports, exports })
}

pub(super) fn init_check(s: &Suspension) -> String {
    if !s.active() {
        return String::new();
    }
    let names: Vec<String> = s.imports.iter().map(|n| format!("\"{n}\"")).collect();
    format!("  jspiOrRefuse([{}]);\n", names.join(", "))
}

pub(super) fn init_promised(s: &Suspension) -> String {
    if !s.active() {
        return String::new();
    }
    let rows: Vec<String> = s.exports.iter().map(|n| format!("{n}: WebAssembly.promising(instance.exports.{n})")).collect();
    format!("  promised = {{ {} }};\n", rows.join(", "))
}

pub(super) const JS_ASYNC_RUNTIME: &str = include_str!("js_host_async.js");

pub(super) const RUN_ASYNC_JS: &str = "\n/** Run `main` (the module's `_start`), which awaits async imports; a non-zero exit rejects with AlmideExit. */\nexport function run() {\n  return serial(async () => {\n    ready();\n    try {\n      await promised._start();\n    } catch (e) {\n      if (e instanceof AlmideExit && e.code === 0) return;\n      throw e;\n    } finally {\n      flush();\n    }\n  });\n}\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    Plain,
    Guarded,
    Async,
}

impl Suspension {
    pub(super) fn entry(&self, export: &str) -> Entry {
        if !self.active() {
            Entry::Plain
        } else if self.exports.contains(export) {
            Entry::Async
        } else {
            Entry::Guarded
        }
    }
}
