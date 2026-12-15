use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use almide_frontend::removed_spellings;

fn declared(module: &str) -> Option<BTreeSet<String>> {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["query", "interface", module, "--json"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("almide query interface");
    if !o.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&o.stdout).expect("interface json")["result"].clone();
    Some(v["functions"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str().map(String::from)).collect())
}

fn surfaces() -> BTreeMap<String, Option<BTreeSet<String>>> {
    static CACHE: std::sync::OnceLock<BTreeMap<String, Option<BTreeSet<String>>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(read_surfaces).clone()
}

fn read_surfaces() -> BTreeMap<String, Option<BTreeSet<String>>> {
    let mut out = BTreeMap::new();
    for r in removed_spellings::all() {
        let module = r.from.split('.').next().unwrap_or("").to_string();
        if !out.contains_key(&module) {
            let s = declared(&module);
            out.insert(module, s);
        }
    }
    out
}

fn returned(surfaces: &BTreeMap<String, Option<BTreeSet<String>>>) -> Vec<String> {
    let repurposed: BTreeSet<&str> = removed_spellings::all()
        .iter()
        .filter_map(|r| match &r.fate {
            removed_spellings::Fate::Rewritten { to, .. } => Some(to.as_str()),
            _ => None,
        })
        .collect();
    removed_spellings::all()
        .iter()
        .filter(|r| !repurposed.contains(r.from.as_str()))
        .filter(|r| {
            let (m, f) = r.from.split_once('.').unwrap_or(("", ""));
            surfaces.get(m).and_then(|s| s.as_ref()).is_some_and(|s| s.contains(f))
        })
        .map(|r| format!("`{}` was removed at dialect epoch {} and is public again", r.from, r.epoch))
        .collect()
}

#[test]
fn no_removed_spelling_is_public_again() {
    assert!(removed_spellings::all().len() >= 34, "the ledger's removals did not parse");
    let back = returned(&surfaces());
    assert!(back.is_empty(), "proofs/dialect-epochs.toml records these as removed:\n{}", back.join("\n"));
}

#[test]
fn the_broken_digests_are_recorded_as_removed() {
    for name in ["hash.md5", "hash.md5_hex", "hash.sha1", "hash.sha1_hex"] {
        let r = removed_spellings::lookup(name).unwrap_or_else(|| panic!("{name}: no removal in the ledger"));
        assert_eq!(r.epoch, 15, "{name}");
    }
}

#[test]
fn control_a_returned_digest_fails_the_gate() {
    let mut s = surfaces();
    assert!(returned(&s).is_empty(), "control baseline must be clean");
    s.get_mut("hash").and_then(|h| h.as_mut()).expect("hash surface").insert("md5".to_string());
    assert!(returned(&s).iter().any(|p| p.contains("`hash.md5`")), "control: a returned md5 must fail the gate");
}
