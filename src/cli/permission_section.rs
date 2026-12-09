//! The permissions a build checked, stated in the wasm artifact it writes
//! (ADR-0042, the stated half of ADR-0041 Open 17).
//!
//! When the `[permissions]` gate passes for a program, the gate records the
//! tables it judged. Packaging then appends them to the module or component
//! as one custom section, `almide.permissions`, whose payload is UTF-8 JSON
//! (format 1, below). Nothing else writes the section: a build whose gate did
//! not run (no manifest) or did not pass (no artifact at all) carries none.
//!
//! Format 1:
//!
//! ```json
//! {
//!   "format": 1,
//!   "almide": "0.71.0",
//!   "manifest": "sha256:<hex of the almide.toml bytes the gate read>",
//!   "program": {
//!     "allow": ["FS.read", "IO.stdout"],
//!     "fs": { "read": ["./data"], "write": [] },
//!     "net": ["api.example.com:443"],
//!     "env": ["HOME"],
//!     "proc": [], "kv": [], "native": []
//!   },
//!   "packages": [ { "package": "fetcher", "allow": […], "fs": …, … } ],
//!   "except": { "fs": [], "net": [], "env": [] }
//! }
//! ```
//!
//! `allow` holds leaf names only, sorted. A place list is as the manifest
//! writes it, except that a network place is `host` or `host:port` in lower
//! case (a url is read as the gate reads it). `"*"` is every place. A list
//! the manifest does not write is `[]`.

use std::cell::RefCell;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::project::{Exceptions, Places, Project};

pub(crate) const SECTION: &str = "almide.permissions";
pub(crate) const FORMAT: u64 = 1;

thread_local! {
    /// The entry whose program last passed the gate on this thread, and the
    /// payload stating what it was judged against.
    static CHECKED: RefCell<Option<(PathBuf, Vec<u8>)>> = const { RefCell::new(None) };
}

fn key(entry: &str) -> PathBuf {
    std::fs::canonicalize(entry).unwrap_or_else(|_| PathBuf::from(entry))
}

/// Forget any earlier record: called before the gate judges, so a gate that
/// refuses, or a program with no manifest, leaves nothing to state.
pub(crate) fn forget() {
    CHECKED.with(|c| *c.borrow_mut() = None);
}

/// The gate passed `entry` against `proj`'s program tables.
pub(crate) fn record_checked(entry: &str, proj: &Project) {
    let payload = match crate::project::manifest_for_entry(entry).map(|m| std::fs::read(&m)) {
        Some(Ok(manifest)) => payload(proj, &manifest),
        _ => return,
    };
    CHECKED.with(|c| *c.borrow_mut() = Some((key(entry), payload)));
}

/// `bytes`, with the section appended when the gate passed `entry` on this
/// thread; unchanged otherwise.
pub(crate) fn sealed(entry: &str, mut bytes: Vec<u8>) -> Vec<u8> {
    let recorded = CHECKED.with(|c| c.borrow().as_ref().filter(|(at, _)| *at == key(entry)).map(|(_, p)| p.clone()));
    if let Some(payload) = recorded {
        bytes.extend(custom_section(SECTION, &payload));
    }
    bytes
}

fn leaves(allow: &[String]) -> Vec<String> {
    let mut names: Vec<String> = allow
        .iter()
        .flat_map(|n| almide::ir::effect::Effect::granted_by(n).unwrap_or_default())
        .map(|e| e.name().to_string())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn list(items: &Option<Vec<String>>) -> Vec<String> {
    items.clone().unwrap_or_default()
}

fn table(allow: &[String], places: &Places, native: &[(String, crate::project::NativeGrant)]) -> serde_json::Map<String, Value> {
    let net: Vec<String> = list(&places.net).iter().map(|p| super::place_gate::net_place_written(p)).collect();
    let mut t = serde_json::Map::new();
    t.insert("allow".into(), json!(leaves(allow)));
    t.insert("fs".into(), json!({ "read": list(&places.fs_read), "write": list(&places.fs_write) }));
    t.insert("net".into(), json!(net));
    t.insert("env".into(), json!(list(&places.env)));
    t.insert("proc".into(), json!(list(&places.proc)));
    t.insert("kv".into(), json!(list(&places.kv)));
    t.insert("native".into(), json!(native.iter().map(|(written, _)| written.clone()).collect::<Vec<_>>()));
    t
}

fn except(e: &Exceptions) -> Value {
    let net: Vec<String> = e.net.iter().map(|p| super::place_gate::net_place_written(p)).collect();
    json!({ "fs": e.fs, "net": net, "env": e.env })
}

/// The section's payload for `proj`, whose manifest's bytes are `manifest`.
pub(crate) fn payload(proj: &Project, manifest: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    let digest: String = sha2::Sha256::digest(manifest).iter().map(|b| format!("{b:02x}")).collect();
    let packages: Vec<Value> = proj
        .package_grants
        .iter()
        .map(|g| {
            let mut t = serde_json::Map::new();
            t.insert("package".into(), json!(g.entry));
            t.extend(table(&g.allow, &g.places, &g.native));
            Value::Object(t)
        })
        .collect();
    // `proc` is held apart from the place lists on the project: the gate
    // reads it from there (`enforce_proc_allowlist`).
    let places = Places { proc: proj.proc_allow.clone().or_else(|| proj.places.proc.clone()), ..proj.places.clone() };
    let doc = json!({
        "format": FORMAT,
        "almide": env!("CARGO_PKG_VERSION"),
        "manifest": format!("sha256:{digest}"),
        "program": Value::Object(table(&proj.permissions, &places, &proj.native_grants)),
        "packages": packages,
        "except": except(&proj.except),
    });
    serde_json::to_vec(&doc).unwrap_or_default()
}

fn leb128(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// A custom section (id 0): its size, its name, its bytes. Valid at the end of
/// a core module and at the top level of a component alike.
pub(crate) fn custom_section(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(name.len() + payload.len() + 5);
    leb128(name.len(), &mut body);
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(payload);
    let mut out = vec![0u8];
    leb128(body.len(), &mut out);
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The payloads of every top-level section named [`SECTION`] in `bytes`.
    fn read_back(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        let mut found = Vec::new();
        let mut depth = 0usize;
        for payload in wasmparser::Parser::new(0).parse_all(bytes) {
            match payload.map_err(|e| e.to_string())? {
                wasmparser::Payload::ModuleSection { .. } | wasmparser::Payload::ComponentSection { .. } => depth += 1,
                wasmparser::Payload::End(_) => depth = depth.saturating_sub(1),
                wasmparser::Payload::CustomSection(reader) if depth == 0 && reader.name() == SECTION => found.push(reader.data().to_vec()),
                _ => {}
            }
        }
        Ok(found)
    }

    #[test]
    fn a_section_appended_to_a_module_reads_back_once() {
        let module = wat::parse_str("(module)").expect("module");
        let mut bytes = module.clone();
        bytes.extend(custom_section(SECTION, b"{\"format\":1}"));
        wasmparser::validate(&bytes).expect("still a valid module");
        assert_eq!(read_back(&bytes).expect("parses"), vec![b"{\"format\":1}".to_vec()]);
        assert!(read_back(&module).expect("parses").is_empty());
    }

    #[test]
    fn a_long_payload_has_a_multi_byte_size() {
        let payload = vec![b'x'; 300];
        let mut bytes = wat::parse_str("(module)").expect("module");
        bytes.extend(custom_section(SECTION, &payload));
        assert_eq!(read_back(&bytes).expect("parses"), vec![payload]);
    }

    #[test]
    fn nothing_is_sealed_for_an_entry_the_gate_did_not_pass() {
        forget();
        let bytes = wat::parse_str("(module)").expect("module");
        assert_eq!(sealed("no-such-entry.almd", bytes.clone()), bytes);
    }
}
