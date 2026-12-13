use std::collections::HashMap;
use almide_ir::*;
use almide_ir::visit::{walk_expr, walk_stmt};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut};
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Postcondition, Target};

#[derive(Debug)]
pub struct ConcretizeTypesPass;

impl NanoPass for ConcretizeTypesPass {
    fn name(&self) -> &str { "ConcretizeTypes" }

    fn targets(&self) -> Option<Vec<Target>> {
        None
    }

    fn barrier(&self) -> bool { true }

    fn depends_on(&self) -> Vec<&'static str> {
        vec!["LambdaTypeResolve"]
    }

    fn postconditions(&self) -> Vec<Postcondition> {
        vec![Postcondition::Custom(audit_remaining_unresolved)]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        erase_wasm_type_aliases(&mut program, _target);

        let symbols = build_symbol_table(&program);

        let mut prog_vt = std::mem::take(&mut program.var_table);

        concretize_top_lets(&mut program, &mut prog_vt, &symbols);
        propagate_top_let_types_by_name(&program, &mut prog_vt);
        concretize_fn_bodies(&mut program, &mut prog_vt, &symbols);

        program.var_table = prog_vt;
        PassResult { program, changed: true }
    }
}

fn erase_wasm_type_aliases(program: &mut IrProgram, _target: Target) {
    let mut aliases: HashMap<String, Ty> = HashMap::new();
    for td in program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter())) {
        if let almide_ir::IrTypeDeclKind::Alias { target: alias_target } = &td.kind {
            aliases.insert(td.name.to_string(), alias_target.clone());
        }
    }
    }

fn concretize_top_let(tl: &mut IrTopLet, prog_vt: &mut VarTable, symbols: &SymbolTable) {
    concretize_expr(&mut tl.value, prog_vt, symbols, &Ty::Unknown);
    if !tl.value.ty.has_unresolved_deep() {
        if tl.ty.has_unresolved_deep() {
            tl.ty = tl.value.ty.clone();
        }
        if (tl.var.0 as usize) < prog_vt.len()
            && prog_vt.get(tl.var).ty.has_unresolved_deep()
        {
            prog_vt.entries[tl.var.0 as usize].ty = tl.value.ty.clone();
        }
    }
}

fn concretize_top_lets(program: &mut IrProgram, prog_vt: &mut VarTable, symbols: &SymbolTable) {
    for tl in &mut program.top_lets {
        concretize_top_let(tl, prog_vt, symbols);
    }
    for module in &mut program.modules {
        for tl in &mut module.top_lets {
            concretize_top_let(tl, prog_vt, symbols);
        }
    }
}

type TopLetKey = (Option<String>, String);

fn collect_top_let_types(program: &IrProgram, prog_vt: &VarTable) -> std::collections::HashMap<TopLetKey, Ty> {
    let mut top_let_types = std::collections::HashMap::new();
    let lets = program.top_lets.iter().chain(program.modules.iter().flat_map(|m| m.top_lets.iter()));
    for tl in lets.filter(|tl| !tl.ty.has_unresolved_deep()) {
        let info = prog_vt.get(tl.var);
        top_let_types.insert((info.module_origin.clone(), info.name.to_string()), tl.ty.clone());
    }
    top_let_types
}

fn top_let_type_for<'a>(types: &'a std::collections::HashMap<TopLetKey, Ty>, origin: &Option<String>, name: &str) -> Option<&'a Ty> {
    if let Some(ty) = types.get(&(origin.clone(), name.to_string())) {
        return Some(ty);
    }
    let mut same_name = types.iter().filter(|((_, n), _)| n == name).map(|(_, ty)| ty);
    match (same_name.next(), same_name.next()) {
        (Some(ty), None) => Some(ty),
        _ => None,
    }
}

fn propagate_top_let_types_by_name(program: &IrProgram, prog_vt: &mut VarTable) {
    let top_let_types = collect_top_let_types(program, prog_vt);
    if top_let_types.is_empty() {
        return;
    }
    for entry in prog_vt.entries.iter_mut().filter(|e| e.ty.has_unresolved_deep()) {
        if let Some(ty) = top_let_type_for(&top_let_types, &entry.module_origin, entry.name.as_str()) {
            entry.ty = ty.clone();
        }
    }
}

fn concretize_fn_bodies(program: &mut IrProgram, prog_vt: &mut VarTable, symbols: &SymbolTable) {
    for func in &mut program.functions {
        let ret = func.ret_ty.clone();
        concretize_expr(&mut func.body, prog_vt, symbols, &ret);
    }
    for module in &mut program.modules {
        for func in &mut module.functions {
            let ret = func.ret_ty.clone();
            concretize_expr(&mut func.body, prog_vt, symbols, &ret);
        }
    }
}

struct SymbolTable {
    sigs: std::collections::HashMap<(String, String), Ty>,
    record_fields: std::collections::HashMap<String, Vec<(almide_base::intern::Sym, Ty)>>,
}

impl SymbolTable {
    fn lookup_module(&self, module: &str, func: &str) -> Option<&Ty> {
        self.sigs.get(&(module.to_string(), func.to_string()))
    }
    fn lookup_named(&self, func: &str) -> Option<&Ty> {
        self.sigs.get(&(String::new(), func.to_string()))
    }
    fn lookup_field(&self, record: &str, field: &str) -> Option<&Ty> {
        let fs = self.record_fields.get(record).or_else(|| {
            self.record_fields.values().find(|fields| {
                fields.iter().any(|(n, _)| n.as_str() == field)
            })
        })?;
        fs.iter().find(|(n, _)| n.as_str() == field).map(|(_, t)| t)
    }
}

include!("pass_concretize_types_signatures.rs");
include!("pass_concretize_types_walker.rs");
include!("pass_concretize_types_call_ret.rs");
include!("pass_concretize_types_unresolved.rs");
