type NativeInput = (almide::ir::IrProgram, check::Checker);

#[cfg(test)]
#[path = "compile_driver_native_tests.rs"]
mod native_frontend_tests;

pub(crate) struct PendingRust {
    ir: almide::ir::IrProgram,
    opts: codegen::CodegenOptions,
    pub(crate) source: String,
    pub(crate) native_input: Option<NativeInput>,
    pub(crate) native_text: String,
    pub(crate) fs_scope: Option<Vec<String>>,
    pub(crate) package: std::collections::HashSet<String>,
}

impl PendingRust {
    pub(crate) fn generate_tests(mut self, metered: Option<almide::ir::IrProgram>) -> Result<String, String> {
        if let Some(pass) = almide_base::env::var("ALMIDE_IR_FAULT") {
            panic!("ALMIDE_IR_FAULT={pass}: the native test render runs no standard-codegen pass to fault");
        }
        let input = self.native_input.take().ok_or_else(|| "native tests require checked IR".to_string())?;
        let host = self.host_source();
        let why = match render_native_tests(&self.source, std::mem::take(&mut self.native_text), host, input, self.fs_scope.clone())? {
            TestRender::Rendered(rust) => return Ok(rust),
            TestRender::Walled(why) => why,
        };
        note_test_wall(&self.source, &why);
        let (source, opts) = (std::mem::take(&mut self.source), self.opts.clone());
        let rust = self.generate();
        Ok(match metered {
            Some(ir) => cli::link_metered_regions(&source, rust, &why, ir, &opts),
            None => rust,
        })
    }

    pub(crate) fn host_source(&self) -> HostSource {
        host_source(&self.ir, &self.opts, &self.native_text)
    }

    pub(crate) fn ir(&self) -> &almide::ir::IrProgram {
        &self.ir
    }

    pub(crate) fn generate(mut self) -> String {
        let t = cli::PhaseTimer::start();
        let code = match codegen::codegen_with(&mut self.ir, codegen::pass::Target::Rust, &self.opts) {
            codegen::CodegenOutput::Source(s) => s,
            codegen::CodegenOutput::Binary(_) => unreachable!(),
        };
        t.lap("codegen");
        code
    }
}

pub(crate) type HostSource = Box<dyn FnOnce() -> String>;

pub(crate) fn host_source(ir: &almide::ir::IrProgram, opts: &codegen::CodegenOptions, native_text: &str) -> HostSource {
    if !native_text.contains("almide_rt_") {
        return Box::new(String::new);
    }
    let (mut ir, opts) = (ir.clone(), opts.clone());
    Box::new(move || match codegen::codegen_with(&mut ir, codegen::pass::Target::Rust, &opts) {
        codegen::CodegenOutput::Source(s) => s,
        codegen::CodegenOutput::Binary(_) => String::new(),
    })
}

pub(crate) enum TestRender {
    Rendered(String),
    Walled(String),
}

pub(crate) fn note_test_wall(source: &str, why: &str) {
    cli::record_native_wall("test", source, why);
    if almide_base::env::flag("ALMIDE_VERBOSE") || almide_base::env::flag("ALMIDE_VERIFIED_DEBUG") {
        crate::err(&format!("note: verified native render walled — building via the standard codegen\n  reason: {why}"));
    }
}

pub(crate) fn render_native_tests(source: &str, native_text: String, host: HostSource, (ir, checker): NativeInput, fs_scope: Option<Vec<String>>) -> Result<TestRender, String> {
    let _callbacks = almide_mir::native_callbacks::Scope::enter(native_text).with_host_source(host);
    let (rust, certs) = match almide_mir::pipeline::try_render_rust_checked_tests_certified(source, ir, checker, fs_scope) {
        Ok(rendered) => rendered,
        Err(error) => return Ok(TestRender::Walled(error.to_string())),
    };
    almide::certificate_gate_native::judge_native(
        &format!("almide {}", env!("ALMIDE_VERSION_LINE")), "native v1 test render", &rust, &certs,
    ).map_err(|e| format!(
        "error[certificate-rejected]: the native v1 test render's own certificate does not hold, which is a compiler bug — please report it\n  {e}"
    ))?;
    if almide_base::env::flag("ALMIDE_VERIFIED_DEBUG") {
        crate::err("native: v1 trust-spine render (test harness)");
    }
    Ok(TestRender::Rendered(rust))
}

pub(crate) fn try_compile_pending(file: &str, no_check: bool, codegen_opts: &codegen::CodegenOptions) -> Result<(PendingRust, Option<almide::ir::IrProgram>, Vec<String>), String> {
    let t = cli::PhaseTimer::start();
    let (mut ir_program, outside_guarantee, mut native_input, source, package) = compile_to_linked_ir_with_source(file, no_check, &t)?;
    if let Some(ir) = ir_program.as_mut() {
        cli::gpu::offer(file, ir, native_input.as_mut().map(|(ir, _)| ir));
    }
    let metered = ir_program.as_ref().filter(|ir| almide::ir::runtime_use::uses_metered_prims(ir)).cloned();
    let ir = ir_program.expect("IR required for codegen");
    let native_text = cli::native_rust_text(file);
    let fs_scope = cli::fs_scope_for(file);
    Ok((PendingRust { ir, opts: codegen_opts.clone(), source, native_input, native_text, fs_scope, package }, metered, outside_guarantee))
}

