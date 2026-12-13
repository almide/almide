use super::ReferenceOracle;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub struct InterpOracle {
    /// Evaluation budget. Generated programs can loop arbitrarily; the
    /// native/wasm rungs are wall-clock bounded, the interp is fuel
    /// bounded. Exhaustion = abstain, never a finding.
    fuel: u64,
    /// Wall-clock bound beside the fuel (#2611; see `run_inner`).
    wall: std::time::Duration,
}

impl InterpOracle {
    pub fn new() -> Self {
        const DEFAULT_FUEL: u64 = 50_000_000;
        Self {
            fuel: DEFAULT_FUEL,
            wall: INTERP_WALL_BUDGET,
        }
    }

    /// An oracle with an explicit budget. Only the tests use this — they
    /// need a budget small enough to exhaust in milliseconds, and the
    /// `FuelExhausted` verdict does not depend on the budget's size.
    #[cfg(test)]
    pub fn with_fuel(fuel: u64) -> Self {
        Self {
            fuel,
            wall: INTERP_WALL_BUDGET,
        }
    }

    /// An oracle with an explicit wall-clock budget (tests only).
    #[cfg(test)]
    pub fn with_wall(fuel: u64, wall: std::time::Duration) -> Self {
        Self { fuel, wall }
    }

    fn run_inner(&self, source: &str) -> Option<almide::interp::RunOutcome> {
        use almide::interp::Interpreter;

        let tokens = almide::lexer::Lexer::tokenize(source);
        let mut parser = almide::parser::Parser::new(tokens);
        let mut prog = parser.parse().ok()?;
        if !parser.errors.is_empty() {
            return None;
        }

        let canon = almide::canonicalize::canonicalize_program(&prog, std::iter::empty());
        let mut checker = almide::check::Checker::from_env(canon.env);
        let diags = checker.infer_program(&mut prog);
        if diags
            .iter()
            .any(|d| d.level == almide::diagnostic::Level::Error)
        {
            return None;
        }

        let mut ir = almide::lower::lower_program(&prog, &checker.env, &checker.type_map);
        almide::optimize::optimize_program(&mut ir);
        almide::mono::monomorphize(&mut ir);
        almide::ir_link::ir_link(&mut ir);

        Some(
            Interpreter::new(&ir)
                .with_fuel(self.fuel)
                .with_wall_deadline(std::time::Instant::now() + self.wall)
                .run_main(),
        )
    }
}

const INTERP_WALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(30);

fn ends_on_an_unholdable_list(out: &almide::interp::RunOutcome) -> bool {
    matches!(out.status, almide::interp::RunStatus::Aborted) && out.stderr.ends_with("Error: out of memory\n")
}

impl ReferenceOracle for InterpOracle {
    fn evaluate(&self, source: &str) -> Option<String> {
        use almide::interp::RunStatus;

        if crate::generator::SANDBOXED_EFFECT_MODULES
            .iter()
            .any(|m| source.contains(&format!("{m}.")) && source.contains(&format!("import {m}")))
        {
            return None;
        }

        let out = catch_unwind(AssertUnwindSafe(|| self.run_inner(source)))
            .ok()
            .flatten()?;
        match out.status {
            RunStatus::Ok => Some(out.stdout),
            RunStatus::Aborted
            | RunStatus::Exited(_)
            | RunStatus::Unsupported(_)
            | RunStatus::FuelExhausted
            | RunStatus::StackExhausted => None,
        }
    }

    fn exhausts_fuel(&self, source: &str) -> bool {
        use almide::interp::RunStatus;

        matches!(
            catch_unwind(AssertUnwindSafe(|| self.run_inner(source))).ok().flatten(),
            Some(out) if matches!(out.status, RunStatus::FuelExhausted | RunStatus::StackExhausted)
                || ends_on_an_unholdable_list(&out)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NON_TERMINATING: &str = r#"
fn main() -> Unit = {
  var seq = -9223372036854775808
  while seq < 3 {
    seq = seq + 1
  }
  println("loop=${seq}")
}
"#;

    const TERMINATING: &str = r#"
fn main() -> Unit = {
  var seq = 0
  while seq < 3 {
    seq = seq + 1
  }
  println("loop=${seq}")
}
"#;

    #[test]
    fn a_quadratic_run_stops_at_the_wall_budget_and_abstains() {
        const QUADRATIC: &str = r#"
fn main() -> Unit = {
  var items: List[Int] = []
  var i = 0
  while i < 100000000 {
    items = items + [i]
    i = i + 1
  }
  println(int.to_string(list.len(items)))
}
"#;
        let oracle = InterpOracle::with_wall(50_000_000, std::time::Duration::from_secs(1));
        let t = std::time::Instant::now();
        assert_eq!(oracle.evaluate(QUADRATIC), None);
        assert!(
            !oracle.exhausts_fuel(QUADRATIC),
            "a deadline is not non-termination evidence"
        );
        assert!(
            t.elapsed() < std::time::Duration::from_secs(20),
            "took {:?}",
            t.elapsed()
        );
    }

    #[test]
    fn non_terminating_loop_exhausts_fuel() {
        let oracle = InterpOracle::with_fuel(100_000);
        assert!(
            oracle.exhausts_fuel(NON_TERMINATING),
            "a ~9.2e18-iteration loop must exhaust the budget, not abstain"
        );
    }

    #[test]
    fn terminating_loop_does_not_exhaust_fuel() {
        let oracle = InterpOracle::with_fuel(100_000);
        assert!(
            !oracle.exhausts_fuel(TERMINATING),
            "a 3-iteration loop must not be reported as non-terminating"
        );
        assert_eq!(oracle.evaluate(TERMINATING).as_deref(), Some("loop=3\n"));
    }

    #[test]
    fn a_counted_range_no_machine_can_finish_is_non_terminating() {
        let count = |a: &str, b: &str| {
            format!(
                "effect fn main() -> Unit = {{\n  let n = list.range({a}, {b}) |> list.fold(0, (a, _x) => a + 1)\n  println(\"n=${{n}}\")\n}}\n"
            )
        };
        let oracle = InterpOracle::new();
        for (a, b) in [
            ("-9223372036854775808", "-0"),
            ("-128", "9223372036854775807"),
            ("255", "9223372036854775807"),
        ] {
            assert!(oracle.exhausts_fuel(&count(a, b)), "list.range({a}, {b})");
        }
        let edge = count("9223372036854775804", "9223372036854775807");
        assert!(!oracle.exhausts_fuel(&edge));
        assert_eq!(oracle.evaluate(&edge).as_deref(), Some("n=3\n"));
    }

    #[test]
    fn fuel_exhaustion_still_abstains_from_the_stdout_vote() {
        let oracle = InterpOracle::with_fuel(100_000);
        assert_eq!(oracle.evaluate(NON_TERMINATING), None);
    }

    #[test]
    fn the_interpreter_can_judge_most_of_the_identity_family() {
        use crate::generator::identity;
        use crate::rng::SplitMix64;

        let oracle = InterpOracle::new();
        const N: u64 = 60;
        let mut voted = 0usize;
        for index in 0..N {
            let plan = identity::plan(&mut SplitMix64::for_program(0x1332, index));
            let (src, expected) = identity::render(&plan);
            if let Some(out) = oracle.evaluate(&src) {
                voted += 1;
                assert_eq!(
                    out, expected,
                    "interp disagreed with the oracle at index {index}"
                );
            }
        }
        eprintln!("interp judged {voted}/{N} identity programs");
        assert!(
            voted * 2 >= N as usize,
            "the interpreter judged only {voted}/{N} identity programs — the family \
             has drifted out of the third judge's reach"
        );
    }

    #[test]
    fn every_shrink_candidate_is_still_an_identity_program() {
        use crate::generator::identity;
        use crate::rng::SplitMix64;

        let oracle = InterpOracle::new();
        let mut checked = 0usize;
        for index in 0..12u64 {
            let plan = identity::plan(&mut SplitMix64::for_program(0xBEEF, index));
            for candidate in identity::shrink(&plan) {
                let (src, expected) = identity::render(&candidate);
                if let Some(out) = oracle.evaluate(&src) {
                    checked += 1;
                    assert_eq!(
                        out, expected,
                        "a shrink candidate stopped being an identity:\n{src}"
                    );
                }
            }
        }
        assert!(checked > 100, "only {checked} candidates were actually run");
    }

    #[test]
    fn unsupported_is_not_non_termination() {
        let oracle = InterpOracle::with_fuel(100_000);
        assert!(!oracle.exhausts_fuel("fn main() -> Unit = { nonexistent_fn() }"));
    }
}
