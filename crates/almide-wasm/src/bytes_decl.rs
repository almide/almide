//! What a stdlib op is DECLARED to do with a byte-buffer parameter (#5013),
//! read off the stdlib's own declarations and never from a list of names.
//!
//! * `@writes_within(b)`: the fn writes bytes of `b` inside the length it
//!   has, and leaves that length alone. Its arm takes `b` through the
//!   copy-on-write gate and then writes the block it holds (the receiver
//!   protocol, bytes_recv.rs), so a loop of such calls judges `b` once
//!   (cow_hoist.rs).
//! * `@reads_only(p, …)`: the fn only reads `p`. Its arm takes no credit of
//!   it, writes nothing through it and keeps no handle to it, so a caller's
//!   block may be lent to it (param_borrow.rs) and a loop may read a buffer
//!   through it without sharing it (cow_hoist.rs).
//!
//! Both are promises the emitter's own arm for that fn keeps, so a
//! declaration counts only where an arm can keep it: on an `@intrinsic` fn,
//! naming a `Bytes` parameter — a `mut` one for `@writes_within`, a plain
//! one for `@reads_only`. Anything else declares nothing, and the tests
//! below hold the stdlib to having no such line. The source read is the
//! bundled stdlib's, so a module of another origin that carries the
//! attribute declares nothing here.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use almide_lang::ast::{AttrValue, Attribute, Decl, Param, Program, TypeExpr};

const WRITES_WITHIN: &str = "writes_within";
const READS_ONLY: &str = "reads_only";

/// One fn's declared buffer parameters, by position.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Buffers {
    writes_within: Option<usize>,
    reads_only: Vec<usize>,
}

/// A module's declarations, by fn name; only the fns that declare something.
type Table = HashMap<String, Buffers>;

/// The position of the `Bytes` parameter `name`, when its `mut` is `is_mut`.
fn buffer_param(params: &[Param], name: &str, is_mut: bool) -> Option<usize> {
    params.iter().position(|p| {
        p.name.as_str() == name && p.is_mut == is_mut && matches!(&p.ty, TypeExpr::Simple { name: ty } if ty.as_str() == "Bytes")
    })
}

/// The parameter names an attribute lists: `@reads_only(a, b)`.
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

/// The bundled `module`'s declarations; empty for a module the stdlib does
/// not bundle.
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

/// The position of the buffer `module.func` is declared to write within.
pub(crate) fn writes_within(module: &str, func: &str) -> Option<usize> {
    table(module).get(func)?.writes_within
}

/// Is argument `k` of `module.func` a buffer the fn is declared only to read?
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

    /// The whole declared set of `bytes`. A fn that joins it is a fn whose
    /// arm must keep the promise: the loop rules reach it with no other
    /// change, so it lands with its own case in tests/cow_hoist_bytes.rs
    /// (a store) or tests/bytes_lent_reads.rs (a read).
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

    /// A declaration counts only where an arm can keep it.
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
        // No `@intrinsic`; a `mut` the write lacks; a `mut` the read has; no
        // `Bytes`; no such parameter.
        for refused in ["has_a_body", "not_mut", "reads_mut", "not_bytes", "no_param"] {
            assert!(!table.contains_key(refused), "`{refused}` declares something");
        }
        assert_eq!(rows(&table), [("kept", Some(0), &[1, 3][..])]);
    }

    /// No line of the bundled stdlib is one the reader drops: every fn that
    /// carries either attribute declares what it lists.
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
                    "{module}.{name}: a `@{WRITES_WITHIN}` / `@{READS_ONLY}` line names something that is not a `Bytes` parameter of an `@intrinsic` fn"
                );
            }
        }
    }
}
