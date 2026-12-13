use std::collections::{HashMap, HashSet};

use almide_ir::{IrProgram, IrTypeDecl, IrTypeDeclKind};

enum TwinShape {
    Record(&'static [&'static str]),
}

struct RuntimeOwned {
    almd: &'static str,
    rust: &'static str,
    module: &'static str,
    twin: Option<TwinShape>,
}

const TABLE: &[RuntimeOwned] = &[
    RuntimeOwned { almd: "Value", rust: "AlmideValue", module: "value", twin: None },
    RuntimeOwned { almd: "HttpRequest", rust: "AlmideHttpRequest", module: "http", twin: None },
    RuntimeOwned { almd: "HttpResponse", rust: "AlmideHttpResponse", module: "http", twin: None },
    RuntimeOwned { almd: "HttpCall", rust: "AlmideHttpCall", module: "http", twin: None },
    RuntimeOwned { almd: "FileStat", rust: "AlmideFileStat", module: "fs", twin: Some(TwinShape::Record(&["size", "is_dir", "is_file", "modified", "device", "inode", "modified_ns", "changed_ns"])) },
    RuntimeOwned { almd: "ProcessStatus", rust: "AlmideProcessStatus", module: "process", twin: Some(TwinShape::Record(&["code", "stdout", "stderr"])) },
];

pub(crate) fn twin_spelling(td: &IrTypeDecl) -> Option<&'static str> {
    let entry = TABLE.iter().find(|e| e.almd == td.name.as_str())?;
    let is_twin = if let (Some(TwinShape::Record(fields)), IrTypeDeclKind::Record { fields: decl }) = (&entry.twin, &td.kind) {
        decl.len() == fields.len()
            && decl.iter().zip(fields.iter()).all(|(d, f)| d.name.as_str() == *f)
    } else {
        false
    };
    is_twin.then_some(entry.rust)
}

pub(crate) fn decl_rust_name(td: &IrTypeDecl) -> String {
    twin_spelling(td).unwrap_or(td.name.as_str()).to_string()
}

pub(crate) fn spellings_for(program: &IrProgram) -> HashMap<String, String> {
    let user_claimed: HashSet<&str> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .filter(|td| twin_spelling(td).is_none())
        .map(|td| td.name.as_str())
        .collect();
    TABLE.iter()
        .filter(|e| !user_claimed.contains(e.almd))
        .map(|e| (e.almd.to_string(), e.rust.to_string()))
        .collect()
}

pub(crate) fn modules_spelled_in(idents: &[&str]) -> Vec<&'static str> {
    TABLE.iter()
        .filter(|e| idents.iter().any(|id| id.starts_with(e.rust)))
        .map(|e| e.module)
        .collect()
}

pub(crate) fn has_runtime_repr(almd: &str) -> bool {
    TABLE.iter().any(|e| e.almd == almd)
}

#[cfg(test)]
mod tests {
    use super::TABLE;

    #[test]
    fn every_runtime_owned_type_has_a_repr() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/rs/src");
        for e in TABLE {
            let text = std::fs::read_to_string(src.join(format!("{}.rs", e.module))).expect("runtime module");
            assert!(text.contains(&format!("impl AlmideRepr for {} ", e.rust)) || text.contains(&format!("impl AlmideRepr for {}{{", e.rust)),
                "{} ({}.rs) has no `impl AlmideRepr for {}`", e.almd, e.module, e.rust);
        }
    }
}
