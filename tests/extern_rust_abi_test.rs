//! The `@extern` parameter ABIs, gated as a matrix: every native binding
//! target (`rust`, its older spelling `rs`, and `c`) × every parameter type
//! (#3045, #3054).
//!
//! A `Bytes` param to an `@extern(rust)` fn used to fail rustc E0308: the call
//! site passed `&AlmideRcCow<Vec<u8>>` (borrow inference gave the hole body
//! `Ref`) while the wrapper took the value. The same split broke a `String`
//! param to an `@extern(c)` fn (`&str` against `String`). Each ABI is now one
//! rule read by the call sites and by the wrapper: `extern_rust_borrow_mode`,
//! and `almide_lang::types::extern_abi` for C.
//!
//! - **rust / rs**: ONE package declares an extern per row of [`ROWS`], a
//!   `native/host.rs` implements each against the host signature the docs
//!   promise (`docs/specs/module-system.md` §11.1), and the package is built
//!   and run once per spelling. A row that drifts fails to compile or prints
//!   the wrong line.
//! - **c**: [`C_ROWS`] bind `#[no_mangle] extern "C"` fns (written in the
//!   package's own `native/host.rs`, so no C toolchain is needed) through
//!   `@extern(c, "c", …)`, built and run the same way. Every type the C table
//!   has NO row for is declared once in a second program, and `check` must
//!   refuse each with E090.
//!
//! [`covering_rows`] is an exhaustive `match` over `Ty` with no wildcard: a
//! new type variant does not compile here until someone decides which row
//! covers it (or says why it is not an extern parameter type), and
//! [`every_ty_variant`] carries the C side of the same decision.

use std::path::Path;
use std::process::Command;

use almide::types::{Ty, TypeConstructorId};

#[derive(Clone)]
struct Row {
    /// Row id: the extern fn is `f_<id>`, the host fn `host::f_<id>`.
    id: &'static str,
    /// The Almide parameter list (without parens) and return type.
    almide_params: &'static str,
    almide_ret: &'static str,
    /// The host fn's Rust parameter list and body — the promised ABI.
    host_params: &'static str,
    host_ret: &'static str,
    host_body: &'static str,
    /// Almide statements run in `main`; they print the expected line.
    call: &'static str,
    expected: &'static str,
}

const ROWS: &[Row] = &[
    Row { id: "int", almide_params: "v: Int", almide_ret: "Int", host_params: "v: i64", host_ret: "i64", host_body: "v + 1",
          call: "println(int.to_string(f_int(41)))", expected: "42" },
    Row { id: "int8", almide_params: "v: Int8", almide_ret: "Int", host_params: "v: i8", host_ret: "i64", host_body: "v as i64",
          call: "let a_int8: Int8 = -3\n  println(int.to_string(f_int8(a_int8)))", expected: "-3" },
    Row { id: "int16", almide_params: "v: Int16", almide_ret: "Int", host_params: "v: i16", host_ret: "i64", host_body: "v as i64",
          call: "let a_int16: Int16 = 300\n  println(int.to_string(f_int16(a_int16)))", expected: "300" },
    Row { id: "int32", almide_params: "v: Int32", almide_ret: "Int", host_params: "v: i32", host_ret: "i64", host_body: "v as i64",
          call: "let a_int32: Int32 = 70000\n  println(int.to_string(f_int32(a_int32)))", expected: "70000" },
    Row { id: "int64", almide_params: "v: Int64", almide_ret: "Int", host_params: "v: i64", host_ret: "i64", host_body: "v",
          call: "let a_int64: Int64 = 5\n  println(int.to_string(f_int64(a_int64)))", expected: "5" },
    Row { id: "uint8", almide_params: "v: UInt8", almide_ret: "Int", host_params: "v: u8", host_ret: "i64", host_body: "v as i64",
          call: "let a_uint8: UInt8 = 200\n  println(int.to_string(f_uint8(a_uint8)))", expected: "200" },
    Row { id: "uint16", almide_params: "v: UInt16", almide_ret: "Int", host_params: "v: u16", host_ret: "i64", host_body: "v as i64",
          call: "let a_uint16: UInt16 = 60000\n  println(int.to_string(f_uint16(a_uint16)))", expected: "60000" },
    Row { id: "uint32", almide_params: "v: UInt32", almide_ret: "Int", host_params: "v: u32", host_ret: "i64", host_body: "v as i64",
          call: "let a_uint32: UInt32 = 7\n  println(int.to_string(f_uint32(a_uint32)))", expected: "7" },
    Row { id: "uint64", almide_params: "v: UInt64", almide_ret: "Int", host_params: "v: u64", host_ret: "i64", host_body: "v as i64",
          call: "let a_uint64: UInt64 = 8\n  println(int.to_string(f_uint64(a_uint64)))", expected: "8" },
    Row { id: "float", almide_params: "v: Float", almide_ret: "Float", host_params: "v: f64", host_ret: "f64", host_body: "v * 2.0",
          call: "println(float.to_string(f_float(1.25)))", expected: "2.5" },
    Row { id: "float32", almide_params: "v: Float32", almide_ret: "Int", host_params: "v: f32", host_ret: "i64", host_body: "(v * 2.0) as i64",
          call: "let a_f32: Float32 = 1.5\n  println(int.to_string(f_float32(a_f32)))", expected: "3" },
    Row { id: "float64", almide_params: "v: Float64", almide_ret: "Int", host_params: "v: f64", host_ret: "i64", host_body: "v as i64",
          call: "let a_f64: Float64 = 9.0\n  println(int.to_string(f_float64(a_f64)))", expected: "9" },
    Row { id: "bool", almide_params: "v: Bool", almide_ret: "Bool", host_params: "v: bool", host_ret: "bool", host_body: "!v",
          call: "println(\"${f_bool(false)}\")", expected: "true" },
    Row { id: "unit", almide_params: "v: Unit", almide_ret: "Int", host_params: "_v: ()", host_ret: "i64", host_body: "11",
          call: "println(int.to_string(f_unit(())))", expected: "11" },
    Row { id: "string", almide_params: "v: String", almide_ret: "Int", host_params: "v: &str", host_ret: "i64", host_body: "v.len() as i64",
          call: "let a_s = \"hello\"\n  println(int.to_string(f_string(a_s)))\n  println(int.to_string(f_string(\"ab\" + a_s)))", expected: "5\n7" },
    // The #3045 row: a let-bound value and a temporary, both borrowed as a slice.
    Row { id: "bytes", almide_params: "v: Bytes", almide_ret: "Int", host_params: "v: &[u8]", host_ret: "i64", host_body: "v.iter().map(|b| *b as i64).sum()",
          call: "let a_b = bytes.from_string(\"AB\")\n  println(int.to_string(f_bytes(a_b)))\n  println(int.to_string(f_bytes(bytes.from_string(\"C\"))))\n  println(int.to_string(bytes.len(a_b)))",
          expected: "131\n67\n2" },
    Row { id: "matrix", almide_params: "v: Matrix", almide_ret: "Int", host_params: "v: &AlmideMatrix", host_ret: "i64", host_body: "(v.rows * 10 + v.cols) as i64",
          call: "let a_m = matrix.zeros(2, 3)\n  println(int.to_string(f_matrix(a_m)))\n  println(int.to_string(f_matrix(matrix.zeros(4, 1))))\n  println(int.to_string(matrix.rows(a_m)))",
          expected: "23\n41\n2" },
    Row { id: "list", almide_params: "v: List[Int]", almide_ret: "Int", host_params: "v: &[i64]", host_ret: "i64", host_body: "v.iter().sum()",
          call: "let a_l = [1, 2, 3]\n  println(int.to_string(f_list(a_l)))\n  println(int.to_string(list.len(a_l)))", expected: "6\n3" },
    Row { id: "list_str", almide_params: "v: List[String]", almide_ret: "Int", host_params: "v: &[String]", host_ret: "i64", host_body: "v.iter().map(|s| s.len() as i64).sum()",
          call: "println(int.to_string(f_list_str([\"ab\", \"c\"])))", expected: "3" },
    Row { id: "map", almide_params: "v: Map[String, Int]", almide_ret: "Int", host_params: "v: &AlmideMap<String, i64>", host_ret: "i64", host_body: "v.len() as i64",
          call: "let a_map = [\"a\": 1, \"b\": 2]\n  println(int.to_string(f_map(a_map)))\n  println(int.to_string(map.len(a_map)))", expected: "2\n2" },
    Row { id: "set", almide_params: "v: Set[Int]", almide_ret: "Int", host_params: "v: &AlmideSet<i64>", host_ret: "i64", host_body: "v.len() as i64",
          call: "println(int.to_string(f_set(set.from_list([1, 2, 2, 3]))))", expected: "3" },
    Row { id: "record", almide_params: "v: Pt", almide_ret: "Int", host_params: "v: &crate::Pt", host_ret: "i64", host_body: "v.x * 10 + v.y",
          call: "let a_p = Pt { x: 1, y: 2 }\n  println(int.to_string(f_record(a_p)))\n  println(int.to_string(a_p.x))", expected: "12\n1" },
    Row { id: "variant", almide_params: "v: Sh", almide_ret: "Int", host_params: "v: crate::Sh", host_ret: "i64",
          host_body: "match v { crate::Sh::Circle(r) => r, crate::Sh::Sq(s) => s * s }",
          call: "println(int.to_string(f_variant(Sq(3))))", expected: "9" },
    Row { id: "option", almide_params: "v: Option[String]", almide_ret: "Int", host_params: "v: Option<String>", host_ret: "i64", host_body: "v.map_or(-1, |s| s.len() as i64)",
          call: "println(int.to_string(f_option(some(\"abc\"))))\n  println(int.to_string(f_option(none)))", expected: "3\n-1" },
    Row { id: "result", almide_params: "v: Result[Int, String]", almide_ret: "Int", host_params: "v: Result<i64, String>", host_ret: "i64", host_body: "v.unwrap_or(-1)",
          call: "println(int.to_string(f_result(ok(4))))\n  println(int.to_string(f_result(err(\"no\"))))", expected: "4\n-1" },
    Row { id: "tuple", almide_params: "v: (Int, String)", almide_ret: "Int", host_params: "v: (i64, String)", host_ret: "i64", host_body: "v.0 + v.1.len() as i64",
          call: "println(int.to_string(f_tuple((10, \"abc\"))))", expected: "13" },
    Row { id: "fn", almide_params: "v: (Int) -> Int", almide_ret: "Int", host_params: "v: &dyn Fn(i64) -> i64", host_ret: "i64", host_body: "v(20)",
          call: "let a_k = 2\n  println(int.to_string(f_fn((x) => x + a_k)))", expected: "22" },
    Row { id: "mut_list", almide_params: "mut v: List[Int]", almide_ret: "Unit", host_params: "v: &mut Vec<i64>", host_ret: "()", host_body: "v.push(9)",
          call: "var a_ml = [1]\n  f_mut_list(a_ml)\n  println(int.to_string(list.len(a_ml)))", expected: "2" },
    Row { id: "mut_bytes", almide_params: "mut v: Bytes", almide_ret: "Unit", host_params: "v: &mut Vec<u8>", host_ret: "()", host_body: "v.push(b'!')",
          call: "var a_mb = bytes.from_string(\"x\")\n  let a_mb0 = a_mb\n  f_mut_bytes(a_mb)\n  println(int.to_string(bytes.len(a_mb)))\n  println(int.to_string(bytes.len(a_mb0)))",
          expected: "2\n1" },
    // ADR-0037 ruling (A): the host writes a std `Vec`; the wrapper copies it
    // back into the caller's list block, and another owner of the block it
    // was copied from keeps its bytes (copy-on-write at the boundary).
    Row { id: "mut_bytes_shared", almide_params: "mut v: Bytes", almide_ret: "Unit", host_params: "v: &mut Vec<u8>", host_ret: "()", host_body: "v[0] = b'y'; v.push(b'!')",
          call: "var a_mbs = bytes.from_string(\"x\")\n  let a_mbs0 = a_mbs\n  f_mut_bytes_shared(a_mbs)\n  println(int.to_string(bytes.get(a_mbs, 0) ?? -1))\n  println(int.to_string(bytes.get(a_mbs, 1) ?? -1))\n  println(int.to_string(bytes.get(a_mbs0, 0) ?? -1))\n  println(int.to_string(bytes.len(a_mbs0)))",
          expected: "121\n33\n120\n1" },
    Row { id: "mut_list_shared", almide_params: "mut v: List[Int]", almide_ret: "Unit", host_params: "v: &mut Vec<i64>", host_ret: "()", host_body: "v[0] = 7; v.push(9)",
          call: "var a_mls2 = [1, 2]\n  let a_mls20 = a_mls2\n  f_mut_list_shared(a_mls2)\n  println(list.join(list.map(a_mls2, (x) => int.to_string(x)), \",\"))\n  println(list.join(list.map(a_mls20, (x) => int.to_string(x)), \",\"))",
          expected: "7,2,9\n1,2" },
    Row { id: "two", almide_params: "a: Bytes, b: String, c: Int", almide_ret: "Int", host_params: "a: &[u8], b: &str, c: i64", host_ret: "i64", host_body: "a.len() as i64 + b.len() as i64 + c",
          call: "println(int.to_string(f_two(bytes.from_string(\"ab\"), \"cde\", 100)))", expected: "105" },
    Row { id: "rawptr", almide_params: "v: Handle", almide_ret: "Int", host_params: "v: *mut u8", host_ret: "i64", host_body: "v.is_null() as i64",
          call: "println(int.to_string(f_rawptr(f_ret_rawptr(0))))", expected: "1" },
    Row { id: "ret_rawptr", almide_params: "n: Int", almide_ret: "Handle", host_params: "_n: i64", host_ret: "*mut u8", host_body: "std::ptr::null_mut()",
          call: "println(int.to_string(f_rawptr(f_ret_rawptr(1))))", expected: "1" },
    // ADR-0031 / #4353: a Region is two host arguments, its base and the
    // runtime's length — the `@extern(c)` pair and the wasm host's
    // `(base, len)` — never the runtime's Region record.
    Row { id: "region", almide_params: "v: Region", almide_ret: "Int", host_params: "v: *mut u8, v_len: usize", host_ret: "i64",
          host_body: "unsafe { std::slice::from_raw_parts(v, v_len) }.iter().map(|b| *b as i64).sum::<i64>() * 1000 + v_len as i64",
          call: "let a_rg = bytes.from_string(\"AB\")\n  println(int.to_string(f_region(ffi.region(a_rg))))\n  println(int.to_string(f_region(ffi.region(bytes.from_string(\"C\")))))",
          expected: "131002\n67001" },
    // Returns: a raw `Vec<u8>` / `AlmideMatrix` is accepted (`.into()`).
    Row { id: "ret_bytes", almide_params: "n: Int", almide_ret: "Bytes", host_params: "n: i64", host_ret: "Vec<u8>", host_body: "vec![7u8; n as usize]",
          call: "let a_rb = f_ret_bytes(3)\n  println(int.to_string(bytes.len(a_rb)))", expected: "3" },
    Row { id: "ret_matrix", almide_params: "n: Int", almide_ret: "Matrix", host_params: "n: i64", host_ret: "AlmideMatrix", host_body: "AlmideMatrix { rows: n as usize, cols: 1, data: vec![0.0; n as usize] }",
          call: "println(int.to_string(matrix.rows(f_ret_matrix(5))))", expected: "5" },
    // ADR-0013: the host speaks `String` while generated code holds the shared
    // buffer; the wrapper converts at the boundary, both ways.
    Row { id: "ret_string", almide_params: "v: String", almide_ret: "String", host_params: "v: &str", host_ret: "String", host_body: "format!(\"<{v}>\")",
          call: "println(f_ret_string(\"q\"))", expected: "<q>" },
    Row { id: "ret_list_str", almide_params: "n: Int", almide_ret: "List[String]", host_params: "n: i64", host_ret: "Vec<String>", host_body: "(0..n).map(|i| i.to_string()).collect()",
          call: "println(list.join(f_ret_list_str(3), \",\"))", expected: "0,1,2" },
    Row { id: "ret_opt_str", almide_params: "v: Option[String]", almide_ret: "Result[String, String]", host_params: "v: Option<String>", host_ret: "Result<String, String>", host_body: "v.ok_or_else(|| \"none\".to_string())",
          call: "println(f_ret_opt_str(some(\"s\")) ?? \"e\")\n  println(match f_ret_opt_str(none) { ok(x) => x, err(e) => e })", expected: "s\nnone" },
    Row { id: "mut_str", almide_params: "mut v: String", almide_ret: "Unit", host_params: "v: &mut String", host_ret: "()", host_body: "v.push_str(\"!\")",
          call: "var a_ms = \"hey\"\n  let a_ms0 = a_ms\n  f_mut_str(a_ms)\n  println(a_ms)\n  println(a_ms0)", expected: "hey!\nhey" },
    Row { id: "mut_list_str", almide_params: "mut v: List[String]", almide_ret: "Unit", host_params: "v: &mut Vec<String>", host_ret: "()", host_body: "v.push(\"z\".to_string())",
          call: "var a_mls = [\"y\"]\n  f_mut_list_str(a_mls)\n  println(list.join(a_mls, \"\"))", expected: "yz" },
];

/// Which row(s) exercise each `Ty` variant as an extern parameter — or why it
/// cannot be one. Exhaustive on purpose (no `_`): a new variant is a compile
/// error here until the ABI has a decision for it.
fn covering_rows(ty: &Ty) -> Result<&'static [&'static str], &'static str> {
    match ty {
        Ty::Int => Ok(&["int"]),
        Ty::Int8 => Ok(&["int8"]),
        Ty::Int16 => Ok(&["int16"]),
        Ty::Int32 => Ok(&["int32"]),
        Ty::Int64 => Ok(&["int64"]),
        Ty::UInt8 => Ok(&["uint8"]),
        Ty::UInt16 => Ok(&["uint16"]),
        Ty::UInt32 => Ok(&["uint32"]),
        Ty::UInt64 => Ok(&["uint64"]),
        Ty::Float => Ok(&["float"]),
        Ty::Float32 => Ok(&["float32"]),
        Ty::Float64 => Ok(&["float64"]),
        Ty::Bool => Ok(&["bool"]),
        Ty::Unit => Ok(&["unit"]),
        Ty::String => Ok(&["string"]),
        Ty::Bytes => Ok(&["bytes", "mut_bytes", "two", "ret_bytes"]),
        Ty::Matrix => Ok(&["matrix", "ret_matrix"]),
        Ty::Applied(id, _) => match id {
            TypeConstructorId::List => Ok(&["list", "list_str", "mut_list"]),
            TypeConstructorId::Map => Ok(&["map"]),
            TypeConstructorId::Set => Ok(&["set"]),
            TypeConstructorId::Option => Ok(&["option"]),
            TypeConstructorId::Result => Ok(&["result"]),
            TypeConstructorId::Tuple => Ok(&["tuple"]),
            TypeConstructorId::Matrix => Ok(&["matrix"]),
            TypeConstructorId::Int | TypeConstructorId::Float | TypeConstructorId::String
            | TypeConstructorId::Bool | TypeConstructorId::Unit | TypeConstructorId::Bytes =>
                Err("nullary constructor ids resolve to the plain Ty variants above"),
            TypeConstructorId::UserDefined(_) => Ok(&["record", "variant"]),
        },
        Ty::Tuple(_) => Ok(&["tuple"]),
        Ty::Named(..) => Ok(&["record", "variant", "region"]),
        Ty::Record { .. } => Ok(&["record"]),
        Ty::Variant { .. } => Ok(&["variant"]),
        Ty::Fn { .. } => Ok(&["fn"]),
        Ty::RawPtr => Ok(&["rawptr", "ret_rawptr"]),
        Ty::OpenRecord { .. } => Err("an open-record param is destructured into fields before codegen"),
        Ty::Union(_) => Err("inline unions lower to a generated enum — a Named type (the variant row)"),
        Ty::TypeVar(_) => Err("generic externs are not analysed; the param stays owned as written"),
        Ty::Never | Ty::Unknown => Err("not a value type"),
        Ty::ConstParam { .. } | Ty::ConstValue { .. } => Err("a const generic, not a parameter's type"),
    }
}

/// One sample of every `Ty` variant that can be a parameter type, with its
/// Almide spelling (the C side's E090 program declares each spelling).
fn every_ty_variant() -> Vec<(Ty, &'static str)> {
    let named = |n: &str| Ty::Named(almide::intern::sym(n), Default::default());
    vec![
        (Ty::Int, "Int"), (Ty::Int8, "Int8"), (Ty::Int16, "Int16"), (Ty::Int32, "Int32"), (Ty::Int64, "Int64"),
        (Ty::UInt8, "UInt8"), (Ty::UInt16, "UInt16"), (Ty::UInt32, "UInt32"), (Ty::UInt64, "UInt64"),
        (Ty::Float, "Float"), (Ty::Float32, "Float32"), (Ty::Float64, "Float64"),
        (Ty::Bool, "Bool"), (Ty::Unit, "Unit"), (Ty::String, "String"), (Ty::Bytes, "Bytes"),
        (Ty::Matrix, "Matrix"), (Ty::RawPtr, "Handle"),
        (Ty::Applied(TypeConstructorId::List, vec![Ty::Int].into()), "List[Int]"),
        (Ty::Applied(TypeConstructorId::Map, vec![Ty::String, Ty::Int].into()), "Map[String, Int]"),
        (Ty::Applied(TypeConstructorId::Set, vec![Ty::Int].into()), "Set[Int]"),
        (Ty::Applied(TypeConstructorId::Option, vec![Ty::Int].into()), "Option[Int]"),
        (Ty::Applied(TypeConstructorId::Result, vec![Ty::Int, Ty::String].into()), "Result[Int, String]"),
        (Ty::Tuple(vec![Ty::Int, Ty::String].into()), "(Int, String)"),
        (named("Pt"), "Pt"),
        (named("Sh"), "Sh"),
        (Ty::Record { fields: vec![(almide::intern::sym("x"), Ty::Int)] }, "{ x: Int }"),
        (Ty::Fn { params: vec![Ty::Int], ret: Box::new(Ty::Int), is_effect: false }, "(Int) -> Int"),
    ]
}

#[test]
fn every_parameter_type_names_rows_that_exist() {
    for (ty, spelling) in every_ty_variant() {
        let rows = covering_rows(&ty).unwrap_or_else(|why| panic!("{spelling} is a parameter type: {why}"));
        for id in rows {
            assert!(ROWS.iter().any(|r| r.id == *id), "{spelling} names row `{id}`, which is not in ROWS");
        }
        // The C side: a type the table accepts has a run row; the rest are
        // the E090 program's business (`c_types_without_a_c_form_are_e090`).
        if almide::types::extern_abi::c_param_abi(&ty).is_some() {
            assert!(
                C_ROWS.iter().any(|r| r.almide_ty == spelling) || C_PARAM_ROWS_ELSEWHERE.contains(&spelling),
                "{spelling} has a C form, and no C_ROWS row exercises it"
            );
        }
    }
}

const PRELUDE: &str = "import bytes\nimport ffi\n\ntype Pt = { x: Int, y: Int }\ntype Sh = | Circle(Int) | Sq(Int)\n\n";

fn rust_program(rows: &[Row], target: &str) -> (String, String) {
    let mut almd = String::from(PRELUDE);
    let mut host = String::from("#![allow(dead_code, unused_imports)]\nuse crate::*;\n\n");
    for r in rows {
        almd.push_str(&format!(
            "@extern({target}, \"crate::host\", \"f_{id}\")\nfn f_{id}({p}) -> {ret} = _\n\n",
            id = r.id, p = r.almide_params, ret = r.almide_ret
        ));
        host.push_str(&format!(
            "pub fn f_{id}({p}) -> {ret} {{ {body} }}\n",
            id = r.id, p = r.host_params, ret = r.host_ret, body = r.host_body
        ));
    }
    almd.push_str("effect fn main() -> Unit = {\n");
    for r in rows {
        almd.push_str(&format!("  {}\n", r.call));
    }
    almd.push_str("}\n");
    (almd, host)
}

/// Write `almd` + `host` as a package in a fresh dir and run `almide <args>`
/// on it: (success, stdout, stderr).
fn run_package(tag: &str, almd: &str, host: &str, args: &[&str]) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("almide_extern_abi_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("native")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let allow = if almd.contains("println(") { "\"IO.stdout\"" } else { "" };
    std::fs::write(dir.join("almide.toml"), format!("[package]\nname = \"extern_abi\"\n\n[permissions]\nallow = [{allow}]\nnative = [\".\"]\n")).unwrap();
    std::fs::write(dir.join("src/main.almd"), almd).unwrap();
    std::fs::write(dir.join("native/host.rs"), host).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(&dir)
        .env("ALMIDE_RUN_PROJECT_DIR", dir.join(".run"))
        .env("ALMIDE_VERIFIED_DEBUG", "1")
        .args(args)
        .arg(Path::new("src/main.almd"))
        .output()
        .expect("spawn almide");
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn assert_rust_target(target: &str) {
    let (almd, host) = rust_program(ROWS, target);
    let (ok, stdout, stderr) = run_package(target, &almd, &host, &["run"]);
    assert!(
        ok,
        "the @extern({target}) ABI matrix failed to build or run\n--- stderr ---\n{stderr}\n--- program ---\n{almd}\n--- host ---\n{host}"
    );
    let expected: String = ROWS.iter().map(|r| format!("{}\n", r.expected)).collect();
    assert_eq!(stdout, expected, "@extern({target}) rows printed the wrong values\n--- program ---\n{almd}");
}

#[test]
fn every_rust_row_compiles_against_its_documented_host_signature_and_runs() {
    assert_rust_target("rust");
}

/// The growing v1 boundary must execute the host implementation, without
/// silently passing this matrix through the reference renderer. The complete
/// ABI matrix above remains required while the remaining adapters are added.
#[test]
fn native_v1_foreign_value_adapters_execute_the_documented_rust_abi() {
    let ids = ["int", "int8", "int16", "int32", "int64", "uint8", "uint16",
        "uint32", "uint64", "float", "float32", "float64", "bool", "unit",
        "string", "bytes", "list", "list_str", "option", "result", "tuple",
        "two", "ret_bytes", "ret_string", "ret_list_str", "ret_opt_str",
        "map", "set", "matrix", "ret_matrix",
        "mut_list", "mut_bytes", "mut_str", "mut_list_str", "fn"];
    let rows: Vec<Row> = ids.iter().map(|id| ROWS.iter().find(|r| r.id == *id).unwrap().clone()).collect();
    for target in ["rust", "rs"] {
        let (almd, host) = rust_program(&rows, target);
        let (ok, stdout, stderr) = run_package(&format!("v1_{target}"), &almd, &host, &["run"]);
        assert!(ok, "{target}: {stderr}");
        assert!(stderr.contains("native: v1 trust-spine render"), "foreign values fell back: {stderr}");
        let expected: String = rows.iter().map(|r| format!("{}\n", r.expected)).collect();
        assert_eq!(stdout, expected, "{target}: {stderr}");
    }
}

/// A callback uses the program's value types, rather than the structural
/// std::String conversion used by a direct foreign argument. Exercise both
/// carrier values passed by value and heap values lent to native dispatch.
#[test]
fn native_v1_foreign_callbacks_preserve_value_types() {
    let rows = [
        Row { id: "cb_string", almide_params: "f: (String) -> String", almide_ret: "String",
            host_params: "f: &dyn Fn(AlmideString) -> AlmideString", host_ret: "String",
            host_body: "format!(\"{}:{}\", f(AlmideString::from(\"a\")), f(AlmideString::from(\"b\")))",
            call: "let suffix = \"!\"\n  println(f_cb_string((s) => s + suffix))\n  println(suffix)", expected: "a!:b!\n!" },
        Row { id: "cb_option", almide_params: "f: (Int?) -> Int?", almide_ret: "Int",
            host_params: "f: &dyn Fn(Option<i64>) -> Option<i64>", host_ret: "i64",
            host_body: "f(Some(5)).unwrap() + f(None).unwrap_or(7)",
            call: "println(int.to_string(f_cb_option((x) => x)))", expected: "12" },
        Row { id: "cb_result", almide_params: "f: (Result[Int, String]) -> Result[Int, String]", almide_ret: "Int",
            host_params: "f: &dyn Fn(Result<i64, AlmideString>) -> Result<i64, AlmideString>", host_ret: "i64",
            host_body: "f(Ok(5)).unwrap() + f(Err(AlmideString::from(\"bad\"))).unwrap_err().len() as i64",
            call: "println(int.to_string(f_cb_result((x) => x)))", expected: "8" },
        Row { id: "cb_list", almide_params: "f: (List[String]) -> List[String]", almide_ret: "Int",
            host_params: "f: &dyn Fn(Vec<AlmideString>) -> Vec<AlmideString>", host_ret: "i64",
            host_body: "f(vec![AlmideString::from(\"abc\")]).iter().map(|s| s.len() as i64).sum()",
            call: "println(int.to_string(f_cb_list((x) => x)))", expected: "3" },
        Row { id: "cb_bytes", almide_params: "f: (Bytes) -> Bytes", almide_ret: "Int",
            host_params: "f: &dyn Fn(AlmideRcCow<Vec<u8>>) -> AlmideRcCow<Vec<u8>>", host_ret: "i64",
            host_body: "f(vec![2u8, 3u8].into()).iter().map(|b| *b as i64).sum()",
            call: "println(int.to_string(f_cb_bytes((x) => x)))", expected: "5" },
        Row { id: "cb_matrix", almide_params: "f: (Matrix) -> Matrix", almide_ret: "Int",
            host_params: "f: &dyn Fn(AlmideRcCow<AlmideMatrix>) -> AlmideRcCow<AlmideMatrix>", host_ret: "i64",
            host_body: "f(AlmideMatrix { rows: 2, cols: 1, data: vec![0.0; 2] }.into()).rows as i64",
            call: "println(int.to_string(f_cb_matrix((x) => x)))", expected: "2" },
    ];
    let mut failures = Vec::new();
    for row in &rows {
        let (almd, host) = rust_program(std::slice::from_ref(row), "rust");
        let (ok, stdout, stderr) = run_package(row.id, &almd, &host, &["run"]);
        if !ok || stdout != format!("{}\n", row.expected) || !stderr.contains("native: v1 trust-spine render") {
            failures.push(format!("{}: success={ok}, stdout={stdout:?}\n{stderr}", row.id));
        }
    }
    assert!(failures.is_empty(), "{} callback ABI rows failed:\n{}", failures.len(), failures.join("\n"));
}

/// `rs` is the older spelling of `rust`: the same wrapper, the same ABI.
#[test]
fn every_rust_row_runs_under_the_rs_spelling_too() {
    assert_rust_target("rs");
}

/// One `@extern(c)` row: the Almide type, the C type of the host fn, and a
/// value to round-trip. The host fn is `extern "C"`, defined in the package's
/// own `native/host.rs` and linked through the `@extern(c, "c", …)` block.
struct CRow {
    id: &'static str,
    almide_ty: &'static str,
    c_ty: &'static str,
    /// Host body over `v`, returning `c_ty` (param rows return what they read).
    host_body: &'static str,
    /// The argument expression, and what printing the round-tripped value shows.
    arg: &'static str,
    print: &'static str,
    expected: &'static str,
}

/// C parameter types exercised by `c_program`'s hand-written rows rather than
/// a [`C_ROWS`] round-trip: `String` (the `strlen` row — a C string is not a
/// return type).
const C_PARAM_ROWS_ELSEWHERE: &[&str] = &["String"];

const C_ROWS: &[CRow] = &[
    CRow { id: "int", almide_ty: "Int", c_ty: "i64", host_body: "v + 1", arg: "41", print: "int.to_string(r)", expected: "42" },
    // `Int` is an `int64_t` (dialect epoch 15, #4447): a value past 32 bits crosses whole.
    CRow { id: "int_wide", almide_ty: "Int", c_ty: "i64", host_body: "v + 1", arg: "5000000000", print: "int.to_string(r)", expected: "5000000001" },
    CRow { id: "int8", almide_ty: "Int8", c_ty: "i8", host_body: "v - 1", arg: "a_i8", print: "int.to_string(int.from(r))", expected: "-4" },
    CRow { id: "int16", almide_ty: "Int16", c_ty: "i16", host_body: "v + 1", arg: "a_i16", print: "int.to_string(int.from(r))", expected: "301" },
    CRow { id: "int32", almide_ty: "Int32", c_ty: "i32", host_body: "v + 1", arg: "a_i32", print: "int.to_string(int.from(r))", expected: "70001" },
    CRow { id: "int64", almide_ty: "Int64", c_ty: "i64", host_body: "v + 1", arg: "a_i64", print: "int.to_string(r)", expected: "6" },
    CRow { id: "uint8", almide_ty: "UInt8", c_ty: "u8", host_body: "v + 1", arg: "a_u8", print: "int.to_string(int.from(r))", expected: "201" },
    CRow { id: "uint16", almide_ty: "UInt16", c_ty: "u16", host_body: "v + 1", arg: "a_u16", print: "int.to_string(int.from(r))", expected: "60001" },
    CRow { id: "uint32", almide_ty: "UInt32", c_ty: "u32", host_body: "v + 1", arg: "a_u32", print: "int.to_string(int.from(r))", expected: "8" },
    CRow { id: "uint64", almide_ty: "UInt64", c_ty: "u64", host_body: "v + 1", arg: "a_u64", print: "int.to_string(int.from_wrapping(r))", expected: "9" },
    CRow { id: "float", almide_ty: "Float", c_ty: "f64", host_body: "v * 2.0", arg: "1.25", print: "float.to_string(r)", expected: "2.5" },
    CRow { id: "float32", almide_ty: "Float32", c_ty: "f32", host_body: "v * 2.0", arg: "a_f32", print: "float.to_string(float.from(r))", expected: "3.0" },
    CRow { id: "float64", almide_ty: "Float64", c_ty: "f64", host_body: "v * 2.0", arg: "a_f64", print: "float.to_string(r)", expected: "18.0" },
    CRow { id: "bool", almide_ty: "Bool", c_ty: "i32", host_body: "1 - v", arg: "false", print: "\"${r}\"", expected: "true" },
    CRow { id: "rawptr", almide_ty: "Handle", c_ty: "*mut u8", host_body: "v", arg: "c_null(0)", print: "int.to_string(c_is_null(r))", expected: "1" },
];

/// The C side: every row above as `c_<id>(v: T) -> T` over an `extern "C"`
/// host fn `cf_<id>`, plus the `String` parameter row (`strlen`-shaped; the
/// wrapper passes a NUL-terminated copy) and a `Unit` return.
fn c_program() -> (String, String) {
    let mut almd = String::from(PRELUDE);
    let mut host = String::from("#![allow(dead_code, unused_imports, clippy::missing_safety_doc)]\n\n");
    for r in C_ROWS {
        almd.push_str(&format!(
            "@extern(c, \"c\", \"cf_{id}\")\nfn c_{id}(v: {t}) -> {t} = _\n\n",
            id = r.id, t = r.almide_ty
        ));
        host.push_str(&format!(
            "#[no_mangle]\npub extern \"C\" fn cf_{id}(v: {c}) -> {c} {{ {body} }}\n",
            id = r.id, c = r.c_ty, body = r.host_body
        ));
    }
    almd.push_str(concat!(
        "@extern(c, \"c\", \"cf_strlen\")\nfn c_strlen(s: String) -> Int = _\n\n",
        "@extern(c, \"c\", \"cf_note\")\nfn c_note(n: Int) -> Unit = _\n\n",
        "@extern(c, \"c\", \"cf_null\")\nfn c_null(n: Int) -> Handle = _\n\n",
        "@extern(c, \"c\", \"cf_is_null\")\nfn c_is_null(p: Handle) -> Int = _\n\n",
    ));
    host.push_str(concat!(
        "#[no_mangle]\npub unsafe extern \"C\" fn cf_strlen(s: *const u8) -> i64 { unsafe { std::ffi::CStr::from_ptr(s as *const std::ffi::c_char) }.to_bytes().len() as i64 }\n",
        "#[no_mangle]\npub extern \"C\" fn cf_note(_n: i64) {}\n",
        "#[no_mangle]\npub extern \"C\" fn cf_null(_n: i64) -> *mut u8 { std::ptr::null_mut() }\n",
        "#[no_mangle]\npub extern \"C\" fn cf_is_null(p: *mut u8) -> i64 { p.is_null() as i64 }\n",
    ));
    almd.push_str(concat!(
        "effect fn main() -> Unit = {\n",
        "  let a_i8: Int8 = -3\n  let a_i16: Int16 = 300\n  let a_i32: Int32 = 70000\n  let a_i64: Int64 = 5\n",
        "  let a_u8: UInt8 = 200\n  let a_u16: UInt16 = 60000\n  let a_u32: UInt32 = 7\n  let a_u64: UInt64 = 8\n",
        "  let a_f32: Float32 = 1.5\n  let a_f64: Float64 = 9.0\n",
    ));
    for r in C_ROWS {
        almd.push_str(&format!("  let r_{id} = c_{id}({arg})\n  println({print})\n",
            id = r.id, arg = r.arg, print = r.print.replace("(r)", &format!("(r_{})", r.id)).replace("${r}", &format!("${{r_{}}}", r.id))));
    }
    almd.push_str(concat!(
        "  let a_s = \"hello\"\n",
        "  println(int.to_string(c_strlen(a_s)))\n",
        "  println(int.to_string(c_strlen(a_s + \"!\")))\n",
        "  println(int.to_string(c_strlen(\"ab\\u{0}cd\")))\n",
        "  c_note(1)\n",
        "  println(a_s)\n",
        "}\n",
    ));
    (almd, host)
}

#[test]
#[cfg(unix)] // links `-lc`; the C binding is exercised where a libc is the platform's
fn every_c_row_compiles_against_its_c_prototype_and_runs() {
    let (almd, host) = c_program();
    let (ok, stdout, stderr) = run_package("c", &almd, &host, &["run"]);
    assert!(
        ok,
        "the @extern(c) ABI matrix failed to build or run\n--- stderr ---\n{stderr}\n--- program ---\n{almd}\n--- host ---\n{host}"
    );
    let mut expected: String = C_ROWS.iter().map(|r| format!("{}\n", r.expected)).collect();
    // strlen: the text, the text + "!", and the copy stops at an interior NUL.
    expected.push_str("5\n6\n2\nhello\n");
    assert_eq!(stdout, expected, "@extern(c) rows printed the wrong values\n--- program ---\n{almd}");
}

/// Every type the C table has no row for — as a parameter, and every return
/// the C table refuses — must be E090 at `check`, one diagnostic each.
#[test]
fn c_types_without_a_c_form_are_e090() {
    use almide::types::extern_abi::{c_param_abi, c_return_abi};
    let mut almd = String::from(PRELUDE);
    let mut want = Vec::new();
    for (i, (ty, spelling)) in every_ty_variant().into_iter().enumerate() {
        if c_param_abi(&ty).is_none() {
            almd.push_str(&format!("@extern(c, \"c\", \"p{i}\")\nfn p{i}(v: {spelling}) -> Int = _\n\n"));
            want.push(format!("fn 'p{i}': parameter 'v' has type"));
        }
        if c_return_abi(&ty).is_none() {
            almd.push_str(&format!("@extern(c, \"c\", \"r{i}\")\nfn r{i}(n: Int) -> {spelling} = _\n\n"));
            want.push(format!("fn 'r{i}': return type"));
        }
    }
    almd.push_str("@extern(c, \"c\", \"m\")\nfn m(mut n: Int) -> Unit = _\n\n");
    want.push("fn 'm': `mut` parameter 'n'".to_string());
    almd.push_str("effect fn main() -> Unit = println(\"x\")\n");
    let (ok, stdout, stderr) = run_package("c_e090", &almd, "", &["check"]);
    let out = format!("{stdout}{stderr}");
    assert!(!ok, "check accepted @extern(c) types with no C form:\n{almd}");
    for w in &want {
        assert!(out.contains(w), "no E090 for `{w}`\n--- check output ---\n{out}\n--- program ---\n{almd}");
    }
    let e090 = out.matches("error[E090]").count();
    assert_eq!(e090, want.len(), "one E090 per declaration\n--- check output ---\n{out}");
    // The rows the table DOES accept are clean: the run program checks.
    let (almd_ok, host) = c_program();
    let (ok, _, stderr) = run_package("c_clean", &almd_ok, &host, &["check"]);
    assert!(ok, "check refused the accepted @extern(c) rows:\n{stderr}");
}

/// ADR-0031 D2, D3, D6 on the native C ABI. A `Region` parameter is two C
/// arguments, the base and the runtime's `size_t` length (`cf_fill` writes
/// exactly `len` bytes, so a wrong length would show in the read-back); a
/// `@region(len = n, release = "…")` return is a read-only Region of `n`
/// bytes whose release function runs exactly once, after the last copy of the
/// region dropped — never while one is alive, never twice.
#[test]
#[cfg(unix)]
fn a_region_crosses_c_as_pointer_and_length_and_is_released_once() {
    let almd = concat!(
        "import ffi\n\n",
        "@extern(c, \"c\", \"cf_fill\")\nfn c_fill(buf: Region, byte: Int) -> Unit = _\n\n",
        "@extern(c, \"c\", \"cf_buf_new\")\n@region(len = n, release = \"cf_buf_free\")\nfn c_buf_new(n: Int) -> Region = _\n\n",
        "@extern(c, \"c\", \"cf_freed\")\nfn c_freed() -> Int = _\n\n",
        "fn show(r: Result[Bytes, String]) -> String = match r {\n  ok(b) => bytes.to_list(b) |> list.map((x) => int.to_string(x)) |> list.join(\",\"),\n  err(e) => \"err \" + e,\n}\n\n",
        "effect fn use_buf() -> Unit = {\n",
        "  let r = c_buf_new(3)\n  let copy = r\n",
        "  println(\"len ${ffi.len(r)} writable ${ffi.is_writable(r)}\")\n",
        "  println(show(ffi.read(copy, 0, 3)))\n",
        "  println(show(ffi.read(r, 1, 3)))\n",
        "  println(\"freed while held ${c_freed()}\")\n",
        "}\n\n",
        "effect fn main() -> Unit = {\n",
        "  let w = ffi.alloc(4)!\n  c_fill(w, 7)\n  println(show(ffi.read(w, 0, 4)))\n",
        "  use_buf()!\n",
        "  println(\"freed after ${c_freed()}\")\n",
        "}\n",
    );
    let host = concat!(
        "#![allow(dead_code, unused_imports, clippy::missing_safety_doc)]\n\n",
        "static FREED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);\n",
        "#[no_mangle]\npub unsafe extern \"C\" fn cf_fill(buf: *mut u8, len: usize, byte: i64) { for i in 0..len { unsafe { *buf.add(i) = byte as u8 } } }\n",
        "#[no_mangle]\npub extern \"C\" fn cf_buf_new(n: i64) -> *mut u8 { let v: Vec<u8> = (1..=n as u8).collect(); Box::into_raw(v.into_boxed_slice()) as *mut u8 }\n",
        "#[no_mangle]\npub unsafe extern \"C\" fn cf_buf_free(p: *mut u8) { FREED.fetch_add(1, std::sync::atomic::Ordering::SeqCst); unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, 3))) } }\n",
        "#[no_mangle]\npub extern \"C\" fn cf_freed() -> i64 { FREED.load(std::sync::atomic::Ordering::SeqCst) as i64 }\n",
    );
    let (ok, stdout, stderr) = run_package("c_region", almd, host, &["run"]);
    assert!(ok, "the Region C ABI program failed\n--- stderr ---\n{stderr}\n--- program ---\n{almd}");
    assert_eq!(
        stdout,
        concat!(
            "7,7,7,7\n",
            "len 3 writable false\n",
            "1,2,3\n",
            "err ffi.read: 3 bytes at offset 1 are outside a region of 3 bytes\n",
            "freed while held 0\n",
            "freed after 1\n",
        ),
        "--- program ---\n{almd}"
    );
}

/// A `Region` return without its length clause is E090: the declaration is
/// the one place a foreign buffer's length can be stated (ADR-0031 D2).
#[test]
fn a_region_return_without_a_region_clause_is_e090() {
    let almd = "import ffi\n\n@extern(c, \"c\", \"cf_buf_new\")\nfn c_buf_new(n: Int) -> Region = _\n\n@extern(c, \"c\", \"cf_bad\")\n@region(len = m, release = \"free\")\nfn c_bad(n: Int) -> Region = _\n\neffect fn main() -> Unit = println(\"x\")\n";
    let (ok, stdout, stderr) = run_package("c_region_e090", almd, "", &["check"]);
    let out = format!("{stdout}{stderr}");
    assert!(!ok, "check accepted a Region return with no length:\n{out}");
    assert!(out.contains("fn 'c_buf_new': a Region return needs the length"), "{out}");
    assert!(out.contains("`len = m` names no parameter"), "{out}");
}

/// #4353: a binding with both `@extern(wasm)` and `@extern(rust)` and a
/// `Region` parameter. The Rust host takes the same two values the wasm host
/// does, `(base, len)`, and the wasm leg accepts the parameter (it refused
/// it with E082 `extern-native` when the native attr was left on the
/// split-off wrapper). The JS-host run of the same shape is
/// `spec/wasm_host_js/extern_region_dual_binding.almd`.
#[test]
fn a_region_param_of_a_dual_wasm_and_rust_binding_is_base_and_length_on_both() {
    let almd = concat!(
        "import ffi\n\n",
        "@extern(wasm, \"sys\", \"log\")\n@extern(rust, \"crate::host\", \"log\")\nfn log(buf: Region) -> Unit = _\n\n",
        "fn say(s: String) -> Unit = log(ffi.region(bytes.from_string(s)))\n\n",
        "effect fn main() -> Unit = {\n  say(\"hi\")\n  say(\"añb\")\n}\n",
    );
    let host = concat!(
        "pub fn log(base: *mut u8, len: usize) {\n",
        "    let seen = unsafe { std::slice::from_raw_parts(base, len) };\n",
        "    println!(\"{} {}\", len, String::from_utf8_lossy(seen));\n",
        "}\n",
    );
    let (ok, stdout, stderr) = run_package("dual_region", almd, host, &["run"]);
    assert!(ok, "the dual Region binding failed on native\n--- stderr ---\n{stderr}\n--- program ---\n{almd}");
    assert_eq!(stdout, "2 hi\n4 añb\n", "--- program ---\n{almd}");
    let (ok, stdout, stderr) = run_package("dual_region_wasm", almd, host, &["check", "--target", "wasm"]);
    assert!(ok, "check --target wasm refused the dual Region binding\n{stdout}{stderr}");
}

#[test]
fn native_v1_foreign_target_overrides_the_body_and_preserves_effect_results() {
    let almd = r#"
@extern(rust, "std::cmp", "min")
fn selected(a: Int, b: Int) -> Int = if a > b then a else b

@extern(rust, "crate::host", "answer")
effect fn answer(okay: Bool) -> Result[String, String] = err("fallback")

effect fn main() -> Unit = {
  println(int.to_string(selected(2, 9)))
  println(match answer(true) { ok(s) => s, err(e) => e })
  println(match answer(false) { ok(s) => s, err(e) => e })
}
"#;
    let host = r#"pub fn answer(okay: bool) -> Result<String, String> {
        if okay { Ok("host-ok".into()) } else { Err("host-err".into()) }
    }"#;
    let (ok, stdout, stderr) = run_package("v1_priority_effect", almd, host, &["run"]);
    assert!(ok, "{stderr}");
    assert!(stderr.contains("native: v1 trust-spine render"), "{stderr}");
    assert_eq!(stdout, "2\nhost-ok\nhost-err\n");
}

#[test]
fn native_v1_foreign_list_sink_is_not_replaced_by_its_fallback() {
    let almd = r#"
@extern(rust, "crate::host", "count")
fn count(xs: List[Int]) -> Int = list.len(xs)
effect fn main() -> Unit = {
  let xs = [1, 2, 3]
  println(int.to_string(count(list.map(xs, (x) => x + 1))))
  println(int.to_string(list.len(xs)))
}
"#;
    let host = "pub fn count(xs: &[i64]) -> i64 { xs.iter().sum::<i64>() + 100 }";
    let (ok, stdout, stderr) = run_package("v1_sink", almd, host, &["run"]);
    assert!(ok, "{stderr}");
    assert!(stderr.contains("native: v1 trust-spine render"), "{stderr}");
    assert_eq!(stdout, "109\n3\n");
}

/// Audit every documented host signature separately so one unsupported type
/// cannot hide the remaining v1 migration work behind a whole-package fallback.
#[test]
#[ignore = "the v1 render lacks the foreign record and variant representations: two rows fall back to the standard codegen (#4641)"]
fn native_v1_all_documented_rust_rows() {
    let mut failures = Vec::new();
    for row in ROWS {
        let mut rows = vec![row.clone()];
        if matches!(row.id, "rawptr" | "ret_rawptr") {
            rows.push(ROWS.iter().find(|r| r.id != row.id && matches!(r.id, "rawptr" | "ret_rawptr")).unwrap().clone());
        }
        let (almd, host) = rust_program(&rows, "rust");
        let (ok, stdout, stderr) = run_package(&format!("v1_all_{}", row.id), &almd, &host, &["run"]);
        let expected: String = rows.iter().map(|r| format!("{}\n", r.expected)).collect();
        if !ok || stdout != expected || !stderr.contains("native: v1 trust-spine render") {
            failures.push(format!("{}: success={ok}, correct={}\n{stderr}", row.id, stdout == expected));
        }
    }
    assert!(failures.is_empty(), "{} documented ABI rows still fail v1:\n{}", failures.len(), failures.join("\n"));
}
