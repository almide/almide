use super::RenderContext;
use almide_ir::annotations::{CodegenAnnotations, VarStorage};
use almide_ir::*;

pub(super) fn with_appender(ctx: &RenderContext, head: &IrExpr, rendered: String) -> String {
    let Some(targets) = ctx.ann.loop_appends.get(&CodegenAnnotations::loop_key(head)) else {
        return rendered;
    };
    if rendered.contains("move ") || rendered.contains("spawn") {
        return rendered;
    }
    for &(id, count) in targets {
        if ctx.ann.global(id).is_some() || ctx.ann.get_var_storage(&id) == VarStorage::RcCow {
            continue;
        }
        if let Some(out) = rewrite(&ctx.var_name(id), count, &rendered) {
            return out;
        }
    }
    rendered
}

fn rewrite(name: &str, count: usize, rendered: &str) -> Option<String> {
    let p = format!("{name}__push");
    if name.starts_with("r#") || mentions(rendered, &p) > 0 {
        return None;
    }
    let spellings = [format!("almide_rt_list_push(&mut {name}, "), format!("{name}.push(")];
    let mut done = 0;
    let mut lines: Vec<String> = Vec::new();
    for l in rendered.lines() {
        let n = mentions(l, name);
        let t = l.trim_start();
        let ind = &l[..l.len() - t.len()];
        match spellings.iter().find_map(|s| t.strip_prefix(s.as_str())) {
            Some(rest) if n == 1 => {
                lines.push(format!("{ind}{p}.push({rest}"));
                done += 1;
            }
            _ if n == 0 => lines.push(l.to_string()),
            _ => return None,
        }
    }
    (done == count && done > 0).then(|| format!("{{\nlet mut {p} = {name}.pusher();\n{}\n}}", lines.join("\n")))
}

fn mentions(t: &str, v: &str) -> usize {
    let b = t.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    t.match_indices(v)
        .filter(|(k, _)| (*k == 0 || !word(b[k - 1])) && b.get(k + v.len()).is_none_or(|c| !word(*c)))
        .count()
}

#[cfg(test)]
mod tests {
    use super::rewrite;

    #[test]
    fn a_loop_that_only_pushes_a_list_takes_an_appender() {
        let l = "while (j < n) {\n    almide_rt_list_push(&mut merged, j);\n    j = (j + 1i64);\n}";
        let got = rewrite("merged", 1, l).unwrap();
        assert_eq!(
            got,
            "{\nlet mut merged__push = merged.pusher();\nwhile (j < n) {\n    merged__push.push(j);\n    j = (j + 1i64);\n}\n}"
        );
        let m = "for x in xs.iter().cloned() {\n    out.push(x);\n}";
        assert!(rewrite("out", 1, m).unwrap().contains("    out__push.push(x);"));
    }

    #[test]
    fn any_other_mention_of_the_list_keeps_the_plain_loop() {
        for l in [
            "while (almide_rt_list_len(&merged) < 9i64) {\n    almide_rt_list_push(&mut merged, 1i64);\n}",
            "while c {\n    almide_rt_list_push(&mut merged, almide_rt_list_len(&merged));\n}",
            "while c {\n    almide_rt_list_push(&mut merged, 1i64);\n    g(&merged);\n}",
            "while c {\n    let mut merged = f();\n    almide_rt_list_push(&mut merged, 1i64);\n}",
            "while c {\n    almide_rt_list_push(merged.make_mut(), 1i64);\n}",
        ] {
            assert_eq!(rewrite("merged", 1, l), None, "{l}");
        }
        assert_eq!(rewrite("merged", 2, "while c {\n    merged.push(1i64);\n}"), None);
        assert_eq!(rewrite("merged", 1, "while c {\n    merged.push(merged__push);\n}"), None);
        assert!(rewrite("xs", 1, "while c {\n    xs.push(1i64);\n    xs2 = 3i64;\n}").is_some());
    }
}
