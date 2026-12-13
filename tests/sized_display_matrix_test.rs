#![allow(dead_code)]

use almide::canonicalize::resolve::{BuiltinArity, BuiltinTypeHead, BUILTIN_TYPE_HEADS};
use almide::types::Ty;

include!("wasm_runtime_test_parts/common.rs");
include!("wasm_runtime_test_parts/interp_leg.rs");

const PATHS: &[&str] = &[
    "interp",
    "interp_mid",
    "concat",
    "list",
    "record",
    "anon_record",
    "generic_record",
    "option",
    "result_ok",
    "result_err",
    "map_key",
    "map_value",
    "set",
    "variant_tuple",
    "variant_record",
    "generic_variant",
    "recursive_generic",
    "nested",
];

const GENERATED_PATHS: &[&str] = &[
    "tuple",
    "err_propagate",
];

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/wasm_cross/sized_display_matrix.almd");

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
fn every_numeric_builtin_is_in_the_display_matrix_or_a_default_width() {
    for h in bare_heads() {
        let ty = (h.build)(&[]);
        let default_width = matches!(ty, Ty::Int | Ty::Float | Ty::Int64 | Ty::Float64);
        let numeric_name = h.name.starts_with("Int") || h.name.starts_with("UInt") || h.name.starts_with("Float");
        if numeric_name && !default_width {
            assert!(
                sized_widths().contains(&h.name),
                "builtin numeric type `{}` is neither a default width nor in the display matrix",
                h.name
            );
        }
    }
    assert_eq!(sized_widths().len(), 8, "sized widths: {:?}", sized_widths());
}

#[test]
fn every_width_has_every_display_path_cell() {
    let src = std::fs::read_to_string(FIXTURE).expect("read the display matrix fixture");
    let mut missing = Vec::new();
    for w in sized_widths() {
        let lw = w.to_lowercase();
        for p in PATHS {
            let cell = format!("fn {p}_{lw}(x: {w})");
            if !src.contains(&cell) {
                missing.push(cell);
            }
            if !src.contains(&format!("{p}_{lw}(x)")) {
                missing.push(format!("{p}_{lw} is never called"));
            }
        }
        if !src.contains(&format!("\"main_line_{lw}: ${{hi_{lw}}}\"")) {
            missing.push(format!("main_line_{lw}"));
        }
        if !src.contains(&format!("row_{lw}(")) {
            missing.push(format!("main does not run row_{lw}"));
        }
    }
    assert!(missing.is_empty(), "sized display matrix has holes:\n  {}", missing.join("\n  "));
}

#[test]
fn every_fixture_cell_is_a_listed_path() {
    let src = std::fs::read_to_string(FIXTURE).expect("read the display matrix fixture");
    let widths: Vec<String> = sized_widths().iter().map(|w| w.to_lowercase()).collect();
    let helpers = ["row"];
    let mut unlisted = Vec::new();
    for line in src.lines() {
        let Some(rest) = line.strip_prefix("fn ").or_else(|| line.strip_prefix("effect fn ")) else { continue };
        let Some(name) = rest.split('(').next() else { continue };
        let Some(w) = widths.iter().find(|w| name.ends_with(&format!("_{w}"))) else { continue };
        let path = &name[..name.len() - w.len() - 1];
        if GENERATED_PATHS.contains(&path) {
            unlisted.push(format!("{name} (a generated column: it walls on the incumbent in the corpus)"));
        } else if !PATHS.contains(&path) && !helpers.contains(&path) {
            unlisted.push(name.to_string());
        }
    }
    assert!(unlisted.is_empty(), "cells outside PATHS: {unlisted:?}");
}

#[test]
fn every_integer_row_checks_its_leaf_against_to_string() {
    let src = std::fs::read_to_string(FIXTURE).expect("read the display matrix fixture");
    let mut missing = Vec::new();
    for w in sized_widths().iter().filter(|w| **w != "Float32") {
        let lw = w.to_lowercase();
        let check = format!("assert_eq(interp_{lw}(x), {lw}.to_string(x))");
        if !src.contains(&check) {
            missing.push(check);
        }
    }
    assert!(missing.is_empty(), "rows without an absolute check:\n  {}", missing.join("\n  "));
}

#[test]
fn the_assert_message_fixture_names_the_upper_half() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/wasm_cross/uint64_assert_display.almd");
    let src = std::fs::read_to_string(path).expect("read the assert display fixture");
    assert!(src.starts_with("// @contract: C-179"), "the fixture must declare C-179");
    assert!(src.contains("18446744073709551615") && src.contains("assert_eq("), "the fixture must fail an assert_eq on u64::MAX");
}

fn probe_values(width: &str) -> Vec<(&'static str, &'static str)> {
    match width {
        "Int8" => vec![("-128", "-128"), ("127", "127")],
        "Int16" => vec![("-32768", "-32768"), ("32767", "32767")],
        "Int32" => vec![("-2147483648", "-2147483648"), ("2147483647", "2147483647")],
        "UInt8" => vec![("0", "0"), ("255", "255")],
        "UInt16" => vec![("0", "0"), ("65535", "65535")],
        "UInt32" => vec![("0", "0"), ("4294967295", "4294967295")],
        "UInt64" => vec![
            ("0", "0"),
            ("9223372036854775807", "9223372036854775807"),
            ("9223372036854775808", "9223372036854775808"),
            ("18446744073709551615", "18446744073709551615"),
        ],
        "Float32" => vec![
            ("float32.from(0.1)", "0.1"),
            ("float32.from(2.0)", "2"),
            ("float32.from(-123.456)", "-123.456"),
        ],
        other => panic!("sized width `{other}` has no probe values in the display matrix"),
    }
}

fn generated_cell(path: &str, width: &str) -> (String, String) {
    let w = width.to_lowercase();
    let vals = probe_values(width);
    let (cell, effect) = match path {
        "tuple" => (format!("fn tuple_{w}(x: {width}) -> String = \"${{(x, 1, x)}}\"\n"), false),
        "err_propagate" => (
            format!(
                "fn fails_{w}(x: {width}) -> Result[Int, {width}] = err(x)\n\n\
                 effect fn lift_{w}(x: {width}) -> Int = fails_{w}(x)!\n\n\
                 effect fn err_propagate_{w}(x: {width}) -> String = match lift_{w}(x) {{\n  \
                 ok(v) => \"ok ${{v}}\",\n  err(e) => e,\n}}\n"
            ),
            true,
        ),
        other => panic!("no generator for display path `{other}`"),
    };
    let calls: String = vals
        .iter()
        .map(|(v, _)| {
            if effect {
                format!("  let s = {path}_{w}({v})!\n  println(s)\n")
            } else {
                format!("  println({path}_{w}({v}))\n")
            }
        })
        .collect();
    let main = if effect { "effect fn main() -> Unit" } else { "fn main() -> Unit" };
    let src = format!("{cell}\n{main} = {{\n{calls}}}\n");
    let expected = vals
        .iter()
        .map(|(_, t)| match path {
            "tuple" => format!("({t}, 1, {t})"),
            _ => t.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    (src, expected)
}

fn tools_armed() -> bool {
    let ok = std::process::Command::new(almide_bin()).arg("--version").output().is_ok()
        && std::process::Command::new("wasmtime").arg("--version").output().is_ok();
    if !ok {
        assert!(
            std::env::var("ALMIDE_EXPECT_TOOLS").map_or(true, |v| v == "0"),
            "ALMIDE_EXPECT_TOOLS is set but the almide binary or wasmtime is missing"
        );
    }
    ok
}

#[test]
fn generated_cells_agree_on_every_leg() {
    if !tools_armed() {
        eprintln!("generated_cells_agree_on_every_leg: almide or wasmtime unavailable — skipping");
        return;
    }
    let mut bad = Vec::new();
    for path in GENERATED_PATHS {
        for width in sized_widths() {
            let (src, expected) = generated_cell(path, width);
            let cell = format!("{path}_{}", width.to_lowercase());
            let native = run_native_capture(&src);
            let wasm = run_wasm_capture(&src).expect("wasmtime spawn");
            let interp = match run_interp_capture(&src) {
                InterpLeg::Ran(code, out, err) => (code, out.trim().to_string(), err.trim().to_string()),
                InterpLeg::Skip(why) => {
                    bad.push(format!("{cell}: the interpreter skipped it ({why})"));
                    continue;
                }
            };
            let want = (0, expected, String::new());
            for (leg, got) in [("native", &native), ("wasm", &wasm), ("interp", &interp)] {
                if *got != want {
                    bad.push(format!("{cell} on {leg}: got {got:?}, want {want:?}\n--- program ---\n{src}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "generated display cells diverge:\n{}", bad.join("\n"));
}

#[test]
fn fixture_and_generated_paths_partition_the_columns() {
    for p in GENERATED_PATHS {
        assert!(!PATHS.contains(p), "`{p}` is both a fixture and a generated column");
    }
    for w in sized_widths() {
        assert!(!probe_values(w).is_empty(), "{w} has no probe values");
    }
}
