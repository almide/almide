#[path = "support/novel.rs"]
mod novel;

use almide::certificate_gate::{judge, Pass};

fn hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn bundle(shipped: &[u8], body: &str) -> Vec<u8> {
    format!("almide-certificate-bundle 2\nproducer test\nartifact sha256 {} artifact.wasm\n{body}", hex(shipped)).into_bytes()
}

#[test]
fn novel_a_certificate_the_linked_verifier_has_not_seen_is_refused() {
    let shipped = novel::ident("module").into_bytes();
    let f = novel::ident("f");
    let good = bundle(&shipped, &format!("witness ownership 2 {f}\nid\n"));
    assert_eq!(judge(&good, &shipped, false), Ok(Pass::Certified), "a well-formed certificate was refused");
    let prop = novel::ident("property");
    let r = judge(&bundle(&shipped, &format!("witness {prop} 2 {f}\nid\n")), &shipped, false);
    assert!(r.as_ref().is_err_and(|e| e.contains("could not read")), "an unknown property was not refused: {r:?}");
    let rec = novel::ident("record");
    let r = judge(&bundle(&shipped, &format!("witness ownership 2 {f}\nid\n{rec} {f}\n")), &shipped, false);
    assert!(r.is_err(), "an unknown record was not refused: {r:?}");
    let other = novel::ident("other").into_bytes();
    let r = judge(&good, &other, false);
    assert!(r.as_ref().is_err_and(|e| e.contains("MISMATCH")), "a certificate over other bytes was not refused: {r:?}");
    let r = judge(&bundle(&shipped, ""), &shipped, false);
    assert!(r.is_err(), "an empty certificate was not refused: {r:?}");
}

#[test]
fn novel_an_incomplete_certificate_is_refused_without_the_flag() {
    let shipped = novel::ident("module").into_bytes();
    let f = novel::ident("f");
    let g = novel::ident("g");
    let why = novel::ident("reason");
    let incomplete = bundle(&shipped, &format!("witness ownership 2 {f}\nid\nuncertified {g} {why}\n"));
    let r = judge(&incomplete, &shipped, false);
    assert!(
        r.as_ref().is_err_and(|e| e.contains("INCOMPLETE") && e.contains(&g) && e.contains(&why) && e.contains("--allow-incomplete-verification")),
        "an incomplete certificate was not refused by default: {r:?}"
    );
    assert_eq!(
        judge(&incomplete, &shipped, true),
        Ok(Pass::IncompleteAllowed(vec![(g.clone(), why.clone())])),
        "the flag did not let the incomplete certificate through naming its function"
    );
    let rejected = bundle(&shipped, &format!("witness {} 2 {f}\nid\nuncertified {g} {why}\n", novel::ident("property")));
    assert!(judge(&rejected, &shipped, true).is_err(), "the flag let an unreadable certificate through");
    let other = novel::ident("other").into_bytes();
    assert!(judge(&incomplete, &other, true).is_err(), "the flag let a certificate over other bytes through");
}

fn module(n: usize) -> Vec<u8> {
    let mut m = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0".to_vec();
    let mut funcs = vec![n as u8];
    funcs.extend(std::iter::repeat_n(0u8, n));
    m.extend([3, funcs.len() as u8]);
    m.extend(funcs);
    let mut code = vec![n as u8];
    for _ in 0..n {
        code.extend([2, 0, 0x0b]);
    }
    m.extend([10, code.len() as u8]);
    m.extend(code);
    m
}

#[test]
fn novel_a_wasm_body_the_certificate_does_not_cover_is_refused() {
    let n = 2 + usize::from_str_radix(&novel::ident("n")[2..], 16).unwrap_or(0) % 5;
    let shipped = module(n);
    let f = novel::ident("f");
    let g = novel::ident("g");
    let v8 = |cov: &str| {
        format!(
            "almide-certificate-bundle 8\nproducer test\nartifact sha256 {} artifact.wasm\nwitness ownership 2 {f}\nid\n{cov}",
            hex(&shipped)
        )
        .into_bytes()
    };
    let rest = "*\n".repeat(n - 1);
    assert_eq!(judge(&v8(&format!("coverage {n} 0\n{f}\n{rest}")), &shipped, false), Ok(Pass::Certified));
    let r = judge(&bundle(&shipped, &format!("witness ownership 2 {f}\nid\n")), &shipped, false);
    assert!(r.as_ref().is_err_and(|e| e.contains("COVERAGE") && e.contains("names no coverage")), "{r:?}");
    let r = judge(&v8(&format!("coverage {} 0\n{f}\n{}", n - 1, "*\n".repeat(n - 2))), &shipped, false);
    assert!(r.as_ref().is_err_and(|e| e.contains(&format!("defines {n}"))), "{r:?}");
    let r = judge(&v8(&format!("coverage {n} 0\n*\n{rest}")), &shipped, false);
    assert!(r.as_ref().is_err_and(|e| e.contains(&f) && e.contains("at no body")), "{r:?}");
    let r = judge(&v8(&format!("coverage {n} 0\n{f}\t{g}\n{rest}")), &shipped, false);
    assert!(r.as_ref().is_err_and(|e| e.contains(&g) && e.contains("no witness or uncertified")), "{r:?}");
}
