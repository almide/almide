use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

const DECLS: &[&str] = &["type Rec = { n: Int }", "type Col = | Red | Blue"];

struct Row {
    left: String,
    op: String,
    right: String,
    result: Option<String>,
}

impl Row {
    fn label(&self) -> String {
        format!("{} {} {}", self.left, self.op, self.right)
    }
}

fn table() -> Vec<Row> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("proofs/operator-table.tsv");
    let text = std::fs::read_to_string(&path).expect("read the table written by `lake exe operatortable`");
    text.lines()
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            let [left, op, right, result] = cells[..] else { panic!("bad row: {line}") };
            let result = (result != "-").then(|| result.to_string());
            Row { left: left.into(), op: op.into(), right: right.into(), result }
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
    assert_eq!(out.status.success(), lines.is_empty(), "exit status and located errors disagree:\n{text}");
    lines
}

fn disagreements(rows: &[Row]) -> Vec<String> {
    let mut groups: BTreeMap<(&str, &str), Vec<&Row>> = BTreeMap::new();
    for row in rows {
        groups.entry((&row.op, &row.left)).or_default().push(row);
    }
    let mut out = Vec::new();
    for group in groups.values() {
        let mut source = DECLS.join("\n");
        source.push('\n');
        for (i, row) in group.iter().enumerate() {
            let expression = match &row.result {
                Some(ty) => format!("{{ let r: {ty} = p {} q; list.len([r]) }}", row.op),
                None => format!("list.len([p {} q])", row.op),
            };
            source.push_str(&format!("fn row{i}(p: {}, q: {}) -> Int = {expression}\n", row.left, row.right));
        }
        source.push_str("fn main() -> Unit = println(\"\")\n");
        let refused = refused_lines(&source);
        for (i, row) in group.iter().enumerate() {
            let refused_here = refused.contains(&(DECLS.len() + 1 + i));
            if refused_here != row.result.is_none() {
                out.push(format!("{}: Lean says {:?}, the checker {}", row.label(), row.result, if refused_here { "refuses" } else { "accepts" }));
            }
        }
    }
    out
}

#[test]
fn the_checker_answers_the_proved_operator_table() {
    let rows = table();
    assert!(rows.len() > 5000, "only {} rows", rows.len());
    assert!(rows.iter().filter(|r| r.result.is_some()).count() > 150);
    let wrong = disagreements(&rows);
    assert!(wrong.is_empty(), "{} row(s) disagree:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_flipped_row_is_reported() {
    let row = |left: &str, right: &str, result: Option<&str>| Row {
        left: left.into(),
        op: "+".into(),
        right: right.into(),
        result: result.map(str::to_string),
    };
    let flipped = [row("Int", "Int", None), row("Int", "Float", Some("Float")), row("Int", "Int", Some("Float"))];
    assert_eq!(disagreements(&flipped).len(), 3);
    let honest = [row("Int", "Int", Some("Int")), row("Int", "Float", None)];
    assert!(disagreements(&honest).is_empty());
}
