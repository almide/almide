use std::path::PathBuf;

const CALLER_GUARANTEED: &[&str] = &[];

fn wasm_src_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("crates/almide-wasm/src")
}

fn code_only(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_str = false;
    let mut escaped = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '/' if chars.peek() == Some(&'/') => break,
            _ => out.push(c),
        }
    }
    out
}

fn functions(src: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut idx = 0usize;
    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim_start();
        let is_fn_line = (trimmed.starts_with("fn ")
            || trimmed.starts_with("pub fn ")
            || trimmed.starts_with("pub(crate) fn "))
            && line.contains('(');
        if !is_fn_line {
            idx += 1;
            continue;
        }
        let name = trimmed
            .rsplit_once("fn ")
            .map(|(_, r)| r)
            .unwrap_or(trimmed)
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("")
            .to_string();
        let start = idx;
        let mut depth = 0i32;
        let mut opened = false;
        while idx < lines.len() {
            for c in code_only(lines[idx]).chars() {
                match c {
                    '{' => {
                        depth += 1;
                        opened = true;
                    }
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            idx += 1;
            if opened && depth <= 0 {
                break;
            }
        }
        if !name.is_empty() {
            out.push((name, lines[start..idx].join("\n")));
        }
    }
    out
}

fn loads_the_payload_slot(body: &str) -> bool {
    let direct = ["i32_load", "i64_load", "f64_load", "i32_load8_u"]
        .iter()
        .any(|op| {
            body.contains(&format!("{op}(slot_memarg(almide_layout::SUM_FIELD))"))
                || body.contains(&format!("{op}(slot_memarg(SUM_FIELD))"))
        });
    if direct {
        return true;
    }
    for line in body.lines() {
        let code = code_only(line);
        let Some(rest) = code.trim_start().strip_prefix("let ") else {
            continue;
        };
        let Some((binding, init)) = rest.split_once('=') else {
            continue;
        };
        if !init.contains("slot_memarg(") || !init.contains("SUM_FIELD") {
            continue;
        }
        let name = binding.trim().trim_start_matches("mut ").trim();
        if name.is_empty() {
            continue;
        }
        if ["i32_load", "i64_load", "f64_load", "i32_load8_u"]
            .iter()
            .any(|op| body.contains(&format!("{op}({name})")))
        {
            return true;
        }
    }
    false
}

fn reads_the_tag(body: &str) -> bool {
    body.contains("SUM_TAG")
}

fn offenders(src: &str) -> Vec<String> {
    functions(src)
        .into_iter()
        .filter(|(name, body)| {
            loads_the_payload_slot(body)
                && !reads_the_tag(body)
                && !CALLER_GUARANTEED.contains(&name.as_str())
        })
        .map(|(name, _)| name)
        .collect()
}

const PRE_FIX_BODY: &str = r#"
pub(crate) fn emit_value_keys_helper() -> Function {
    let (v, p, end, dst, cur) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let m_pay = slot_memarg(almide_layout::SUM_FIELD);
    let mut f = Function::new([(4, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).i32_load(m_pay).local_set(v); // pairs list
    i.local_get(v).i32_load(len_memarg()).call(F_ALLOC).local_set(dst);
    i.local_get(p).i32_load(raw8()).i32_load(slot_memarg(0));
    i.local_get(dst);
    i.end();
    f
}
"#;

#[test]
fn the_gate_fires_on_the_pre_fix_body() {
    assert_eq!(
        offenders(PRE_FIX_BODY),
        vec!["emit_value_keys_helper".to_string()],
        "this gate no longer flags the source it was built for. Note the \
         pre-fix body DOES contain `slot_memarg(0)` — its pair-key read — so a \
         gate that accepted a bare 0 as a tag read would report nothing here."
    );
}

#[test]
fn the_gate_clears_a_guarded_body() {
    let guarded = PRE_FIX_BODY.replace(
        "let mut i = f.instructions();",
        "let mut i = f.instructions();\n    i.local_get(v)\
         .i32_load(slot_memarg(almide_layout::SUM_TAG));",
    );
    assert!(
        offenders(&guarded).is_empty(),
        "the guarded form must pass, or the gate is unsatisfiable"
    );
}

#[test]
fn a_doc_comment_belongs_to_the_function_below_it() {
    let src = "\
fn clean() -> u32 {
    let m_pay = slot_memarg(almide_layout::SUM_FIELD);
    i.i32_load(m_pay);
    i.i32_load(slot_memarg(almide_layout::SUM_TAG));
    0
}

/// Mentions SUM_FIELD in prose and loads nothing.
fn other() -> u32 {
    1
}
";
    let fns = functions(src);
    assert_eq!(fns.len(), 2, "expected two functions, got {fns:?}");
    assert!(
        !fns[0].1.contains("Mentions SUM_FIELD in prose"),
        "the doc comment of `other` was swept into `clean`"
    );
    assert!(offenders(src).is_empty());
}

#[test]
fn every_payload_slot_load_in_the_wasm_crate_reads_the_tag() {
    let dir = wasm_src_dir();
    let mut checked = 0usize;
    let mut all: Vec<String> = Vec::new();
    let mut readers: Vec<String> = Vec::new();

    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    entries.sort();

    for path in &entries {
        let src = std::fs::read_to_string(path).expect("read");
        checked += 1;
        for (name, body) in functions(&src) {
            if loads_the_payload_slot(&body) {
                readers.push(name.clone());
                if !reads_the_tag(&body) && !CALLER_GUARANTEED.contains(&name.as_str()) {
                    all.push(format!("{}::{name}", path.file_name().unwrap().to_string_lossy()));
                }
            }
        }
    }

    assert!(checked > 10, "only {checked} files scanned — wrong directory?");
    assert!(
        readers.len() >= 4,
        "only {} payload-slot loaders found ({readers:?}) — has SUM_FIELD been \
         renamed, or the loads moved behind a helper? This gate must not pass \
         vacuously.",
        readers.len()
    );

    assert!(
        all.is_empty(),
        "these functions load the Value payload slot (SUM_FIELD) without \
         reading the tag (SUM_TAG): {all:?}\n\n\
         The payload slot only means what the tag says it means, and under tag \
         Null it is never written at all — loading it unguarded walks whatever \
         the reused block last held (#2395). Either guard on the tag, or add \
         the name to CALLER_GUARANTEED naming the call sites that establish it."
    );
}
