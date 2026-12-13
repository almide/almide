const BASELINE: usize = 155;

#[test]
fn spanless_wall_count_only_goes_down() {
    let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut count = 0usize;
    let mut stack = vec![src_root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).expect("read source");
                count += text.matches("LowerError::Unsupported(").count();
            }
        }
    }
    assert!(
        count <= BASELINE,
        "{count} spanless `LowerError::Unsupported(` mentions (baseline {BASELINE}) — \
         new wall sites must use `LowerError::at(<node>.span, reason)` so the wall \
         renders with a source location (#931)"
    );
    assert!(
        count >= BASELINE * 9 / 10,
        "sanity: the scan found only {count} mentions (baseline {BASELINE}) — \
         the source layout moved out from under this ratchet; re-point it and \
         lower BASELINE consciously (#988)"
    );
    if count < BASELINE {
        eprintln!(
            "spanless wall count is {count}, below the {BASELINE} baseline — \
             lower BASELINE in this test to lock in the progress"
        );
    }
}
