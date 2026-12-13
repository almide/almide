use super::LowerCtx;
use crate::types::{Ty, TypeEnv};
use almide_base::intern::{sym, Sym};
use almide_ir::declared_repr::{DeclaredReprTable, ReprFacts, ReprSynth};
use almide_ir::*;
use std::collections::{HashMap, HashSet};

struct LowerFacts<'a> {
    env: &'a TypeEnv,
    explicit: &'a HashSet<Sym>,
    def_map: &'a HashMap<Sym, DefId>,
}

impl ReprFacts for LowerFacts<'_> {
    fn repr_target(&self, ty: &Ty) -> Option<CallTarget> {
        let key = explicit_convention_fn(self.env, self.explicit, ty, "repr")?;
        Some(convention_call_target(key))
    }

    fn unfold_named(&self, ty: &Ty) -> Option<Ty> {
        crate::secret_type::unfold_named(self.env, ty)
    }

    fn def_id(&self, key: &str) -> Option<DefId> {
        self.def_map.get(&sym(key)).copied()
    }
}

pub(super) fn explicit_convention_fn(env: &TypeEnv, explicit: &HashSet<Sym>, ty: &Ty, convention: &str) -> Option<Sym> {
    if let Ty::Named(type_name, _) = ty {
        let fn_name = sym(&format!("{}.{}", type_name, convention));
        if explicit.contains(&fn_name) {
            return Some(fn_name);
        }
        if crate::canonicalize::registration::declared_convention_key(env, type_name.as_str(), convention).is_some() {
            return crate::canonicalize::registration::convention_emit_key(env, type_name.as_str(), convention);
        }
    }
    None
}

fn convention_call_target(key: Sym) -> CallTarget {
    let k = key.as_str();
    let mut segs = k.splitn(2, '.');
    if let (Some(m), Some(rest)) = (segs.next(), segs.next())
        && almide_lang::stdlib_info::is_bundled_module(m)
        && rest.contains('.')
    {
        return CallTarget::Module { module: sym(m), func: sym(rest), def_id: None };
    }
    CallTarget::Named { name: key }
}

impl LowerCtx<'_> {
    pub(super) fn render_declared(&mut self, expr: IrExpr) -> IrExpr {
        let facts = LowerFacts { env: self.env, explicit: &self.explicit_convention_fns, def_map: &self.def_map };
        let scope = self.current_module.map(|m| format!("{}_", m.as_str().replace('.', "_"))).unwrap_or_default();
        let mut synth = ReprSynth {
            facts: &facts,
            var_table: &mut self.var_table,
            out: &mut self.synthesized_fns,
            pending: &mut self.declared_repr_pending,
            scope,
        };
        synth.render_declared(expr)
    }

    pub(super) fn declared_repr_table(&self) -> DeclaredReprTable {
        let facts = LowerFacts { env: self.env, explicit: &self.explicit_convention_fns, def_map: &self.def_map };
        let mut table = DeclaredReprTable::default();
        for (name, shape) in &self.env.types {
            if name.as_str().starts_with("<type-params:") {
                continue;
            }
            let named = Ty::Named(*name, Default::default());
            if let Some(t) = facts.repr_target(&named) {
                table.targets.insert(*name, t);
            }
            let params = match self.env.types.get(&crate::canonicalize::resolve::type_params_key(name.as_str())) {
                Some(Ty::Tuple(ps)) => ps.iter().filter_map(|p| match p { Ty::TypeVar(g) => Some(*g), _ => None }).collect(),
                _ => Vec::new(),
            };
            table.shapes.insert(*name, (params, shape.clone()));
        }
        table
    }
}
