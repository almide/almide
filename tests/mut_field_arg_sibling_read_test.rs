use std::path::Path;
use std::process::Command;

struct Mutator {
    module: &'static str,
    name: String,
    params: Vec<String>,
}

/// The receiver: a field of `r`, or for bytes the Buf `b`, which a record
/// field cannot hold (E134).
fn receiver_of(module: &str) -> &'static str {
    match module {
        "bytes" => "b",
        "string" => "r.s",
        "list" => "r.xs",
        "map" => "r.m",
        other => panic!("no receiver field for module {other}"),
    }
}

fn split_params(list: &str) -> Vec<String> {
    let (mut out, mut depth, mut cur) = (Vec::new(), 0i32, String::new());
    for c in list.chars() {
        match c {
            '[' | '(' => { depth += 1; cur.push(c); }
            ']' | ')' => { depth -= 1; cur.push(c); }
            ',' if depth == 0 => { out.push(cur.trim().to_string()); cur.clear(); }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() { out.push(cur.trim().to_string()); }
    out
}

fn mutators() -> Vec<Mutator> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib");
    let mut out = Vec::new();
    for module in ["bytes", "string", "list", "map"] {
        let src = std::fs::read_to_string(root.join(format!("{module}.almd"))).expect("stdlib source");
        for line in src.lines() {
            let t = line.trim_start().trim_start_matches("pub ");
            let Some(rest) = t.strip_prefix("fn ") else { continue };
            let Some(open) = rest.find('(') else { continue };
            let name = rest[..open].split('[').next().unwrap_or("").to_string();
            let after = &rest[open + 1..];
            if !after.starts_with("mut ") { continue; }
            let Some(close) = after.rfind(") ->") else { continue };
            let params = split_params(&after[..close]);
            // A Reader moves through bytes; the mutators here write a buffer.
            if module == "bytes" && !params[0].ends_with(": Buf") { continue; }
            let rest_types: Vec<String> = params[1..]
                .iter()
                .map(|p| p.split_once(':').map_or(p.as_str(), |(_, ty)| ty).trim().to_string())
                .collect();
            if rest_types.is_empty() { continue; }
            out.push(Mutator { module, name, params: rest_types });
        }
    }
    out
}

fn arg_for(module: &str, ty: &str) -> String {
    match (module, ty) {
        (_, "Int") | ("list", "A") | ("map", "V") => "pos(r)".into(),
        (_, "Float") => "flt(r)".into(),
        (_, "String") | ("map", "K") => "key(r)".into(),
        (_, "Bool") => "flag(r)".into(),
        (_, "Bytes") | (_, "Span") => "src(r)".into(),
        (_, "IntForm") => "U8".into(),
        (_, "FloatForm") => "F32Le".into(),
        (m, t) => panic!("no sibling-read argument for {m}.* parameter type {t} — extend arg_for"),
    }
}

fn statements(ms: &[Mutator], hoisted: bool, indent: &str) -> String {
    let mut out = String::new();
    for (i, m) in ms.iter().enumerate() {
        let args: Vec<String> = m.params.iter().map(|t| arg_for(m.module, t)).collect();
        let recv = receiver_of(m.module);
        if hoisted {
            out.push_str(&format!("{indent}{}.{}({recv}, {})\n", m.module, m.name, args.join(", ")));
        } else {
            let names: Vec<String> = (0..args.len()).map(|j| format!("a{i}_{j}")).collect();
            // A form is a constant at the call (E139), so it is not bound.
            let is_form = |t: &str| t == "IntForm" || t == "FloatForm";
            let mut passed = Vec::new();
            for ((n, a), t) in names.iter().zip(&args).zip(&m.params) {
                if is_form(t) {
                    passed.push(a.clone());
                } else {
                    out.push_str(&format!("{indent}let {n} = {a}\n"));
                    passed.push(n.clone());
                }
            }
            out.push_str(&format!("{indent}{}.{}({recv}, {})\n", m.module, m.name, passed.join(", ")));
        }
        out.push_str(&format!("{indent}r.n = (r.n + 1) % 5\n"));
    }
    out
}

fn program(ms: &[Mutator], hoisted: bool) -> String {
    format!(
        r#"type R = {{ s: String, xs: List[Int], m: Map[String, Int], n: Int }}

fn pos(r: R) -> Int = r.n + 1
fn flt(r: R) -> Float = float.from(r.n) + 0.5
fn key(r: R) -> String = "k${{int.to_string(r.n)}}"
fn flag(r: R) -> Bool = r.n % 2 == 0
fn src(r: R) -> Bytes = bytes.from_list([r.n, 2, 3, 4])

fn show(r: R, b: Span) -> String = "${{bytes.to_list(b)}} ${{r.s}} ${{r.xs}} ${{r.m}} ${{r.n}}"

fn drive(mut r: R, mut b: Buf) -> Unit = {{
{in_param}}}

effect fn main() -> Unit = {{
  var r = R {{ s: "s", xs: [0], m: [:], n: 0 }}
  var b = bytes.buf(40)
{in_var}  println(show(r, b))
  drive(r, b)
  println(show(r, b))
}}
"#,
        in_param = statements(ms, hoisted, "  "),
        in_var = statements(ms, hoisted, "  "),
    )
}

fn run_native(src: &str, dir: &Path, label: &str) -> String {
    let file = dir.join(format!("{label}.almd"));
    std::fs::write(&file, src).expect("write program");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("spawn almide");
    assert!(
        out.status.success(),
        "{label}: native build/run failed ({:?}):\n{}\n--- program ---\n{src}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn every_in_place_mutator_with_a_field_receiver_evaluates_sibling_reads_before_the_borrow() {
    let ms = mutators();
    // Bytes 2.0 (#5509) folded the width-named writers (`put_u16_le`, …)
    // into one function per verb with the form as an argument: the scan finds
    // 13 now, where it found several dozen before.
    assert!(ms.len() >= 13, "found only {} mutators — the signature scan broke", ms.len());
    for (m, f) in [("bytes", "put_int"), ("bytes", "copy_within"), ("string", "push"), ("list", "push")] {
        assert!(ms.iter().any(|x| x.module == m && x.name == f), "{m}.{f} missing from the matrix");
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let hoisted = run_native(&program(&ms, true), dir.path(), "hoisted");
    let bound = run_native(&program(&ms, false), dir.path(), "let_bound");
    assert!(hoisted.lines().count() == 2, "expected two state lines, got:\n{hoisted}");
    assert_eq!(hoisted, bound, "an inline sibling read answered differently from its let-bound spelling");
}
