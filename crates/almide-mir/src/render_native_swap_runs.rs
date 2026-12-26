use crate::render_native_loops::{assigned_var, indent_of, is_note, is_var, let_parts};

const FLIP: &str = "almide_list_flip";
const COPY_LONG: &str = "almide_list_copy_long";
const SHORT_COPY: i64 = 512;

pub(crate) fn runtime_items(bodies: &str) -> Result<Vec<&'static str>, String> {
    let named: Vec<&str> = [FLIP, COPY_LONG].into_iter().filter(|f| bodies.contains(&format!("{f}("))).collect();
    match named.is_empty() {
        true => Ok(Vec::new()),
        false => crate::native_floor::runtime_items_named_by(&named.join(" ")),
    }
}

pub(crate) fn long_copies(out: String) -> String {
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let mut at = 0;
    while let Some(s) = (at..lines.len()).find(|&i| copied_rounds(&lines[i]).is_some()) {
        at = s + 1;
        let Some(e) = close_of(&lines, s) else { continue };
        let Some(test) = long_copy(&lines[s..e]) else { continue };
        let pad = " ".repeat(indent_of(&lines[s]));
        lines[s] = format!("{pad}{test} else {{ {}", lines[s].trim());
        lines[e] = format!("{pad}}} }}");
        at = e + 1;
    }
    let mut s = lines.join("\n");
    if out.ends_with('\n') {
        s.push('\n');
    }
    s
}

fn copied_rounds(l: &str) -> Option<(&str, &str)> {
    let (at, n) = l.trim().strip_prefix("for ")?.strip_suffix(" {")?.split_once(" in 0i64..")?;
    (is_var(at) && is_var(n)).then_some((at, n))
}

fn long_copy(round: &[String]) -> Option<String> {
    let (at, n) = copied_rounds(&round[0])?;
    let body: Vec<&str> = round[1..].iter().map(|l| l.trim()).filter(|l| !is_note(l)).collect();
    let [read, write] = body.as_slice() else { return None };
    let (held, "i64", get) = let_parts(read)? else { return None };
    let from = get.strip_prefix("almide_idx_get(")?.strip_suffix(&format!(", {at})"))?;
    let to = write.strip_prefix("almide_idx_set(")?.strip_suffix(&format!(", {at}, {held});"))?;
    let owner = |s: &str| is_var(s.strip_suffix("_w").or_else(|| s.strip_suffix("_r")).unwrap_or(s));
    (owner(from) && to.ends_with("_w") && owner(to) && from != to).then(|| {
        format!("if {n} > {SHORT_COPY} && {COPY_LONG}({to}, {from}, {n}) {{}}")
    })
}

struct SwapRun {
    list: String,
    lo: String,
    hi: String,
}

pub(crate) fn checked_once_swaps(out: String) -> String {
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let mut at = 0;
    while let Some(s) = (at..lines.len()).find(|&i| lines[i].trim() == "loop {") {
        at = s + 1;
        let Some(e) = close_of(&lines, s) else { continue };
        if let Some(run) = swap_run(&lines[s + 1..e]) {
            let walk = walk_of(&run, indent_of(&lines[s]));
            at = s + walk.len();
            lines.splice(s..=e, walk);
        }
    }
    let mut s = lines.join("\n");
    if out.ends_with('\n') {
        s.push('\n');
    }
    s
}

fn close_of(lines: &[String], s: usize) -> Option<usize> {
    let ind = indent_of(&lines[s]);
    (s + 1..lines.len()).find(|&k| indent_of(&lines[k]) == ind && lines[k].trim() == "}")
}

fn swap_run(body: &[String]) -> Option<SwapRun> {
    let body: Vec<&str> = body.iter().map(|l| l.trim()).filter(|l| !is_note(l)).collect();
    let [cond, leave, first, last, front, back, steps @ ..] = body.as_slice() else { return None };
    let [up_one, up_sum, up_set, down_one, down_diff, down_set] = steps else { return None };
    let (more, "bool", test) = let_parts(cond)? else { return None };
    let (lo, hi) = test.split_once(" < ")?;
    let (list, _) = first.split_once("almide_idx_get(")?.1.split_once(", ")?;
    let owner = list.strip_suffix("_w")?;
    let (held, "i64", read_lo) = let_parts(first)? else { return None };
    let (other, "i64", read_hi) = let_parts(last)? else { return None };
    let shape = [lo, hi, owner].into_iter().all(is_var)
        && lo != hi
        && *leave == format!("if !{more} {{ break; }}")
        && read_lo == format!("almide_idx_get({list}, {lo})")
        && read_hi == format!("almide_idx_get({list}, {hi})")
        && *front == format!("almide_idx_set({list}, {lo}, {other});")
        && *back == format!("almide_idx_set({list}, {hi}, {held});")
        && steps_by_one([up_one, up_sum, up_set], lo, "wrapping_add")
        && steps_by_one([down_one, down_diff, down_set], hi, "wrapping_sub");
    shape.then(|| SwapRun { list: list.to_string(), lo: lo.to_string(), hi: hi.to_string() })
}

fn steps_by_one([one, next, set]: [&str; 3], v: &str, op: &str) -> bool {
    let (Some((unit, "i64", "1i64")), Some((to, "i64", sum))) = (let_parts(one), let_parts(next)) else { return false };
    sum == format!("{v}.{op}({unit})") && assigned_var(set) == Some(v) && set.ends_with(&format!(" = {to};"))
}

fn walk_of(SwapRun { list, lo, hi }: &SwapRun, indent: usize) -> Vec<String> {
    [
        format!("if {lo} < {hi} {{"),
        format!("    let rounds: i64 = {FLIP}({list}, {lo}, {hi}, almide_oob);"),
        format!("    {lo} = {lo}.wrapping_add(rounds);"),
        format!("    {hi} = {hi}.wrapping_sub(rounds);"),
        "}".to_string(),
    ]
    .into_iter()
    .map(|l| format!("{}{l}", " ".repeat(indent)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::{checked_once_swaps, long_copies, runtime_items};

    const SWAP: &str = r#"fn f(mut v0: AlmideList<i64>) {
    let v0_w: &mut [i64] = v0.make_mut();
    loop {
        let v4: bool = v1 < v2;
        if !v4 { break; }
        let mut v5: i64 = almide_idx_get(v0_w, v1);
        let mut v6: i64 = almide_idx_get(v0_w, v2);
        almide_idx_set(v0_w, v1, v6);
        almide_idx_set(v0_w, v2, v5);
        let mut v7: i64 = 1i64;
        let mut v8: i64 = v1.wrapping_add(v7);
        v1 = v8;
        let mut v9: i64 = 1i64;
        let mut v10: i64 = v2.wrapping_sub(v9);
        v2 = v10;
    }
    v3 = v1;
}
"#;

    #[test]
    fn a_swap_from_both_ends_tests_its_range_once() {
        let got = checked_once_swaps(SWAP.to_string());
        assert!(got.contains("    if v1 < v2 {\n        let rounds: i64 = almide_list_flip(v0_w, v1, v2, almide_oob);\n"), "{got}");
        assert!(!got.contains("loop {") && !got.contains("almide_idx_"), "{got}");
        assert!(got.ends_with("    }\n    v3 = v1;\n}\n"), "{got}");
    }

    #[test]
    fn a_swap_inside_another_loop_is_found() {
        let got = checked_once_swaps(format!("    loop {{\n{}\n    }}\n", SWAP.lines().map(|l| format!("        {l}")).collect::<Vec<_>>().join("\n")));
        assert_eq!(got.matches("loop {").count(), 1, "{got}");
        assert_eq!(got.matches("almide_list_flip(").count(), 1, "{got}");
    }

    #[test]
    fn a_loop_that_differs_in_any_line_is_left_alone() {
        for (was, now) in [
            ("v1 < v2;", "v1 <= v2;"),
            ("v1 < v2;", "v1 < v1;"),
            ("if !v4 {", "if !v3 {"),
            ("almide_idx_get(v0_w, v2)", "almide_idx_get(v11_w, v2)"),
            ("almide_idx_set(v0_w, v1, v6);", "almide_idx_set(v0_w, v1, v5);"),
            ("almide_idx_set(v0_w, v2, v5);", "almide_idx_set(v0_w, v1, v5);"),
            ("v7: i64 = 1i64;", "v7: i64 = 2i64;"),
            ("v1.wrapping_add(v7)", "v1.wrapping_sub(v7)"),
            ("v2.wrapping_sub(v9)", "v1.wrapping_sub(v9)"),
            ("        v2 = v10;\n", "        v2 = v8;\n"),
            ("        v2 = v10;\n", "        v2 = v10;\n        v11 = v5;\n"),
            ("        v1 = v8;\n", ""),
        ] {
            let src = SWAP.replace(was, now);
            assert_ne!(src, SWAP, "{was}");
            assert_eq!(checked_once_swaps(src.clone()), src, "{was} -> {now}");
        }
    }

    #[test]
    fn only_a_program_that_flips_carries_the_routine() {
        assert_eq!(runtime_items("fn f() {}"), Ok(Vec::new()));
        let items = runtime_items(&checked_once_swaps(SWAP.to_string())).expect("the routine is a runtime item");
        assert!(items.iter().any(|t| t.contains("pub fn almide_list_flip(")), "{items:?}");
        assert!(!items.iter().any(|t| t.contains("pub fn almide_list_copy_long(")), "{items:?}");
        let items = runtime_items(&long_copies(COPY.to_string())).expect("the copy is a runtime item");
        assert!(items.iter().any(|t| t.contains("pub fn almide_list_copy_long(")), "{items:?}");
    }

    const COPY: &str = "    for v3 in 0i64..v2 {\n        let mut v4: i64 = almide_idx_get(v0_r, v3);\n        almide_idx_set(v1_w, v3, v4);\n    }\n    v5 = v2;\n";

    #[test]
    fn a_long_copy_in_range_goes_out_as_one_and_any_other_keeps_the_loop() {
        let got = long_copies(COPY.to_string());
        assert!(got.starts_with("    if v2 > 512 && almide_list_copy_long(v1_w, v0_r, v2) {} else { for v3 in 0i64..v2 {\n"), "{got}");
        assert!(got.contains("almide_idx_set(v1_w, v3, v4);\n    } }\n    v5 = v2;\n"), "{got}");
        for from in ["v0", "v0_w"] {
            let got = long_copies(COPY.replacen("(v0_r, v3)", &format!("({from}, v3)"), 1));
            assert!(got.contains(&format!("almide_list_copy_long(v1_w, {from}, v2) {{}} else")), "{got}");
        }
    }

    #[test]
    fn a_copy_that_differs_in_any_line_is_left_alone() {
        for (was, now) in [
            ("0i64..v2", "1i64..v2"),
            ("0i64..v2", "0i64..v0_r.len() as i64"),
            ("(v0_r, v3)", "(v1_w, v3)"),
            ("(v0_r, v3)", "(v0_r, v6)"),
            ("(v0_r, v3)", "(&v0, v3)"),
            ("(v1_w, v3, v4)", "(v1, v3, v4)"),
            ("(v1_w, v3, v4)", "(v1_w, v6, v4)"),
            ("(v1_w, v3, v4)", "(v1_w, v3, v6)"),
            ("v4);\n", "v4);\n        v7 = v4;\n"),
        ] {
            let src = COPY.replacen(was, now, 1);
            assert_ne!(src, COPY, "{was}");
            assert_eq!(long_copies(src.clone()), src, "{was} -> {now}");
        }
    }
}
