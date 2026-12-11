//! #4916: the native certificate's host-op capabilities and the checker's
//! categories are two declarations of what one stdlib call reaches. The
//! checker admits a call under `[permissions].allow` by its categories
//! (`almide_ir::effect::stdlib_call_effect`: the fn's `@category`, else its
//! module's row); the certificate counts `HostOp::caps` at the call site. When
//! they differ, a program the checker admits can carry a capability witness
//! that names a different authority (fs.temp_dir and unix.shm_create did, until
//! both tables were edited by hand). This gate reads every row of `HOST_OPS` —
//! the rows themselves, no list kept here — and holds the two declarations to
//! one map from category leaf to capability.

use almide_ir::effect::{stdlib_call_effect, Effect};
use almide_mir::host_ops::HOST_OPS;
use almide_mir::Capability;
use std::collections::BTreeSet;

/// The capabilities the checker's categories for `module.func` stand for:
/// what a manifest granting exactly those leaves declares on the certificate
/// (`certificate::manifest_caps`), so a grant of exactly what a call reaches
/// is a grant its certificate accepts.
fn checker_caps(module: &str, func: &str) -> BTreeSet<Capability> {
    let leaves: Vec<String> = stdlib_call_effect(module, func).into_iter().map(|e: Effect| e.name().to_string()).collect();
    almide_mir::certificate::manifest_caps(&leaves).into_iter().collect()
}

/// Every disagreement between the two tables, one line each.
fn disagreements(rows: &[(&str, &str, BTreeSet<Capability>)]) -> Vec<String> {
    rows.iter()
        .filter_map(|(m, f, caps)| {
            let cats = checker_caps(m, f);
            (cats != *caps).then(|| format!("{m}.{f}: certificate {caps:?}, checker categories {cats:?}"))
        })
        .collect()
}

fn host_op_rows() -> Vec<(&'static str, &'static str, BTreeSet<Capability>)> {
    HOST_OPS.iter().filter(|r| r.runner.is_none()).map(|r| (r.module, r.func, r.caps.iter().copied().collect())).collect()
}

/// A test runner's own op (ADR-0041 review) counts its capabilities on the
/// certificate and is charged to no table: its declaration names no category,
/// its row carries the written reason, and it is a `testing` op.
#[test]
fn a_runner_op_declares_no_category_and_carries_its_reason() {
    let runners: Vec<_> = HOST_OPS.iter().filter(|r| r.runner.is_some()).collect();
    assert!(!runners.is_empty(), "no runner row: the field went unread");
    for r in runners {
        assert_eq!(r.module, "testing", "{}.{}: only the test runner's ops are its own", r.module, r.func);
        assert!(checker_caps(r.module, r.func).is_empty(), "{}.{}: a runner op's declaration charges a category", r.module, r.func);
        assert!(!r.caps.is_empty(), "{}.{}: a runner op counts nothing on the certificate", r.module, r.func);
        assert!(r.runner.is_some_and(|why| why.split_whitespace().count() >= 5), "{}.{}: no written reason", r.module, r.func);
    }
}

#[test]
fn every_host_op_counts_the_capabilities_its_categories_name() {
    let rows = host_op_rows();
    assert!(rows.len() > 50, "HOST_OPS read {} rows: the table moved", rows.len());
    let bad = disagreements(&rows);
    assert!(bad.is_empty(), "host op capabilities disagree with the checker's categories (#4916):\n{}", bad.join("\n"));
}

/// A capability an op touches without charging it is declared on its row
/// with a written reason (#4916), and is not also among the row's charged
/// capabilities.
#[test]
fn every_subsumed_capability_carries_a_reason_and_is_not_charged() {
    let subsumed: Vec<_> = HOST_OPS.iter().flat_map(|r| r.subsumed.iter().map(move |s| (r, s))).collect();
    assert!(!subsumed.is_empty(), "no row declares a subsumed capability: the field went unread");
    for (r, (cap, reason)) in subsumed {
        assert!(reason.split_whitespace().count() >= 5, "{}.{}: subsumed {cap:?} has no written reason", r.module, r.func);
        assert!(!r.caps.contains(cap), "{}.{}: {cap:?} is both charged and subsumed", r.module, r.func);
    }
}

/// The control: one row's capability set moved by one leaf — for every row,
/// both directions (a capability dropped, an unrelated one added) — is caught.
#[test]
fn a_row_whose_capabilities_drift_from_its_categories_is_caught() {
    let rows = host_op_rows();
    let all = [
        Capability::Stdout, Capability::Entropy, Capability::CliArgs, Capability::FsRead,
        Capability::FsWrite, Capability::Clock, Capability::Stdin, Capability::Net, Capability::Process,
        Capability::Kv, Capability::System,
    ];
    for (i, (m, f, caps)) in rows.iter().enumerate() {
        let extra = all.iter().copied().find(|c| !caps.contains(c)).expect("a capability the row lacks");
        let mut added = rows.clone();
        added[i].2.insert(extra);
        assert!(disagreements(&added).iter().any(|l| l.starts_with(&format!("{m}.{f}:"))), "{m}.{f} + {extra:?} not caught");
        if let Some(c) = caps.iter().next() {
            let mut dropped = rows.clone();
            dropped[i].2.remove(c);
            assert!(disagreements(&dropped).iter().any(|l| l.starts_with(&format!("{m}.{f}:"))), "{m}.{f} - {c:?} not caught");
        }
    }
}
