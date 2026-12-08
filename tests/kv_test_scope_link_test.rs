//! C-472's native half is three texts that have to name one another, and no
//! compiler pass ties them: the emit template of a `test` block calls
//! `almide_test_scope_enter()`, the host lifecycle prelude defines it beside
//! `almide_test_scope()`, and the kv runtime reads the latter to tell one
//! block's stores from the next's.
//!
//! `spec/stdlib/kv_test.almd` measures the behaviour (a block starts with
//! every store empty). This file holds the wiring: with the call gone from
//! the template every block would run in scope 0, and a store one block wrote
//! would be read by the next whenever two happened to run on one thread.

/// The emit template of the Rust target, as shipped.
const RUST_TEMPLATES: &str = include_str!("../crates/almide-codegen/templates/rust.toml");

/// The native kv runtime, as spliced into a program.
const KV_RUNTIME: &str = include_str!("../runtime/rs/src/kv.rs");

/// The `template = "…"` line that renders a `test` block: the one that starts
/// the `#[test]` function.
fn test_block_template() -> &'static str {
    RUST_TEMPLATES
        .lines()
        .find(|l| l.trim_start().starts_with("template = ") && l.contains("#[test]"))
        .expect("the Rust templates render a `test` block as a #[test] fn")
}

#[test]
fn a_test_block_enters_its_scope_before_its_body() {
    let template = test_block_template();
    let enter = template.find("almide_test_scope_enter();").expect("the test template enters a store scope");
    let body = template.find("{body}").expect("the test template has a body");
    assert!(enter < body, "the scope is entered after the body ran: {template}");
}

#[test]
fn the_prelude_defines_the_scope_the_template_enters_and_the_kv_runtime_reads() {
    let prelude = almide_codegen::HOST_LIFECYCLE_PRELUDE;
    assert!(prelude.contains("fn almide_test_scope_enter()"), "the prelude lost the fn the test template calls");
    assert!(prelude.contains("fn almide_test_scope() -> u64"), "the prelude lost the fn the kv runtime reads");
    assert!(KV_RUNTIME.contains("almide_test_scope()"), "the kv runtime no longer keys its stores by the running test block");
}
