use std::collections::{BTreeMap, BTreeSet};

pub(crate) const TWIN_MOD: &str = "__almide_scoped_fs";

struct Item {
    name: String,
    text: String,
}

impl Item {
    fn is_pub(&self) -> bool {
        self.text.lines().find(|l| !l.starts_with("#[")).is_some_and(|l| l.starts_with("pub "))
    }
}

pub(crate) fn scoped_twin(src: &str, entries: &BTreeSet<String>, writers: &BTreeSet<String>, rt_use: &str) -> (String, BTreeSet<String>) {
    let items = top_level_fns(src);
    let by_name: BTreeMap<&str, &Item> = items.iter().map(|i| (i.name.as_str(), i)).collect();
    let mut keep: BTreeSet<String> = entries.iter().filter(|e| by_name.contains_key(e.as_str())).cloned().collect();
    let mut work: Vec<String> = keep.iter().cloned().collect();
    while let Some(n) = work.pop() {
        for id in idents(&by_name[n.as_str()].text) {
            let Some(item) = by_name.get(id) else { continue };
            if item.is_pub() && rewrite(&item.text) == item.text {
                continue;
            }
            if keep.insert(id.to_string()) {
                work.push(id.to_string());
            }
        }
    }
    let mut out = format!(
        "\n// The scoped twin of the fs runtime (#4084): src/cli/fs_scope_twin.rs.\n#[allow(unused_imports, dead_code, unused_variables, unused_mut, unused_parens)]\nmod {TWIN_MOD} {{\nuse super::*;\n{rt_use}use std::path::Path;\nuse almide_sfs::FsScopedPathExt as _;\n"
    );
    for i in &items {
        if keep.contains(&i.name) {
            let text = rewrite(&i.text);
            out.push_str(&if writers.contains(&i.name) { writing(&text) } else { text });
            out.push('\n');
        }
    }
    out.push_str("}\n");
    let twinned = entries.iter().filter(|e| keep.contains(*e)).cloned().collect();
    (out, twinned)
}

const WRITING: &str = " let __almide_writing = almide_sfs::writing();";

fn writing(text: &str) -> String {
    let head: usize = text.split_inclusive('\n').take_while(|l| l.starts_with("#[")).map(str::len).sum();
    let Some(open) = text[head..].find('{').map(|at| head + at + 1) else {
        panic!("[permissions] fs: a runtime fn that only writes has no body to mark:\n{text}")
    };
    format!("{}{WRITING}{}", &text[..open], &text[open..])
}

fn rewrite(text: &str) -> String {
    let mut s = text.replace("std::fs::", "almide_sfs::");
    s = s.replace("use std::os::unix::fs::MetadataExt as _;", "");
    for m in ["exists", "is_dir", "is_file", "is_symlink"] {
        s = s.replace(&format!(".{m}()"), &format!(".__almide_s_{m}()"));
    }
    s
}

#[cfg(test)]
fn twin_leaks(twin: &str) -> Vec<String> {
    let mut out = Vec::new();
    for pat in [
        "std::fs::",
        "use std::fs",
        ".read_dir(",
        ".canonicalize(",
        ".symlink_metadata(",
        ".read_link(",
        ".try_exists(",
        "File::create(",
        "std::os::",
        "libc::",
    ] {
        if twin.contains(pat) {
            out.push(pat.to_string());
        }
    }
    for line in twin.lines() {
        if line.contains(".metadata()") && !line.contains("file.metadata()") {
            out.push(format!("unexpected .metadata(): {}", line.trim()));
        }
    }
    out
}

fn idents(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| w.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_'))
}

fn top_level_fns(src: &str) -> Vec<Item> {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut starts = Vec::with_capacity(lines.len());
    let mut off = 0;
    for l in &lines {
        starts.push(off);
        off += l.len();
    }
    let mut out = Vec::new();
    let mut k = 0;
    while k < lines.len() {
        let l = lines[k];
        let head = l.strip_prefix("pub(crate) ").or_else(|| l.strip_prefix("pub ")).unwrap_or(l);
        let Some(rest) = head.strip_prefix("fn ") else {
            k += 1;
            continue;
        };
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let mut a = k;
        while a > 0 && lines[a - 1].starts_with("#[") {
            a -= 1;
        }
        let Some(end) = body_end(src, starts[k]) else {
            k += 1;
            continue;
        };
        out.push(Item { name, text: src[starts[a]..end].to_string() });
        k = lines.iter().enumerate().skip(k).find(|(i, _)| starts[*i] >= end).map_or(lines.len(), |(i, _)| i);
    }
    out
}

fn body_end(src: &str, from: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut i = from;
    let mut depth = 0i32;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            b'r' if (b.get(i + 1) == Some(&b'"') || b.get(i + 1) == Some(&b'#')) && !b[i.saturating_sub(1)].is_ascii_alphanumeric() => {
                let mut j = i + 1;
                let mut hashes = 0;
                while b.get(j) == Some(&b'#') {
                    hashes += 1;
                    j += 1;
                }
                if b.get(j) != Some(&b'"') {
                    i += 1;
                    continue;
                }
                let close = format!("\"{}", "#".repeat(hashes));
                i = j + 1 + src[j + 1..].find(&close)? + close.len() - 1;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'\'' => {
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                } else if b.get(i + 2) == Some(&b'\'') {
                    i += 2;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs_src() -> &'static str {
        crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().find(|(m, _)| *m == "fs").map(|(_, s)| *s).expect("fs runtime")
    }

    #[test]
    fn the_twin_covers_every_guarded_fn_and_reaches_fs_only_through_the_facade() {
        let entries: BTreeSet<String> =
            super::super::fs_runtime_guards().into_iter().filter(|(_, g)| *g != "__almide_fs_root").map(|(n, _)| n).filter(|n| super::super::fs_runtime_str_fns().contains(n)).collect();
        assert!(entries.len() > 30, "{entries:?}");
        let (twin, twinned) = scoped_twin(fs_src(), &entries, &BTreeSet::new(), "");
        assert_eq!(twinned, entries, "a guarded fn is missing from the twin");
        assert_eq!(twin_leaks(&twin), Vec::<String>::new(), "{twin}");
        assert!(twin.contains("almide_sfs::read_to_string"));
        assert!(twin.contains(".__almide_s_is_dir()"));
    }

    #[test]
    fn a_fn_that_only_writes_holds_the_writing_mark_and_no_other_fn_does() {
        let entries: BTreeSet<String> =
            super::super::fs_runtime_guards().into_iter().filter(|(_, g)| *g != "__almide_fs_root").map(|(n, _)| n).filter(|n| super::super::fs_runtime_str_fns().contains(n)).collect();
        let writers: BTreeSet<String> = super::super::fs_write_only_symbols().into_iter().filter(|w| entries.contains(w)).collect();
        for name in ["almide_rt_fs_remove", "almide_rt_fs_remove_all", "almide_rt_fs_write"] {
            assert!(writers.contains(name), "{name} is not read as a fn that only writes: {writers:?}");
        }
        for name in ["almide_rt_fs_is_dir", "almide_rt_fs_exists", "almide_rt_fs_read_text", "almide_rt_fs_copy", "almide_rt_fs_stat"] {
            assert!(entries.contains(name) && !writers.contains(name), "{name} reads, and is marked as a fn that only writes");
        }
        let (twin, _) = scoped_twin(fs_src(), &entries, &writers, "");
        let marked: BTreeSet<String> = top_level_fns(&twin).into_iter().filter(|i| i.text.contains(WRITING)).map(|i| i.name).collect();
        assert_eq!(marked, writers, "the mark is on the fns that only write, and on no other");
        let remove_all = top_level_fns(&twin).into_iter().find(|i| i.name == "almide_rt_fs_remove_all").expect("remove_all is twinned");
        assert!(remove_all.text.find(WRITING) < remove_all.text.find(".__almide_s_is_dir()"), "the mark is held before the fn asks: {}", remove_all.text);
    }

    #[test]
    fn fn_items_are_cut_at_their_own_closing_brace() {
        let src = "fn a() { let s = \"}\"; let c = '}'; let r = r#\"}\"#; /* } */ }\n// x\npub fn b<'a>(x: &'a str) -> &'a str {\n    x\n}\nstruct S;\n";
        let items = top_level_fns(src);
        assert_eq!(items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(items[0].text.ends_with("*/ }"));
        assert!(items[1].text.ends_with("}"));
    }
}
