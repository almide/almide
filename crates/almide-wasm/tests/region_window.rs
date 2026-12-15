mod harness;
use harness::run_wasm;

const TREES: &str = r#"type Tree = Leaf | Node(Tree, Tree)

fn make(depth: Int) -> Tree =
  if depth == 0 then Leaf
  else Node(make(depth - 1), make(depth - 1))

fn check(tree: Tree) -> Int = match tree {
  Leaf => 1,
  Node(left, right) => check(left) + check(right) + 1,
}

fn check_trees(iterations: Int, depth: Int) -> Int = {
  var total = 0
  for _ in 0..<iterations {
    total = total + check(make(depth))
  }
  total
}

effect fn main() -> Unit = {
  let keep = make(6)
  println("sum=${check_trees(64, 8)} keep=${check(keep)} one=${check(make(4))}")
}
"#;

const NO_WINDOW: &str = r#"type Tree = Leaf | Node(Tree, Tree)

let base = 2

fn make(depth: Int) -> Tree =
  if depth == 0 then Leaf
  else Node(make(depth - 1), make(depth - 1))

fn make_g(depth: Int) -> Tree = make(depth + base)

fn check(tree: Tree) -> Int = match tree {
  Leaf => 1,
  Node(left, right) => check(left) + check(right) + 1,
}

fn left_of(tree: Tree) -> Tree = match tree {
  Leaf => Leaf,
  Node(left, _) => left,
}

effect fn main() -> Unit =
  println("g=${check(make_g(3))} l=${check(left_of(make(5)))}")
"#;

fn run(name: &str, src: &str) -> (String, u64) {
    let ir = almide_spine::s5::lower_to_ir(name, src).expect("front end");
    let bytes = almide_wasm::emit_program(&ir)
        .unwrap_or_else(|e| panic!("the structural leg must lower {name}: {e:?}"));
    let out = run_wasm(&bytes).expect("wasmtime run");
    assert_eq!(out.exit, 0, "{name} stderr: {}", out.stderr);
    (out.stdout, out.heap_end.expect("__heap export present"))
}

#[test]
fn a_window_reclaims_the_producer_wholesale() {
    let (out, heap) = run("trees.almd", TREES);
    assert_eq!(out, "sum=32704 keep=127 one=31\n");
    assert!(heap < 128 * 1024, "heap high-water {heap} — the window did not reclaim");
}

#[test]
fn a_refused_window_keeps_output_equality() {
    let (out, _) = run("no_window.almd", NO_WINDOW);
    assert_eq!(out, "g=63 l=31\n");
}

const WINDOW_ONLY: &str = r#"type Tree = Leaf | Node(Tree, Tree)

fn make(depth: Int) -> Tree =
  if depth == 0 then Leaf
  else Node(make(depth - 1), make(depth - 1))

fn check(tree: Tree) -> Int = match tree {
  Leaf => 1,
  Node(left, right) => check(left) + check(right) + 1,
}

fn check_trees(iterations: Int, depth: Int) -> Int = {
  var total = 0
  for _ in 0..<iterations {
    total = total + check(make(depth))
  }
  total
}

effect fn main() -> Unit = println("${check_trees(64, 8)}")
"#;

fn call_graph(bytes: &[u8]) -> (std::collections::HashMap<String, u32>, Vec<std::collections::HashSet<u32>>) {
    use wasmparser::{Operator, Parser, Payload, TypeRef};
    let (mut exports, mut bodies, mut imported) = (std::collections::HashMap::new(), Vec::new(), 0u32);
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.expect("valid module") {
            Payload::ImportSection(r) => {
                for group in r {
                    for item in group.expect("imports") {
                        imported += u32::from(matches!(item.expect("import").1.ty, TypeRef::Func(_)));
                    }
                }
            }
            Payload::ExportSection(r) => {
                for e in r {
                    let e = e.expect("export");
                    exports.insert(e.name.to_string(), e.index);
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut calls = std::collections::HashSet::new();
                for op in body.get_operators_reader().expect("operators") {
                    if let Operator::Call { function_index } | Operator::ReturnCall { function_index } = op.expect("op") {
                        calls.insert(function_index);
                    }
                }
                bodies.push(calls);
            }
            _ => {}
        }
    }
    let mut graph = vec![std::collections::HashSet::new(); imported as usize];
    graph.extend(bodies);
    (exports, graph)
}

#[test]
fn a_window_site_leaves_the_producers_result_to_the_restore() {
    let ir = almide_spine::s5::lower_to_ir("window_only.almd", WINDOW_ONLY).expect("front end");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let (exports, graph) = call_graph(&bytes);
    let (site, make, check) = (exports["check_trees"], exports["make"], exports["check"]);
    for &callee in &graph[site as usize] {
        let recursive = callee != make && callee != check && graph[callee as usize].contains(&callee);
        assert!(!recursive, "check_trees calls the self-recursive helper {callee}: the window site walks the producer's tree");
    }
    let out = run_wasm(&bytes).expect("wasmtime run");
    assert_eq!((out.exit, out.stdout.as_str()), (0, "32704\n"), "{}", out.stderr);
}

fn window_only(iterations: u32, depth: u32) -> String {
    WINDOW_ONLY.replace("check_trees(64, 8)", &format!("check_trees({iterations}, {depth})"))
}

fn sets_heap_pointer(bytes: &[u8], name: &str) -> bool {
    use wasmparser::{Operator, Parser, Payload, TypeRef};
    let (mut fn_index, mut heap_global, mut imported, mut bodies) = (None, None, 0u32, Vec::new());
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.expect("valid module") {
            Payload::ImportSection(r) => {
                for group in r {
                    for item in group.expect("imports") {
                        imported += u32::from(matches!(item.expect("import").1.ty, TypeRef::Func(_)));
                    }
                }
            }
            Payload::ExportSection(r) => {
                for e in r {
                    let e = e.expect("export");
                    match e.name {
                        "__heap" => heap_global = Some(e.index),
                        n if n == name => fn_index = Some(e.index),
                        _ => {}
                    }
                }
            }
            Payload::CodeSectionEntry(body) => bodies.push(
                body.get_operators_reader()
                    .expect("operators")
                    .into_iter()
                    .filter_map(|op| match op.expect("op") {
                        Operator::GlobalSet { global_index } => Some(global_index),
                        _ => None,
                    })
                    .collect::<Vec<u32>>(),
            ),
            _ => {}
        }
    }
    let (f, g) = (fn_index.expect("the fn is exported"), heap_global.expect("__heap is exported"));
    bodies[(f - imported) as usize].contains(&g)
}

#[test]
fn a_window_local_node_costs_one_inlined_allocation_and_no_free() {
    let _guard = almide_wasm::alloc_count::CountGuard::set();
    let count = |depth: u32| {
        let ir = almide_spine::s5::lower_to_ir("window_only.almd", &window_only(64, depth)).expect("front end");
        let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
        let out = run_wasm(&bytes).expect("wasmtime run");
        assert_eq!(out.exit, 0, "{}", out.stderr);
        (out.alloc_count.expect("counters"), bytes)
    };
    let ((c8, bytes), (c9, _)) = (count(8), count(9));
    let nodes = 64 * (511 - 255);
    assert_eq!(c9.allocs - c8.allocs, nodes, "allocs per node: {c8} → {c9}");
    assert_eq!(c9.frees, c8.frees, "frees per node must be zero: {c8} → {c9}");
    assert_eq!(c9.reused, c8.reused, "a window-local node never comes off a free list: {c8} → {c9}");
    assert!(sets_heap_pointer(&bytes, "make"), "`make` allocates through `$alloc` instead of the inlined bump");
}
