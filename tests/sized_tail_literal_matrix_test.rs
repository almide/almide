use almide::canonicalize::resolve::{BuiltinArity, BuiltinTypeHead, BUILTIN_TYPE_HEADS};
use almide::types::Ty;

const POSITIONS: &[&str] = &[
    "whole",
    "if_arm",
    "match_arm",
    "block_tail",
    "let_annot",
    "some_payload",
    "ok_payload",
    "err_payload",
    "effect_tail",
    "effect_ok",
    "lambda_let",
    "lambda_arg",
];

fn bare_heads() -> impl Iterator<Item = &'static BuiltinTypeHead> {
    BUILTIN_TYPE_HEADS.iter().filter(|h| matches!(h.arity, BuiltinArity::Bare))
}

fn sized_widths() -> Vec<&'static str> {
    bare_heads()
        .filter(|h| {
            matches!(
                (h.build)(&[]),
                Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 | Ty::Float32
            )
        })
        .map(|h| h.name)
        .collect()
}

#[test]
fn every_numeric_builtin_is_classified() {
    for h in bare_heads() {
        let ty = (h.build)(&[]);
        let default_width = matches!(ty, Ty::Int | Ty::Float | Ty::Int64 | Ty::Float64);
        let numeric_name = h.name.starts_with("Int") || h.name.starts_with("UInt") || h.name.starts_with("Float");
        if numeric_name && !default_width {
            assert!(
                sized_widths().contains(&h.name),
                "builtin numeric type `{}` is neither a default width nor in the sized matrix",
                h.name
            );
        }
    }
    assert_eq!(sized_widths().len(), 8, "sized widths: {:?}", sized_widths());
}

#[test]
fn every_width_has_every_tail_position_cell() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/wasm_cross/sized_tail_literal_matrix.almd");
    let src = std::fs::read_to_string(path).expect("read the matrix fixture");
    let mut missing = Vec::new();
    for w in sized_widths() {
        let w = w.to_lowercase();
        for p in POSITIONS {
            let cell = format!("fn {p}_{w}(");
            if !src.contains(&cell) {
                missing.push(cell);
            }
            let used = format!("{p}_{w}(n)");
            let used_whole = format!("{p}_{w}()");
            if !src.contains(&used) && !src.contains(&used_whole) {
                missing.push(format!("{p}_{w} is never called"));
            }
        }
        let shown = format!("show_{w}(1)!");
        if !src.contains(&shown) {
            missing.push(format!("main does not run show_{w}"));
        }
    }
    assert!(missing.is_empty(), "sized tail-literal matrix has holes:\n  {}", missing.join("\n  "));
}

const DECL_POSITIONS: &[&str] = &[
    "rec",
    "low",
    "var",
    "top",
];

#[test]
fn every_width_has_every_declared_default_cell() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/wasm_cross/sized_field_default_matrix.almd");
    let src = std::fs::read_to_string(path).expect("read the field-default matrix fixture");
    let mut missing = Vec::new();
    for w in sized_widths() {
        for p in DECL_POSITIONS {
            let cell = match *p {
                "top" => format!("{}_{}", p.to_uppercase(), w.to_uppercase()),
                _ => format!("{p}_{}", w.to_lowercase()),
            };
            if !src.contains(&format!("{cell}: {w} = ")) {
                missing.push(format!("{cell}: {w} = .."));
            }
            if !src.contains(&format!("{cell}}}")) {
                missing.push(format!("{cell} is never printed"));
            }
        }
    }
    assert!(missing.is_empty(), "sized declared-default matrix has holes:\n  {}", missing.join("\n  "));
}
