use std::collections::HashMap;
use almide_ir::*;
use almide_ir::top_let_storage::{build_global_tables, dependency_init_order, top_let_inputs, GlobalInfo};
use crate::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct TopLetStoragePass;

impl NanoPass for TopLetStoragePass {
    fn name(&self) -> &str { "TopLetStorage" }

    fn targets(&self) -> Option<Vec<Target>> { None }

    fn depends_on(&self) -> Vec<&'static str> { vec!["IrLinkFlatten", "SharedCellBorrow", "RangeCountingVars"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut inputs: Vec<(bool, TopLetKind, VarId, bool)> = Vec::new();
        for tl in &program.top_lets {
            inputs.push(top_let_inputs(tl));
        }
        for m in &program.modules {
            for tl in &m.top_lets {
                inputs.push(top_let_inputs(tl));
            }
        }

        let (globals, alias, offenders) = build_global_tables(&inputs, &program.var_table);

        let init_order: Vec<VarId> = dependency_init_order(&program, &alias);

        if !offenders.is_empty() {
            let mut msg = String::new();
            msg.push_str("error: [COMPILER BUG] unresolvable module-global reference(s)\n");
            msg.push_str(&format!(
                "  {} VarId(s) carry a module_origin but match no top-let declaration —\n",
                offenders.len()
            ));
            msg.push_str("  the walker/emitter would improvise storage for them (the #486/#500\n");
            msg.push_str("  silent-miscompile class), so the build is refused instead.\n");
            const MAX_LISTED: usize = 10;
            for o in offenders.iter().take(MAX_LISTED) {
                msg.push_str(&format!("    - {}\n", o));
            }
            if offenders.len() > MAX_LISTED {
                msg.push_str(&format!("    … and {} more\n", offenders.len() - MAX_LISTED));
            }
            msg.push_str("  Please report this at https://github.com/almide/almide/issues\n");
            eprint!("{}", msg);
            std::process::exit(1);
        }

        let globals: HashMap<VarId, GlobalInfo> = globals;
        program.codegen_annotations.globals = globals;
        program.codegen_annotations.global_alias = alias;
        program.codegen_annotations.global_init_order = init_order;
        PassResult { program, changed: false }
    }
}
