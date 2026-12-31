mod harness;

static COLLECTOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

const HEAD: &str = r#"type Row = { pair: (String, String), name: String }
    fn put(xs: List[Int], i: Int, v: Int) -> List[Int] = list.set(xs, i, v)
    fn show(xs: List[Int]) -> String = xs |> list.map((x) => int.to_string(x)) |> list.join(",")
    fn pair(i: Int) -> (String, String) = ("a" + int.to_string(i), "b" + int.to_string(i))
    fn swap(p: (String, String)) -> (String, String) = match p { (a, b) => (b, a) }
"#;

struct Built {
    swap: Option<String>,
    allocs: u64,
    stdout: String,
}

fn build(rest: &str) -> Built {
    let src = format!("{HEAD}\n{rest}");
    let _alone = COLLECTOR.lock().unwrap_or_else(|p| p.into_inner());
    let ir = almide_spine::s5::lower_to_ir("last_read.almd", &src).expect("front");
    almide_wasm::witness::start_collecting();
    let bytes = {
        let _counts = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("emit")
    };
    let mut certs: std::collections::BTreeMap<_, _> = almide_wasm::witness::take().into_iter().collect();
    for (name, cert) in &certs {
        assert!(almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes()), "{name}: {cert}");
    }
    let run = harness::run_wasm(&bytes).expect("run");
    assert_eq!(run.exit, 0, "{}", run.stderr);
    let counts = run.alloc_count.as_ref().expect("the harness counts allocations");
    assert_eq!(counts.allocs, counts.frees);
    Built { swap: certs.remove("swap"), allocs: counts.allocs as u64, stdout: run.stdout.clone() }
}

fn takes(b: &Built) -> bool {
    b.swap.as_ref().is_some_and(|c| c.contains('u') && c.contains('k'))
}

fn steps(n: u32, reread: bool) -> Built {
    let kept = if reread { "list.len(a)" } else { "3" };
    build(&format!(
        r#"fn steps(xs: List[Int], n: Int) -> List[Int] =
          if n == 0 then xs
          else {{
            let a = put(xs, n % 3, n)
            let b = put(a, (n + 1) % 3, 0 - {kept})
            steps(b, n - 1)
          }}
        fn main() -> Unit = println(show(steps(list.range(0, 3), {n})))"#
    ))
}

#[test]
fn a_value_passed_for_the_last_time_is_updated_in_place() {
    let (short, long) = (steps(3, false), steps(6, false));
    assert_eq!(short.allocs, long.allocs);
    assert_eq!(long.stdout, "-3,1,-3\n");
}

#[test]
fn a_value_read_later_in_the_same_call_is_copied() {
    let (short, long) = (steps(3, true), steps(6, true));
    assert!(long.allocs > short.allocs, "{} {}", short.allocs, long.allocs);
    assert_eq!(long.stdout, "-3,1,-3\n");
}

#[test]
fn a_value_read_after_the_call_keeps_its_contents() {
    let b = build(
        r#"fn main() -> Unit = {
          let a = put(list.range(0, 3), 0, 7)
          let b = put(a, 1, 8)
          println("${show(a)} ${show(b)}")
        }"#,
    );
    assert_eq!(b.stdout, "7,1,2 7,8,2\n");
}

#[test]
fn a_value_from_outside_the_loop_is_kept_for_the_next_round() {
    let b = build(
        r#"fn main() -> Unit = {
          let base = list.range(0, 3)
          for i in 0..<3 { println(show(put(base, 0, i + 5))) }
        }"#,
    );
    assert_eq!(b.stdout, "5,1,2\n6,1,2\n7,1,2\n");
}

#[test]
fn a_match_takes_a_parameter_whose_calls_pass_a_fresh_let_for_the_last_time() {
    let b = build(
        r#"fn main() -> Unit = {
          let p = pair(1)
          let q = swap(p)
          println("${q}")
        }"#,
    );
    assert!(takes(&b), "{:?}", b.swap);
    assert_eq!(b.stdout, "(\"b1\", \"a1\")\n");
}

#[test]
fn a_let_that_reads_a_field_does_not_count_as_handed_over() {
    let b = build(
        r#"fn main() -> Unit = {
          let row = { pair: pair(1), name: "r" }
          let p = row.pair
          let q = swap(p)
          println("${q} ${row.pair}")
        }"#,
    );
    assert!(!takes(&b), "{:?}", b.swap);
    assert_eq!(b.stdout, "(\"b1\", \"a1\") (\"a1\", \"b1\")\n");
}
