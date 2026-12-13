mod common;
use common::reject_reason;

#[test]
fn mirrors_the_kernel_examples() {
    for (w, accept) in [
        ("iadd", true),
        ("i", false),
        ("i{a|a}dd", true),
        ("i{a|}d", false),
        ("iidd", true),
        ("idd", false),
    ] {
        assert_eq!(
            reject_reason(w).is_none(),
            accept,
            "witness {w:?}: pre-flight disagrees with the kernel example"
        );
    }
}

#[test]
fn test_block_bodies_own_every_heap_object_they_acquire() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = std::fs::read_to_string(root.join("spec/lang/fallible_lambda_test.almd"))
        .expect("read the L9 fixture");
    let certs =
        almide_mir::pipeline::ownership_certificates(&source).expect("the L9 fixture must lower");
    assert!(
        certs.iter().any(|(n, _)| n.contains("L9")),
        "the L9 test body must reach the certificate view — if it stopped \
         lowering, this gate went vacuous"
    );
    let bad: Vec<String> = certs
        .iter()
        .flat_map(|(name, cert)| {
            cert.lines()
                .filter_map(move |l| reject_reason(l).map(|r| format!("{name}: {l:?} — {r}")))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "unbalanced ownership witness(es):\n  {}",
        bad.join("\n  ")
    );
}
