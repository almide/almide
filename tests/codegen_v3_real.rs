use almide::codegen::{self, template};
use almide::codegen::pass::Target;
use almide::codegen::walker::{self, RenderContext};
#[allow(unused_imports)]
use almide::ir::IrProgram;

const IR_JSON: &str = include_str!("fixtures/codegen_v3_ir.json");

#[test]
fn test_real_ir_rust_walker() {
    let program: IrProgram = serde_json::from_str(IR_JSON)
        .expect("failed to parse IR JSON");

    let templates = template::rust_templates();
    let ctx = RenderContext::new(&templates, &program.var_table);
    let output = walker::render_program(&ctx, &program);

    eprintln!("=== v3 Rust Walker Output ===\n{}", output);

    assert!(output.contains("fn find_price"), "should have find_price function");
    assert!(output.contains("fn total"), "should have total function");
    assert!(output.contains("fn greet"), "should have greet function");

    assert!(output.contains("AlmideList<"), "should use AlmideList for List (ADR-0037)");
    assert!(output.contains("i64"), "should use i64 for Int");
    assert!(output.contains("String"), "should use String type");

    assert!(output.contains("Option<") || output.contains("option"), "should have Option type");

    assert!(output.contains("Hello") || output.contains("greet"), "should have greet function");
}

#[test]
fn test_emit_end_to_end_rust() {
    let mut program: IrProgram = serde_json::from_str(IR_JSON)
        .expect("failed to parse IR JSON");

    let output = match codegen::codegen(&mut program, Target::Rust) {
        codegen::CodegenOutput::Source(s) => s,
        codegen::CodegenOutput::Binary(_) => unreachable!(),
    };
    eprintln!("=== codegen::codegen Rust ===\n{}", output);

    assert!(output.contains("pub fn find_price"), "should have pub fn");
    assert!(output.contains("pub fn find_price(products: &[Product]"), "find_price reads its list borrowed");
    assert!(output.contains("(products).iter().find(") && output.contains("}).cloned()"), "should have the find stage, cloning only what it returns");
    assert!(output.contains("format!"), "should have format!");
}

