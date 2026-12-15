use proptest::prelude::*;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn binary_ok() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        Command::new(almide_bin())
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
}

fn run_native_capture(source: &str) -> (i32, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("prog.almd");
    let bin_path = dir.path().join("prog_native");
    std::fs::write(&src_path, source).unwrap();
    let build = Command::new(almide_bin())
        .args(["build", src_path.to_str().unwrap(), "-o", bin_path.to_str().unwrap()])
        .output()
        .expect("failed to invoke almide build");
    if !build.status.success() {
        return (
            build.status.code().unwrap_or(-1),
            String::new(),
            String::from_utf8_lossy(&build.stderr).trim().to_string(),
        );
    }
    let out = Command::new(&bin_path).output().expect("failed to run native binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

fn run_wasm_capture(source: &str) -> Option<(i32, String, String)> {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("prog.almd");
    let wasm_path = dir.path().join("prog.wasm");
    std::fs::write(&src_path, source).unwrap();
    let build = Command::new(almide_bin())
        .args([
            "build",
            src_path.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            wasm_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to invoke almide build --target wasm");
    if !build.status.success() {
        return Some((
            build.status.code().unwrap_or(-1),
            String::new(),
            format!("wasm build failed: {}", String::from_utf8_lossy(&build.stderr).trim()),
        ));
    }
    match Command::new("wasmtime").arg("--dir=/").arg(wasm_path.to_str().unwrap()).output() {
        Ok(o) => Some((
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).trim().to_string(),
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )),
        Err(_) => None,
    }
}

const OP_CREATE: usize = 0;
const OP_ALIAS: usize = 1;
const OP_INDEX_ASSIGN: usize = 2;
const OP_PUSH: usize = 3;
const OP_POP: usize = 4;
const OP_CLEAR: usize = 5;
const OP_COUNT: usize = 6;

const MAX_BINDINGS: usize = 6;
const MAX_INIT_LEN: usize = 4;
const INIT_VAL_MIN: i64 = 1;
const INIT_VAL_SPAN: usize = 9;
const MUT_VAL_BASE: i64 = 90;
const MUT_VAL_SPAN: i64 = 10;
const STEP_DIVISOR: usize = 2;
const MAX_STEPS: usize = 14;

#[derive(Clone, Debug)]
struct Scenario {
    source: String,
    expected: String,
}

struct Bind {
    name: String,
    vals: Vec<i64>,
    mutable: bool,
}

struct Tape<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Tape<'_> {
    fn byte(&mut self) -> usize {
        let b = self.bytes.get(self.pos).copied().unwrap_or(0) as usize;
        self.pos += 1;
        b
    }
    fn choice(&mut self, n: usize) -> usize {
        self.byte() % n.max(1)
    }
    fn bit(&mut self) -> bool {
        self.byte() & 1 == 0
    }
}

fn build_scenario(tape_bytes: &[u8]) -> Scenario {
    let mut t = Tape { bytes: tape_bytes, pos: 0 };
    let mut binds: Vec<Bind> = Vec::new();
    let mut stmts: Vec<String> = Vec::new();
    let mut next_id: usize = 0;
    let mut mut_counter: i64 = 0;

    let steps = (tape_bytes.len() / STEP_DIVISOR + 1).min(MAX_STEPS);

    let mutable_idxs = |binds: &[Bind], non_empty: bool| -> Vec<usize> {
        binds
            .iter()
            .enumerate()
            .filter(|(_, b)| b.mutable && (!non_empty || !b.vals.is_empty()))
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };

    for _ in 0..steps {
        let mut op = t.choice(OP_COUNT);
        op = match op {
            OP_ALIAS if binds.is_empty() => OP_CREATE,
            OP_CREATE if binds.len() >= MAX_BINDINGS => OP_PUSH,
            OP_ALIAS if binds.len() >= MAX_BINDINGS => OP_PUSH,
            OP_INDEX_ASSIGN if mutable_idxs(&binds, true).is_empty() => OP_CREATE,
            OP_PUSH if mutable_idxs(&binds, false).is_empty() => OP_CREATE,
            OP_POP if mutable_idxs(&binds, true).is_empty() => OP_CREATE,
            OP_CLEAR if mutable_idxs(&binds, false).is_empty() => OP_CREATE,
            other => other,
        };

        match op {
            OP_CREATE => {
                let name = format!("v{next_id}");
                next_id += 1;
                let len = 1 + t.choice(MAX_INIT_LEN);
                let vals: Vec<i64> =
                    (0..len).map(|_| INIT_VAL_MIN + t.choice(INIT_VAL_SPAN) as i64).collect();
                let lit =
                    vals.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ");
                stmts.push(format!("  var {name} = [{lit}]"));
                binds.push(Bind { name, vals, mutable: true });
            }
            OP_ALIAS => {
                let src = t.choice(binds.len());
                let name = format!("v{next_id}");
                next_id += 1;
                let vals = binds[src].vals.clone();
                let mutable = t.bit();
                let kw = if mutable { "var" } else { "let" };
                let src_name = binds[src].name.clone();
                stmts.push(format!("  {kw} {name} = {src_name}"));
                binds.push(Bind { name, vals, mutable });
            }
            OP_INDEX_ASSIGN => {
                let cands = mutable_idxs(&binds, true);
                let c = cands[t.choice(cands.len())];
                let i = t.choice(binds[c].vals.len());
                let x = MUT_VAL_BASE + (mut_counter % MUT_VAL_SPAN);
                mut_counter += 1;
                binds[c].vals[i] = x;
                let name = binds[c].name.clone();
                stmts.push(format!("  {name}[{i}] = {x}"));
            }
            OP_PUSH => {
                let cands = mutable_idxs(&binds, false);
                let c = cands[t.choice(cands.len())];
                let x = MUT_VAL_BASE + (mut_counter % MUT_VAL_SPAN);
                mut_counter += 1;
                binds[c].vals.push(x);
                let name = binds[c].name.clone();
                stmts.push(format!("  list.push({name}, {x})"));
            }
            OP_POP => {
                let cands = mutable_idxs(&binds, true);
                let c = cands[t.choice(cands.len())];
                binds[c].vals.pop();
                let name = binds[c].name.clone();
                stmts.push(format!("  list.pop({name})"));
            }
            OP_CLEAR => {
                let cands = mutable_idxs(&binds, false);
                let c = cands[t.choice(cands.len())];
                binds[c].vals.clear();
                let name = binds[c].name.clone();
                stmts.push(format!("  list.clear({name})"));
            }
            _ => unreachable!("op clamped to a known code"),
        }
    }

    if binds.is_empty() {
        let vals = vec![INIT_VAL_MIN];
        stmts.push("  var v0 = [1]".to_string());
        binds.push(Bind { name: "v0".to_string(), vals, mutable: true });
    }

    let mut expected_lines: Vec<String> = Vec::new();
    for b in &binds {
        stmts.push(format!("  println(\"{}=\" + show({}))", b.name, b.name));
        let shown = b.vals.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",");
        expected_lines.push(format!("{}={}", b.name, shown));
    }

    let source = format!(
        "fn show(xs: List[Int]) -> String = \
         list.join(list.map(xs, (x) => int.to_string(x)), \",\")\n\
         \n\
         fn main() -> Unit = {{\n{}\n}}\n",
        stmts.join("\n")
    );
    Scenario { source, expected: expected_lines.join("\n") }
}

fn arb_scenario() -> impl Strategy<Value = Scenario> {
    prop::collection::vec(any::<u8>(), 6..40).prop_map(|tape| build_scenario(&tape))
}

fn case_count() -> u32 {
    std::env::var("ALMIDE_SEMLAW_CASES")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(32)
        .max(1)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: case_count(),
        max_shrink_iters: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn value_semantics_matches_independent_model(sc in arb_scenario()) {
        if !binary_ok() {
            return Ok(());
        }
        let (rc, rout, rerr) = run_native_capture(&sc.source);
        prop_assert_eq!(
            rc, 0,
            "native exited {} (stderr: {})\n--- source ---\n{}",
            rc, rerr, sc.source
        );
        prop_assert_eq!(
            &rout, &sc.expected,
            "NATIVE diverges from the independent value-semantics model\n--- source ---\n{}",
            sc.source
        );

        if let Some((wc, wout, werr)) = run_wasm_capture(&sc.source) {
            prop_assert_eq!(
                wc, 0,
                "wasm exited {} (stderr: {})\n--- source ---\n{}",
                wc, werr, sc.source
            );
            prop_assert_eq!(
                &wout, &sc.expected,
                "WASM diverges from the independent value-semantics model\n--- source ---\n{}",
                sc.source
            );
        }
    }
}

#[test]
fn model_ground_truth_matches_compiler_on_known_shapes() {
    if !binary_ok() {
        eprintln!("skipping: almide binary unavailable");
        return;
    }
    let source = "fn show(xs: List[Int]) -> String = \
                  list.join(list.map(xs, (x) => int.to_string(x)), \",\")\n\
                  \n\
                  fn main() -> Unit = {\n\
                  \x20 var a = [1, 2, 3]\n\
                  \x20 var b = a\n\
                  \x20 a[0] = 90\n\
                  \x20 println(\"a=\" + show(a))\n\
                  \x20 println(\"b=\" + show(b))\n\
                  \x20 var c = b\n\
                  \x20 list.push(b, 91)\n\
                  \x20 println(\"b2=\" + show(b))\n\
                  \x20 println(\"c=\" + show(c))\n\
                  }\n";
    let expected = "a=90,2,3\nb=1,2,3\nb2=1,2,3,91\nc=1,2,3";

    let (rc, rout, rerr) = run_native_capture(source);
    assert_eq!(rc, 0, "native build/run failed: {rerr}");
    assert_eq!(rout, expected, "model ground truth disagrees with native compiler");

    if let Some((wc, wout, werr)) = run_wasm_capture(source) {
        assert_eq!(wc, 0, "wasm build/run failed: {werr}");
        assert_eq!(wout, expected, "model ground truth disagrees with wasm compiler");
    }
}

#[test]
fn builder_is_total_and_self_consistent() {
    for seed in 0u8..32 {
        let tape: Vec<u8> = (0..24).map(|i| seed.wrapping_mul(31).wrapping_add(i)).collect();
        let sc = build_scenario(&tape);
        assert!(sc.source.contains("fn main()"), "must emit a main");
        assert!(sc.source.contains("println("), "must observe at least one binding");
        assert!(!sc.expected.is_empty(), "must have a ground-truth expectation");
        for line in sc.expected.lines() {
            assert!(line.contains('='), "expected line malformed: {line}");
        }
    }
    let sc = build_scenario(&[]);
    assert!(sc.source.contains("println("));
    assert!(!sc.expected.is_empty());
}
