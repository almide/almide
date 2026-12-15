#![allow(dead_code)]

use std::path::{Path, PathBuf};

include!("wasm_runtime_test_parts/interp_leg.rs");

fn spec_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/wasm_cross")
}

fn ledger_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/almide-interp/interp-abstain-ledger.txt")
}

#[test]
fn interp_abstain_ledger_and_interp_bridge_fallback_ledger() {
    let Some(sweep) = sweep_corpus() else {
        return;
    };
    let mut failures = audit_abstain_ledger(&sweep);
    failures.push_str(&audit_bridge_fallback_ledger(&sweep));
    if !failures.is_empty() {
        panic!("{failures}");
    }
}

type SweepRow = (String, InterpLeg, Vec<(String, String)>);

const SHARD_GATE: &str = "interp_ledger";

struct Sweep {
    rows: Vec<SweepRow>,
    all_stems: Vec<String>,
    shard: Option<almide_corpus::CorpusShard>,
}

impl Sweep {
    fn walked(&self) -> std::collections::BTreeSet<String> {
        self.rows.iter().map(|(stem, _, _)| stem.clone()).collect()
    }

    fn slice(&self) -> Option<almide_corpus::CorpusShard> {
        match self.shard {
            Some(s @ almide_corpus::CorpusShard::Slice { .. }) => Some(s),
            _ => None,
        }
    }

    fn merge_n(&self) -> Option<usize> {
        match self.shard {
            Some(almide_corpus::CorpusShard::Merge { n }) => Some(n),
            _ => None,
        }
    }

    fn partial(&self) -> bool {
        self.slice().is_some() || !almide_corpus::full_run()
    }

    fn refuse_update_under_shard(&self) {
        almide_corpus::refuse_regen("interp ledgers");
        assert!(
            self.shard.is_none(),
            "ALMIDE_UPDATE_INTERP_LEDGER over a corpus slice or merge would not be one sweep of the whole corpus — unset ALMIDE_CORPUS_SHARD to regenerate"
        );
    }
}

fn sweep_corpus() -> Option<Sweep> {
    let dir = spec_dir();
    if !dir.exists() {
        eprintln!("interp ledgers: {} missing — skipping", dir.display());
        return None;
    }
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "almd").unwrap_or(false))
        .collect();
    entries.sort_by_key(|e| e.path());
    if entries.is_empty() {
        eprintln!("interp ledgers: corpus empty — skipping");
        return None;
    }
    let stem_of = |e: &std::fs::DirEntry| e.path().file_stem().unwrap().to_str().unwrap().to_string();
    entries = almide_corpus::select(entries, SHARD_GATE, |e| format!("spec/wasm_cross/{}", e.file_name().to_string_lossy()));
    let all_stems: Vec<String> = entries.iter().map(stem_of).collect();
    let shard = almide_corpus::corpus_shard();
    if let Some(s) = shard {
        entries = s.apply(entries, SHARD_GATE, stem_of);
        if let almide_corpus::CorpusShard::Slice { .. } = s {
            let walked: Vec<String> = entries.iter().map(stem_of).collect();
            almide_corpus::write_partial(s, SHARD_GATE, "fixtures", &walked);
        }
    }
    let stems: Vec<String> = entries.iter().map(stem_of).collect();
    let sources: Vec<String> = entries
        .iter()
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    let rows = interp_sweep_parallel(&sources, &stems);
    Some(Sweep {
        rows: stems
            .into_iter()
            .zip(rows)
            .map(|(stem, (leg, fallbacks))| (stem, leg, fallbacks))
            .collect(),
        all_stems,
        shard,
    })
}

fn audit_abstain_ledger(sweep: &Sweep) -> String {
    if let Some(n) = sweep.merge_n() {
        eprintln!("interp_abstain_ledger: merge/{n} — fixture-keyed, judged whole in each shard; nothing to merge");
        return String::new();
    }
    let total = sweep.rows.len();
    let observed: Vec<(String, String)> = sweep
        .rows
        .iter()
        .filter_map(|(name, leg, _)| match leg {
            InterpLeg::Skip(reason) => Some((name.clone(), reason.replace('\n', " "))),
            InterpLeg::Ran(..) => None,
        })
        .collect();

    if std::env::var("ALMIDE_UPDATE_INTERP_LEDGER").is_ok() {
        sweep.refuse_update_under_shard();
        let mut out = String::from(
            "# interp-abstain-ledger — fixtures of spec/wasm_cross/ the reference\n\
             # interpreter cannot evaluate (its self-reported coverage gaps), i.e. the\n\
             # current boundary of the executable spec. CG-1 gap audit; shrink to zero.\n\
             #\n\
             # Format: <fixture-stem>  <reason>  (two spaces separate them)\n\
             # Gate:   wasm_runtime_interp_ledger.rs::interp_abstain_ledger — fails on a\n\
             #         new abstain missing here, on a stale entry that now evaluates, AND\n\
             #         on a recorded reason the interpreter no longer reports (#2333: the\n\
             #         reason is what check-abstain-classes.sh classifies, so it is held\n\
             #         equal, not merely carried).\n\
             # Regenerate (then review the diff!):\n\
             #   ALMIDE_UPDATE_INTERP_LEDGER=1 cargo test --test wasm_runtime_interp_ledger interp_abstain_ledger\n\
             # Preferred alternative to adding an entry: widen the interp glue\n\
             # (bridge.rs / hofs.rs / dispatch.rs — see crates/almide-interp/CLAUDE.md).\n\
             #\n\
             # READING A ROW THAT NAMES A DECLARED TYPE (#2359). When a reason says the\n\
             # impl the interp RESOLVED declares some element type, that type is the\n\
             # parameter of the body the interp picked — NOT the program's type, and not a\n\
             # sign the fixture is miscompiled. The interp resolves a public container fn\n\
             # to its SCALAR core by name (`set.len` -> `set_len(s: Set[Int])` in\n\
             # stdlib/set_core.almd), because the pass that picks the _str/_skv/_hval\n\
             # variant is a MIR lowering it never runs. So a Set[String] fixture can\n\
             # legitimately meet a Set[Int] declaration here. Materializing anyway is what\n\
             # the guard refuses: a body comparing slots as raw i64s would run over heap\n\
             # values and same-content strings in different blocks would miss — a WRONG\n\
             # VOTE, which is worse than an abstain. Two readers took the older wording\n\
             # (\"under the declared element type Int\") as a claim about the program and\n\
             # went looking for a miscompile; the rows now say whose declaration it is.\n\n",
        );
        for (n, r) in &observed {
            out.push_str(&format!("{n}  {r}\n"));
        }
        std::fs::write(ledger_path(), out).unwrap();
        eprintln!(
            "interp_abstain_ledger: regenerated with {} abstain(s) of {} fixtures — review the diff",
            observed.len(),
            total
        );
        return String::new();
    }

    let ledger_text = std::fs::read_to_string(ledger_path()).unwrap_or_else(|_| {
        panic!(
            "interp-abstain-ledger.txt missing at {} — seed it with \
             ALMIDE_UPDATE_INTERP_LEDGER=1 cargo test --test wasm_runtime_interp_ledger interp_abstain_ledger",
            ledger_path().display()
        )
    });
    let mut recorded = parse_reason_ledger(&ledger_text, false);
    if sweep.partial() {
        let walked = sweep.walked();
        recorded.retain(|n, _| walked.contains(n));
    }
    let ledger: std::collections::BTreeSet<String> = recorded.keys().cloned().collect();
    let observed_set: std::collections::BTreeSet<String> =
        observed.iter().map(|(n, _)| n.clone()).collect();

    let new_abstains: Vec<&(String, String)> = observed
        .iter()
        .filter(|(n, _)| !ledger.contains(n))
        .collect();
    let stale: Vec<&String> = ledger
        .iter()
        .filter(|n| !observed_set.contains(*n))
        .collect();

    eprintln!(
        "\ninterp_abstain_ledger (executable-spec coverage): {} fixtures | {} evaluated | {} abstained (ledgered){}",
        total,
        total - observed.len(),
        observed.len(),
        match sweep.slice() {
            Some(almide_corpus::CorpusShard::Slice { k, n }) =>
                format!(" — shard {k}/{n}: stale judged against the ledger ∩ this shard"),
            _ => String::new(),
        }
    );

    let mut failures = String::new();
    if !new_abstains.is_empty() {
        failures.push_str(&format!(
            "\nUNLEDGERED ABSTAIN(S) — the interpreter cannot evaluate {} fixture(s) not \
             recorded in interp-abstain-ledger.txt:\n",
            new_abstains.len()
        ));
        for (n, r) in &new_abstains {
            failures.push_str(&format!("    - {n}: {r}\n"));
        }
        failures.push_str(
            "  Preferred fix: widen the interp glue so the fixture evaluates \
             (bridge.rs / hofs.rs / dispatch.rs — see crates/almide-interp/CLAUDE.md).\n  \
             Otherwise: record the abstention in the ledger IN THIS SAME PR \
             (ALMIDE_UPDATE_INTERP_LEDGER=1 regenerates) — shrinking the executable \
             spec's coverage is a reviewed decision, never a silent drift.\n",
        );
    }
    if !stale.is_empty() {
        failures.push_str(&format!(
            "\nSTALE LEDGER ENTRY(IES) — {} ledgered fixture(s) no longer abstain \
             (now evaluated, renamed, or removed):\n",
            stale.len()
        ));
        for n in &stale {
            failures.push_str(&format!("    - {n}\n"));
        }
        failures.push_str(
            "  Remove the entries (ALMIDE_UPDATE_INTERP_LEDGER=1 regenerates) — \
             the ledger may only shrink toward zero.\n",
        );
    }
    let drifted: Vec<(&String, &String, &String)> = observed
        .iter()
        .filter_map(|(n, r)| {
            recorded
                .get(n)
                .filter(|rec| *rec != r)
                .map(|rec| (n, rec, r))
        })
        .collect();
    if !drifted.is_empty() {
        failures.push_str(&format!(
            "\nDRIFTED REASON(S) — {} ledgered fixture(s) still abstain, but for a \
             reason the ledger does not record:\n",
            drifted.len()
        ));
        for (n, rec, obs) in &drifted {
            failures.push_str(&format!(
                "    - {n}\n        recorded: {rec}\n        observed: {obs}\n"
            ));
        }
        failures.push_str(
            "  The reason is the auditable half of this ledger — check-abstain-classes.sh \
             classifies each abstain by its TEXT, so a reason that moves without the ledger \
             moving unclasses the row the next time anyone regenerates. Re-record in this \
             same PR (ALMIDE_UPDATE_INTERP_LEDGER=1) and keep the class patterns matching.\n",
        );
    }
    failures
}

fn fallback_ledger_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/almide-interp/interp-bridge-fallback-ledger.txt")
}

fn audit_bridge_fallback_ledger(sweep: &Sweep) -> String {
    let slice = sweep.slice();
    let partial = sweep.partial();
    let mut observed: std::collections::BTreeMap<String, (String, String)> =
        std::collections::BTreeMap::new();
    let mut calls = 0usize;
    let walked_n;
    if let Some(n) = sweep.merge_n() {
        almide_corpus::assert_partials_cover(n, SHARD_GATE, &sweep.all_stems);
        for lines in almide_corpus::read_partials(n, SHARD_GATE, "bridge") {
            for l in lines {
                let mut it = l.splitn(3, '\t');
                let name = it.next().expect("bridge partial row: name").to_string();
                let stem = it.next().expect("bridge partial row: fixture").to_string();
                let why = it.next().expect("bridge partial row: reason").to_string();
                witness_min(&mut observed, name, stem, why);
            }
        }
        walked_n = sweep.all_stems.len();
        eprintln!("interp_bridge_fallback_ledger: merged {n} shard partial(s) — {} name(s)", observed.len());
    } else {
        for (stem, _, fallbacks) in &sweep.rows {
            calls += fallbacks.len();
            for (name, why) in fallbacks {
                witness_min(&mut observed, name.clone(), stem.clone(), why.replace('\n', " "));
            }
        }
        walked_n = sweep.rows.len();
        if let Some(s) = slice {
            let rows: Vec<String> = observed
                .iter()
                .map(|(n, (stem, why))| format!("{n}\t{stem}\t{why}"))
                .collect();
            almide_corpus::write_partial(s, SHARD_GATE, "bridge", &rows);
        }
    }

    if std::env::var("ALMIDE_UPDATE_INTERP_LEDGER").is_ok() {
        sweep.refuse_update_under_shard();
        let mut out = String::from(
            "# interp-bridge-fallback-ledger — the `module.func` names the hand-mirrored\n\
             # bridge (crates/almide-interp/src/bridge.rs) answers over the spec/wasm_cross\n\
             # corpus (#2185): `floor:` rows are consumed INSIDE a self-hosted body (the\n\
             # bridge is that tier's floor, like prim.*); the others are boundary\n\
             # fallbacks where the body abstained or has no body. The body is the third\n\
             # vote; this is the bridge's measured residue. An arm absent here is dead.\n\
             #\n\
             # Format: <module.func>  <witness>  <floor: … | why the body abstained>\n\
             #         witness = the smallest fixture stem (byte order) reaching the name\n\
             # Gate:   wasm_runtime_interp_ledger.rs::interp_bridge_fallback_ledger —\n\
             #         fails on a name missing here AND on a ledgered name the corpus no\n\
             #         longer reaches through the bridge (a shadowed arm: delete it), AND\n\
             #         on a recorded reason or witness that differs from the observed one\n\
             #         (#3203: this file equals a regeneration).\n\
             # Regenerate (then review the diff!):\n\
             #   ALMIDE_UPDATE_INTERP_LEDGER=1 cargo test --test wasm_runtime_interp_ledger interp_bridge_fallback_ledger\n\n",
        );
        for (name, (stem, why)) in &observed {
            out.push_str(&format!("{name}  {stem}  {why}\n"));
        }
        std::fs::write(fallback_ledger_path(), out).unwrap();
        eprintln!(
            "interp_bridge_fallback_ledger: regenerated with {} name(s) ({} calls) — review the diff",
            observed.len(),
            calls
        );
        return String::new();
    }

    let ledger_text = std::fs::read_to_string(fallback_ledger_path()).unwrap_or_else(|_| {
        panic!(
            "interp-bridge-fallback-ledger.txt missing at {} — seed it with \
             ALMIDE_UPDATE_INTERP_LEDGER=1 cargo test --test wasm_runtime_interp_ledger interp_bridge_fallback_ledger",
            fallback_ledger_path().display()
        )
    });
    let rows = parse_ledger_rows(&ledger_text, true);
    let recorded: std::collections::BTreeMap<String, String> = rows
        .iter()
        .map(|(n, (_, why))| (n.clone(), why.clone()))
        .collect();
    let ledger: std::collections::BTreeSet<String> = recorded.keys().cloned().collect();

    let unledgered: Vec<(&String, &(String, String))> = observed
        .iter()
        .filter(|(n, _)| !ledger.contains(*n))
        .collect();
    let stale: Vec<&String> = if partial {
        Vec::new()
    } else {
        ledger.iter().filter(|n| !observed.contains_key(*n)).collect()
    };

    eprintln!(
        "\ninterp_bridge_fallback_ledger: {} bridge name(s) still answer as the body's fallback ({} calls over {} fixtures){}",
        observed.len(),
        calls,
        walked_n,
        match slice {
            Some(almide_corpus::CorpusShard::Slice { k, n }) => format!(" — shard {k}/{n}: new names judged here, stale/drift in the merge"),
            _ if partial => " — CI slice: new names judged; stale/drift/witness on the full run".to_string(),
            _ => String::new(),
        }
    );

    let mut failures = String::new();
    if !unledgered.is_empty() {
        failures.push_str(&format!(
            "\nUNLEDGERED BRIDGE FALLBACK(S) — {} name(s) the bridge answered for that \
             interp-bridge-fallback-ledger.txt does not record:\n",
            unledgered.len()
        ));
        for (n, (stem, why)) in &unledgered {
            failures.push_str(&format!("    - {n} (first in {stem}): {why}\n"));
        }
        failures.push_str(
            "  Preferred fix: widen the prim floor so the self-hosted body evaluates \
             (dispatch_module.rs / heap.rs — see crates/almide-interp/CLAUDE.md).\n  \
             Otherwise: record the fallback IN THIS SAME PR (ALMIDE_UPDATE_INTERP_LEDGER=1 \
             regenerates) — a third vote taken from a Rust copy is a reviewed decision.\n",
        );
    }
    if !stale.is_empty() {
        failures.push_str(&format!(
            "\nSTALE LEDGER ENTRY(IES) — {} ledgered name(s) the corpus no longer reaches \
             through the bridge (the body evaluates now, or the fixture is gone):\n",
            stale.len()
        ));
        for n in &stale {
            failures.push_str(&format!("    - {n}\n"));
        }
        failures.push_str(
            "  Delete the shadowed arm from bridge*.rs and the entry \
             (ALMIDE_UPDATE_INTERP_LEDGER=1 regenerates) — the ledger may only shrink.\n",
        );
    }
    let drifted: Vec<(&String, &String, &String)> = observed
        .iter()
        .filter(|_| !partial)
        .filter_map(|(n, (_, why))| {
            recorded
                .get(n)
                .filter(|rec| *rec != why)
                .map(|rec| (n, rec, why))
        })
        .collect();
    if !drifted.is_empty() {
        failures.push_str(&format!(
            "\nDRIFTED REASON(S) — {} ledgered name(s) the bridge still answers for, but \
             for a reason the ledger does not record:\n",
            drifted.len()
        ));
        for (n, rec, obs) in &drifted {
            failures.push_str(&format!(
                "    - {n}\n        recorded: {rec}\n        observed: {obs}\n"
            ));
        }
        failures.push_str(
            "  The reason says WHY the body did not vote — the whole point of the row. \
             Re-record it in this same PR (ALMIDE_UPDATE_INTERP_LEDGER=1).\n",
        );
    }
    let misattributed: Vec<(&String, &String, &String)> = observed
        .iter()
        .filter(|_| !partial)
        .filter_map(|(n, (stem, _))| {
            rows.get(n)
                .map(|(rec, _)| rec)
                .filter(|rec| *rec != stem)
                .map(|rec| (n, rec, stem))
        })
        .collect();
    if !misattributed.is_empty() {
        failures.push_str(&format!(
            "\nDRIFTED WITNESS(ES) — {} ledgered name(s) whose recorded witness fixture is not \
             the smallest corpus stem that reaches it through the bridge:\n",
            misattributed.len()
        ));
        for (n, rec, obs) in &misattributed {
            failures.push_str(&format!(
                "    - {n}\n        recorded: {rec}\n        observed: {obs}\n"
            ));
        }
        failures.push_str(
            "  A new fixture sorting ahead of the witness (or the witness no longer reaching \
             the name) moves it. Re-record it in this same PR (ALMIDE_UPDATE_INTERP_LEDGER=1) \
             so the committed ledger stays equal to a regeneration.\n",
        );
    }
    failures
}

fn witness_min(
    observed: &mut std::collections::BTreeMap<String, (String, String)>,
    name: String,
    stem: String,
    why: String,
) {
    match observed.get_mut(&name) {
        Some(e) if stem < e.0 => *e = (stem, why),
        Some(_) => {}
        None => {
            observed.insert(name, (stem, why));
        }
    }
}

fn parse_reason_ledger(
    text: &str,
    has_fixture: bool,
) -> std::collections::BTreeMap<String, String> {
    parse_ledger_rows(text, has_fixture)
        .into_iter()
        .map(|(n, (_, why))| (n, why))
        .collect()
}

fn parse_ledger_rows(
    text: &str,
    has_fixture: bool,
) -> std::collections::BTreeMap<String, (String, String)> {
    let mut recorded = std::collections::BTreeMap::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let (name, rest) = line
            .split_once("  ")
            .expect("ledger row needs a name and reason");
        let (witness, reason) = if has_fixture {
            let (fixture, reason) = rest
                .trim()
                .split_once("  ")
                .expect("bridge ledger row needs a witness fixture and reason");
            assert!(
                !fixture.trim().is_empty(),
                "bridge witness must not be empty"
            );
            (fixture.trim(), reason.trim())
        } else {
            ("", rest.trim())
        };
        assert!(!reason.is_empty(), "ledger reason must not be empty");
        assert!(
            recorded
                .insert(name.to_string(), (witness.to_string(), reason.to_string()))
                .is_none(),
            "duplicate ledger name: {name}"
        );
    }
    recorded
}

#[test]
fn malformed_reason_records_fail_closed() {
    for (text, has_fixture) in [
        ("name", false),
        ("name  ", false),
        ("name  reason\nname  different reason", false),
        ("module.fn  witness", true),
        ("module.fn  witness  ", true),
        ("module.fn  witness  reason\nmodule.fn  other  reason", true),
    ] {
        assert!(
            std::panic::catch_unwind(|| parse_reason_ledger(text, has_fixture)).is_err(),
            "malformed row was accepted: {text:?}"
        );
    }
    for (text, has_fixture) in [
        ("# comment\nname  observed reason\n", false),
        ("name  witness  observed reason\n", true),
    ] {
        assert_eq!(
            parse_reason_ledger(text, has_fixture)["name"],
            "observed reason"
        );
    }
}

#[test]
fn a_reason_naming_a_declared_type_says_whose_declaration_it_is() {
    let text = std::fs::read_to_string(ledger_path()).expect("read abstain ledger");
    let mut offenders = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((stem, reason)) = line.split_once("  ") else {
            continue;
        };
        if !reason.contains("declare") {
            continue;
        }
        let names_owner = reason.contains("interp RESOLVED") || reason.contains("no declared");
        if !names_owner {
            offenders.push(format!("{stem}: {reason}"));
        }
    }
    assert!(
        offenders.is_empty(),
        "abstain reason(s) name a declared type without saying whose declaration it is:\n  {}\n\n\
         Say which body the declaration belongs to. A bare \"the declared element type Int\" on a \
         Set[String] fixture reads as a miscompiled program; it is the scalar core impl the interp \
         resolved by name, because the _str/_skv/_hval variant choice is a MIR pass it does not run.",
        offenders.join("\n  ")
    );
}

#[test]
fn bridge_witness_is_the_smallest_stem_in_any_arrival_order() {
    let rows = [
        ("endian_explicit_import", "r1"),
        ("declaration_literal_domain", "r2"),
        ("a-b", "r3"),
        ("a", "r4"),
    ];
    for order in [[0, 1, 2, 3], [3, 2, 1, 0], [1, 3, 0, 2]] {
        let mut observed = std::collections::BTreeMap::new();
        for i in order {
            let (stem, why) = rows[i];
            witness_min(&mut observed, "int.f".into(), stem.into(), why.into());
        }
        assert_eq!(observed["int.f"], ("a".to_string(), "r4".to_string()));
    }
}
