//! #5013 — a byte buffer a fn only READS through the byte ops that borrow it
//! (`bytes.len`, the scalar position reads, a window copy's source:
//! `bytes_rw::borrows_buffer`) is a BORROWED parameter (src/param_borrow.rs).
//!
//! Before, any parameter handed straight to a stdlib op was owned — the safe
//! reading for an op with an rc == 1 fast path — so a matcher or a decoder
//! that takes its input by value paid a share and a release of the input on
//! every call. These ops only load from the block.

mod harness;

const PROGRAM: &str = r#"fn sum(src: Bytes, n: Int) -> Int = {
  var acc = bytes.len(src)
  for i in 0..<n {
    acc = acc + (bytes.get_u16_le(src, i) ?? 0)
  }
  acc
}

fn blit(mut dst: Bytes, src: Bytes, n: Int) -> Unit = {
  bytes.copy_from(dst, src, 1, 0, n)
}

fn listed(src: Bytes) -> List[Int] = bytes.to_list(src)

fn main() -> Unit = {
  let src = bytes.from_list([1, 2, 3, 4])
  var dst = bytes.zeros(4)
  var total = 0
  for round in 0..<3 {
    total = total + sum(src, 3)
    blit(dst, src, 2)
  }
  println("${total} ${bytes.to_list(dst)} ${listed(src)} ${bytes.to_list(src)}")
}
"#;

/// The ownership table itself, read from the export notes: `sum`'s buffer
/// and `blit`'s source are borrowed; `blit`'s destination (written) and a
/// buffer handed to an op outside the borrowing set stay owned.
#[test]
fn a_buffer_only_read_by_borrowing_ops_is_a_borrowed_parameter() {
    let ir = almide_spine::s5::lower_to_ir("lent_reads.almd", PROGRAM).expect("lowers");
    let owned = {
        let _host = almide_wasm::host_exports::JsHostGuard::set();
        almide_wasm::emit_program(&ir).expect("emits");
        almide_wasm::host_exports::export_param_owned()
    };
    assert_eq!(owned["sum"], [false, false], "sum(src, n): the buffer is only read");
    assert_eq!(owned["blit"][..2], [true, false], "blit(dst, src, ..): the destination is written, the source only read");
    assert_eq!(owned["listed"], [true], "listed(src): `bytes.to_list` is not a borrowing position");
}

/// The program runs the same on both legs, and every block the wasm leg
/// allocated is freed: a borrowed parameter's caller kept the credit and
/// released it exactly once.
#[test]
fn the_borrowed_buffer_is_released_exactly_once() {
    let ir = almide_spine::s5::lower_to_ir("lent_reads.almd", PROGRAM).expect("lowers");
    let bytes = {
        let _counts = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("emits")
    };
    let run = harness::run_wasm(&bytes).expect("runs");
    let interp = almide_spine::s5::run_file("lent_reads.almd", PROGRAM).expect("interp runs");
    assert_eq!((run.exit, interp.exit), (0, 0), "{} / {}", run.stderr, interp.stderr);
    assert_eq!(run.stdout, interp.stdout, "wasm and the interpreter disagree");
    assert_eq!(run.stdout, "6942 [0, 1, 2, 0] [1, 2, 3, 4] [1, 2, 3, 4]\n");
    let counts = run.alloc_count.expect("the harness counts allocations");
    assert_eq!(counts.allocs, counts.frees, "every block is freed once");
}
