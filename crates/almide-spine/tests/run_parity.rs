use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

const BASELINE: &str = "proofs/run-parity-unsupported-baseline.txt";

fn stem_of(rel: &str) -> String {
    std::path::Path::new(rel).file_stem().and_then(|s| s.to_str()).unwrap_or(rel).to_string()
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("test harness invariant")
}

fn normalized_hash(stdout: &str) -> String {
    let no_nul: String = stdout.chars().filter(|c| *c != '\0').collect();
    let trimmed = no_nul.trim_end_matches('\n');
    let text = if trimmed.is_empty() { String::new() } else { format!("{trimmed}\n") };
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()
}

#[test]
fn wasm_cross_fixtures_run_identically_on_the_interpreter() {
    let root = workspace_root();
    let golden = root.join("crates/almide-spine/tests/golden");
    let mut manifest: BTreeMap<String, (String, i32)> = BTreeMap::new();
    let text = std::fs::read_to_string(golden.join("spec-run-manifest.txt")).expect("run scripts/gen-run-manifest.sh");
    almide_corpus::verify_oracle_header(&root, &text)
        .unwrap_or_else(|e| panic!("spec-run-manifest.txt: {e}"));
    for l in almide_corpus::manifest_rows(&text) {
        let mut it = l.splitn(3, '\t');
        let h = it.next().expect("test harness invariant").to_string();
        let rc: i32 = it.next().expect("test harness invariant").parse().expect("test harness invariant");
        let p = it.next().expect("test harness invariant").to_string();
        assert!(manifest.insert(p, (h, rc)).is_none());
    }
    assert!(manifest.len() > 550, "suspiciously small manifest");

    let max_unsupported = almide_corpus::ratchet_ceiling(&root, BASELINE, "unsupported");
    let max_fuel = almide_corpus::ratchet_ceiling(&root, BASELINE, "fuel_exhausted");

    const GATE: &str = "run_parity";
    let selected: Vec<String> = almide_corpus::select(manifest.keys().cloned().collect(), GATE, |k| k.clone());
    let full = almide_corpus::full_run();
    let shard = almide_corpus::corpus_shard();
    if let Some(almide_corpus::CorpusShard::Merge { n }) = shard {
        let expected: Vec<String> = selected.clone();
        almide_corpus::assert_partials_cover(n, GATE, &expected);
        let mut sums: BTreeMap<String, usize> = BTreeMap::new();
        for lines in almide_corpus::read_partials(n, GATE, "counts") {
            for l in lines {
                let (k, v) = l.split_once('\t').expect("counts partial row: name<TAB>value");
                *sums.entry(k.to_string()).or_default() += v.trim().parse::<usize>().expect("counts partial value");
            }
        }
        let count = |k: &str| *sums.get(k).unwrap_or_else(|| panic!("counts partial has no `{k}` row"));
        let (n_ok, n_unsupported, n_fuel, rows) =
            (count("identical"), count("unsupported"), count("fuel_exhausted"), count("rows"));
        assert_eq!(rows, expected.len(), "the {n} shards walked {rows} rows, this run selected {} of the manifest's {}", expected.len(), manifest.len());
        assert!(rows > 0, "the {n} shards judged no row");
        println!("run parity (merge of {n} shards): {n_ok} identical, {n_unsupported} unsupported-skipped, {n_fuel} fuel-exhausted over {rows} rows");
        if !full {
            println!("  CI slice: {rows} of {} rows — the ceilings ({BASELINE}) are judged on the full run", manifest.len());
            return;
        }
        assert!(
            n_unsupported <= max_unsupported,
            "unsupported count {n_unsupported} exceeds the shrink-only ceiling {max_unsupported} ({BASELINE})"
        );
        assert!(n_fuel <= max_fuel, "fuel-exhausted count {n_fuel} exceeds ceiling {max_fuel} ({BASELINE})");
        return;
    }
    let keep: std::collections::BTreeSet<&String> = selected.iter().collect();
    let mut rows: Vec<(&String, &(String, i32))> = manifest.iter().filter(|(rel, _)| keep.contains(rel)).collect();
    assert!(!rows.is_empty() && rows.len() == selected.len(), "run_parity: {} row(s) to judge of {} selected", rows.len(), selected.len());
    if let Some(s) = shard {
        rows = s.apply(rows, GATE, |(rel, _)| stem_of(rel));
        let walked: Vec<String> = rows.iter().map(|(rel, _)| (*rel).clone()).collect();
        almide_corpus::write_partial(s, GATE, "fixtures", &walked);
    }

    let mut mismatches = Vec::new();
    let mut front_end_failures = Vec::new();
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let mut n_unsupported = 0usize;
    let mut n_fuel = 0usize;
    let mut n_ok = 0usize;
    let mut walls: Vec<(String, std::time::Duration)> = Vec::with_capacity(rows.len());
    for (rel, (want_hash, want_exit)) in rows {
        let text = std::fs::read_to_string(almide_corpus::resolve(&root, rel)).expect("test harness invariant");
        let t0 = std::time::Instant::now();
        let path = rel.clone();
        let outcome = almide_corpus::run_limited(rel, almide_corpus::FIXTURE_LIMIT, move |stop| {
            almide_spine::s5::run_file_until(&path, &text, Some(stop.flag()))
        });
        walls.push((stem_of(rel), t0.elapsed()));
        match outcome {
            Ok(out) if out.exit == -2 => {
                let reason = out.stderr.lines().next().unwrap_or("?").to_string();
                *unsupported.entry(reason).or_default() += 1;
                n_unsupported += 1;
            }
            Ok(out) if out.exit == -3 => {
                n_fuel += 1;
            }
            Ok(out) if out.stack_exhausted => {
                if normalized_hash(&out.stdout) == *want_hash && out.exit == *want_exit {
                    n_ok += 1;
                } else {
                    n_fuel += 1;
                }
            }
            Ok(out) => {
                if normalized_hash(&out.stdout) == *want_hash && out.exit == *want_exit {
                    n_ok += 1;
                } else {
                    mismatches.push(format!("{rel} (exit {} vs {want_exit})", out.exit));
                }
            }
            Err(e) => front_end_failures.push(format!("{rel}: {e}")),
        }
    }
    almide_corpus::record_weights("run_parity", GATE, &walls);
    println!("run parity: {n_ok} identical, {n_unsupported} unsupported-skipped, {n_fuel} fuel-exhausted, {} diverge", mismatches.len());
    for (reason, n) in unsupported.iter().take(10) {
        println!("  unsupported ×{n}: {reason}");
    }
    assert!(
        front_end_failures.is_empty(),
        "{} fixtures failed before execution, first: {}",
        front_end_failures.len(), front_end_failures[0]
    );
    if let Some(s) = shard {
        let counts = [
            format!("identical\t{n_ok}"),
            format!("unsupported\t{n_unsupported}"),
            format!("fuel_exhausted\t{n_fuel}"),
            format!("rows\t{}", n_ok + n_unsupported + n_fuel + mismatches.len()),
        ];
        almide_corpus::write_partial(s, GATE, "counts", &counts);
        println!("  ceilings ({BASELINE}) are judged by the merge over every shard, not here");
        assert!(
            mismatches.is_empty(),
            "{} fixtures of this shard diverge from the oracle run, first: {}",
            mismatches.len(), mismatches[0]
        );
        return;
    }
    if full {
        assert!(
            n_unsupported <= max_unsupported,
            "unsupported count {n_unsupported} exceeds the shrink-only ceiling {max_unsupported} ({BASELINE})"
        );
        assert!(n_fuel <= max_fuel, "fuel-exhausted count {n_fuel} exceeds ceiling {max_fuel} ({BASELINE})");
    } else {
        println!("  CI slice: {} of {} rows — the ceilings ({BASELINE}) are judged on the full run", selected.len(), manifest.len());
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} fixtures diverge from the oracle run, first: {}",
        mismatches.len(), selected.len(), mismatches[0]
    );
}

#[test]
fn a_cut_fixture_stops_its_interpreter_run() {
    const HANG_BACKSTOP: std::time::Duration = std::time::Duration::from_secs(300);
    let src = "fn main() -> Unit = {\n  var items: List[Int] = []\n  while true {\n    items = items + [1]\n  }\n  println(\"${list.len(items)}\")\n}\n";
    let (tx, rx) = std::sync::mpsc::channel();
    let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        almide_corpus::run_limited("spec/lang/grows_forever.almd", std::time::Duration::from_secs(2), move |stop| {
            let r = almide_spine::s5::run_file_until("grows_forever.almd", src, Some(stop.flag()));
            let _ = tx.send(r.as_ref().map(|o| (o.exit, o.stderr.clone())).map_err(Clone::clone));
            r.map(|_| ())
        })
    }))
    .expect_err("an endless fixture must be cut");
    let msg = p.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(msg.contains("spec/lang/grows_forever.almd") && msg.contains("2s") && msg.contains("cut"), "{msg}");
    let ended = rx
        .recv_timeout(HANG_BACKSTOP)
        .expect("the cut run never ended: its stop did not reach the interpreter");
    assert_eq!(ended, Ok((-2, almide::interp::STOPPED.to_string())), "the cut run ended, but not by its stop");
}

#[test]
fn a_run_whose_stop_is_already_set_ends_as_stopped() {
    let src = "fn main() -> Unit = {\n  var s = 0\n  while true {\n    s = s + 1\n  }\n  println(\"${s}\")\n}\n";
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let r = almide_spine::s5::run_file_until("stopped_before_start.almd", src, Some(stop)).expect("lowers");
    assert_eq!((r.exit, r.stderr.as_str(), r.stdout.as_str()), (-2, almide::interp::STOPPED, ""));
}

#[test]
fn a_user_fn_spelled_like_a_stdlib_impl_runs_the_users_body() {
    let src = r#"effect fn list_len(xs: List[String], i: Int) -> Int = list.len(xs) + i
fn map_len(m: Map[String, Int], i: Int) -> Int = map.len(m) * 100 + i
fn string_len(s: String) -> Int = string.len(s) + 1000
fn int_to_string(n: Int) -> String = "user:" + int.to_string(n)
fn list_map(xs: List[Int], k: Int) -> List[Int] = list.map(xs, (x) => x * k)
fn process_stdin_lines() -> String = "user stdin"

effect fn main() -> Unit = {
  let a = list_len(["a", "b"], 10)!
  println(int.to_string(a))
  println(int.to_string(map_len(["a": 1, "b": 2], 7)))
  println(int.to_string(string_len("abc")))
  println(int_to_string(5))
  println("${list_map([1, 2], 3)}")
  println(process_stdin_lines())
  println(int.to_string(list.len([1, 2, 3])))
  println(int.to_string(string.len("hello")))
  println(int.to_string(map.len(["x": 1])))
  println("${list.map([1, 2], (x) => x + 1)}")
}
"#;
    let r = almide_spine::s5::run_file("impl_name_collision.almd", src).expect("lowers");
    assert_eq!((r.exit, r.stderr.as_str()), (0, ""));
    assert_eq!(r.stdout, "12\n207\n1003\nuser:5\n[3, 6]\nuser stdin\n3\n5\n1\n[2, 3]\n");
}
