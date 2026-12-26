use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use almide::ast::{visit_expr, Decl, Expr, ExprKind, Stmt};
use almide::lexer::Lexer;
use almide::parser::Parser;

const DIGITS: &str = "one frame per decimal digit of an Int (n / 10 per level): at most 19";
const JSON_NESTING: &str = "one frame per level of array/object nesting in the JSON text, not per element";
const TOML_NESTING: &str = "one frame per level of array/inline-table nesting in the TOML text, not per element; refused past 1000";
const VALUE_NESTING: &str = "one frame per level of array/object nesting in the Value, not per element";
const PATH_SEGMENTS: &str = "one frame per segment of the JSON path, not per element of the document";
const DIR_DEPTH: &str = "one frame per directory level / path segment, not per directory entry";
const ARENA_DOUBLING: &str =
    "one frame per doubling of the backtracking arena: log2 of its final size, not the input's length";
const PATTERN_NESTING: &str =
    "a few frames per level of group nesting in the PATTERN text, not per input character, piece or repetition count; regex.new refuses nesting past 250 (C-395)";

const HALVING: &str = "one frame per halving of the list (n / 2 per level): log2 of its length, at most 63";

const NEXT_TURN: &str = "the call sits in the closure that starts the next turn, which the runner calls from its own loop after this turn has returned: one frame";

const BOUNDED: &[(&str, &str, &str, &str)] = &[
    ("bytes.almd", "merge_sort_with", "merge_sort_with", HALVING),
    ("env.almd", "__step_loop", "__step_loop", NEXT_TURN),
    ("http.almd", "__step_loop", "__step_loop", NEXT_TURN),
    ("datetime_format.almd", "__iso_digits", "__iso_digits", DIGITS),
    ("float_to_string.almd", "__sf_pow10_small", "__sf_pow10_small",
        "called only with j < 9 (`__sf_pow10_loop` takes 10^9 steps above that): at most 8 frames"),
    ("fs_walk.almd", "__walk_entries", "__walk_into", DIR_DEPTH),
    ("fs_walk.almd", "__glob_dstar_match", "__glob_segs_match", DIR_DEPTH),
    ("int_to_string.almd", "__itos_fill", "__itos_fill", DIGITS),
    ("int_to_string.almd", "__itos_fill_neg", "__itos_fill_neg", DIGITS),
    ("io_read_n_bytes.almd", "__read_n_chunked", "__read_n_chunked",
        "one frame per 64 MiB chunk of the requested length"),
    ("json_parse.almd", "__jp_array", "__jp_value", JSON_NESTING),
    ("json_parse.almd", "__jp_object", "__jp_value", JSON_NESTING),
    ("toml.almd", "__tm_array", "__tm_value", TOML_NESTING),
    ("toml.almd", "__tm_inline", "__tm_keyval", TOML_NESTING),
    ("toml.almd", "__tm_keyval", "__tm_value", TOML_NESTING),
    ("json_path.almd", "__jpr_items", "json_path_rm_go", PATH_SEGMENTS),
    ("json_path.almd", "__jpr_pairs", "json_path_rm_go", PATH_SEGMENTS),
    ("json_path.almd", "json_path_rm_field", "__jpr_pairs", PATH_SEGMENTS),
    ("json_path.almd", "json_path_rm_index", "__jpr_items", PATH_SEGMENTS),
    ("list.almd", "__fallible_sort_with", "__fallible_sort_with", HALVING),
    ("list.almd", "sort_with", "sort_with", HALVING),
    ("list_to_string.almd", "__lts_fill_digits", "__lts_fill_digits", DIGITS),
    ("list_to_string.almd", "__lts_fill_neg", "__lts_fill_neg", DIGITS),
    ("map_to_string.almd", "__mts_fill_digits", "__mts_fill_digits", DIGITS),
    ("map_to_string.almd", "__mts_fill_neg", "__mts_fill_neg", DIGITS),
    ("option_to_string_li.almd", "__otsli_fill_digits", "__otsli_fill_digits", DIGITS),
    ("option_to_string_li.almd", "__otsli_fill_neg", "__otsli_fill_neg", DIGITS),
    ("option_to_string_msi.almd", "__omsi_fill_digits", "__omsi_fill_digits", DIGITS),
    ("option_to_string_msi.almd", "__omsi_fill_neg", "__omsi_fill_neg", DIGITS),
    ("option_to_string_nested.almd", "__onest_fill_digits", "__onest_fill_digits", DIGITS),
    ("option_to_string_nested.almd", "__onest_fill_neg", "__onest_fill_neg", DIGITS),
    ("regex_engine.almd", "__rx_ngroups", "__rx_ngroups",
        "one frame per capture group written in the pattern text, not per input character"),
    ("regex_engine.almd", "__rx_grow", "__rx_drive", ARENA_DOUBLING),
    ("regex_engine.almd", "__rx_c_alts", "__rx_c_seq", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_c_copy", "__rx_c_alts", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_c_seq", "__rx_c_piece", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_c_counted", "__rx_c_alts", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_ck_arms", "__rx_ck_seq", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_ck_piece", "__rx_ck_arms", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_ck_seq", "__rx_ck_piece", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_regrow", "__rx_pike_run",
        "one frame per quadrupling of a Pike VM buffer (stack, thread table, visited set): log4 of its final size, not the input's length"),
    ("regex_engine.almd", "__rx_null_alts", "__rx_null_seq", PATTERN_NESTING),
    ("regex_engine.almd", "__rx_null_seq", "__rx_null_piece", PATTERN_NESTING),
    ("result_to_string.almd", "__rts_fill_digits", "__rts_fill_digits", DIGITS),
    ("result_to_string.almd", "__rts_fill_neg", "__rts_fill_neg", DIGITS),
    ("set_to_string.almd", "__sts_fill_digits", "__sts_fill_digits", DIGITS),
    ("set_to_string.almd", "__sts_fill_neg", "__sts_fill_neg", DIGITS),
    ("string.almd", "merge_sort_with", "merge_sort_with", HALVING),
    ("value_core.almd", "__varr_eq", "value_eq", VALUE_NESTING),
    ("value.almd", "__set_steps", "__set_steps", PATH_SEGMENTS),
    ("value.almd", "__remove_steps", "__remove_steps", PATH_SEGMENTS),
    ("value.almd", "__nests_past", "__nests_past", VALUE_NESTING),
    ("value_core.almd", "__vobj_eq", "value_eq", VALUE_NESTING),
    ("value_core.almd", "__drop_value", "__vdrop_arr", VALUE_NESTING),
    ("value_core.almd", "__drop_value", "__vdrop_obj", VALUE_NESTING),
    ("value_core.almd", "__vdrop_arr", "__drop_value", VALUE_NESTING),
    ("value_core.almd", "__vdrop_obj", "__drop_value", VALUE_NESTING),
    ("value_core.almd", "__vstr_arr", "value_stringify", VALUE_NESTING),
    ("value_core.almd", "__vstr_obj", "value_stringify", VALUE_NESTING),
    ("value_core.almd", "value_stringify", "__vstr_arr", VALUE_NESTING),
    ("value_core.almd", "value_stringify", "__vstr_obj", VALUE_NESTING),
    ("value_core.almd", "__vsp_arr", "json_stringify_pretty_at", VALUE_NESTING),
    ("value_core.almd", "__vsp_obj", "json_stringify_pretty_at", VALUE_NESTING),
    ("value_core.almd", "json_stringify_pretty_at", "__vsp_arr", VALUE_NESTING),
    ("value_core.almd", "json_stringify_pretty_at", "__vsp_obj", VALUE_NESTING),
];

fn tail_positions(e: &Expr, out: &mut HashSet<*const Expr>) {
    out.insert(e as *const Expr);
    match &e.kind {
        ExprKind::If { then, else_, .. } | ExprKind::IfLet { then, else_, .. } => {
            tail_positions(then, out);
            tail_positions(else_, out);
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                tail_positions(&arm.body, out);
            }
        }
        ExprKind::Block { stmts, expr } => {
            for stmt in stmts {
                if let Stmt::Guard { else_, .. } | Stmt::GuardLet { else_, .. } = stmt {
                    tail_positions(else_, out);
                }
            }
            if let Some(last) = expr {
                tail_positions(last, out);
            }
        }
        ExprKind::Pipe { right, .. } => tail_positions(right, out),
        ExprKind::Paren { expr } | ExprKind::TypeAscription { expr, .. } => tail_positions(expr, out),
        _ => {}
    }
}

fn local_calls(body: &Expr, names: &BTreeSet<&'static str>) -> Vec<(&'static str, *const Expr)> {
    let mut out = Vec::new();
    visit_expr(body, &mut |e| match &e.kind {
        ExprKind::Call { callee, .. } => {
            if let ExprKind::Ident { name } = &callee.kind
                && names.contains(name.as_str())
            {
                out.push((name.as_str(), e as *const Expr));
            }
        }
        ExprKind::Pipe { right, .. } => {
            if let ExprKind::Ident { name } = &right.kind
                && names.contains(name.as_str())
            {
                out.push((name.as_str(), &**right as *const Expr));
            }
        }
        _ => {}
    });
    out
}

fn components(graph: &BTreeMap<&'static str, BTreeSet<&'static str>>) -> Vec<BTreeSet<&'static str>> {
    struct St<'g> {
        graph: &'g BTreeMap<&'static str, BTreeSet<&'static str>>,
        index: BTreeMap<&'static str, usize>,
        low: BTreeMap<&'static str, usize>,
        stack: Vec<&'static str>,
        on_stack: BTreeSet<&'static str>,
        next: usize,
        out: Vec<BTreeSet<&'static str>>,
    }
    fn strong(st: &mut St, v: &'static str) {
        st.index.insert(v, st.next);
        st.low.insert(v, st.next);
        st.next += 1;
        st.stack.push(v);
        st.on_stack.insert(v);
        let succs: Vec<&'static str> = st.graph.get(v).map(|s| s.iter().copied().collect()).unwrap_or_default();
        for w in succs {
            if !st.index.contains_key(w) {
                strong(st, w);
                let lw = st.low[w];
                let lv = st.low[v];
                st.low.insert(v, lv.min(lw));
            } else if st.on_stack.contains(w) {
                let iw = st.index[w];
                let lv = st.low[v];
                st.low.insert(v, lv.min(iw));
            }
        }
        if st.low[v] == st.index[v] {
            let mut comp = BTreeSet::new();
            while let Some(w) = st.stack.pop() {
                st.on_stack.remove(w);
                comp.insert(w);
                if w == v {
                    break;
                }
            }
            st.out.push(comp);
        }
    }
    let mut st = St {
        graph,
        index: BTreeMap::new(),
        low: BTreeMap::new(),
        stack: Vec::new(),
        on_stack: BTreeSet::new(),
        next: 0,
        out: Vec::new(),
    };
    for &v in graph.keys() {
        if !st.index.contains_key(v) {
            strong(&mut st, v);
        }
    }
    st.out
}

fn non_tail_recursive_calls(file: &str, source: &str) -> BTreeSet<(&'static str, &'static str)> {
    let tokens = Lexer::tokenize(source);
    let mut parser = Parser::new(tokens);
    let program = parser.parse().unwrap_or_else(|e| panic!("{file}: parse failed: {e:?}"));
    assert!(parser.errors.is_empty(), "{file}: parsed only via error recovery");

    let fns: Vec<(&'static str, &Expr)> = program
        .decls
        .iter()
        .filter_map(|d| match d {
            Decl::Fn { name, body: Some(body), .. } => Some((name.as_str(), body)),
            _ => None,
        })
        .collect();
    let names: BTreeSet<&'static str> = fns.iter().map(|(n, _)| *n).collect();

    let mut graph: BTreeMap<&'static str, BTreeSet<&'static str>> = BTreeMap::new();
    let mut sites: BTreeMap<&'static str, Vec<(&'static str, bool)>> = BTreeMap::new();
    for (name, body) in &fns {
        let mut tail = HashSet::new();
        tail_positions(body, &mut tail);
        let calls: Vec<(&'static str, bool)> = local_calls(body, &names)
            .into_iter()
            .map(|(callee, node)| (callee, tail.contains(&node)))
            .collect();
        graph.entry(name).or_default().extend(calls.iter().map(|(c, _)| *c));
        sites.entry(name).or_default().extend(calls);
    }

    let mut found = BTreeSet::new();
    for comp in components(&graph) {
        for f in &comp {
            for (callee, is_tail) in &sites[f] {
                if comp.contains(callee) && !is_tail {
                    found.insert((*f, *callee));
                }
            }
        }
    }
    found
}

#[test]
fn stdlib_recursion_depth_is_bounded_or_declared() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("stdlib/ dir missing")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "almd"))
        .collect();
    files.sort();
    assert!(files.len() > 100, "expected the full stdlib sweep, got {}", files.len());

    let mut found: BTreeSet<(String, &'static str, &'static str)> = BTreeSet::new();
    for path in &files {
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        let source = std::fs::read_to_string(path).expect("read stdlib file");
        for (f, callee) in non_tail_recursive_calls(&file, &source) {
            found.insert((file.clone(), f, callee));
        }
    }

    let declared: BTreeSet<(String, &'static str, &'static str)> =
        BOUNDED.iter().map(|(file, f, callee, _)| (file.to_string(), *f, *callee)).collect();
    assert_eq!(declared.len(), BOUNDED.len(), "BOUNDED lists a call twice");

    let undeclared: Vec<_> = found.difference(&declared).collect();
    assert!(
        undeclared.is_empty(),
        "non-tail recursion in the self-hosted stdlib with no stated depth bound:\n{}\n\n\
         Each of these calls keeps its caller's frame alive, so the depth is the number of \
         times the group recurses. If that number follows the input's length (bytes, \
         elements, repetitions), the function overflows the stack on large inputs — first on \
         wasm, whose stack is far smaller than native's — which is #2291 / #2306. Rewrite it \
         so the recursive call is the last thing the function does (carry the running result \
         in an accumulator parameter), or as a loop that grows its result with `list.push`. \
         If the depth is bounded by something else (digits of an Int, nesting of a document), \
         add the call to BOUNDED in {} with that bound.",
        undeclared.iter().map(|(file, f, c)| format!("  stdlib/{file}: {f} -> {c}")).collect::<Vec<_>>().join("\n"),
        file!(),
    );

    let stale: Vec<_> = declared.difference(&found).collect();
    assert!(
        stale.is_empty(),
        "BOUNDED lists calls that are no longer non-tail recursion — delete these entries \
         (the list only shrinks):\n{}",
        stale.iter().map(|(file, f, c)| format!("  stdlib/{file}: {f} -> {c}")).collect::<Vec<_>>().join("\n"),
    );
}

#[test]
fn detector_classifies_tail_and_non_tail_calls() {
    let source = r#"
fn tail_if(n: Int) -> Int = if n <= 0 then 0 else tail_if(n - 1)

fn tail_match(n: Int, acc: Int) -> Int = match n {
  0 => acc,
  _ => tail_match(n - 1, acc + 1),
}

fn tail_block(n: Int) -> Int = {
  let m = n - 1
  if m <= 0 then 0 else tail_block(m)
}

fn tail_pipe(n: Int) -> Int = if n <= 0 then 0 else (n - 1) |> tail_pipe

fn operand(n: Int) -> Int = if n <= 0 then 0 else 1 + operand(n - 1)

fn let_bound(n: Int) -> Int = if n <= 0 then 0
else {
  let r = let_bound(n - 1)
  r
}

fn subject(n: Int) -> Int = match subject(n - 1) {
  0 => 0,
  r => r,
}

fn argument(n: Int) -> Int = if n <= 0 then 0 else tail_if(argument(n - 1))

fn in_lambda(xs: List[Int]) -> List[Int] = xs |> list.map((x) => in_lambda([x]) |> list.len)

fn mutual_a(n: Int) -> Int = if n <= 0 then 0 else mutual_b(n - 1)

fn mutual_b(n: Int) -> Int = 1 + mutual_a(n)

fn not_recursive(n: Int) -> Int = 1 + tail_if(n)

// The #2291 shape, verbatim before the fix.
fn __cp_count(base: Int, n: Int) -> Int = if n <= 0 then 0
else {
  let b = prim.load8(base)
  let step = if b / 64 == 2 then 0 else 1
  let rest = __cp_count(base + 1, n - 1)
  step + rest
}

// The #2306 shape, verbatim before the fix.
fn iterate[T](seed: T, f: (T) -> T, n: Int) -> List[T] = if n <= 0 then []
else [seed] + iterate(f(seed), f, n - 1)
"#;
    let found = non_tail_recursive_calls("detector_fixture", source);
    let expected: BTreeSet<(&str, &str)> = [
        ("operand", "operand"),
        ("let_bound", "let_bound"),
        ("subject", "subject"),
        ("argument", "argument"),
        ("in_lambda", "in_lambda"),
        ("mutual_b", "mutual_a"),
        ("__cp_count", "__cp_count"),
        ("iterate", "iterate"),
    ]
    .into_iter()
    .collect();
    assert_eq!(found, expected);
}
