mod harness;

const PROGRAM: &str = r#"fn sum(src: Bytes, n: Int) -> Int = {
  var acc = bytes.len(src)
  for i in 0..<n {
    acc = acc + (bytes.try_get_int(src, i, U16Le) ?? 0)
  }
  acc
}

fn blit(mut dst: Buf, src: Bytes, n: Int) -> Unit = {
  bytes.copy_from(dst, src, 1, 0, n)
}

fn listed(src: Bytes) -> List[Int] = bytes.to_list(src)

fn main() -> Unit = {
  let src = bytes.from_list([1, 2, 3, 4])
  var dst = bytes.buf(4)
  var total = 0
  for round in 0..<3 {
    total = total + sum(src, 3)
    blit(dst, src, 2)
  }
  println("${total} ${bytes.to_list(dst)} ${listed(src)} ${bytes.to_list(src)}")
}
"#;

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
