use crate::render_native_loops::{indent_of, is_var, var_lines};

pub(crate) fn hoisted_slices(out: String) -> String {
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let mut at = 0;
    while let Some(s) = (at..lines.len()).find(|&i| is_opener(&lines[i])) {
        at = s + 1;
        let e = close_of(&lines, s).unwrap_or(s);
        let body: &[String] = lines.get(s + 1..e).unwrap_or(&[]);
        let moving = body.iter().any(|l| l.contains("move ") || l.contains("spawn"));
        let mut binds: Vec<String> = Vec::new();
        let found = if moving { Vec::new() } else { candidates(body) };
        let named = if found.is_empty() { Default::default() } else { var_lines(&lines[s..=e]) };
        for v in found {
            let Some(writes) = only_element_access(&lines[s..=e], &v, named.get(&v).map_or(&[], |at| at.as_slice())) else { continue };
            let pad = " ".repeat(indent_of(&lines[s]));
            let (name, bind) = if writes {
                (format!("{v}_w"), format!("{pad}let {v}_w: &mut [i64] = {v}.make_mut();"))
            } else {
                (format!("{v}_r"), format!("{pad}let {v}_r: &[i64] = &{v};"))
            };
            for l in &mut lines[s + 1..e] {
                *l = l.replace(&format!("almide_idx_get(&{v}, "), &format!("almide_idx_get({name}, "));
                for place in ["&mut ", "&mut *"] {
                    *l = l.replace(&format!("almide_idx_set({place}{v}, "), &format!("almide_idx_set({name}, "));
                }
            }
            binds.push(bind);
        }
        if !binds.is_empty() {
            at += binds.len();
            lines.splice(s..s, binds);
        }
    }
    let mut s = lines.join("\n");
    if out.ends_with('\n') {
        s.push('\n');
    }
    s
}

fn is_opener(l: &str) -> bool {
    let t = l.trim();
    t == "loop {" || (t.starts_with("for ") && t.ends_with(" {"))
}

fn close_of(lines: &[String], s: usize) -> Option<usize> {
    let ind = indent_of(&lines[s]);
    (s + 1..lines.len()).find(|&k| indent_of(&lines[k]) == ind && lines[k].trim() == "}")
}

fn candidates(body: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for l in body {
        for pat in ["almide_idx_get(&", "almide_idx_set(&mut ", "almide_idx_set(&mut *"] {
            let mut rest = l.as_str();
            while let Some(k) = rest.find(pat) {
                rest = &rest[k + pat.len()..];
                let v = rest.split(',').next().unwrap_or("");
                if is_var(v) && !seen.iter().any(|x| x == v) {
                    seen.push(v.to_string());
                }
            }
        }
    }
    seen
}

fn only_element_access(region: &[String], v: &str, named: &[usize]) -> Option<bool> {
    let get = format!("almide_idx_get(&{v}, ");
    let sets = [format!("almide_idx_set(&mut {v}, "), format!("almide_idx_set(&mut *{v}, ")];
    let once = |t: &str| {
        let b = t.as_bytes();
        let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        t.match_indices(v)
            .filter(|(k, _)| (*k == 0 || !word(b[k - 1])) && b.get(k + v.len()).is_none_or(|c| !word(*c)))
            .count()
            == 1
    };
    let mut writes = false;
    for l in named.iter().map(|&i| &region[i]) {
        let t = l.trim();
        let read = t
            .strip_prefix("let mut ")
            .and_then(|r| r.split_once(": i64 = "))
            .is_some_and(|(x, rhs)| is_var(x) && rhs.starts_with(&get) && rhs.ends_with(");"));
        let write = sets.iter().any(|set| t.starts_with(set)) && t.ends_with(");");
        if !(read || write) || !once(t) {
            return None;
        }
        writes |= write;
    }
    Some(writes)
}

#[cfg(test)]
mod tests {
    use super::hoisted_slices;

    const FLIP: &str = "fn f(mut v0: AlmideList<i64>) {\n    let mut v1: i64 = 0i64;\n    loop {\n        let v2: bool = v1 < v3;\n        if !v2 { break; }\n        let mut v4: i64 = almide_idx_get(&v0, v1);\n        almide_idx_set(&mut v0, v1, v4);\n        v1 = v5;\n    }\n}\n";

    #[test]
    fn a_loop_that_writes_a_list_borrows_its_elements_once() {
        let got = hoisted_slices(FLIP.to_string());
        assert!(got.contains("    let v0_w: &mut [i64] = v0.make_mut();\n    loop {\n"), "{got}");
        assert!(got.contains("almide_idx_get(v0_w, v1)") && got.contains("almide_idx_set(v0_w, v1, v4)"), "{got}");
        assert!(!got.contains("&mut v0,"), "{got}");
    }

    #[test]
    fn a_loop_that_only_reads_a_list_borrows_it_shared() {
        let src = "fn f(v0: AlmideList<i64>) {\n    for v1 in 0i64..v3 {\n        let mut v4: i64 = almide_idx_get(&v0, v1);\n        v6 = v4;\n    }\n}\n";
        let got = hoisted_slices(src.to_string());
        assert!(got.contains("    let v0_r: &[i64] = &v0;\n    for v1 in 0i64..v3 {\n"), "{got}");
        assert!(got.contains("almide_idx_get(v0_r, v1)"), "{got}");
    }

    #[test]
    fn any_other_mention_keeps_the_handle() {
        for other in [
            "v0.push(v4);",
            "let mut v9: AlmideList<i64> = v0.clone();",
            "v7 = almd_g(&v0);",
            "let mut v8: i64 = almide_idx_get(&v0, v0);",
            "almide_idx_set(&mut v0, v1, v0.len() as i64);",
        ] {
            let src = FLIP.replace("        v1 = v5;\n", &format!("        {other}\n        v1 = v5;\n"));
            let got = hoisted_slices(src.clone());
            assert!(!got.contains("v0_w") && !got.contains("v0_r"), "{other}: {got}");
        }
    }

    #[test]
    fn the_outermost_loop_that_qualifies_takes_the_slice() {
        let src = "fn f(mut v0: AlmideList<i64>) {\n    loop {\n        if !v2 { break; }\n        for v1 in 0i64..v3 {\n            almide_idx_set(&mut v0, v1, v4);\n        }\n        let mut v6: i64 = almide_idx_get(&v0, v7);\n    }\n}\n";
        let got = hoisted_slices(src.to_string());
        assert_eq!(got.matches("let v0_w").count(), 1, "{got}");
        assert!(got.contains("    let v0_w: &mut [i64] = v0.make_mut();\n    loop {\n"), "{got}");
    }

    #[test]
    fn a_push_in_the_outer_loop_leaves_the_slice_to_the_inner_one() {
        let src = "fn f(mut v0: AlmideList<i64>) {\n    loop {\n        if !v2 { break; }\n        v0.push(v9);\n        for v1 in 0i64..v3 {\n            almide_idx_set(&mut v0, v1, v4);\n        }\n    }\n}\n";
        let got = hoisted_slices(src.to_string());
        assert!(got.contains("        let v0_w: &mut [i64] = v0.make_mut();\n        for v1 in 0i64..v3 {\n"), "{got}");
        assert!(got.contains("        v0.push(v9);\n"), "{got}");
    }

    #[test]
    fn a_loop_holding_a_moving_closure_keeps_the_handle() {
        let src = FLIP.replace("        v1 = v5;\n", "        let v9 = move |v10: i64| v10;\n        v1 = v5;\n");
        assert_eq!(hoisted_slices(src.clone()), src);
    }
}
