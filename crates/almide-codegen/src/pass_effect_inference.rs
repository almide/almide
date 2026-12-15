use almide_ir::*;
use super::pass::{NanoPass, PassResult, Target};

pub use almide_ir::effect::{Effect, FunctionEffects, EffectMap};

pub(crate) fn module_to_effect(module: &str, func: &str) -> Vec<Effect> {
    let func = almide_ir::mono_name::mono_instance_base(func).unwrap_or(func);
    if almide_ir::effect::stdlib_fn_judges_a_place(module, func) {
        return Vec::new();
    }
    almide_ir::effect::stdlib_call_effect(module, func)
}

pub(crate) fn runtime_name_to_effect(name: &str) -> Vec<Effect> {
    almide_ir::effect::runtime_symbol_effect(name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ForeignCode {
    None,
    Unbounded,
    OfPackage,
    Declared(Vec<Effect>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answered {
    ByTheCallTable,
    ByItsRecord,
    ByItsPackage,
}

pub(crate) fn foreign_code(func: &IrFunction, answered: Answered) -> ForeignCode {
    let spliced = answered != Answered::ByTheCallTable && has_inline_rust(func);
    if func.extern_attrs.is_empty() && !spliced {
        return ForeignCode::None;
    }
    match answered {
        Answered::ByTheCallTable => ForeignCode::Unbounded,
        Answered::ByItsRecord => ForeignCode::Declared(almide_ir::native_review::declared_effects(&func.attrs)),
        Answered::ByItsPackage => ForeignCode::OfPackage,
    }
}

pub(crate) fn has_inline_rust(func: &IrFunction) -> bool {
    func.attrs.iter().any(|a| a.name.as_str() == "inline_rust")
}

pub(crate) fn is_stdlib_module(module: &IrModule) -> bool {
    module.package.is_none() && module.versioned_name.is_none() && almide_lang::stdlib_info::is_any_stdlib(module.name.as_str())
}

#[derive(Debug)]
pub struct EffectInferencePass;

impl NanoPass for EffectInferencePass {
    fn name(&self) -> &str { "EffectInference" }
    fn targets(&self) -> Option<Vec<Target>> { None }

    fn run_before(&self) -> Vec<&'static str> { vec!["StdlibLowering", "ResultPropagation"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let effect_map = crate::effect_flow::infer(&program);
        if almide_base::env::flag("ALMIDE_DEBUG_EFFECTS") {
            debug_print_effects(&effect_map);
        }
        program.effect_map = effect_map;
        PassResult { program, changed: true }
    }
}

fn debug_print_effects(effect_map: &EffectMap) {
    let mut entries: Vec<_> = effect_map.functions.iter().collect();
    entries.sort_by_key(|(name, _)| (*name).clone());
    for (name, fe) in &entries {
        if !fe.transitive.is_empty() || !fe.indirect.is_empty() {
            eprintln!(
                "[EffectInference] {} → {} {}",
                name,
                fe.report(),
                if fe.is_effect { "(effect fn)" } else { "" }
            );
        }
    }
    let (pure, dependent, effects) = EffectMap::summary_counts(entries.iter().map(|(_, fe)| *fe));
    eprintln!(
        "[EffectInference] {} functions analyzed: {} pure, {} callback-dependent, {} with effects",
        entries.len(), pure, dependent, effects
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn module_to_effect_mapping() {
        assert_eq!(module_to_effect("fs", "read_text"), vec![Effect::FsRead]);
        assert_eq!(module_to_effect("fs", "write_text"), vec![Effect::FsWrite]);
        assert_eq!(module_to_effect("io", "read_line"), vec![Effect::IoStdin]);
        assert!(module_to_effect("path", "join").is_empty());
        assert_eq!(module_to_effect("http", "get"), vec![Effect::NetFetch]);
        assert!(module_to_effect("url", "parse").is_empty());
        assert_eq!(module_to_effect("env", "get"), vec![Effect::EnvRead]);
        assert_eq!(module_to_effect("process", "exec"), vec![Effect::Proc]);
        assert_eq!(module_to_effect("datetime", "now"), vec![Effect::Time]);
        assert_eq!(module_to_effect("random", "int"), vec![Effect::Rand]);
        assert_eq!(module_to_effect("fan", "map"), vec![Effect::Fan]);
        assert!(module_to_effect("list", "map").is_empty());
        assert!(module_to_effect("string", "len").is_empty());
        assert!(module_to_effect("math", "sqrt").is_empty());
    }

    #[test]
    fn runtime_name_to_effect_mapping() {
        assert_eq!(runtime_name_to_effect("almide_rt_fs_read_text"), vec![Effect::FsRead]);
        assert_eq!(runtime_name_to_effect("almide_http_get"), vec![Effect::NetFetch]);
        assert_eq!(runtime_name_to_effect("almide_rt_env_get"), vec![Effect::EnvRead]);
        assert_eq!(runtime_name_to_effect("almide_rt_process_exec"), vec![Effect::Proc]);
        assert_eq!(runtime_name_to_effect("almide_rt_datetime_now"), vec![Effect::Time]);
        assert_eq!(runtime_name_to_effect("almide_rt_random_float"), vec![Effect::Rand]);
        assert!(runtime_name_to_effect("almide_rt_list_map").is_empty());
        assert_eq!(runtime_name_to_effect("println"), Effect::ALL.to_vec());
    }

    fn extern_fn(name: &str, is_effect: bool) -> IrFunction {
        IrFunction {
            name: almide_base::intern::sym(name),
            params: vec![],
            ret_ty: almide_lang::types::Ty::Unit,
            body: IrExpr { kind: IrExprKind::Hole, ty: almide_lang::types::Ty::Unit, span: None, def_id: None },
            is_effect,
            is_test: false,
            generics: None,
            extern_attrs: vec![almide_lang::ast::ExternAttr {
                target: almide_base::intern::sym("rust"),
                module: almide_base::intern::sym("host"),
                function: almide_base::intern::sym(name),
                returns_promise: false,
            }],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Public,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: vec![], // fresh-fn: a test fixture extern with no params
            module_origin: None,
        }
    }

    #[test]
    fn an_extern_fn_is_its_packages_native_code() {
        for is_effect in [false, true] {
            let f = extern_fn("push_u32", is_effect);
            assert_eq!(foreign_code(&f, Answered::ByItsPackage), ForeignCode::OfPackage, "is_effect={is_effect}");
            assert_eq!(foreign_code(&f, Answered::ByTheCallTable), ForeignCode::Unbounded, "is_effect={is_effect}");
        }
    }

    #[test]
    fn an_inline_rust_fn_outside_the_stdlib_is_its_packages_native_code() {
        let mut f = extern_fn("splice", false);
        f.extern_attrs.clear();
        assert_eq!(foreign_code(&f, Answered::ByItsPackage), ForeignCode::None, "a plain fn declares nothing");
        f.attrs.push(almide_lang::ast::Attribute {
            name: almide_base::intern::sym("inline_rust"),
            args: vec![],
            span: None,
        });
        assert_eq!(foreign_code(&f, Answered::ByItsPackage), ForeignCode::OfPackage);
        assert_eq!(foreign_code(&f, Answered::ByTheCallTable), ForeignCode::None, "the stdlib's own templates are categorised by the call table");
    }

    #[test]
    fn a_reviewed_extern_fn_is_charged_what_it_declares() {
        let mut f = extern_fn("read_len", false);
        let category = |names: &[&str]| almide_lang::ast::Attribute {
            name: almide_base::intern::sym("category"),
            args: names
                .iter()
                .map(|n| almide_lang::ast::AttrArg { name: None, value: almide_lang::ast::AttrValue::String { value: n.to_string() } })
                .collect(),
            span: None,
        };
        assert_eq!(foreign_code(&f, Answered::ByItsRecord), ForeignCode::Declared(vec![]));
        f.attrs.push(category(&["FS.write", "FS.read"]));
        assert_eq!(foreign_code(&f, Answered::ByItsRecord), ForeignCode::Declared(vec![Effect::FsRead, Effect::FsWrite]));
        assert_eq!(foreign_code(&f, Answered::ByItsPackage), ForeignCode::OfPackage, "a declaration with no record is inert");
    }

    #[test]
    fn effect_display() {
        assert_eq!(format!("{}", Effect::FsRead), "FS.read");
        assert_eq!(format!("{}", Effect::Proc), "Proc");
    }

    #[test]
    fn format_effects_empty() {
        let effects = HashSet::new();
        assert_eq!(EffectMap::format_effects(&effects), "{}");
    }

    #[test]
    fn format_effects_sorted() {
        let mut effects = HashSet::new();
        effects.insert(Effect::NetFetch);
        effects.insert(Effect::FsRead);
        assert_eq!(EffectMap::format_effects(&effects), "{FS.read, Net.fetch}");
    }
}
