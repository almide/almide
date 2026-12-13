use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const FLOOR: &str = "proofs/native-verified-floor.txt";

fn reason_class(e: &str) -> String {
    let mut out = String::new();
    let mut in_tick = false;
    for c in e.chars() {
        match c {
            '`' => {
                in_tick = !in_tick;
                if in_tick {
                    out.push('_');
                }
            }
            _ if in_tick => {}
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect()
}

fn floor_callee(e: &str) -> Option<String> {
    if !e.contains("native runtime floor") {
        return None;
    }
    let start = e.find("call to `")? + "call to `".len();
    let len = e[start..].find('`')?;
    Some(e[start..start + len].to_string())
}

#[test]
fn the_native_verified_floor_holds() {
    std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(check)
        .expect("spawn")
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e));
}

fn check() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<_> = std::fs::read_dir(root.join("spec/wasm_cross"))
        .expect("spec/wasm_cross")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "almd"))
        .collect();
    files.sort();
    let mut rendered = BTreeSet::new();
    let mut walls: BTreeMap<String, usize> = BTreeMap::new();
    let mut floor_callees: BTreeMap<String, usize> = BTreeMap::new();
    for p in &files {
        let rel = p.strip_prefix(root).expect("under the root").display().to_string();
        let src = std::fs::read_to_string(p).expect("read");
        match almide_mir::pipeline::try_render_rust_source(&src) {
            Ok(_) => {
                rendered.insert(rel);
            }
            Err(e) => {
                let e = e.to_string();
                if let Some(callee) = floor_callee(&e) {
                    *floor_callees.entry(callee).or_default() += 1;
                }
                *walls.entry(reason_class(&e)).or_default() += 1
            }
        }
    }
    let total = files.len();
    let mut hist: Vec<_> = walls.into_iter().collect();
    hist.sort_by_key(|e| std::cmp::Reverse(e.1));
    eprintln!("native verified render: {} of {total} spec/wasm_cross fixtures", rendered.len());
    for (reason, n) in hist.iter().take(15) {
        eprintln!("  {n:4}  {reason}");
    }
    let mut callees: Vec<_> = floor_callees.into_iter().collect();
    callees.sort_by_key(|e| std::cmp::Reverse(e.1));
    eprintln!("first-wall calls outside the native runtime floor, by callee:");
    for (callee, n) in &callees {
        eprintln!("  {n:4}  {callee}");
    }

    let floor_path = root.join(FLOOR);
    if almide_base::env::flag("ALMIDE_UPDATE_NATIVE_VERIFIED_FLOOR") {
        let mut out = String::from(
            "# spec/wasm_cross fixtures the verified native renderer (v1 trust spine,\n\
             # almide_mir::pipeline::try_render_rust_source) renders, #4006. GROW-ONLY; re-anchor with\n\
             # ALMIDE_UPDATE_NATIVE_VERIFIED_FLOOR=1 cargo test --test native_verified_floor_test\n",
        );
        out.push_str(&format!("# rendered: {} of {total}\n", rendered.len()));
        for r in &rendered {
            out.push_str(r);
            out.push('\n');
        }
        std::fs::write(&floor_path, out).expect("write the floor");
        return;
    }
    let floor: BTreeSet<String> = std::fs::read_to_string(&floor_path)
        .expect("proofs/native-verified-floor.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    let lost: Vec<_> = floor.difference(&rendered).collect();
    let gained: Vec<_> = rendered.difference(&floor).collect();
    assert!(
        lost.is_empty(),
        "{} fixture(s) on the native verified floor now wall — the native certificate's coverage went down: {lost:?}",
        lost.len()
    );
    assert!(
        gained.is_empty(),
        "{} fixture(s) render natively but are not on the floor — grow it: \
         ALMIDE_UPDATE_NATIVE_VERIFIED_FLOOR=1 cargo test --test native_verified_floor_test: {gained:?}",
        gained.len()
    );
}
