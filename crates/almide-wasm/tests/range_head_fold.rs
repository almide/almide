mod harness;
use harness::run_wasm;

fn requested(src: &str) -> (String, u64, u64, u64) {
    let ir = almide_spine::s5::lower_to_ir("range_head_fold.almd", src).expect("front");
    let bytes = {
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe")
    };
    let r = run_wasm(&bytes).expect("run");
    assert_eq!(r.exit, 0, "{}", r.stderr);
    let c = r.alloc_count.expect("the armed module exports the counters");
    (r.stdout, c.bytes, c.allocs, c.frees)
}

fn program(head: &str, fold: &str, n: u64) -> String {
    let head = head.replace("{n}", &n.to_string());
    format!("effect fn main() -> Unit = {{\n  let r = {head} {fold}\n  println(\"${{r}}\")\n}}\n")
}

const HEADS: [&str; 2] = ["list.range(3, {n})", "(3..<{n})"];

const SHAPES: [(&str, &str); 3] = [
    ("bare fold", "|> list.fold(0, (a, x) => a + x)"),
    ("fused map/filter fold", "|> list.map((x) => x * 3) |> list.filter((x) => x % 2 == 0) |> list.fold(0, (a, x) => a + x)"),
    ("fold with a heap accumulator", "|> list.fold(\"\", (a, x) => if x == 7 then a + \"seven\" else a)"),
];

#[test]
fn a_range_head_folded_once_allocates_nothing_per_element() {
    let mut failures = Vec::new();
    for head in HEADS {
        for (name, fold) in SHAPES {
            let (out1, small, a1, f1) = requested(&program(head, fold, 1_000));
            let (_, large, a2, f2) = requested(&program(head, fold, 100_000));
            assert_eq!(a1, f1, "{head} {name}: n=1000 leaked {} block(s)", a1 - f1);
            assert_eq!(a2, f2, "{head} {name}: n=100000 leaked {} block(s)", a2 - f2);
            if large != small {
                failures.push(format!("{head} {name}: {small} -> {large} bytes requested as the span grew 100x"));
            }
            assert_eq!(out1, requested(&program(HEADS[0], fold, 1_000)).0, "{head} {name}");
        }
    }
    assert!(failures.is_empty(), "range heads materialized on wasm:\n{}", failures.join("\n"));
}

#[test]
fn a_fold_source_survives_an_init_that_rebinds_it() {
    let cases = [
        ("var xs = [\"a\", \"b\", \"c\"]\n  let r = xs |> list.fold({\n    xs = [\"z\"]\n    \"\"\n  }, (a, x) => a + x)", "abc"),
        ("var xs = [\"a\", \"b\", \"c\"]\n  let r = xs |> list.scan({\n    xs = [\"z\"]\n    \"\"\n  }, (a, x) => a + x)", "[\"a\", \"ab\", \"abc\"]"),
        ("var s = set.from_list([\"a\", \"b\"])\n  let r = s |> set.fold({\n    s = set.from_list([\"z\"])\n    \"\"\n  }, (a, x) => a + x)", "ab"),
        ("var m = [\"a\": \"1\", \"b\": \"2\"]\n  let r = m |> map.fold({\n    m = [\"z\": \"9\"]\n    \"\"\n  }, (a, (k, v)) => a + k + v)", "a1b2"),
    ];
    for (body, want) in cases {
        let src = format!("effect fn main() -> Unit = {{\n  {body}\n  println(\"${{r}}\")\n}}\n");
        let (out, _, allocs, frees) = requested(&src);
        assert_eq!(out.trim(), want, "{body}");
        assert_eq!(allocs, frees, "{body}: leaked {} block(s)", allocs - frees);
    }
}

#[test]
fn a_counted_range_head_reads_the_built_lists_sequence() {
    let cases = [
        ("list.range(5, 5) |> list.fold(42, (a, x) => a + x)", "42"),
        ("list.range(5, 2) |> list.fold(42, (a, x) => a + x)", "42"),
        ("list.range(-3, 3) |> list.fold(0, (a, x) => a * 2 + x)", "-132"),
        ("list.range(9223372036854775805, 9223372036854775807) |> list.fold(0, (a, x) => a * 0 + x)", "9223372036854775806"),
        ("list.range(0, 6) |> list.filter((x) => x % 2 == 1) |> list.fold(\"\", (a, x) => a + int.to_string(x))", "135"),
    ];
    for (expr, want) in cases {
        let src = format!("effect fn main() -> Unit = {{\n  let r = {expr}\n  println(\"${{r}}\")\n}}\n");
        let (out, ..) = requested(&src);
        assert_eq!(out.trim(), want, "{expr}");
    }
}
