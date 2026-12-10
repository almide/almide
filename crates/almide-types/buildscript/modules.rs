//! Generate `src/generated/modules.rs`: what each stdlib module says about
//! itself (#5148).
//!
//! A module a program can import opens its source, `stdlib/<module>.almd`,
//! with one line:
//!
//! ```text
//! // @module(description = "process execution", effects = "all Proc")
//! ```
//!
//! The keys:
//!
//! - `description` the one-line text error hints show. Required.
//! - `effects`     what its functions do to the host. Required. `pure`, or
//!   `all A, B` (every function carries these categories unless it declares
//!   its own with `@category`), or `effect fns A, B` (only its `effect fn`s
//!   do). `effect fns` with no category leaves each one to its own
//!   `@category`.
//! - `registry`    `"bundled"` when the module is loaded from its source only
//!   (`ffi`, `unix`, ...); without it the module is also one of
//!   `STDLIB_MODULES`.
//! - `host_calls`  `"true"` on a `pure` module whose `@intrinsic`s are audited
//!   as host calls all the same (`ffi`, `zlib`).
//!
//! A module whose native runtime is written against crates.io crates names
//! each one on a line of its own, the value as Cargo writes it:
//!
//! ```text
//! // @crate flate2 = "1"
//! ```
//!
//! Both are comments to the compiler, so a declaration adds nothing to the
//! embedded source. A source with no `@module` line is a part of a module
//! (`stdlib/float_parse.almd`), not a module. A line that does not read, a
//! missing key and an unknown one fail the build.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Module {
    name: String,
    description: String,
    effects: String,
    bundled_only: bool,
    host_calls: bool,
    crates: Vec<(String, String)>,
}

pub fn generate(files: &[PathBuf], out: &Path) {
    let modules: Vec<Module> = files
        .iter()
        .filter_map(|path| {
            let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            let name = path.file_stem().expect("almd file has a stem").to_string_lossy().to_string();
            read(&name, &src).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        })
        .collect();
    super::in_checkout::write_if_changed(out, &render(&modules));
}

/// The declaration of one source, `None` when it has no `@module` line.
fn read(name: &str, src: &str) -> Result<Option<Module>, String> {
    let mut module: Option<Module> = None;
    let mut crates: Vec<(String, String)> = Vec::new();
    for line in src.lines().filter_map(|l| l.strip_prefix("// @")) {
        if let Some(rest) = line.strip_prefix("module(") {
            let args = rest.strip_suffix(')').ok_or("`@module(...)` does not end its line")?;
            if module.replace(module_of(name, args)?).is_some() {
                return Err("two `@module` lines".into());
            }
        } else if let Some(rest) = line.strip_prefix("crate ") {
            let (krate, spec) = rest.split_once(" = ").ok_or_else(|| format!("`@crate {rest}` is not `name = spec`"))?;
            crates.push((krate.trim().to_string(), spec.trim().to_string()));
        }
    }
    match module {
        Some(m) => Ok(Some(Module { crates, ..m })),
        None if crates.is_empty() => Ok(None),
        None => Err("a `@crate` line in a source with no `@module` line".into()),
    }
}

fn module_of(name: &str, args: &str) -> Result<Module, String> {
    let mut m = Module { name: name.to_string(), ..Module::default() };
    let mut rest = args.trim();
    while !rest.is_empty() {
        let (key, after) = rest.split_once(" = \"").ok_or_else(|| format!("`@module`: `{rest}` is not `key = \"value\"`"))?;
        let (value, after) = after.split_once('"').ok_or_else(|| format!("`@module`: `{key}` has no closing quote"))?;
        set(&mut m, key.trim(), value)?;
        rest = after.trim_start_matches(',').trim_start();
    }
    if m.description.is_empty() || m.effects.is_empty() {
        return Err("`@module` needs `description` and `effects`".into());
    }
    let word = m.effects.trim_start_matches("effect ").split(' ').next().unwrap_or("");
    if !matches!(word, "pure" | "all" | "fns") {
        return Err(format!("`@module`: effects = \"{}\" is not `pure`, `all ...` or `effect fns ...`", m.effects));
    }
    Ok(m)
}

fn set(m: &mut Module, key: &str, value: &str) -> Result<(), String> {
    let truth = || match value {
        "true" => Ok(true),
        other => Err(format!("`@module`: {key} = \"{other}\" (write \"true\", or leave the key out)")),
    };
    match key {
        "description" => m.description = value.to_string(),
        "effects" => m.effects = value.to_string(),
        "host_calls" => m.host_calls = truth()?,
        "registry" if value == "bundled" => m.bundled_only = true,
        "registry" => return Err(format!("`@module`: registry = \"{value}\" (write \"bundled\", or leave the key out)")),
        other => return Err(format!("`@module` has no key `{other}`")),
    }
    Ok(())
}

fn render(modules: &[Module]) -> String {
    let mut out = String::from("// @generated by crates/almide-types/build.rs — do not edit.\n");
    let mut list = |doc: &str, name: &str, keep: &dyn Fn(&Module) -> bool| {
        let names: Vec<String> = modules.iter().filter(|m| keep(m)).map(|m| format!("{:?}", m.name)).collect();
        writeln!(out, "\n{doc}\npub const {name}: &[&str] = &[{}];", names.join(", ")).expect("write to String");
    };
    list("/// Every stdlib module but the ones loaded from their source only.", "STDLIB_MODULES", &|m| !m.bundled_only);
    list("/// Every stdlib module, each written in Almide and embedded in the compiler binary.", "BUNDLED_MODULES", &|_| true);
    list(
        "/// The modules whose `@intrinsic`s are audited as host calls: the ones with effects, and the pure ones that declare `host_calls`.",
        "HOST_CALL_MODULES",
        &|m| m.effects != "pure" || m.host_calls,
    );
    list("/// The other modules: no function of one reaches the host.", "PURE_MODULES", &|m| m.effects == "pure" && !m.host_calls);
    table(&mut out, modules, "/// Module, its one-line description.", "MODULE_DESCRIPTIONS", &|m| &m.description);
    table(
        &mut out,
        modules,
        "/// Module, its `effects` declaration (`almide_ir::effect` reads it into categories).",
        "MODULE_EFFECTS",
        &|m| &m.effects,
    );
    out.push_str("\n/// Runtime module, the crates.io crates it is written against as (name, Cargo spec).\npub const MODULE_CRATES: &[(&str, &[(&str, &str)])] = &[\n");
    for m in modules.iter().filter(|m| !m.crates.is_empty()) {
        writeln!(out, "    ({:?}, &[", m.name).expect("write to String");
        for (krate, spec) in &m.crates {
            // A version alone is its text; a table is the table.
            let spec = spec.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(spec);
            writeln!(out, "        ({krate:?}, {spec:?}),").expect("write to String");
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    source_fn(&mut out, modules);
    out
}

fn table(out: &mut String, modules: &[Module], doc: &str, name: &str, value: &dyn Fn(&Module) -> &String) {
    writeln!(out, "\n{doc}\npub const {name}: &[(&str, &str)] = &[").expect("write to String");
    for m in modules {
        writeln!(out, "    ({:?}, {:?}),", m.name, value(m)).expect("write to String");
    }
    out.push_str("];\n");
}

fn source_fn(out: &mut String, modules: &[Module]) {
    out.push_str("\n/// The embedded source of a stdlib module, `None` for a name that is not one.\npub fn bundled_source(name: &str) -> Option<&'static str> {\n    match name {\n");
    for m in modules {
        writeln!(out, "        {:?} => Some(crate::embedded::SRC_{}),", m.name, m.name.to_uppercase()).expect("write to String");
    }
    out.push_str("        _ => None,\n    }\n}\n");
}
