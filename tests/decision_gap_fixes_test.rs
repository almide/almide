use std::process::Command;

#[path = "support/novel.rs"]
mod novel;

fn check(prog: &str) -> String {
    let td = tempfile::TempDir::new().unwrap();
    let f = td.path().join("main.almd");
    std::fs::write(&f, prog).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&f).current_dir(td.path()).output().expect("almide runs");
    format!("exit {:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn refused(code: &str, prog: &str) {
    let out = check(prog);
    assert!(out.contains(&format!("[{code}]")), "a fresh program was admitted ({code} expected):\n{prog}\n{out}");
}

fn admitted(prog: &str) {
    let out = check(prog);
    assert!(out.contains("exit Some(0)"), "a program the language admits was refused:\n{prog}\n{out}");
}

#[test]
fn novel_e011_by_declaration_kind() {
    let (l, apply, f) = (novel::ident("acc"), novel::ident("apply"), novel::ident("tally"));
    let helper = format!("fn {apply}(ws: List[Int], g: (Int) -> Int) -> Int = list.fold(ws, 0, (a, w) => a + g(w))\n\n");
    refused("E011", &format!(
        "{helper}fn {f}(ws: List[Int]) -> Int = {{\n  var {l} = 0\n  {apply}(ws, (w) => {{ {l} = {l} + w; w }}) + {l}\n}}\n\neffect fn main() -> Unit = println(int.to_string({f}([1, 2, 3])))\n"
    ));
    admitted(&format!(
        "var {l} = 0\n\n{helper}fn {f}(ws: List[Int]) -> Int = {apply}(ws, (w) => {{ {l} = {l} + w; w }})\n\neffect fn main() -> Unit = println(int.to_string({f}([1, 2, 3])))\n"
    ));
    admitted(&format!(
        "{helper}fn {f}(mut {l}: Int, ws: List[Int]) -> Int = {apply}(ws, (w) => {{ {l} = {l} + w; w }})\n\neffect fn main() -> Unit = {{\n  var n = 0\n  println(int.to_string({f}(n, [1, 2, 3])))\n}}\n"
    ));
}

#[test]
fn novel_e087_an_unnamed_builtin_in_a_scoped_fn() {
    let f = novel::ident("chk");
    refused("E087", &format!("scoped fn {f}(n: Int) -> Int = {{\n  assert_ne(n, 0)\n  n\n}}\n\neffect fn main() -> Unit = println(int.to_string({f}(3)))\n"));
}

#[test]
fn novel_e110_a_sent_out_type_inside_a_list() {
    let (t, h) = (novel::ident("Acct").replace('_', ""), novel::ident("handle"));
    let t = format!("Z{t}");
    refused("E110", &format!(
        "import http\n\ntype {t}: Codec = {{ name: String, admin: Bool }}\n\neffect fn {h}(req: HttpRequest) -> Int = match http.decode_json[List[{t}]](req) {{\n  ok(xs) => list.len(xs),\n  err(_) => 0,\n}}\n\neffect fn main() -> Unit = println(\"x\")\n"
    ));
}

#[test]
fn novel_e119_a_region_through_a_destructuring_let() {
    let (keep, stash, a) = (novel::ident("keep"), novel::ident("stash"), novel::ident("a"));
    refused("E119", &format!(
        "import ffi\n\nvar {stash}: Option[Region] = none\n\n@export(c, \"{keep}\")\nfn {keep}(r: Region) -> Int = {{\n  let ({a}, _) = (r, 1)\n  {stash} = some({a})\n  0\n}}\n\neffect fn main() -> Unit = println(\"x\")\n"
    ));
    novel_e119_judges_every_export_target();
}

#[test]
fn novel_e119_judges_every_export_target() {
    let (target, f) = (novel::ident("tgt"), novel::ident("keep"));
    refused("E119", &format!("import ffi\n\n@export({target}, \"{f}\")\nfn {f}(r: Region) -> Region = r\n\neffect fn main() -> Unit = ()\n"));
    let good = format!("import ffi\n\n@export({target}, \"{f}\")\nfn {f}(r: Region) -> Int = 0\n\neffect fn main() -> Unit = ()\n");
    assert!(!check(&good).contains("[E119]"), "control: a non-escaping @export({target}) fn was refused with E119:\n{good}");
}

fn run_on(prog: &str, target: Option<&str>) -> String {
    let td = tempfile::TempDir::new().unwrap();
    let f = td.path().join("main.almd");
    std::fs::write(&f, prog).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.arg("run").arg(&f);
    if let Some(t) = target {
        c.arg("--target").arg(t);
    }
    let o = c.current_dir(td.path()).output().expect("almide runs");
    format!("exit {:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn novel_e087_a_stdlib_call_admitted_by_its_signature() {
    let (f, g) = (novel::ident("hrs"), novel::ident("same"));
    let good = format!("scoped fn {f}(n: Int) -> Int = datetime.hour(datetime.add_hours(n, 5))\n\neffect fn main() -> Unit = println(int.to_string(scoped {{\n  {f}(0)\n}}))\n");
    admitted(&good);
    for t in [None, Some("wasm")] {
        let out = run_on(&good, t);
        assert!(out.contains("exit Some(0)") && out.contains("\n5\n"), "the admitted scoped program did not print 5 on {t:?}:\n{good}\n{out}");
    }
    refused("E087", &format!("scoped fn {g}(n: Int) -> Bool = int.to_string(n) == \"7\"\n\neffect fn main() -> Unit = println(bool.to_string(scoped {{\n  {g}(7)\n}}))\n"));
}
