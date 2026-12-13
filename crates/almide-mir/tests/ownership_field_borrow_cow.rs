mod common;
use common::reject_reason;

#[test]
fn a_bound_field_borrow_owns_its_block_across_the_field_cow() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = std::fs::read_to_string(root.join("spec/lang/field_borrow_cow_test.almd"))
        .expect("read the fixture");
    let certs = almide_mir::pipeline::ownership_certificates(&source).expect("the fixture must lower");
    let body: Vec<&(String, String)> =
        certs.iter().filter(|(n, _)| n.contains("a bound field keeps its value")).collect();
    assert_eq!(body.len(), 1, "the test body must reach the certificate view: {:?}", certs.iter().map(|(n, _)| n).collect::<Vec<_>>());
    let (_, cert) = body[0];
    let bad: Vec<String> = cert.lines().filter_map(|l| reject_reason(l).map(|r| format!("{l:?} — {r}"))).collect();
    assert!(bad.is_empty(), "rejected ownership line(s):\n  {}", bad.join("\n  "));
    assert!(cert.lines().any(|l| l.starts_with('a') && l.ends_with('d')), "no owned `snap` line in {cert:?}");
}
