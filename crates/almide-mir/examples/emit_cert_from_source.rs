use almide_frontend::canonicalize;
use almide_frontend::check::Checker;
use almide_frontend::ir_link;
use almide_frontend::lower::lower_program;
use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;
use almide_mir::certificate::{
    apply_manifest_caps, call_modes_witness, cap_witness_string, name_witness_string,
    ownership_certificate, render_served_callee, transitive_cap_witness_string,
};
use almide_optimize::{mono, optimize};
use std::collections::BTreeMap;

fn die(msg: String) -> ! {
    eprintln!("{msg}");
    std::process::exit(2);
}

fn read_manifest_allow(path: &str) -> Vec<String> {
    almide::project::parse_toml(std::path::Path::new(path))
        .unwrap_or_else(|e| die(format!("cannot read manifest {path}: {e}")))
        .permissions
}

fn source_to_ir(source: &str) -> almide_ir::IrProgram {
    let tokens = Lexer::tokenize(source);
    let mut parser = Parser::new(tokens);
    let mut prog = match parser.parse() {
        Ok(p) => p,
        Err(e) => die(format!("parse error: {e:?}")),
    };
    if !parser.errors.is_empty() {
        die(format!("parse errors: {:?}", parser.errors));
    }
    let canon = canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = Checker::from_env(canon.env);
    let diags = checker.infer_program(&mut prog);
    let errors: Vec<_> = diags
        .iter()
        .filter(|d| d.level == almide_frontend::diagnostic::Level::Error)
        .map(|d| d.message.clone())
        .collect();
    if !errors.is_empty() {
        die(format!("type errors: {errors:?}"));
    }
    let mut ir = lower_program(&prog, &checker.env, &checker.type_map);
    optimize::optimize_program(&mut ir);
    mono::monomorphize(&mut ir);
    ir_link::ir_link(&mut ir);
    ir
}

fn collect_top_level_globals(
    ir: &almide_ir::IrProgram,
) -> (
    std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty>,
    std::collections::HashMap<almide_ir::VarId, almide_ir::IrExpr>,
) {
    let mut globals: std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty> =
        std::collections::HashMap::new();
    let mut global_inits: std::collections::HashMap<almide_ir::VarId, almide_ir::IrExpr> =
        std::collections::HashMap::new();
    for tl in &ir.top_lets {
        globals.insert(tl.var, tl.ty.clone());
        global_inits.insert(tl.var, tl.value.clone());
    }
    for m in &ir.modules {
        for tl in &m.top_lets {
            globals.insert(tl.var, tl.ty.clone());
            global_inits.insert(tl.var, tl.value.clone());
        }
    }
    (globals, global_inits)
}

fn dump_mir_ops(
    ir: &almide_ir::IrProgram,
    func_name: &str,
    globals: &std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty>,
    global_inits: &std::collections::HashMap<almide_ir::VarId, almide_ir::IrExpr>,
) {
    let mut record_layouts = almide_mir::lower::build_record_layouts(&ir.type_decls);
    let mut variant_layouts = almide_mir::lower::build_variant_layouts(&ir.type_decls);
    for m in &ir.modules {
        record_layouts.extend(almide_mir::lower::build_record_layouts(&m.type_decls));
        variant_layouts.extend(almide_mir::lower::build_variant_layouts(&m.type_decls));
    }
    for f in &ir.functions {
        if !f.name.as_str().contains(func_name) {
            continue;
        }
        match almide_mir::lower::lower_function_all_with_globals(
            f,
            globals,
            global_inits,
            &record_layouts,
            &variant_layouts,
        ) {
            Ok(mirs) => {
                for mir in &mirs {
                    eprintln!("=== {} ===", mir.name);
                    eprintln!("ownership cert: {}", ownership_certificate(mir));
                    for (i, op) in mir.ops.iter().enumerate() {
                        eprintln!("  [{i}] {op:?}");
                    }
                }
            }
            Err(e) => eprintln!("=== {} WALL: {e:?} ===", f.name.as_str()),
        }
    }
}

fn lower_program_functions(
    ir: &almide_ir::IrProgram,
    globals: &std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty>,
) -> BTreeMap<String, almide_mir::MirFunction> {
    let mut program: BTreeMap<String, almide_mir::MirFunction> = BTreeMap::new();
    for f in &ir.functions {
        if let Ok(m) = almide_mir::lower::lower_function(f, globals) {
            program.insert(f.name.as_str().to_string(), m);
        }
    }
    program
}

fn lower_program_with_lifted_lambdas(
    ir: &almide_ir::IrProgram,
    globals: &std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty>,
    global_inits: &std::collections::HashMap<almide_ir::VarId, almide_ir::IrExpr>,
) -> BTreeMap<String, almide_mir::MirFunction> {
    let record_layouts = almide_mir::lower::build_record_layouts(&ir.type_decls);
    let variant_layouts = almide_mir::lower::build_variant_layouts(&ir.type_decls);
    let mut program: BTreeMap<String, almide_mir::MirFunction> = BTreeMap::new();
    for f in &ir.functions {
        if let Ok(mirs) = almide_mir::lower::lower_function_all_with_globals(
            f,
            globals,
            global_inits,
            &record_layouts,
            &variant_layouts,
        ) {
            for m in mirs {
                program.insert(m.name.clone(), m);
            }
        }
    }
    program
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| {
        die("usage: emit_cert_from_source <file.almd> [function] [ownership|names|caps] [manifest.toml]".into())
    });
    let func_name = args.next().unwrap_or_else(|| "main".to_string());
    let property = args.next().unwrap_or_else(|| "ownership".to_string());
    let manifest_allow: Option<Vec<String>> = args.next().map(|p| read_manifest_allow(&p));

    let source =
        std::fs::read_to_string(&path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")));
    let ir = source_to_ir(&source);

    let (globals, global_inits) = collect_top_level_globals(&ir);

    let func = ir
        .functions
        .iter()
        .find(|f| f.name.as_str() == func_name)
        .or_else(|| ir.functions.first())
        .unwrap_or_else(|| die(format!("no function `{func_name}` in {path}")));

    if property == "ir" {
        eprintln!("{:#?}", func.body);
        return;
    }

    if property == "mir" {
        dump_mir_ops(&ir, func_name.as_str(), &globals, &global_inits);
        return;
    }

    let mut mir = almide_mir::lower::lower_function(func, &globals)
        .unwrap_or_else(|e| die(format!("lowering `{func_name}` is out of subset: {e:?}")));
    if let Some(allow) = &manifest_allow {
        apply_manifest_caps(&mut mir, allow);
    }

    match property.as_str() {
        "ownership" => print!("{}", ownership_certificate(&mir)),
        "names" => print!("{}", name_witness_string(&mir)),
        "caps" => print!("{}", cap_witness_string(&mir)),
        "tcaps" => {
            let program = lower_program_functions(&ir, &globals);
            print!("{}", transitive_cap_witness_string(&mir, &program));
        }
        "modes" => {
            let program = lower_program_with_lifted_lambdas(&ir, &globals, &global_inits);
            print!(
                "{}",
                call_modes_witness(&program, &render_served_callee)
            );
        }
        other => die(format!(
            "unknown property: {other} (try: ownership | names | caps | tcaps | modes)"
        )),
    }
}
