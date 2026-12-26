use std::collections::BTreeMap;
use std::path::PathBuf;

fn src_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn rust_sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![src_dir()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path
                    .strip_prefix(src_dir())
                    .expect("under src")
                    .to_string_lossy()
                    .into_owned();
                out.push((name, std::fs::read_to_string(&path).expect("read source")));
            }
        }
    }
    out.sort();
    out
}

const DECLARED_COW_CALLERS: &[(&str, &str)] = &[
    (
        "bytes_recv.rs",
        "a record var's Bytes field — the pool holds strings, nullary variant cases and \
         closure blocks, never a record with a field or a Bytes",
    ),
    (
        "concat_dying.rs",
        "$list_push on a dying var whose slice type is a List (#3530) — lists are never pooled",
    ),
    (
        "data_unwrap.rs",
        "an owned Option or Result carrier made unique before its payload is moved out (#5347) — \
         nothing is written into the block, its payload is read and the block flat-released, \
         and the pool holds no Option or Result block",
    ),
    ("emitter_vars.rs","reads a `mut` var — only a Str is a reachable static"),
    (
        "list_edit.rs",
        "the owned source of list.set / swap / update, refused unless it is a SliceTy::List \
         (#3533) — lists are never pooled",
    ),
    (
        "mirror_swap.rs",
        "the list a swap or copy loop stores into, refused unless its slice type is a \
         SliceTy::List with plain 8-byte slots — lists are never pooled",
    ),
    ("stmts_append.rs", "$list_push — lists are never pooled"),
    ("stmts_index.rs", "element slot — lists are never pooled"),
    ("tail_append.rs", "$list_push — lists are never pooled"),
];

#[test]
fn cow_then_write_is_still_the_declared_set() {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for (name, text) in rust_sources() {
        let n = text.matches("self.cow_fn_of(").count();
        if n > 0 {
            *found.entry(name).or_default() += n;
        }
    }
    let declared: BTreeMap<&str, &str> = DECLARED_COW_CALLERS.iter().copied().collect();

    let unexpected: Vec<&String> = found.keys().filter(|f| !declared.contains_key(f.as_str())).collect();
    assert!(
        unexpected.is_empty(),
        "a new cow-then-write site appeared in {unexpected:?}.\n\
         The #2344 pool-dedup argument rests on the declared sites being \
         the only ones, because a deduped literal block is shared between the \
         sites that name it. Before adding this file to DECLARED_COW_CALLERS, \
         establish that the new site cannot reach a POOLED block — either its \
         value is never a string literal, or it tests the static boundary \
         itself the way emit_str_append and try_map_set_in_place do. `$cow` \
         is not the protection: emit_cow returns a static uncopied."
    );

    let missing: Vec<&&str> = declared
        .keys()
        .filter(|f| !found.contains_key(**f))
        .collect();
    assert!(
        missing.is_empty(),
        "declared cow-then-write site(s) {missing:?} no longer call cow_fn_of.\n\
         If the site is gone the entry should go with it; a declaration that \
         matches nothing is how this gate would quietly stop checking anything."
    );
    assert_eq!(found.len(), DECLARED_COW_CALLERS.len(), "found: {found:?}");
}

#[test]
fn the_pool_still_admits_only_strings_and_block_payloads() {
    let func_rs = std::fs::read_to_string(src_dir().join("func.rs")).expect("read func.rs");
    let pool_impl = func_rs
        .split_once("impl Pool {")
        .expect("Pool impl")
        .1
        .split_once("\n}\n")
        .expect("end of Pool impl")
        .0;
    let entry_points: Vec<&str> = pool_impl
        .lines()
        .filter(|l| l.trim_start().starts_with("pub(crate) fn "))
        .map(|l| l.trim())
        .collect();
    assert_eq!(
        entry_points,
        vec![
            "pub(crate) fn new() -> Self {",
            "pub(crate) fn intern(&mut self, s: &str) -> u32 {",
            "pub(crate) fn intern_block(&mut self, payload: &[u8]) -> u32 {",
        ],
        "the Pool's entry points changed. Dedup is safe because the pool holds \
         string literals and capture-free closure blocks — neither has element \
         slots a program can assign into. A new way in needs that argument \
         re-made before this list is updated."
    );
}

#[test]
fn cow_still_returns_a_static_uncopied() {
    let alloc_rs = std::fs::read_to_string(src_dir().join("runtime_alloc_cow.rs")).expect("read runtime_alloc_cow.rs");
    let body = alloc_rs
        .split_once("pub(crate) fn emit_cow(")
        .expect("emit_cow")
        .1;
    let head: String = body.lines().take(14).collect::<Vec<_>>().join("\n");
    assert!(
        head.contains("G_LINE_END"),
        "emit_cow no longer tests the static boundary up front:\n{head}"
    );
}

mod harness;

fn wasm_stdout(src: &str) -> (String, i32) {
    let ir = almide_spine::s5::lower_to_ir("pool_key_space.almd", src).expect("front end accepts");
    let bytes = almide_wasm::emit_program(&ir).expect("structural leg emits");
    let r = harness::run_wasm(&bytes).expect("engine runs the module");
    (r.stdout, r.exit)
}

#[test]
fn a_literal_that_spells_a_block_key_is_not_the_block() {
    let (out, exit) = wasm_stdout(
        r#"fn helper(x: Int) -> Int = x + 1
fn apply(f: (Int) -> Int, v: Int) -> Int = f(v)
fn main() -> Unit = {
  let g: (Int) -> Int = helper
  println("apply=${apply(g, 1)}")
  println("len=${string.len("\u{0}blk:[1, 0, 0, 0]")}")
}
"#,
    );
    assert_eq!(exit, 0, "the program runs: {out}");
    assert!(
        out.contains("len=17"),
        "a string literal took a closure block's address — it reported its length as the \
         block's payload size instead of its own. stdout:\n{out}"
    );
}

#[test]
fn a_block_does_not_take_the_address_of_a_literal_that_spells_its_key() {
    let (out, exit) = wasm_stdout(
        r#"fn helper(x: Int) -> Int = x + 1
fn apply(f: (Int) -> Int, v: Int) -> Int = f(v)
fn main() -> Unit = {
  println("len=${string.len("\u{0}blk:[1, 0, 0, 0]")}")
  let g: (Int) -> Int = helper
  println("apply=${apply(g, 1)}")
}
"#,
    );
    assert_eq!(
        exit, 0,
        "a closure block took a string literal's address, so the call read ASCII text as a \
         table index. stdout:\n{out}"
    );
    assert!(out.contains("apply=2"), "stdout:\n{out}");
}
