mod harness;
use harness::run_wasm;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("test harness invariant")
}

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/alloc-baseline.txt")
}

fn count_baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/alloc-count-baseline.txt")
}

fn live_baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/live-at-exit-baseline.txt")
}

type LiveRow = (Option<i64>, String);

fn read_live_ledger(path: &std::path::Path) -> std::collections::BTreeMap<String, LiveRow> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let mut cols = l.splitn(3, '\t');
            let (v, issue, rel) = (cols.next(), cols.next(), cols.next());
            let (Some(v), Some(issue), Some(rel)) = (v, issue, rel) else {
                panic!("live-at-exit row `{l}` is not `live<TAB>#issue<TAB>fixture`")
            };
            let v = if v == "~" { None } else { Some(v.parse().expect("live count")) };
            (rel.to_string(), (v, issue.to_string()))
        })
        .collect()
}

const LIVE_HEADER: &str = "\
# Live heap blocks at exit on the structural wasm leg (allocs - frees - region_reclaimed,
# top-let globals released) — crates/almide-wasm/tests/alloc_ledger.rs. SHRINK-ONLY:
# an unlisted fixture must exit with 0 live blocks; a row may only go down, and must
# be lowered when it does. Every row names the issue that owns its leak mechanism.
# live<TAB>issue<TAB>fixture
";

fn live_verdict(rel: &str, want: Option<&LiveRow>, got: Option<i64>) -> Option<String> {
    if let Some((_, issue)) = want
        && !(issue.starts_with('#') && issue[1..].parse::<u32>().is_ok())
    {
        return Some(format!("{rel}: live-at-exit row names no issue (`{issue}`) — file one per leak mechanism"));
    }
    let got = got?;
    match want {
        Some((None, _)) => None,
        Some((Some(w), issue)) if got > *w => Some(format!(
            "{rel}: {got} heap block(s) live at exit, ledger allows {w} ({issue}) — a new leak"
        )),
        Some((Some(w), issue)) if got < *w => Some(format!(
            "{rel}: {got} heap block(s) live at exit < pinned {w} ({issue}) — lower the row (shrink-only ratchet)"
        )),
        Some(_) => None,
        None if got != 0 => Some(format!(
            "{rel}: {got} heap block(s) live at exit on the wasm leg — a new leak (native drops them; \
             ALMIDE_WASM_ALLOC_COUNT=1 almide run {rel} --target wasm shows the counts)"
        )),
        None => None,
    }
}

fn watermark(bytes: &[u8]) -> u64 {
    let r = run_wasm(bytes).expect("engine runs the module");
    r.heap_end.expect("__heap export present")
}

fn counted(bytes: &[u8]) -> (String, u64, String, Option<i64>) {
    let r = run_wasm(bytes).expect("engine runs the armed module");
    let c = r.alloc_count.expect("the armed module exports the counters");
    (
        format!("{}\t{}\t{}\t{}", c.allocs, c.reused, c.bytes, c.frees),
        r.heap_end.expect("__heap export present"),
        r.stdout,
        (r.exit == 0).then(|| c.live()),
    )
}

type Ledger = (std::collections::BTreeMap<String, Option<String>>, std::collections::BTreeSet<String>);

fn read_ledger(path: &std::path::Path) -> Ledger {
    let mut pinned = std::collections::BTreeMap::new();
    let mut refused = std::collections::BTreeSet::new();
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| {
        panic!("{} — generate with ALMIDE_UPDATE_ALLOC=1", path.display())
    });
    for l in text.lines() {
        let (v, rel) = l.rsplit_once('\t').expect("baseline row");
        if v == "!" {
            refused.insert(rel.to_string());
        } else {
            pinned.insert(rel.to_string(), if v == "~" { None } else { Some(v.to_string()) });
        }
    }
    (pinned, refused)
}

fn is_host_variant(text: &str) -> bool {
    text.lines().any(|l| matches!(l.trim(), "import fs" | "import env" | "import process"))
}

fn verdict(what: &str, rel: &str, want: Option<Option<String>>, got: Option<&str>) -> Option<String> {
    match (want, got) {
        (Some(Some(want)), Some(w)) if want == w => None,
        (Some(Some(want)), Some(w)) => Some(format!("{rel}: {what} {w} != pinned {want}").replace('\t', " ")),
        (Some(None), _) => None,
        (Some(Some(_)), None) => {
            Some(format!("{rel}: host-variant fixture carries a pinned {what} — regenerate"))
        }
        (None, _) => Some(format!("{rel}: not in the {what} ledger — regenerate to ratify")),
    }
}

fn generated_rows(
    rel: &str,
    bytes: Option<&[u8]>,
    armed: Option<&[u8]>,
    old_live: Option<&LiveRow>,
) -> (String, String, String) {
    match (bytes, armed) {
        (Some(bytes), Some(armed)) => {
            let (w, w2) = (watermark(bytes), watermark(bytes));
            let ((c, _, _, l), (c2, _, _, l2)) = (counted(armed), counted(armed));
            let issue = old_live.map_or("#?", |(_, i)| i.as_str());
            let live = match (l, l2) {
                (Some(a), Some(b)) if a != b => format!("~\t{issue}\t{rel}\n"),
                (Some(a), _) if a != 0 => format!("{a}\t{issue}\t{rel}\n"),
                _ => String::new(),
            };
            (
                if w == w2 { format!("{w}\t{rel}\n") } else { format!("~\t{rel}\n") },
                if c == c2 { format!("{c}\t{rel}\n") } else { format!("~\t{rel}\n") },
                live,
            )
        }
        _ => (format!("~\t{rel}\n"), format!("~\t{rel}\n"), String::new()),
    }
}

fn emit_armed(ir: &almide_ir::IrProgram) -> Vec<u8> {
    let _guard = almide_wasm::alloc_count::CountGuard::set();
    almide_wasm::emit_program(ir).expect("the armed emission of a fixture the unarmed one accepted")
}

fn note_refusal(rel: &str, what: &str, refused: &mut std::collections::BTreeSet<String>, offences: &mut Vec<String>) {
    if !refused.remove(rel) {
        offences.push(format!("{rel}: structural leg refuses it but the {what} has no `!` row — regenerate"));
    }
}

fn check_fixture(
    rel: &str,
    bytes: Option<&[u8]>,
    armed: Option<&[u8]>,
    (pinned, count_pinned, live_pinned): (Option<Option<String>>, Option<Option<String>>, Option<&LiveRow>),
    offences: &mut Vec<String>,
) {
    let got = bytes.map(|b| run_wasm(b).expect("engine runs the module"));
    let got_s = got.as_ref().map(|r| r.heap_end.expect("__heap export present").to_string());
    let deterministic = matches!(pinned, Some(Some(_)));
    offences.extend(verdict("watermark", rel, pinned, got_s.as_deref()));
    let armed_got = armed.map(counted);
    offences.extend(verdict("count", rel, count_pinned, armed_got.as_ref().map(|(c, _, _, _)| c.as_str())));
    match &armed_got {
        Some((_, _, _, live)) => offences.extend(live_verdict(rel, live_pinned, *live)),
        None if live_pinned.is_some() => {
            offences.push(format!("{rel}: has a live-at-exit row but is not measured (refused or host-variant)"))
        }
        None => {}
    }
    let (Some(r), Some((_, aw, astdout, _))) = (&got, &armed_got) else { return };
    if deterministic && Some(*aw) != r.heap_end {
        offences.push(format!(
            "{rel}: the armed module's watermark {aw} != the unarmed {:?} — the counter perturbed the heap",
            r.heap_end
        ));
    }
    if *astdout != r.stdout {
        offences.push(format!("{rel}: the armed module's stdout differs from the unarmed one"));
    }
}

#[cfg_attr(debug_assertions, ignore = "ledger sweep is release-only (CI: release-shape job)")]
#[test]
fn corpus_allocation_watermarks_hold() {
    let root = workspace_root();
    let manifest = std::fs::read_to_string(
        root.join("crates/almide-spine/tests/golden/spec-run-manifest.txt"),
    )
    .expect("run manifest");

    let update = std::env::var("ALMIDE_UPDATE_ALLOC").is_ok();
    if update {
        almide_corpus::refuse_regen("alloc_ledger");
    }
    let (bp, cp, lp) = (baseline_path(), count_baseline_path(), live_baseline_path());
    let ((mut baseline, mut refused), (mut counts, mut count_refused)) =
        if update { Default::default() } else { (read_ledger(&bp), read_ledger(&cp)) };
    let mut live = read_live_ledger(&lp);

    let mut rows = String::new();
    let mut count_rows = String::new();
    let mut live_rows = String::from(LIVE_HEADER);
    let mut offences = Vec::new();
    let selected: Vec<&str> = almide_corpus::select(
        almide_corpus::manifest_rows(&manifest).map(|line| line.splitn(3, '\t').nth(2).expect("manifest row")).collect(),
        "alloc_ledger",
        |rel| rel.to_string(),
    );
    let ran: std::collections::BTreeSet<String> = selected.iter().map(|r| r.to_string()).collect();
    let judged = |rel: &str| almide_corpus::full_run() || ran.contains(rel);
    for rel in selected {
        let text = std::fs::read_to_string(almide_corpus::resolve(&root, rel)).expect("fixture readable");
        let emitted = if is_host_variant(&text) {
            None
        } else {
            let ir = almide_spine::s5::lower_to_ir(rel, &text).expect("front");
            match almide_wasm::emit_program(&ir) {
                Ok(b) => Some((b, emit_armed(&ir))),
                Err(_) => {
                    if update {
                        rows.push_str(&format!("!\t{rel}\n"));
                        count_rows.push_str(&format!("!\t{rel}\n"));
                    } else {
                        note_refusal(rel, "ledger", &mut refused, &mut offences);
                        note_refusal(rel, "count ledger", &mut count_refused, &mut offences);
                    }
                    continue;
                }
            }
        };
        let (bytes, armed) = match &emitted {
            Some((b, a)) => (Some(b.as_slice()), Some(a.as_slice())),
            None => (None, None),
        };
        if update {
            let (r, c, l) = generated_rows(rel, bytes, armed, live.get(rel));
            rows.push_str(&r);
            count_rows.push_str(&c);
            live_rows.push_str(&l);
            continue;
        }
        let live_row = live.remove(rel);
        check_fixture(rel, bytes, armed, (baseline.remove(rel), counts.remove(rel), live_row.as_ref()), &mut offences);
    }
    if update {
        std::fs::write(&bp, &rows).expect("write baseline");
        std::fs::write(&cp, &count_rows).expect("write count baseline");
        std::fs::write(&lp, &live_rows).expect("write live-at-exit baseline");
        return;
    }
    live.retain(|rel, _| judged(rel));
    baseline.retain(|rel, _| judged(rel));
    counts.retain(|rel, _| judged(rel));
    refused.retain(|rel| judged(rel));
    count_refused.retain(|rel| judged(rel));
    for rel in live.keys() {
        offences.push(format!("{rel}: in the live-at-exit ledger but not measured (not in the corpus, refused or host-variant) — drop the row"));
    }
    for (rel, _) in baseline {
        offences.push(format!("{rel}: in the ledger but not in the corpus — regenerate"));
    }
    for (rel, _) in counts {
        offences.push(format!("{rel}: in the count ledger but not in the corpus — regenerate"));
    }
    for rel in refused.iter().chain(&count_refused) {
        offences.push(format!(
            "{rel}: ledgered `!` (structural-refused) but now lowers — regenerate to ratify the emit"
        ));
    }
    assert!(
        offences.is_empty(),
        "allocation ledger ({} drift(s)) — an allocation change is ratified by \
         ALMIDE_UPDATE_ALLOC=1 regeneration, never silently:\n{}",
        offences.len(),
        offences.join("\n")
    );
}
