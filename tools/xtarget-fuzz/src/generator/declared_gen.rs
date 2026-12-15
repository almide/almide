use super::Project;

/// The functions this module has probes for. A function declared on fewer
/// targets that is not here is reported as not inspectable, never passed.
pub const RECIPES: &[&str] = &["process.current_exe", "process.output_bytes", "process.spawn_detached", "fs.append_text_private"];

fn module_of(func: &str) -> Module {
    if func.starts_with("process.") {
        Module::Process
    } else if func.starts_with("fs.") {
        Module::Fs
    } else {
        panic!("{func} has no declared-targets probe (generator/declared_gen.rs RECIPES)")
    }
}

enum Module {
    Process,
    Fs,
}

/// The complexity probe: `k` calls at size `n`. Without the call
/// (`with_call` false) the loop only counts.
pub fn call_program(func: &str, n: u64, k: u64, with_call: bool) -> String {
    match module_of(func) {
        Module::Process => super::declared_process::call_program(func, n, k, with_call),
        Module::Fs => super::declared_fs::call_program(func, n, k, with_call),
    }
}

/// Parity program `index` of the campaign seeded `seed`, centred on `func`.
/// Returns the source, whose `// @expect` lines are the stdout it must print.
pub fn parity_program(func: &str, seed: u64, index: u64) -> String {
    match module_of(func) {
        Module::Process => super::declared_process::parity_program(func, seed, index),
        Module::Fs => super::declared_fs::parity_program(func, seed, index),
    }
}

/// The diamond: `base` wraps the call, `left` and `right` import base and
/// wrap its `call`, `main` calls directly and through both paths.
pub fn diamond_project(func: &str) -> Project {
    match module_of(func) {
        Module::Process => super::declared_process::diamond_project(func),
        Module::Fs => super::declared_fs::diamond_project(func),
    }
}

/// What the diamond's main must print: each path's lines, in turn.
pub fn diamond_expected(func: &str) -> String {
    match module_of(func) {
        Module::Process => super::declared_process::diamond_expected(func),
        Module::Fs => super::declared_fs::diamond_expected(func),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_module_probe_is_listed() {
        let modules = [super::super::declared_process::RECIPES, &["fs.append_text_private"]];
        for func in modules.concat() {
            assert!(RECIPES.contains(&func), "{func} has probes but is not in RECIPES");
        }
    }

    #[test]
    fn the_diamond_prints_each_path_in_turn() {
        for func in RECIPES {
            let project = diamond_project(func);
            let main = &project.files.iter().find(|(p, _)| p.ends_with("main.almd")).expect("a main").1;
            let (d, l, r) = (main.find("println(\"d = "), main.find("println(\"l = "), main.find("println(\"r = "));
            assert!(d.is_some() && d < l && l < r, "{func}: {main}");
            assert_eq!(diamond_expected(func).lines().count() % 3, 0, "{func}");
        }
    }
}
