pub(crate) struct Case {
    pub(crate) tag: u32,
    pub(crate) own_box: Vec<bool>,
}

pub(crate) fn clone_impl(name: &str, cases: &[Case]) -> Option<String> {
    let hole = cases.iter().find(|c| c.own_box.is_empty())?.tag;
    if !cases.iter().any(|c| c.own_box.last() == Some(&true)) {
        return None;
    }
    let mut arms = String::new();
    for c in cases {
        let t = c.tag;
        let n = c.own_box.len();
        if n == 0 {
            arms.push_str(&format!("                Self::C{t} => {{\n                    std::mem::forget(std::mem::replace(dst, Self::C{t}));\n                    break;\n                }}\n"));
            continue;
        }
        let binds = (0..n).map(|k| format!("f{k}")).collect::<Vec<_>>().join(", ");
        let descends = c.own_box[n - 1];
        let copies = (0..n)
            .map(|k| if descends && k == n - 1 { format!("Box::new(Self::C{hole})") } else { format!("f{k}.clone()") })
            .collect::<Vec<_>>()
            .join(", ");
        arms.push_str(&format!("                Self::C{t}({binds}) => {{\n                    std::mem::forget(std::mem::replace(dst, Self::C{t}({copies})));\n"));
        if descends {
            let skip = "_, ".repeat(n - 1);
            arms.push_str(&format!("                    dst = match dst {{ Self::C{t}({skip}d) => &mut **d, _ => unreachable!() }};\n                    src = &**f{};\n                }}\n", n - 1));
        } else {
            arms.push_str("                    break;\n                }\n");
        }
    }
    Some(format!(
        "impl Clone for {name} {{\n    fn clone(&self) -> Self {{\n        let mut root = Self::C{hole};\n        let mut src = self;\n        let mut dst = &mut root;\n        loop {{\n            match src {{\n{arms}            }}\n        }}\n        root\n    }}\n}}\n"
    ))
}

#[cfg(test)]
#[path = "render_native_spine_clone_test.rs"]
mod tests;
