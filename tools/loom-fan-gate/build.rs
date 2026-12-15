use std::fs;
use std::path::PathBuf;

const SOURCE: &str = "../../runtime/rs/src/list.rs";
const FIRST: &str = "fn almide_fan_deal<";
const LAST: &str = "fn almide_fan_steal(";

const CONTROLS: &[(&str, &str, &str)] = &[
    ("nowait", "if gate.inside.load(Ordering::SeqCst) == 0 {", "if true {"),
    ("noreaders", "while slot.readers.load(Ordering::SeqCst) > 0 {", "while false {"),
    (
        "refparam",
        "fn almide_fan_help(gate: *const AlmideFanGate) {",
        "fn almide_fan_help(gate: *const AlmideFanGate) {\n    almide_fan_help_ref(unsafe { &*gate })\n}\n\nfn almide_fan_help_ref(gate: &AlmideFanGate) {",
    ),
];

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-env-changed=LOOM_FAN_CONTROL");
    let src = fs::read_to_string(SOURCE).expect("read runtime/rs/src/list.rs");
    let lines: Vec<&str> = src.lines().collect();
    let start = lines.iter().position(|l| l.starts_with(FIRST)).expect("`fn almide_fan_deal` is gone from list.rs");
    let last = lines.iter().position(|l| l.starts_with(LAST)).expect("`fn almide_fan_steal` is gone from list.rs");
    let end = last + lines[last..].iter().position(|l| *l == "}").expect("the end of `fn almide_fan_steal`");
    let span = &lines[start..=end];

    let mut out = String::new();
    let mut fn_consts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < span.len() {
        let line = span[i];
        if line.starts_with("const ") {
            let mut item = String::from(line);
            while !item.trim_end().ends_with(';') {
                i += 1;
                item.push('\n');
                item.push_str(span[i]);
            }
            let item = rewrite_paths(&item);
            if item.contains("crate::shim::") {
                let (head, init) = item.split_once(" = ").expect("const NAME: T = E;");
                let (name, ty) = head["const ".len()..].split_once(": ").expect("const NAME: T");
                let init = init.trim_end().trim_end_matches(';');
                out.push_str(&format!("fn {name}() -> {ty} {{ {init} }}\n"));
                fn_consts.push(name.to_string());
            } else {
                out.push_str(&item);
                out.push('\n');
            }
            i += 1;
            continue;
        }
        let mut l = rewrite_paths(line);
        if l.contains("= const { ") && l.trim_end().ends_with(" };") {
            l = l.replacen("= const { ", "= ", 1);
            let cut = l.rfind(" };").unwrap();
            l = format!("{};", &l[..cut]);
        }
        if l.starts_with("static ") {
            l = format!("loom::lazy_static! {{ static ref {} }}", &l["static ".len()..]);
        }
        out.push_str(&l);
        out.push('\n');
        i += 1;
    }
    for name in &fn_consts {
        let pat = format!("[{name}; ");
        while let Some(at) = out.find(&pat) {
            let close = at + out[at..].find(']').unwrap();
            out.replace_range(at..=close, &format!("std::array::from_fn(|_| {name}())"));
        }
    }

    let control = std::env::var("LOOM_FAN_CONTROL").unwrap_or_default();
    if !control.is_empty() {
        let (_, anchor, with) = CONTROLS.iter().find(|(c, ..)| *c == control).unwrap_or_else(|| panic!("unknown LOOM_FAN_CONTROL {control:?}"));
        let n = out.matches(anchor).count();
        assert_eq!(n, 1, "control {control}: its anchor `{anchor}` occurs {n} times in the gate source — update the control");
        out = out.replacen(anchor, with, 1);
    }
    let out = protect_reference_params(&out);

    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("gate.rs");
    fs::write(dest, out).unwrap();
}

fn rewrite_paths(s: &str) -> String {
    s.replace("std::sync::atomic::", "crate::shim::atomic::")
        .replace("std::sync::Mutex", "crate::shim::Mutex")
        .replace("std::cell::UnsafeCell", "crate::shim::UnsafeCell")
        .replace("std::thread_local!", "loom::thread_local!")
        .replace("std::thread::", "crate::shim::thread::")
        .replace("std::time::Instant", "crate::shim::Instant")
        .replace("std::hint::spin_loop", "loom::hint::spin_loop")
}

fn protect_reference_params(src: &str) -> String {
    let shared: Vec<String> = src
        .lines()
        .filter_map(|l| l.strip_prefix("unsafe impl Sync for ").and_then(|r| r.strip_suffix(" {}")))
        .map(str::to_string)
        .collect();
    assert!(!shared.is_empty(), "no `unsafe impl Sync for T {{}}` in the gate source: the protector rewrite has nothing to protect");
    let mut out = String::new();
    let mut in_impl: Option<&str> = None;
    let mut protected = 0;
    for line in src.lines() {
        out.push_str(line);
        out.push('\n');
        let trimmed = line.trim_start();
        for t in &shared {
            if line == format!("struct {t} {{") {
                out.push_str("    __protector: crate::shim::Live,\n");
            } else if line.trim_end().ends_with(&format!("= {t} {{")) {
                out.push_str("        __protector: crate::shim::Live::new(),\n");
            } else if line == format!("impl {t} {{") {
                in_impl = Some(t.as_str());
            }
        }
        if line == "}" {
            in_impl = None;
        }
        if !(trimmed.starts_with("fn ") && line.trim_end().ends_with('{')) {
            continue;
        }
        let params = &trimmed[trimmed.find('(').unwrap() + 1..];
        let mut names: Vec<&str> = Vec::new();
        if params.starts_with("&self") && in_impl.is_some() {
            names.push("self");
        }
        for t in &shared {
            let pat = format!(": &{t}");
            let mut rest = params;
            while let Some(at) = rest.find(&pat) {
                let after = rest[at + pat.len()..].chars().next();
                if matches!(after, Some(',') | Some(')')) {
                    let head = &rest[..at];
                    let name = head.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap();
                    names.push(name);
                }
                rest = &rest[at + pat.len()..];
            }
        }
        for name in names {
            out.push_str(&format!("    let _protector = crate::shim::Protector(&{name}.__protector);\n"));
            protected += 1;
        }
    }
    assert!(protected > 0, "the protector rewrite found no reference parameter to a shared type");
    out
}
