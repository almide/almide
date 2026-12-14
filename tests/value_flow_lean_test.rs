use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

const DECLS: &[&str] = &[
    "type Rec = { n: Int }",
    "type Rec2 = { n: Int }",
    "type Col = | Red | Blue",
    "type Age = Int",
    "type Box[T] = { v: T }",
    "fn same[T](a: T, b: T) -> Int = 1",
];

const PLACES: &[&str] = &[
    "{ let x: SLOT = @; list.len([x]) }",
    "{ let f = (x: SLOT) => list.len([x]); f(@) }",
    "{ var x: SLOT = q; x = @; list.len([x]) }",
    "{ let xs: List[SLOT] = [q, @]; list.len(xs) }",
    "{ var xs: List[SLOT] = [q]; list.push(xs, @); list.len(xs) }",
    "{ var xs: List[SLOT] = [q]; xs[0] = @; list.len(xs) }",
    "{ var m: Map[String, SLOT] = [\"k\": q]; m[\"k\"] = @; map.len(m) }",
    "{ let x: SLOT = if n > 0 then q else @; list.len([x]) }",
    "{ let x: SLOT = match n { 0 => q, _ => @ }; list.len([x]) }",
    "same(q, @)",
    "{ let o: Option[SLOT] = some(q); let x: SLOT = o ?? @; list.len([x]) }",
    "{ let x: Option[SLOT] = some(@); list.len([x]) }",
    "{ let x: Result[SLOT, String] = ok(@); list.len([x]) }",
    "{ let x: (SLOT, Int) = (@, 1); list.len([x]) }",
    "{ let f: (Int) -> SLOT = (i) => @; list.len([f(1)]) }",
    "list.len([q] + [@])",
];

struct Row {
    literal: bool,
    source: String,
    target: String,
    accept: bool,
}

struct Trial<'a> {
    row: &'a Row,
    place: &'a str,
}

impl Trial<'_> {
    fn function(&self, i: usize) -> String {
        let (value, parameter) = if self.row.literal {
            (self.row.source.as_str(), String::new())
        } else {
            ("p", format!("p: {}, ", self.row.source))
        };
        let body = self.place.replace('@', value).replace("SLOT", &self.row.target);
        format!("fn row{i}({parameter}q: {}, n: Int) -> Int = {body}\n", self.row.target)
    }
}

fn table() -> Vec<Row> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("proofs/value-flow-table.tsv");
    let text = std::fs::read_to_string(&path).expect("read the table written by `lake exe flowtable`");
    text.lines()
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            let [kind, source, target, verdict] = cells[..] else { panic!("bad row: {line}") };
            assert!(matches!(kind, "value" | "literal") && matches!(verdict, "accept" | "refuse"), "bad row: {line}");
            Row { literal: kind == "literal", source: source.into(), target: target.into(), accept: verdict == "accept" }
        })
        .collect()
}

fn located_line(text: &str) -> Option<usize> {
    if let Some(rest) = text.trim_start().strip_prefix("at line ") {
        return rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok();
    }
    let (_, place) = text.split_once("--> ")?;
    let numbers: Vec<usize> = place.rsplit(':').map_while(|p| p.trim().parse().ok()).take(2).collect();
    numbers.last().copied()
}

fn refused_lines(source: &str) -> BTreeSet<usize> {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("rows.almd");
    std::fs::write(&file, source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!text.contains("internal compiler error"), "{text}");
    let mut lines = BTreeSet::new();
    let mut in_error = false;
    for line in text.lines() {
        if line.starts_with("error") {
            in_error = true;
        } else if line.starts_with("warning") {
            in_error = false;
        } else if in_error && let Some(at) = located_line(line) {
            lines.insert(at);
            in_error = false;
        }
    }
    assert_eq!(out.status.success(), lines.is_empty(), "exit status and located errors disagree:\n{text}\n{source}");
    lines
}

fn disagreements(rows: &[Row]) -> Vec<String> {
    let mut groups: BTreeMap<(&str, &str), Vec<Trial>> = BTreeMap::new();
    for row in rows {
        for place in PLACES {
            groups.entry((&row.target, place)).or_default().push(Trial { row, place });
        }
    }
    let mut out = Vec::new();
    for group in groups.values() {
        let mut source = DECLS.join("\n");
        source.push('\n');
        for (i, trial) in group.iter().enumerate() {
            source.push_str(&trial.function(i));
        }
        source.push_str("fn main() -> Unit = println(\"\")\n");
        let refused = refused_lines(&source);
        for (i, Trial { row, place }) in group.iter().enumerate() {
            let accepted = !refused.contains(&(DECLS.len() + 1 + i));
            if accepted != row.accept {
                let verdict = if accepted { "accepts" } else { "refuses" };
                out.push(format!("{} into {}: the checker {verdict} `{place}`", row.source, row.target));
            }
        }
    }
    out
}

#[test]
fn the_checker_answers_the_proved_value_flow_table() {
    let rows = table();
    assert!(rows.len() > 1700, "only {} rows", rows.len());
    assert!(rows.iter().filter(|r| r.accept).count() > 150);
    let wrong = disagreements(&rows);
    assert!(wrong.is_empty(), "{} trial(s) disagree:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_float_literal_past_float32_is_refused_behind_a_type_parameter() {
    for place in PLACES {
        let row = |source: &str, target: &str, accept| Row { literal: true, source: source.into(), target: target.into(), accept };
        let rows = [row("1.0e39", "Float32", false), row("1.0e39", "Float", true), row("1.5", "Float32", true), row("1.5", "Int", false)];
        for row in &rows {
            let mut source = DECLS.join("\n");
            source.push('\n');
            source.push_str(&Trial { row, place }.function(0));
            source.push_str("fn main() -> Unit = println(\"\")\n");
            assert_eq!(refused_lines(&source).is_empty(), row.accept, "{} into {} at `{place}`", row.source, row.target);
        }
    }
}

#[test]
fn a_flipped_row_is_reported_in_every_place() {
    let row = |literal, source: &str, target: &str, accept| Row { literal, source: source.into(), target: target.into(), accept };
    let flipped = [row(false, "Int", "Int8", true), row(false, "Int", "Int64", false), row(true, "300", "Int8", true), row(true, "1", "Int8", false)];
    assert_eq!(disagreements(&flipped).len(), flipped.len() * PLACES.len());
    let honest = [row(false, "Int", "Int8", false), row(true, "1", "Int8", true)];
    assert!(disagreements(&honest).is_empty());
}
