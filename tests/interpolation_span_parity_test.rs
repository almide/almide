use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

#[derive(Debug)]
struct Diag {
    line: usize,
    col: usize,
    end_col: Option<usize>,
    has_fix: bool,
    suggestions: usize,
}

impl Diag {
    fn width(&self) -> Option<usize> {
        self.end_col.map(|e| e.saturating_sub(self.col))
    }
}

fn diagnostics(dir: &std::path::Path, source: &str) -> Vec<Diag> {
    let file = dir.join("interp.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .args(["check", file.to_str().unwrap(), "--json"])
        .output()
        .expect("run almide check --json");
    let envelope = serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap_or_default();
    envelope["diagnostics"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|v| v.get("line").and_then(|x| x.as_u64()).is_some())
        .map(|v| Diag {
            line: v["line"].as_u64().unwrap() as usize,
            col: v["col"].as_u64().unwrap() as usize,
            end_col: v.get("end_col").and_then(|x| x.as_u64()).map(|x| x as usize),
            has_fix: v.get("try_replace").map(|x| !x.is_null()).unwrap_or(false),
            suggestions: v
                .get("suggestions")
                .and_then(|x| x.as_array())
                .map(|a| a.len())
                .unwrap_or(0),
        })
        .collect()
}

const BOTH_POSITIONS: &str = "fn main() -> Unit = {\n\
\x20 let a = list.nope([1])\n\
\x20 println(\"${list.nope([1])}\")\n\
}\n";

#[test]
fn an_interpolated_span_measures_the_same_as_a_plain_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let diags = diagnostics(dir.path(), BOTH_POSITIONS);
    assert_eq!(diags.len(), 2, "expected one diagnostic per position: {diags:?}");

    let (plain, interpolated) = (&diags[0], &diags[1]);
    assert_eq!(plain.line, 2, "{diags:?}");
    assert_eq!(interpolated.line, 3, "{diags:?}");

    assert_eq!(
        interpolated.width(),
        plain.width(),
        "the same call measured differently inside `${{}}`: {diags:?}"
    );
    assert!(
        interpolated.width().is_some(),
        "an interpolated span with no end cannot be underlined or replaced: {diags:?}"
    );
}

#[test]
fn an_interpolated_call_still_gets_its_fix_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let diags = diagnostics(dir.path(), BOTH_POSITIONS);
    let (plain, interpolated) = (&diags[0], &diags[1]);

    assert!(plain.has_fix, "the plain position lost its fix-it: {diags:?}");
    assert_eq!(
        interpolated.has_fix, plain.has_fix,
        "a fix-it offered outside `${{}}` and withheld inside it: {diags:?}"
    );
    assert_eq!(
        interpolated.suggestions, plain.suggestions,
        "suggestion counts differ by position: {diags:?}"
    );
}

#[test]
fn nesting_does_not_shift_the_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let baseline = diagnostics(dir.path(), BOTH_POSITIONS)[0]
        .width()
        .expect("the plain position measures");

    let cases = [
        "fn main() -> Unit = {\n  println(\"a ${string.len(\"x\")} b ${list.nope([1])} c\")\n}\n",
        "fn main() -> Unit = {\n  println(\"${\"inner ${list.nope([1])}\"}\")\n}\n",
    ];
    for source in cases {
        let diags = diagnostics(dir.path(), source);
        let nested = diags
            .iter()
            .find(|d| d.width().is_some())
            .unwrap_or_else(|| panic!("no measurable span in:\n{source}\n{diags:?}"));
        assert_eq!(
            nested.width(),
            Some(baseline),
            "nesting shifted the end in:\n{source}\n{diags:?}"
        );
        assert!(nested.has_fix, "nested position lost its fix-it:\n{source}\n{diags:?}");
    }
}
