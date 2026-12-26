use crate::render_native_loops::{assigned_var, indent_of, is_note, is_var, let_parts};

const FLIP: &str = "almide_list_flip";

pub(crate) fn runtime_items(bodies: &str) -> Result<Vec<&'static str>, String> {
    match bodies.contains(&format!("{FLIP}(")) {
        true => crate::native_floor::runtime_items_named_by(FLIP),
        false => Ok(Vec::new()),
    }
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
        format!("    if {lo} < 0 || {hi} as usize >= {list}.len() {{ almide_oob() }}"),
        format!("    let rounds: i64 = {FLIP}(&mut {list}[{lo} as usize..{hi} as usize + 1]);"),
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
    use super::{checked_once_swaps, runtime_items};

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
        assert_eq!(got.matches("almide_oob()").count(), 1, "{got}");
        assert!(got.contains("    if v1 < v2 {\n        if v1 < 0 || v2 as usize >= v0_w.len() { almide_oob() }\n"), "{got}");
        assert!(got.contains("almide_list_flip(&mut v0_w[v1 as usize..v2 as usize + 1])"), "{got}");
        assert!(!got.contains("loop {") && !got.contains("almide_idx_"), "{got}");
        assert!(got.ends_with("    }\n    v3 = v1;\n}\n"), "{got}");
    }

    #[test]
    fn a_swap_inside_another_loop_is_found() {
        let got = checked_once_swaps(format!("    loop {{\n{}\n    }}\n", SWAP.lines().map(|l| format!("        {l}")).collect::<Vec<_>>().join("\n")));
        assert_eq!(got.matches("loop {").count(), 1, "{got}");
        assert_eq!(got.matches("almide_oob()").count(), 1, "{got}");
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
    }
}
