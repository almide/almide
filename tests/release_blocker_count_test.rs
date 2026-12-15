use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn run(args: &[&str], listing: &str) -> Output {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/count-release-blockers.sh");
    let mut child = Command::new("bash")
        .arg(&script)
        .arg("--from-stdin")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn bash");
    if let Err(e) = child.stdin.take().unwrap().write_all(listing.as_bytes()) {
        assert_eq!(
            e.kind(),
            std::io::ErrorKind::BrokenPipe,
            "writing the listing to the script: {e}"
        );
    }
    child.wait_with_output().expect("wait for the script")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn total_line(out: &Output) -> String {
    stdout(out)
        .lines()
        .find(|l| l.starts_with("release-blockers: "))
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("no `release-blockers:` line in:\n{}", stdout(out)))
}

const OVERLAP: &str = "I-unsound\t2395\tvalue.keys walks memory\n\
                       I-unsound\t2397\tfold returns freed memory\n\
                       I-unsound\t2398\tcaptured String reads a wrong byte\n\
                       I-divergence\t2395\tvalue.keys walks memory\n\
                       I-divergence\t2396\tone-label blocker\n\
                       I-divergence\t2397\tfold returns freed memory\n\
                       I-divergence\t2398\tcaptured String reads a wrong byte\n";

#[test]
fn an_issue_under_two_blocker_labels_is_counted_once() {
    let out = run(&[], OVERLAP);
    assert!(
        out.status.success(),
        "report mode must exit 0:\n{}",
        stdout(&out)
    );
    assert_eq!(
        total_line(&out),
        "release-blockers: 4",
        "the total is the size of the issue SET, not the sum of the label rows (7):\n{}",
        stdout(&out)
    );
    let text = stdout(&out);
    assert!(text.contains("I-unsound (3):"), "{text}");
    assert!(text.contains("I-divergence (4):"), "{text}");
    assert!(
        text.contains("label-memberships: 7 across 4 issues (3 carry more than one blocker label)"),
        "{text}"
    );
    assert!(!text.contains("I-miscompile"), "{text}");
    assert!(!text.contains("regression"), "{text}");
}

#[test]
fn a_forged_summing_total_would_have_read_seven() {
    let memberships = OVERLAP.lines().count();
    let mut distinct: Vec<&str> = OVERLAP
        .lines()
        .map(|l| l.split('\t').nth(1).unwrap())
        .collect();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(memberships, 7);
    assert_eq!(distinct.len(), 4);
    assert_ne!(memberships, distinct.len());
}

#[test]
fn gate_exit_code_follows_the_distinct_count() {
    let out = run(
        &["--gate"],
        "I-unsound\t10\tone issue\nI-divergence\t10\tone issue\n",
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "an open blocker must fail --gate:\n{}",
        stdout(&out)
    );
    assert_eq!(total_line(&out), "release-blockers: 1");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("must not ship over an open blocker"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = run(&["--gate"], "");
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert_eq!(total_line(&out), "release-blockers: 0");

    let out = run(&[], OVERLAP);
    assert_eq!(out.status.code(), Some(0));
}

fn run_with_failing_gh(args: &[&str]) -> Output {
    let shim = tempfile::tempdir().expect("tempdir");
    let gh = shim.path().join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\necho 'gh: HTTP 401 bad credentials' >&2\nexit 1\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!(
        "{}:{}",
        shim.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/count-release-blockers.sh");
    Command::new("bash")
        .arg(&script)
        .args(args)
        .env("PATH", path)
        .stdin(Stdio::null())
        .output()
        .expect("run the script")
}

#[test]
fn a_gh_failure_is_no_verdict_not_zero() {
    for args in [&[][..], &["--gate"][..]] {
        let out = run_with_failing_gh(args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: stdout={}\nstderr={err}",
            stdout(&out)
        );
        assert!(
            err.contains(
                "::error::count-release-blockers: gh listing failed (exit 1) — no verdict"
            ),
            "{args:?}: {err}"
        );
        assert!(
            !stdout(&out).contains("release-blockers:"),
            "{args:?}: a failed listing printed a count:\n{}",
            stdout(&out)
        );
    }
}

#[test]
fn an_unknown_argument_is_refused_not_ignored() {
    let out = run(&["--gates"], OVERLAP);
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
