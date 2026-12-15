use std::process::Command;

const TYPES: &str = "type Item = { id: Int }\ntype User = { id: Int }\ntype Named = { r: User }\ntype Plain = { r: { id: Int } }\n\
fn anon(r: { id: Int }) -> Int = r.id\n\
fn user(r: User) -> Int = r.id\n\
fn open(r: { id: Int, .. }) -> Int = r.id\n\
fn anons(r: List[{ id: Int }]) -> Int = list.len(r)\n\
fn users(r: List[User]) -> Int = list.len(r)\n\
fn maybe_anon(r: Option[{ id: Int }]) -> Bool = option.is_some(r)\n\
fn maybe_user(r: Option[User]) -> Bool = option.is_some(r)\n\
fn same[T](a: T, b: T) -> T = a\n\
fn make_user(n: Int) -> User = { id: n }\n\
fn make_anon(n: Int) -> { id: Int } = { id: n }\n";

const REFUSED: &[&str] = &[
    "anon(u)",
    "user(a)",
    "u |> anon",
    "anons([u])",
    "users([a])",
    "anons(list.map([1], (n) => make_user(n)))",
    "users(list.map([1], (n) => make_anon(n)))",
    "maybe_anon(some(u))",
    "maybe_user(some(a))",
    "{ let x: { id: Int } = u; x.id }",
    "{ let x: User = a; x.id }",
    "{ var x: { id: Int } = { id: 1 }; x = u; x.id }",
    "{ var x: User = { id: 1 }; x = a; x.id }",
    "Plain { r: u }.r.id",
    "Named { r: a }.r.id",
    "(if u.id > 3 then a else u).id",
    "[a, u] |> list.len",
    "a == u",
    "u != a",
    "[a] == [u]",
    "same(a, u).id",
    "{ let f: ({ id: Int }) -> Int = (r: User) => r.id; f(a) }",
    "{ let x = { id: 4 }; user(x) + anon(x) }",
    "{ let x = { id: 4 }; anon(x) + user(x) }",
    "{ let w = { r: { id: 4 } }; user(w.r) + anon(w.r) }",
    "{ let w = Plain { r: { id: 4 } }; user(w.r) }",
    "{ let w = { r: a }; user(w.r) }",
    "{ let xs = [a]; user(xs[0]) }",
    "{ let xs = [{ id: 4 }]; user(xs[0]) + anon(xs[0]) }",
    "match some(a) { some(r) => user(r), none => 0 }",
    "{ var w = { r: a }; w.r = u; w.r.id }",
];

const ACCEPTED: &[(&str, &str)] = &[
    ("anon(a)", "9"),
    ("user(u)", "7"),
    ("open(a) + open(u)", "16"),
    ("anon({ id: 4 })", "4"),
    ("user({ id: 4 })", "4"),
    ("{ id: 4 } |> user", "4"),
    ("{ let x = { id: 4 }; user(x) }", "4"),
    ("{ let x = { id: 4 }; anon(x) }", "4"),
    ("{ let x = { id: 4 }; open(x) + user(x) }", "8"),
    ("users([{ id: 4 }])", "1"),
    ("anons([{ id: 4 }])", "1"),
    ("users([u, { id: 4 }])", "2"),
    ("users([{ id: 4 }, u])", "2"),
    ("{ let xs = [{ id: 4 }]; users(xs) }", "1"),
    ("{ let xs = [{ id: 4 }]; anons(xs) }", "1"),
    ("{ let xs = list.map([1, 2], (n) => { id: n }); users(xs) }", "2"),
    ("users(list.map([1, 2], (n) => { id: n }))", "2"),
    ("anons(list.map([1, 2], (n) => { id: n }))", "2"),
    ("[1, 2] |> list.map((n) => { id: n }) |> users", "2"),
    ("users(list.repeat({ id: 4 }, 3))", "3"),
    ("maybe_user(some({ id: 4 }))", "true"),
    ("{ let x = some({ id: 4 }); maybe_user(x) }", "true"),
    ("(some(u) ?? { id: 4 }).id", "7"),
    ("{ let x: User = { id: 4 }; x.id }", "4"),
    ("{ var x: User = { id: 1 }; x = { id: 4 }; x.id }", "4"),
    ("Named { r: { id: 4 } }.r.id", "4"),
    ("Plain { r: { id: 4 } }.r.id", "4"),
    ("{ let x = if u.id > 3 then { id: 4 } else u; x.id }", "4"),
    ("{ let x = if u.id > 3 then u else { id: 4 }; x.id }", "7"),
    ("u == { id: 7 }", "true"),
    ("{ id: 9 } == a", "true"),
    ("[u] == [{ id: 7 }]", "true"),
    ("{ let x = { id: 7 }; x == u }", "true"),
    ("same(u, { id: 4 }).id", "7"),
    ("same({ id: 4 }, u).id", "4"),
    ("{ let f: (Int) -> User = (n) => { id: n }; f(4).id }", "4"),
    ("make_user(4).id + make_anon(5).id", "9"),
    ("anon({ id: u.id })", "7"),
    ("user({ id: a.id })", "9"),
    ("{ let w = { r: { id: 4 } }; user(w.r) }", "4"),
    ("{ let w = { r: { id: 4 } }; anon(w.r) }", "4"),
    ("{ let w = { q: { r: { id: 4 } } }; user(w.q.r) }", "4"),
    ("{ let w = ({ id: 4 }, 1); user(w.0) }", "4"),
    ("{ let (r, _) = ({ id: 4 }, 1); user(r) }", "4"),
    ("{ let xs = [{ id: 4 }]; user(xs[0]) }", "4"),
    ("{ let xs = [{ id: 4 }]; match list.get(xs, 0) { some(r) => user(r), none => 0 } }", "4"),
    ("match some({ id: 4 }) { some(r) => user(r), none => 0 }", "4"),
    ("match { id: 4 } { r => user(r) }", "4"),
    ("{ let x = some({ id: 4 }); if let r = x { user(r) } else { 0 } }", "4"),
    ("{ let xs = [{ id: 4 }]; var t = 0; for r in xs { t = t + user(r) }; t }", "4"),
    ("{ let w = { r: { id: 4 } }; let b = { ...w, r: u }; b.r.id }", "7"),
    ("{ var w = { r: { id: 4 } }; w.r = u; w.r.id }", "7"),
    ("{ var xs = [{ id: 4 }]; xs[0] = u; xs[0].id }", "7"),
    ("(some({ id: 4 }) ?? u).id", "4"),
    ("{ let xs = [{ id: 4 }] + [u]; users(xs) }", "2"),
];

#[test]
fn a_top_level_let_has_the_type_it_is_written_with() {
    let source = |annotation: &str| format!(
        "type Item = {{ id: Int }}\ntype User = {{ id: Int }}\nlet first{annotation} = {{ id: 7 }}\n\
         fn user(r: User) -> Int = r.id\nfn main() -> Unit = println(\"${{user(first)}}\")\n"
    );
    let (ok, out, err) = almide(&["check"], &source(""));
    assert!(!ok && format!("{out}{err}").contains("annotate it `User`"), "{out}{err}");
    for target in ["rust", "wasm"] {
        let (ok, out, err) = almide(&["run", "--target", target], &source(": User"));
        assert!(ok && out == "7\n", "{target}: {out}{err}");
    }
}

fn program(rows: &[&str]) -> String {
    let mut out = TYPES.to_string();
    for (i, row) in rows.iter().enumerate() {
        out.push_str(&format!("fn row{i}(u: User, a: {{ id: Int }}) -> String = {{\n  let out = {row}\n  \"${{out}}\"\n}}\n"));
    }
    out.push_str("fn main() -> Unit = {\n");
    for i in 0..rows.len() {
        out.push_str(&format!("  println(row{i}({{ id: 7 }}, {{ id: 9 }}))\n"));
    }
    out + "}\n"
}

fn almide(args: &[&str], source: &str) -> (bool, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).arg(&file).output().expect("run almide");
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn a_declared_record_and_an_anonymous_type_do_not_mix() {
    let passed: Vec<String> = REFUSED
        .iter()
        .filter_map(|row| {
            let (ok, out, err) = almide(&["check"], &program(&[row]));
            let text = format!("{out}{err}");
            (ok || !(text.contains("error[E001]") || text.contains("error[E037]"))).then(|| format!("{row}\n{text}"))
        })
        .collect();
    assert!(passed.is_empty(), "{} of {} not refused:\n{}", passed.len(), REFUSED.len(), passed.join("\n"));
}

#[test]
fn a_record_literal_takes_either_type() {
    let refused: Vec<String> = ACCEPTED
        .iter()
        .filter_map(|(row, _)| {
            let (ok, out, err) = almide(&["check"], &program(&[row]));
            (!ok).then(|| format!("{row}\n{out}{err}"))
        })
        .collect();
    assert!(refused.is_empty(), "{} of {} refused:\n{}", refused.len(), ACCEPTED.len(), refused.join("\n"));
}

#[test]
fn an_earlier_type_of_the_same_shape_changes_nothing() {
    let rows: Vec<&str> = ACCEPTED.iter().map(|(row, _)| *row).collect();
    let wanted: Vec<&str> = ACCEPTED.iter().map(|(_, want)| *want).collect();
    let source = program(&rows);
    for (source, shape) in [(source.clone(), "with it"), (source.replacen("type Item = { id: Int }\n", "", 1), "without it")] {
        for target in ["rust", "wasm"] {
            let (ok, out, err) = almide(&["run", "--target", target], &source);
            assert!(ok, "{target} {shape}: {err}");
            let got: Vec<&str> = out.lines().collect();
            for ((row, want), got) in rows.iter().zip(&wanted).zip(&got) {
                assert_eq!(want, got, "{target} {shape}: {row}");
            }
            assert_eq!(got.len(), wanted.len(), "{target} {shape}");
        }
    }
}

#[test]
fn the_refusal_names_both_ways_out() {
    let (_, out, err) = almide(&["check"], &program(&["anon(u)"]));
    let text = format!("{out}{err}");
    assert!(text.contains("write `User` in the type, or `{ id: Int, .. }`"), "{text}");
}

#[test]
fn a_record_literal_taken_out_by_a_bang_or_a_fan_takes_either_type() {
    let source = |body: &str| format!(
        "type Item = {{ id: Int }}\ntype User = {{ id: Int }}\nfn user(r: User) -> Int = r.id\neffect fn main() -> Unit = {{\n{body}}}\n"
    );
    let bang = source("  let kept = some({ id: 4 })\n  println(\"${user(kept!)}\")\n");
    let fan = source(
        "  let xs = [{ id: 5 }]\n  let (p, q) = fan { xs[0], xs[0] }\n  println(\"${user(p) + user(q)}\")\n  \
         let late = fan.timeout(duration.s(5)) { xs[0] }!\n  println(\"${user(late)}\")\n",
    );
    for (source, target, want) in [(&bang, "rust", "4\n"), (&bang, "wasm", "4\n"), (&fan, "wasm", "10\n5\n")] {
        let (ok, out, err) = almide(&["run", "--target", target], source);
        assert!(ok && out == want, "{target}: {out}{err}");
    }
}

#[test]
fn a_record_prints_the_name_of_its_own_type() {
    let source = "type R = { v: String, n: Int }\nfn take(r: R) -> Int = r.n\neffect fn main() -> Unit = {\n  \
        let named: { n: Int, v: String } = { n: 2, v: \"s\" }\n  let free = { n: 3, v: \"t\" }\n  \
        let fixed = { v: \"u\", n: 4 }\n  let k = take(fixed)\n  println(\"${named} ${free} ${fixed} ${k}\")\n}\n";
    for target in ["rust", "wasm"] {
        let (ok, out, err) = almide(&["run", "--target", target], source);
        assert!(ok && out == "{ n: 2, v: \"s\" } { n: 3, v: \"t\" } R { v: \"u\", n: 4 } 4\n", "{target}: {out}{err}");
    }
}

#[test]
fn a_literal_no_use_fixes_has_no_order() {
    let source = |annotation: &str| format!(
        "type Inner: Ord = {{ n: Int, s: String }}\neffect fn main() -> Unit = {{\n  \
         let xs{annotation} = [{{ n: 2, s: \"x\" }}, {{ n: 1, s: \"y\" }}]\n  \
         for i in list.sort(xs) {{ println(\"${{i.n}}\") }}\n}}\n"
    );
    let (ok, out, err) = almide(&["check"], &source(""));
    assert!(!ok && format!("{out}{err}").contains("has no ordering"), "{out}{err}");
    for target in ["rust", "wasm"] {
        let (ok, out, err) = almide(&["run", "--target", target], &source(": List[Inner]"));
        assert!(ok && out == "1\n2\n", "{target}: {out}{err}");
    }
}
