const STREAMING_MATRIX: &[(&str, Option<&str>)] = &[
    (
        "fn fold_lines[A](path: String, init: A, f: (A, String) -> A) -> Result[A, String]",
        Some("fn __fallible_fold_lines[A](path: String, init: A, f: (A, String) -> Result[A, String]) -> Result[A, String]"),
    ),
    (
        "fn for_each_line(path: String, f: (String) -> Unit) -> Result[Unit, String]",
        Some("fn __fallible_for_each_line(path: String, f: (String) -> Result[Unit, String]) -> Result[Unit, String]"),
    ),
    (
        "fn fold_lines_range[A](path: String, start: Int, end: Int, init: A, f: (A, String) -> A) -> Result[A, String]",
        None,
    ),
    (
        "fn fold_lines_chunked[A](path: String, workers: Int, init: A, f: (A, String) -> A) -> Result[List[A], String]",
        None,
    ),
];

fn fs_almd() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib/fs.almd"),
    )
    .expect("read stdlib/fs.almd")
}

#[test]
fn fs_streaming_family_is_exactly_the_four_walkers() {
    let src = fs_almd();
    for (cell, _) in STREAMING_MATRIX {
        assert!(src.contains(cell), "streaming family cell missing or reshaped: {cell}");
    }
    let walkers = src
        .lines()
        .filter(|l| l.starts_with("effect fn ") && l.contains("line") && !l.contains("read_lines"))
        .count();
    let carriers = STREAMING_MATRIX.iter().filter(|(_, c)| c.is_some()).count();
    assert_eq!(
        walkers,
        4 + carriers,
        "the streaming-lines family changed size ({walkers} != {}) — update the \
         family rule (stdlib/fs.almd comment + this gate + C-220) in the same PR",
        4 + carriers
    );
}

#[test]
fn every_streaming_cell_decides_its_fallible_form() {
    let src = fs_almd();
    for (cell, carrier) in STREAMING_MATRIX {
        let name = cell["fn ".len()..]
            .split(['[', '('])
            .next()
            .expect("cell name");
        match carrier {
            Some(sig) => assert!(
                src.contains(sig),
                "{name} declares a fallible callback form but the carrier is missing or \
                 reshaped: {sig}\nthe checker's normalize_fallible_hof_callback rewrites \
                 `fs.{name}(.., (..) => f(..)!)` to it; deleting it breaks the \
                 polymorphic form at a distance"
            ),
            None => assert!(
                !src.contains(&format!("__fallible_{name}")),
                "{name} is a REASONED omission from the ADR-0006 column (a partitioned \
                 walk has no defined first err) but a `__fallible_{name}` carrier \
                 exists — decide the rule in the gate, the stdlib comment and C-220 \
                 together, never point-wise"
            ),
        }
    }
}

#[test]
fn every_accumulating_walker_carries_all_four_acc_twins() {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/almide-types/src/self_host_registry.rs"),
    )
    .expect("read self_host_registry.rs");
    for walker in ["fold_lines", "fold_lines_chunked", "fold_lines_range"] {
        for suf in ["msi", "i", "ls", "s"] {
            let surface = format!("\"fs.{walker}_{suf}\"");
            assert!(
                src.contains(&surface),
                "twin matrix cell missing: {surface} — every accumulating \
                 streaming walker carries all four accumulator twins (add the \
                 self-host twin in stdlib/fs_fold_lines.almd, register it, and \
                 route it in mod_p4_h.rs, in the same PR)"
            );
        }
    }
}

#[test]
fn the_frontend_dispatch_table_matches_the_matrix() {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/almide-frontend/src/check/infer_calls_closures.rs"),
    )
    .expect("read infer_calls_closures.rs");
    let table = src
        .lines()
        .find(|l| l.contains("const FALLIBLE_HOF_FS"))
        .and_then(|_| {
            src.split("const FALLIBLE_HOF_FS")
                .nth(1)
                .and_then(|s| s.split(';').next())
                .map(|s| s.to_string())
        })
        .expect("FALLIBLE_HOF_FS table");
    for (cell, carrier) in STREAMING_MATRIX {
        let name = cell["fn ".len()..]
            .split(['[', '('])
            .next()
            .expect("cell name");
        let listed = table.contains(&format!("\"{name}\""));
        assert_eq!(
            listed,
            carrier.is_some(),
            "FALLIBLE_HOF_FS and the streaming matrix disagree about {name} \
             (dispatch lists it: {listed}, matrix has a carrier: {})",
            carrier.is_some()
        );
    }
}
