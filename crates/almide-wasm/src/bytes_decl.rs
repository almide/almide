use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use almide_lang::ast::{AttrValue, Attribute, Decl, Param, Program, TypeExpr};

const WRITES_WITHIN: &str = "writes_within";
const READS_ONLY: &str = "reads_only";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Buffers {
    writes_within: Option<usize>,
    reads_only: Vec<usize>,
}

type Table = HashMap<String, Buffers>;

fn buffer_param(params: &[Param], name: &str, is_mut: bool) -> Option<usize> {
    params.iter().position(|p| {
        p.name.as_str() == name && p.is_mut == is_mut && matches!(&p.ty, TypeExpr::Simple { name: ty } if matches!(ty.as_str(), "Bytes" | "Buf" | "Span"))
    })
}

fn named(attr: &Attribute) -> impl Iterator<Item = &str> {
    attr.args.iter().filter_map(|a| match (&a.name, &a.value) {
        (None, AttrValue::Ident { name }) => Some(name.as_str()),
        _ => None,
    })
}

fn read(program: &Program) -> Table {
    let mut out = Table::new();
    for d in &program.decls {
        let Decl::Fn { name, attrs, params, .. } = d else { continue };
        if !attrs.iter().any(|a| a.name.as_str() == "intrinsic") {
            continue;
        }
        let of = |attr: &str, is_mut: bool| -> Vec<usize> {
            let listed = attrs.iter().filter(|a| a.name.as_str() == attr).flat_map(named);
            listed.filter_map(|p| buffer_param(params, p, is_mut)).collect()
        };
        let made = Buffers { writes_within: of(WRITES_WITHIN, true).first().copied(), reads_only: of(READS_ONLY, false) };
        if made != Buffers::default() {
            out.insert(name.to_string(), made);
        }
    }
    out
}

fn table(module: &str) -> &'static Table {
    static CACHE: OnceLock<Mutex<HashMap<String, &'static Table>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(module) {
        return hit;
    }
    let program = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached);
    let made: &'static Table = Box::leak(Box::new(program.map(read).unwrap_or_default()));
    cache.lock().unwrap_or_else(|e| e.into_inner()).entry(module.to_string()).or_insert(made)
}

pub(crate) fn writes_within(module: &str, func: &str) -> Option<usize> {
    table(module).get(func)?.writes_within
}

pub(crate) fn reads_only(module: &str, func: &str, k: usize) -> bool {
    table(module).get(func).is_some_and(|b| b.reads_only.contains(&k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(t: &Table) -> Vec<(&str, Option<usize>, &[usize])> {
        let mut out: Vec<_> = t.iter().map(|(f, b)| (f.as_str(), b.writes_within, &b.reads_only[..])).collect();
        out.sort();
        out
    }

    #[test]
    fn the_bytes_module_declares_exactly_these() {
        assert_eq!(
            rows(table("bytes")),
            [("copy_from", Some(0), &[1][..]), ("copy_within", Some(0), &[][..]), ("fill", Some(0), &[][..]), ("len", None, &[0][..])]
        );
        assert_eq!(writes_within("bytes", "copy_from"), Some(0));
        assert_eq!(writes_within("bytes", "len"), None);
        assert_eq!(writes_within("bytes", "push"), None, "`push` grows its buffer: not a store within its length");
        assert!(reads_only("bytes", "copy_from", 1) && !reads_only("bytes", "copy_from", 0));
        assert!(reads_only("bytes", "len", 0) && !reads_only("bytes", "len", 1));
        assert!(table("no_such_module").is_empty());
    }

    #[test]
    fn a_declaration_the_arm_cannot_keep_declares_nothing() {
        let program = almide_lang::parse_cached(
            r#"@intrinsic("x_kept")
@writes_within(b)
@reads_only(src, more)
fn kept(mut b: Bytes, src: Bytes, n: Int, more: Bytes) -> Unit = _

@writes_within(b)
@reads_only(src)
fn has_a_body(mut b: Bytes, src: Bytes) -> Unit = bytes.fill(b, bytes.len(src))

@intrinsic("x_not_mut")
@writes_within(b)
fn not_mut(b: Bytes) -> Unit = _

@intrinsic("x_reads_mut")
@reads_only(b)
fn reads_mut(mut b: Bytes) -> Unit = _

@intrinsic("x_not_bytes")
@writes_within(xs)
@reads_only(s)
fn not_bytes(mut xs: List[Int], s: String) -> Unit = _

@intrinsic("x_no_param")
@writes_within(c)
@reads_only(c)
fn no_param(mut b: Bytes) -> Unit = _
"#,
        )
        .expect("parses");
        let fns = program.decls.iter().filter(|d| matches!(d, Decl::Fn { .. })).count();
        assert_eq!(fns, 6, "the six declarations above are all read as fns");
        let table = read(program);
        for refused in ["has_a_body", "not_mut", "reads_mut", "not_bytes", "no_param"] {
            assert!(!table.contains_key(refused), "`{refused}` declares something");
        }
        assert_eq!(rows(&table), [("kept", Some(0), &[1, 3][..])]);
    }

    #[test]
    fn every_declaration_in_the_stdlib_is_read() {
        for module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(program) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) else {
                continue;
            };
            for d in &program.decls {
                let Decl::Fn { name, attrs, .. } = d else { continue };
                let listed = |attr: &str| attrs.iter().filter(|a| a.name.as_str() == attr).map(|a| a.args.len()).sum::<usize>();
                let got = table(module).get(name.as_str()).cloned().unwrap_or_default();
                assert_eq!(
                    (listed(WRITES_WITHIN), listed(READS_ONLY)),
                    (usize::from(got.writes_within.is_some()), got.reads_only.len()),
                    "{module}.{name}: a `@{WRITES_WITHIN}` / `@{READS_ONLY}` line names something that is not a `Bytes`, `Buf` or `Span` parameter of an `@intrinsic` fn"
                );
            }
        }
    }
}
