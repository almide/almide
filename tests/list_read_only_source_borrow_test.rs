use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const RANGE_OPS: &[(&str, &str)] = &[
    ("slice", "list.len(list.slice(cs, 1, 3))"),
    ("take", "list.len(list.take(cs, 2))"),
    ("drop", "list.len(list.drop(cs, 2))"),
    ("take_end", "list.len(list.take_end(cs, 2))"),
    ("drop_end", "list.len(list.drop_end(cs, 2))"),
    ("take_while", "list.len(list.take_while(cs, is_a))"),
    ("drop_while", "list.len(list.drop_while(cs, is_a))"),
    ("window", "list.len(list.window(cs, 2))"),
    ("chunk", "list.len(list.chunk(cs, 2))"),
    ("get", "string.len(list.get(cs, 1) ?? \"\")"),
    ("first", "string.len(list.first(cs) ?? \"\")"),
    ("last", "string.len(list.last(cs) ?? \"\")"),
    ("find", "string.len(list.find(cs, is_a) ?? \"\")"),
    ("find_index", "list.find_index(cs, is_a) ?? 9"),
    ("index_of", "list.index_of(cs, \"b\") ?? 9"),
    ("contains", "if list.contains(cs, \"b\") then 1 else 0"),
    ("any", "if list.any(cs, is_a) then 1 else 0"),
    ("all", "if list.all(cs, is_a) then 1 else 0"),
    ("len", "list.len(cs)"),
    ("is_empty", "if list.is_empty(cs) then 1 else 0"),
    ("join", "string.len(list.join(cs, \",\"))"),
];

const EXPECTED: &[i64] = &[2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 0, 2, 1, 1, 0, 4, 0, 7];

const FUSED: &[&str] = &["find", "find_index", "any", "all"];

const MAY_CONSUME: &[&str] = &[
    "map", "filter", "filter_map", "flat_map", "fold", "reduce", "scan", "partition", "group_by",
    "group_count",
    "sort_by", "sort_by_float", "unique_by", "enumerate", "zip", "zip_with", "intersperse", "shuffle",
    "insert", "remove_at", "update",
];

fn call_sites<'a>(code: &'a str, op: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    let direct = format!("almide_rt_list_{op}(");
    for (i, _) in code.match_indices(&direct) {
        let end = i + direct.len();
        out.push((&code[i..end], code[end..].split([',', ')']).next().unwrap()));
    }
    let mono = "almide_rt_list___almd_mono";
    for (i, _) in code.match_indices(mono) {
        let rest = &code[i + mono.len()..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || !rest[digits..].starts_with(&format!("_{op}__")) {
            continue;
        }
        let Some(paren) = rest.find('(') else { continue };
        let end = i + mono.len() + paren + 1;
        out.push((&code[i..end], code[end..].split([',', ')']).next().unwrap()));
    }
    out
}

fn root() -> &'static str {
    env!("CARGO_MANIFEST_DIR")
}

fn list_intrinsics() -> Vec<(String, bool)> {
    let src = std::fs::read_to_string(format!("{}/stdlib/list.almd", root())).unwrap();
    let mut out = Vec::new();
    let mut sym: Option<String> = None;
    let mut consume = false;
    for line in src.lines() {
        if let Some(rest) = line.strip_prefix("@intrinsic(\"almide_rt_list_") {
            sym = rest.split('"').next().map(str::to_string);
            consume = false;
        } else if line.starts_with("@consume(") {
            consume = consume || line.contains("xs");
        } else if line.starts_with("fn ") {
            if let Some(s) = sym.take() {
                out.push((s, consume));
            }
            consume = false;
        }
    }
    assert!(out.len() > 40, "stdlib/list.almd lost its intrinsics? found {}", out.len());
    out
}

fn runtime_first_param(op: &str) -> String {
    let src = std::fs::read_to_string(format!("{}/runtime/rs/src/list.rs", root())).unwrap();
    let head = format!("pub fn almide_rt_list_{op}");
    let line = src.lines().find(|l| l.starts_with(&head) && l[head.len()..].starts_with(['<', '(']))
        .unwrap_or_else(|| panic!("runtime/rs/src/list.rs has no `{head}`"));
    let params = &line[line.find('(').unwrap() + 1..];
    params.split(':').nth(1).unwrap_or("").trim().to_string()
}

#[test]
fn range_ops_borrow_and_only_whole_traversal_ops_consume() {
    let intrinsics = list_intrinsics();
    for &(op, _) in RANGE_OPS {
        let (_, consume) = intrinsics.iter().find(|(s, _)| s == op)
            .unwrap_or_else(|| panic!("list.{op} is not an intrinsic any more — update RANGE_OPS"));
        assert!(!consume, "list.{op} only reads a range of its source but is `@consume(xs)` (#3397)");
        let ty = runtime_first_param(op);
        assert!(ty.starts_with('&'), "almide_rt_list_{op} takes its source as `{ty}`, not a borrow (#3397)");
    }
    for (op, consume) in &intrinsics {
        if *consume {
            assert!(
                MAY_CONSUME.contains(&op.as_str()),
                "list.{op} is `@consume(xs)` but is not in MAY_CONSUME: an op that does not visit every \
                 source element must borrow it (a used-afterwards source is cloned whole per call, #3397)"
            );
        }
    }
}

fn program() -> String {
    let calls: Vec<String> = RANGE_OPS.iter().map(|(_, c)| format!("    {c},")).collect();
    format!(
        "fn is_a(s: String) -> Bool = s == \"a\"\n\n\
         fn probe(cs: List[String]) -> List[Int] =\n  [\n{calls}\n  ]\n\n\
         effect fn main() -> Unit = {{\n\
         \x20 let cs = [\"a\", \"a\", \"b\", \"c\"]\n\
         \x20 let here = [\n{here}\n  ]\n\
         \x20 println(list.join(list.map(probe(cs), (n) => int.to_string(n)), \" \"))\n\
         \x20 println(list.join(list.map(here, (n) => int.to_string(n)), \" \"))\n\
         \x20 for c in cs {{ println(c) }}\n\
         \x20 println(list.join(cs, \"\"))\n\
         }}\n",
        calls = calls.join("\n"),
        here = calls.join("\n"),
    )
}

#[test]
fn range_ops_emit_a_borrow_of_a_used_afterwards_source() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("range_ops.almd");
    std::fs::write(&src, program()).unwrap();

    let out = Command::new(almide()).args([src.to_str().unwrap(), "--target", "rust"]).output().unwrap();
    assert!(out.status.success(), "emit failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let rust = String::from_utf8_lossy(&out.stdout);
    let user: String = ["pub fn probe(", "pub fn __almide_main("]
        .iter()
        .filter_map(|h| rust.find(h).map(|i| rust[i..].split("\n}\n").next().unwrap().to_string()))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        user.contains("pub fn probe(") && user.contains("pub fn __almide_main("),
        "the emitted Rust lost `probe` or `__almide_main`"
    );
    for whole in ["cs.clone(", "cs.to_vec(", "(cs).clone(", "(cs).to_vec("] {
        assert!(!user.contains(whole), "a range op copies its whole source on native: `{whole}` (#3397)\n{user}");
    }
    for &(op, _) in RANGE_OPS {
        let sites = call_sites(&user, op);
        assert!(
            sites.len() >= 2 || (sites.is_empty() && FUSED.contains(&op)),
            "list.{op}: expected one runtime call in `probe` and one in `__almide_main`, found {}",
            sites.len()
        );
        for (call, arg) in sites {
            assert!(
                !arg.contains(".clone(") && !arg.contains(".to_vec(") && !arg.contains(".to_owned("),
                "list.{op} clones its source on native: `{call}{arg}` (#3397)"
            );
        }
    }

    let run = Command::new(almide()).args(["run", src.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    let want: Vec<String> = EXPECTED.iter().map(i64::to_string).collect();
    let want = want.join(" ");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![want.as_str(), want.as_str(), "a", "a", "b", "c", "aabc"],
        "native run disagrees:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

use almide_codegen::owned_source::owned_twins;

const TWIN_EXTRA: &[&str] = &["find"];

const POINT_EDITS: &[&str] = &["set", "swap"];

fn stdlib_return_type(op: &str) -> String {
    let src = std::fs::read_to_string(format!("{}/stdlib/list.almd", root())).unwrap();
    let head = format!("fn {op}");
    let line = src.lines().find(|l| l.starts_with(&head) && l[head.len()..].starts_with(['[', '(']))
        .unwrap_or_else(|| panic!("stdlib/list.almd has no `{head}`"));
    line.rsplit("->").next().unwrap().trim_end_matches("= _").trim().to_string()
}

#[test]
fn every_sub_list_range_op_has_an_owned_twin_that_takes_the_source_by_value() {
    let list_twins: Vec<(&str, &str)> = owned_twins()
        .filter(|(b, _)| b.starts_with("almide_rt_list_"))
        .collect();
    let twin_ops: Vec<&str> = list_twins.iter()
        .map(|(b, _)| b.strip_prefix("almide_rt_list_").unwrap())
        .collect();
    for &(op, _) in RANGE_OPS {
        let sub_list = stdlib_return_type(op) == "List[A]";
        let want = sub_list || TWIN_EXTRA.contains(&op);
        assert_eq!(
            twin_ops.contains(&op), want,
            "list.{op} (returns `{}`): an owned twin is {} by the family rule (#3398)",
            stdlib_return_type(op), if want { "required" } else { "not expected" }
        );
    }
    let src = std::fs::read_to_string(format!("{}/runtime/rs/src/list.rs", root())).unwrap();
    for (borrowed, owned) in list_twins {
        assert_eq!(*owned, format!("{borrowed}_owned"), "the twin of {borrowed} is named `{borrowed}_owned`");
        let op = borrowed.strip_prefix("almide_rt_list_").unwrap();
        assert!(
            RANGE_OPS.iter().any(|(o, _)| *o == op) || POINT_EDITS.contains(&op),
            "{borrowed} has a twin but is neither a RANGE op nor a point edit"
        );
        let head = format!("pub fn {owned}");
        let line = src.lines().find(|l| l.starts_with(&head) && l[head.len()..].starts_with(['<', '(']))
            .unwrap_or_else(|| panic!("runtime/rs/src/list.rs has no `{head}`"));
        let first = line[line.find('(').unwrap() + 1..].split(',').next().unwrap();
        assert!(
            first.contains(": AlmideList<") && !first.contains('&'),
            "{owned} must take its source by value (`mut xs: AlmideList<T>`), not `{first}`"
        );
    }
}

fn last_use_program() -> String {
    "fn is_a(s: String) -> Bool = s == \"a\"\n\
     \n\
     fn mk() -> List[String] = [\"a\", \"a\", \"b\", \"c\"]\n\
     \n\
     fn by_drop(xs: List[String], acc: Int) -> Int =\n\
     \x20 match xs {\n\
     \x20   [] => acc,\n\
     \x20   [x, ..] => by_drop(list.drop(xs, 1), acc + string.len(x)),\n\
     \x20 }\n\
     \n\
     fn by_rest(xs: List[String], acc: Int) -> Int =\n\
     \x20 match xs {\n\
     \x20   [] => acc,\n\
     \x20   [x, ..rest] => by_rest(rest, acc + string.len(x)),\n\
     \x20 }\n\
     \n\
     effect fn main() -> Unit = {\n\
     \x20 let s_take = mk()\n  let s_drop = mk()\n  let s_take_while = mk()\n  let s_drop_while = mk()\n\
     \x20 let s_find = mk()\n  let s_slice = mk()\n  let s_take_end = mk()\n  let s_drop_end = mk()\n\
     \x20 let s_set = mk()\n  let s_swap = mk()\n\
     \x20 let n = list.len(s_take) + list.len(s_drop) + list.len(s_take_while) + list.len(s_drop_while)\n\
     \x20   + list.len(s_find) + list.len(s_slice) + list.len(s_take_end) + list.len(s_drop_end)\n\
     \x20   + list.len(s_set) + list.len(s_swap)\n\
     \x20 let r = [\n\
     \x20   list.len(list.take(s_take, 2)),\n\
     \x20   list.len(list.drop(s_drop, 1)),\n\
     \x20   list.len(list.take_while(s_take_while, is_a)),\n\
     \x20   list.len(list.drop_while(s_drop_while, is_a)),\n\
     \x20   string.len(list.find(s_find, (s) => s == \"b\" or s == \"zz\") ?? \"\"),\n\
     \x20   list.len(list.slice(s_slice, 1, 3)),\n\
     \x20   list.len(list.take_end(s_take_end, 3)),\n\
     \x20   list.len(list.drop_end(s_drop_end, 3)),\n\
     \x20   list.len(list.set(s_set, 0, \"z\")),\n\
     \x20   list.len(list.swap(s_swap, 0, 1)),\n\
     \x20 ]\n\
     \x20 let both = mk()\n\
     \x20 let kept = list.take(both, 1)\n\
     \x20 let moved = list.drop(both, 1)\n\
     \x20 println(list.join(list.map(r, (k) => int.to_string(k)), \" \"))\n\
     \x20 println(\"${n} ${list.join(kept, \"\")} ${list.join(moved, \"\")} ${by_drop(mk(), 0)} ${by_rest(mk(), 0)}\")\n\
     }\n"
        .to_string()
}

fn emit_rust(name: &str, src: &str) -> (tempfile::TempDir, std::path::PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, src).unwrap();
    let out = Command::new(almide()).args([path.to_str().unwrap(), "--target", "rust"]).output().unwrap();
    assert!(out.status.success(), "emit failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let rust = String::from_utf8_lossy(&out.stdout).to_string();
    (dir, path, rust)
}

fn fn_body<'a>(rust: &'a str, name: &str) -> &'a str {
    let head = format!("pub fn {name}(");
    let i = rust.find(&head).unwrap_or_else(|| panic!("the emitted Rust lost `{head}`"));
    rust[i..].split("\n}\n").next().unwrap()
}

#[test]
fn a_range_op_at_its_sources_last_use_moves_it_into_the_owned_twin() {
    let (_dir, src, rust) = emit_rust("last_use.almd", &last_use_program());
    let main = fn_body(&rust, "__almide_main");
    for (_, owned) in owned_twins().filter(|(b, _)| b.starts_with("almide_rt_list_")) {
        let op = owned.strip_prefix("almide_rt_list_").unwrap().strip_suffix("_owned").unwrap();
        let moved = format!("{owned}(s_{op}");
        let fused_borrow = op == "find" && main.contains(&format!("(s_{op}).iter().find(")) && main.contains("}).cloned()");
        assert!(
            main.contains(&moved) || fused_borrow,
            "list.{op} at the last use of its source does not move it: expected `{moved}` (#3398)\n{main}"
        );
        for copy in [format!("s_{op}.clone("), format!("s_{op}.to_vec(")] {
            assert!(!main.contains(&copy), "list.{op} copies a source it could move: `{copy}`\n{main}");
        }
    }
    assert!(main.contains("almide_rt_list_take(&both"), "a source read again must stay borrowed\n{main}");
    assert!(main.contains("almide_rt_list_drop_owned(both"), "the source's last use must move it\n{main}");
    for f in ["by_drop", "by_rest"] {
        let body = fn_body(&rust, f);
        assert!(
            body.contains("almide_rt_list_drop_owned(xs, 1i64)"),
            "`{f}` clones the kept elements of its loop param per iteration instead of moving them (#3398)\n{body}"
        );
    }

    let run = Command::new(almide()).args(["run", src.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).lines().collect::<Vec<_>>(),
        vec!["2 3 2 2 1 2 3 1 4 4", "40 a abc 4 4"],
        "native run disagrees:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

fn scalar_later_arg_program() -> String {
    "fn walk(xs: List[List[Int]], k: Int) -> Int =\n\
     \x20 if list.len(xs) == 0 then k else walk(list.slice(xs, 1, list.len(xs)), k + 1)\n\
     \n\
     fn mk() -> List[List[Int]] = list.map(list.range(0, 6), (i) => [i, i])\n\
     \n\
     effect fn main() -> Unit = {\n\
     \x20 let dead = mk()\n\
     \x20 let d = list.take(dead, if list.is_empty(dead) then 0 else list.len(dead) - 2)\n\
     \x20 let kept = mk()\n\
     \x20 let k = list.slice(kept, 1, list.len(kept))\n\
     \x20 let other = mk()\n\
     \x20 let o = list.slice(other, 1, list.len(list.reverse(other)))\n\
     \x20 println(\"${walk(mk(), 0)} ${list.len(d)} ${list.len(k)} ${list.len(kept)} ${list.len(o)}\")\n\
     }\n"
        .to_string()
}

#[test]
fn a_scalar_read_of_the_source_in_a_later_argument_still_lets_it_move() {
    let (_dir, src, rust) = emit_rust("scalar_later_arg.almd", &scalar_later_arg_program());
    let walk = fn_body(&rust, "walk");
    assert!(
        walk.contains("almide_rt_list_slice_owned(xs, 1i64, "),
        "the loop param of `walk` is dead after `list.slice(xs, 1, list.len(xs))` but is not moved (#3519)\n{walk}"
    );
    assert!(!walk.contains("almide_rt_list_slice(&xs"), "`walk` still clones the kept elements (#3519)\n{walk}");
    let main = fn_body(&rust, "__almide_main");
    assert!(main.contains("almide_rt_list_take_owned(dead, "), "a dead local read by `list.len` in a later argument is not moved (#3519)\n{main}");
    assert!(main.contains("almide_rt_list_slice(&kept, 1i64, "), "a source read again after the call must stay borrowed\n{main}");
    assert!(!main.contains("almide_rt_list_slice_owned(kept"), "a source read again after the call is moved\n{main}");
    assert!(main.contains("almide_rt_list_slice(&other, "), "a later argument that is not a scalar read of the source must keep the borrow\n{main}");

    let run = Command::new(almide()).args(["run", src.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "6 4 5 6 5",
        "native run disagrees:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn perf_tail_recursion_moves_instead_of_cloning() {
    if Command::new("rustc").arg("--version").output().is_err() {
        eprintln!("skip: rustc unavailable");
        return;
    }
    let src = "import env\n\
        \n\
        fn moved(xs: List[List[Int]], acc: Int) -> Int =\n\
        \x20 match xs {\n\
        \x20   [] => acc,\n\
        \x20   [x, ..] => moved(list.drop(xs, 1), acc + list.len(x)),\n\
        \x20 }\n\
        \n\
        fn kept(xs: List[List[Int]], acc: Int) -> Int =\n\
        \x20 match xs {\n\
        \x20   [] => acc,\n\
        \x20   [x, ..] => kept(list.drop(xs, 1), acc + list.len(x) + (if list.is_empty(xs) then 1 else 0)),\n\
        \x20 }\n\
        \n\
        effect fn main() -> Unit = {\n\
        \x20 let xs = list.map(list.range(0, 2000), (i) => list.range(i, i + 64))\n\
        \x20 let t0 = datetime.now_ms()\n\
        \x20 let a = moved(xs, 0) + moved(xs, 0) + moved(xs, 0) + moved(xs, 0) + moved(xs, 0)\n\
        \x20 let t1 = datetime.now_ms()\n\
        \x20 let b = kept(xs, 0) + kept(xs, 0) + kept(xs, 0) + kept(xs, 0) + kept(xs, 0)\n\
        \x20 let t2 = datetime.now_ms()\n\
        \x20 println(\"${a} ${b} ${t1 - t0} ${t2 - t1}\")\n\
        }\n";
    let (dir, _path, rust) = emit_rust("tail_perf.almd", src);
    assert!(fn_body(&rust, "moved").contains("almide_rt_list_drop_owned(xs, 1i64)"), "the moved shape lost its move");
    assert!(fn_body(&rust, "kept").contains("almide_rt_list_drop(&xs, 1i64)"), "the control no longer borrows");
    let rs = dir.path().join("tail_perf.rs");
    std::fs::write(&rs, &rust).unwrap();
    let bin = dir.path().join("tail_perf");
    let rustc = Command::new("rustc")
        .args(["--edition", "2021", "-O", "-A", "warnings", "-o"])
        .arg(&bin)
        .arg(&rs)
        .output()
        .unwrap();
    assert!(rustc.status.success(), "the emitted Rust does not compile:\n{}", String::from_utf8_lossy(&rustc.stderr));
    let run = Command::new(&bin).output().unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    let f: Vec<i64> = stdout.split_whitespace().map(|w| w.parse().unwrap()).collect();
    assert_eq!(f.len(), 4, "unexpected output: {stdout}\n{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!((f[0], f[1]), (640000, 640000), "the two shapes disagree on the sum");
    let (moved_ms, kept_ms) = (f[2], f[3]);
    assert!(
        moved_ms * 5 <= kept_ms.max(1),
        "moving the source at its last use is not faster than cloning its elements: \
         moved {moved_ms} ms vs kept {kept_ms} ms (#3398)"
    );
}

const SELECTED_SOURCE_OPS: &[(&str, &str)] = &[
    ("take", "list.len(list.take(SRC, 2))"),
    ("drop", "list.len(list.drop(SRC, 1))"),
    ("take_while", "list.len(list.take_while(SRC, is_a))"),
    ("drop_while", "list.len(list.drop_while(SRC, is_a))"),
    ("find", "string.len(list.find(SRC, (s) => s == \"b\") ?? \"\")"),
    ("slice", "list.len(list.slice(SRC, 1, 3))"),
    ("take_end", "list.len(list.take_end(SRC, 3))"),
    ("drop_end", "list.len(list.drop_end(SRC, 3))"),
    ("set", "list.len(list.set(SRC, 0, \"z\"))"),
    ("swap", "list.len(list.swap(SRC, 0, 1))"),
];

#[test]
fn a_source_a_selection_still_borrows_is_not_moved_into_the_owned_twin() {
    let twins: Vec<String> = owned_twins()
        .filter_map(|(b, _)| b.strip_prefix("almide_rt_list_").map(str::to_string))
        .collect();
    for op in &twins {
        assert!(
            SELECTED_SOURCE_OPS.iter().any(|(o, _)| o == op),
            "list.{op} has an owned twin but no row in SELECTED_SOURCE_OPS (#3870)"
        );
    }
    let mut fns = String::new();
    let mut main = String::new();
    for (op, call) in SELECTED_SOURCE_OPS {
        let call = call.replace("SRC", "xs");
        fns += &format!(
            "fn sel_{op}() -> String = {{\n  let xs = mk()\n  let a = if list.contains([1], 5) then xs else xs\n  let n = {call}\n  \"{op} ${{list.len(a)}} ${{n}}\"\n}}\n\n"
        );
        main += &format!("  println(sel_{op}())\n");
    }
    let src = format!(
        "fn is_a(s: String) -> Bool = s == \"a\"\n\nfn mk() -> List[String] = [\"a\", \"a\", \"b\", \"c\"]\n\n{fns}effect fn main() -> Unit = {{\n{main}}}\n"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selected_source.almd");
    std::fs::write(&path, &src).unwrap();
    let run = Command::new(almide()).args(["run", path.to_str().unwrap()]).output().unwrap();
    assert!(
        run.status.success(),
        "a source chosen by a live selection was moved (#3870):\n{}\n{src}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).lines().collect::<Vec<_>>(),
        vec!["take 4 2", "drop 4 3", "take_while 4 2", "drop_while 4 2", "find 4 1", "slice 4 2", "take_end 4 3", "drop_end 4 1", "set 4 4", "swap 4 4"],
        "native run disagrees"
    );
}
