use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};


fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn load_tsv_by_path(path: &Path, path_col_second: bool) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e} (run scripts/gen-ast-manifest.sh)", path.display()));
    for l in almide_corpus::manifest_rows(&text) {
        let (a, b) = l.split_once('\t').unwrap_or_else(|| panic!("malformed line: {l}"));
        let (key, val) = if path_col_second { (b, a) } else { (a, b) };
        assert!(out.insert(key.to_string(), val.to_string()).is_none(), "duplicate path {key}");
    }
    out
}

#[test]
fn spec_corpus_ast_matches_oracle_hashes() {
    let root = workspace_root();
    let golden = root.join("crates/almide-syntax/tests/golden");
    let text = std::fs::read_to_string(golden.join("spec-ast-manifest.txt")).expect("run scripts/gen-ast-manifest.sh");
    almide_corpus::verify_oracle_header(&root, &text)
        .unwrap_or_else(|e| panic!("spec-ast-manifest.txt: {e}"));
    let manifest = load_tsv_by_path(&golden.join("spec-ast-manifest.txt"), true);
    let exclusions = load_tsv_by_path(&golden.join("spec-ast-exclusions.txt"), false);

    let files = almide_corpus::walk_spec(&root);
    assert!(!files.is_empty());
    let slice = almide_corpus::ci_slice();
    for (rel, _) in &files {
        if slice.is_some_and(|s| !s.keeps(rel)) {
            continue;
        }
        let in_m = manifest.contains_key(rel);
        let in_e = exclusions.contains_key(rel);
        assert!(in_m ^ in_e, "{rel}: must be in exactly one of manifest/exclusions (manifest={in_m}, excluded={in_e})");
    }
    if slice.is_none() {
        assert_eq!(files.len(), manifest.len() + exclusions.len(), "stale manifest entries for files no longer in spec/");
    }
    let keep: std::collections::BTreeSet<String> =
        almide_corpus::select(manifest.keys().cloned().collect(), "ast_parity", |k| k.clone()).into_iter().collect();
    let manifest: BTreeMap<String, String> = manifest.into_iter().filter(|(k, _)| keep.contains(k)).collect();
    assert!(!manifest.is_empty(), "ast_parity: no manifest row selected");

    let mut mismatches = Vec::new();
    for (rel, want) in &manifest {
        let input = std::fs::read_to_string(almide_corpus::resolve(&root, rel)).unwrap();
        let tokens = almide_syntax::lexer::Lexer::tokenize(&input);
        let mut parser = almide_syntax::parser::Parser::new(tokens).with_file(rel);
        let prog = parser
            .parse()
            .unwrap_or_else(|e| panic!("{rel}: oracle parsed this but greenfield failed: {e}"));
        assert!(parser.errors.is_empty(), "{rel}: oracle emitted AST but greenfield has parse errors: {:?}", parser.errors[0]);
        let pretty = serde_json::to_string_pretty(&prog).unwrap();
        let json = almide_base::echo::json_visible(&pretty);
        let got = Sha256::digest(format!("{json}\n").as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if got != *want {
            mismatches.push(rel.clone());
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} files diverge from the oracle AST, first: {} (regenerate a diff locally: target/release/almide {} --emit-ast)",
        mismatches.len(), manifest.len(), mismatches[0], mismatches[0]
    );
}
