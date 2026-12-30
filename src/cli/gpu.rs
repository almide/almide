use std::sync::atomic::{AtomicBool, Ordering};

use almide::ir::IrProgram;
use almide_gpu_kernel::kernel::{ENTRY_POINT, WORKGROUP_SIZE};
use almide_gpu_kernel::offload::{offload, Site, RUNNER_MODULE};

static ASKED: AtomicBool = AtomicBool::new(false);
static LINKED: AtomicBool = AtomicBool::new(false);

const DEVICE: &str = include_str!("gpu_runner/device.rs.txt");
const PROGRAM: &str = include_str!("gpu_runner/program.rs.txt");
const RUN_MANIFEST: &str = include_str!("gpu_runner/Cargo.toml.txt");
const TRACE_OFF: &str = "const TRACE: bool = false;";
const KERNEL_IMPORT: &str = "use crate::kernel::{ENTRY_POINT, WORKGROUP_SIZE};\n";

/// `--gpu` (#1331) on `run`, `build` or `check`.
pub fn ask(on: bool, target: Option<&str>) {
    if on && target.is_some_and(|t| t.starts_with("wasm") || t == "wasi") {
        crate::err(&format!("warning: --gpu has no effect on --target {}: every fan.map runs on the CPU, with the same result", target.unwrap_or_default()));
        return;
    }
    ASKED.store(on, Ordering::Relaxed);
}

pub fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

/// Offer the program's `fan.map` sites to the device, and say which stay on
/// the CPU. `checked` is the IR the certified renderer starts from.
pub fn offer(file: &str, ir: &mut IrProgram, checked: Option<&mut IrProgram>) {
    if !asked() {
        return;
    }
    let linked = offload(ir);
    let sites = checked.map_or_else(|| linked.clone(), offload);
    LINKED.store(linked.iter().chain(&sites).any(|s| s.refusal.is_none()), Ordering::Relaxed);
    for s in &sites {
        report(file, s);
    }
}

/// `check --gpu`: what [`offer`] would say, with nothing built.
pub fn survey(file: &str, ir: Option<&IrProgram>) {
    if let (true, Some(ir)) = (asked(), ir) {
        offer(file, &mut ir.clone(), None);
    }
}

fn report(file: &str, s: &Site) {
    let Some(why) = &s.refusal else { return };
    let at = s.span.map_or_else(|| file.to_string(), |p| format!("{file}:{}:{}", p.line, p.col));
    crate::err(&format!("warning: this fan.map runs on the CPU, not the GPU: {why}\n  --> {at}\n  in {}()\n  note: the result is the same either way", s.function));
}

pub(super) fn runner() -> Option<(String, Vec<crate::project::NativeDep>)> {
    LINKED.load(Ordering::Relaxed).then(|| (runner_source(), runner_crates()))
}

fn runner_source() -> String {
    let device = DEVICE.replace(KERNEL_IMPORT, &format!("const ENTRY_POINT: &str = {ENTRY_POINT:?};\nconst WORKGROUP_SIZE: u32 = {WORKGROUP_SIZE};\n"));
    let program = PROGRAM
        .replace("use crate::device::", "use device::")
        .replace(TRACE_OFF, &format!("const TRACE: bool = {};", almide_base::env::flag("ALMIDE_DBG_FAN")));
    format!("mod device {{\n{device}}}\n{program}")
}

fn runner_crates() -> Vec<crate::project::NativeDep> {
    let spec = |name: &str| {
        let line = RUN_MANIFEST.lines().find_map(|l| l.strip_prefix(name)?.trim_start().strip_prefix('=')).unwrap_or_default();
        crate::project::NativeDep { name: name.into(), spec: line.trim().trim_matches('"').into(), target: None }
    };
    vec![spec("wgpu"), spec("pollster")]
}

pub(super) const MODULE: &str = RUNNER_MODULE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runner_stands_alone_and_pins_its_crates() {
        let source = runner_source();
        assert!(!source.contains("crate::"), "the generated crate has no such path:\n{source}");
        assert!(source.contains("pub fn int_map(") && PROGRAM.contains(TRACE_OFF), "{source}");
        let crates = runner_crates();
        assert!(crates.iter().all(|c| !c.spec.is_empty()), "{crates:?}");
        assert!(crates[0].spec.starts_with("{ version"), "{crates:?}");
    }
}
