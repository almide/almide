mod harness;

static COLLECTOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

const HEAD: &str = r#"fn mark(s: String) -> String = s + "!"
    fn pair(i: Int) -> (String, String) = ("a" + int.to_string(i), "b" + int.to_string(i))
    fn same(p: (String, String)) -> (String, String) = p
    fn swap(p: (String, String)) -> (String, String) = match p { (a, b) => (b, a) }
"#;

fn swap_line(main: &str) -> (String, harness::RunResult) {
    let src = format!("{HEAD}\n{main}");
    let _alone = COLLECTOR.lock().unwrap_or_else(|p| p.into_inner());
    let ir = almide_spine::s5::lower_to_ir("param.almd", &src).expect("front");
    almide_wasm::witness::start_collecting();
    let bytes = {
        let _counts = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("emit")
    };
    let certs: std::collections::BTreeMap<_, _> = almide_wasm::witness::take().into_iter().collect();
    for (name, cert) in &certs {
        assert!(almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes()), "{name}: {cert}");
    }
    let run = harness::run_wasm(&bytes).expect("run");
    assert_eq!(run.exit, 0, "{}", run.stderr);
    let counts = run.alloc_count.as_ref().expect("the harness counts allocations");
    assert_eq!(counts.allocs, counts.frees);
    (certs["swap"].clone(), run)
}

fn takes(cert: &str) -> bool {
    cert.contains('u') && cert.contains('k')
}

#[test]
fn a_parameter_every_call_hands_over_is_taken_apart() {
    let (cert, run) = swap_line(
        r#"fn main() -> Unit = {
          var p = pair(1)
          for i in 0..<3 { p = swap(p) }
          println("${p} ${swap(pair(2))}")
        }"#,
    );
    assert!(takes(&cert), "{cert}");
    assert_eq!(run.stdout, "(\"b1\", \"a1\") (\"b2\", \"a2\")\n");
}

#[test]
fn a_parameter_one_call_only_lends_stays_borrowed() {
    let (cert, run) = swap_line(
        r#"fn main() -> Unit = {
          let held = pair(1)
          println("${swap(pair(2))} ${swap(held)} ${held}")
        }"#,
    );
    assert!(!takes(&cert), "{cert}");
    assert_eq!(run.stdout, "(\"b2\", \"a2\") (\"b1\", \"a1\") (\"a1\", \"b1\")\n");
}

#[test]
fn a_function_used_as_a_value_keeps_its_parameter_borrowed() {
    let (cert, run) = swap_line(
        r#"fn main() -> Unit = {
          let held = [pair(1)]
          println("${swap(pair(2))} ${held |> list.map(swap)} ${held}")
        }"#,
    );
    assert!(!takes(&cert), "{cert}");
    assert_eq!(run.stdout, "(\"b2\", \"a2\") [(\"b1\", \"a1\")] [(\"a1\", \"b1\")]\n");
}

#[test]
fn a_value_handed_over_while_another_name_holds_it_stays_whole() {
    let (cert, run) = swap_line(
        r#"fn main() -> Unit = {
          var p = pair(1)
          let old = same(p)
          p = swap(p)
          println("${p} ${old}")
        }"#,
    );
    assert!(takes(&cert), "{cert}");
    assert_eq!(run.stdout, "(\"b1\", \"a1\") (\"a1\", \"b1\")\n");
}

#[test]
fn a_variable_another_name_is_bound_to_is_not_handed_over() {
    let (cert, run) = swap_line(
        r#"fn main() -> Unit = {
          var p = pair(1)
          let old = p
          p = swap(p)
          println("${p} ${old}")
        }"#,
    );
    assert!(!takes(&cert), "{cert}");
    assert_eq!(run.stdout, "(\"b1\", \"a1\") (\"a1\", \"b1\")\n");
}
