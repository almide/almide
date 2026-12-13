//! The wasm test runner's progress report: which test started, and whether the
//! run reached the runner's end.
//!
//! The runner and the tests share ONE stdout, and it is the only channel every
//! host offers the runner: a stock runtime gives a WASI p1 module fds 0-2, the
//! preopened directories (which the program writes too) and an exit status (a
//! trap has no say in it). The runner's lines used to be recognised by their
//! spelling, `test: <name> ... `, which a test can print as well: the harness
//! then named a test that never started, and on a stock runtime passed a file
//! whose tests never ran (#5290; #3489 and #4255 are the same family).
//!
//! So the runner signs its lines. [`ProgressMark`] is drawn at random for each
//! module, kept as text in the runner `main`'s own literals, and
//! [`ProgressMark::read`] takes as a record only what carries it, and takes
//! the records out of the text a user sees. An Almide program cannot read its
//! module's memory, and the harness gives it no file that holds the module, so
//! a test can print any line and still not a record.

use std::hash::{BuildHasher, Hasher};

/// The record that a test starts; its header line follows.
const STARTED: &str = "+";
/// The record that the runner reached its end: every selected test finished.
const ENDED: &str = ".";

/// The text that makes a line of the run's stdout the RUNNER's. One per module.
pub struct ProgressMark(String);

impl ProgressMark {
    /// A fresh mark: 128 bits from std's per-process random hash keys, which
    /// nothing the program can observe depends on.
    pub fn fresh() -> ProgressMark {
        let word = |n: u64| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(n);
            h.finish()
        };
        ProgressMark(format!("{:016x}{:016x}", word(0), word(1)))
    }

    /// What the runner prints to open the test `name`.
    pub(crate) fn header(mark: Option<&ProgressMark>, name: &str) -> String {
        let header = format!("test: {name} ... ");
        match mark {
            Some(ProgressMark(m)) => format!("{m}{STARTED}\n{header}"),
            None => header,
        }
    }

    /// What the runner prints when a test returned: its `ok`, and after the
    /// `last` one the record of the end. The two are one print, so a marked
    /// runner makes exactly the calls an unmarked one makes.
    pub(crate) fn passed(mark: Option<&ProgressMark>, last: bool) -> String {
        match mark {
            Some(ProgressMark(m)) if last => format!("ok\n{m}{ENDED}"),
            _ => "ok".to_string(),
        }
    }

    /// The report in a run's captured stdout.
    pub fn read(&self, stdout: &str) -> TestProgress {
        let mut pieces = stdout.split(self.0.as_str());
        let mut progress = TestProgress {
            stdout: pieces.next().unwrap_or_default().to_string(),
            tests: Vec::new(),
            ended: false,
        };
        for piece in pieces {
            let (record, text) = piece.split_once('\n').unwrap_or((piece, ""));
            // The next record means the test before it returned.
            if let Some(test) = progress.tests.last_mut() {
                test.finish();
            }
            progress.stdout.push_str(text);
            if record == ENDED {
                progress.ended = true;
                continue;
            }
            let (name, printed) = text.strip_prefix("test: ").and_then(|t| t.split_once(" ... \n")).unwrap_or((text, ""));
            progress.tests.push(StartedTest { name: name.to_string(), stdout: printed.to_string(), finished: false });
        }
        progress
    }
}

/// What a run's stdout says about its tests.
pub struct TestProgress {
    /// The stdout without the records: the runner's header and `ok` lines and
    /// everything the tests printed, as printed.
    pub stdout: String,
    /// The tests that started, in order.
    pub tests: Vec<StartedTest>,
    /// The runner reached its end. A run of no test has no record at all.
    pub ended: bool,
}

/// One test that started.
pub struct StartedTest {
    /// The `test "…"` name as written in the source.
    pub name: String,
    /// What it printed.
    pub stdout: String,
    /// It returned. At most the last one of a run did not.
    pub finished: bool,
}

impl StartedTest {
    /// The runner's `ok` line after the test's own output is the runner's.
    fn finish(&mut self) {
        self.finished = true;
        if let Some(printed) = self.stdout.strip_suffix("ok\n") {
            self.stdout.truncate(printed.len());
        }
    }
}

impl TestProgress {
    /// How many tests returned.
    pub fn finished(&self) -> usize {
        self.tests.iter().filter(|t| t.finished).count()
    }

    /// The test the run stopped in, when it stopped in one.
    pub fn stopped_in(&self) -> Option<&StartedTest> {
        self.tests.last().filter(|t| !t.finished)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A runner's stdout over `tests` (name, what it prints, whether it
    /// returns), built from the lines the runner is synthesized with.
    fn run(mark: &ProgressMark, tests: &[(&str, &str, bool)]) -> String {
        let mut out = String::new();
        for (k, (name, printed, returns)) in tests.iter().enumerate() {
            out.push_str(&format!("{}\n{printed}", ProgressMark::header(Some(mark), name)));
            if !returns {
                break;
            }
            out.push_str(&format!("{}\n", ProgressMark::passed(Some(mark), k + 1 == tests.len())));
        }
        out
    }

    #[test]
    fn a_complete_run_reads_back_as_its_tests_and_the_text_without_records() {
        let mark = ProgressMark::fresh();
        let p = mark.read(&run(&mark, &[("one", "P1\n", true), ("two", "no newline", true)]));
        assert!(p.ended);
        assert_eq!(p.finished(), 2);
        assert!(p.stopped_in().is_none());
        assert_eq!(p.stdout, "test: one ... \nP1\nok\ntest: two ... \nno newlineok\n");
        assert_eq!(p.tests[1].stdout, "no newline");
    }

    #[test]
    fn the_runners_spelling_and_another_mark_are_the_tests_own_text() {
        let (mark, other) = (ProgressMark::fresh(), ProgressMark::fresh());
        let lies = format!("test: two ... \nok\n{}", run(&other, &[("two", "", true), ("three", "", true)]));
        let p = mark.read(&run(&mark, &[("one", &lies, false), ("two", "", true)]));
        assert!(!p.ended);
        assert_eq!(p.finished(), 0);
        assert_eq!(p.tests.len(), 1);
        assert_eq!(p.stopped_in().map(|t| (t.name.as_str(), t.stdout.as_str())), Some(("one", lies.as_str())));
    }

    /// A partial line before a record stays whole, and an unfinished test's
    /// own trailing `ok` is not the runner's.
    #[test]
    fn text_around_a_record_is_kept() {
        let mark = ProgressMark::fresh();
        let p = mark.read(&run(&mark, &[("one", "a", true), ("two", "ok\n", false)]));
        assert_eq!(p.stdout, "test: one ... \naok\ntest: two ... \nok\n");
        assert_eq!(p.stopped_in().map(|t| t.stdout.as_str()), Some("ok\n"));
    }
}
