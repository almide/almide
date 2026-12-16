use std::path::{Path, PathBuf};

use crate::diagnostic::Diagnostic;
use crate::package_tree::{self, Links, TreeSum};
use crate::review_trust::{Policy, Signed};

/// The floor a signer vouches for when it signs an evidence record: it re-ran
/// the record's counts and they matched.
pub const MEASURED: &str = "measured";

/// The directory of the root project that holds evidence records, one per
/// package version, named by the version's content hash.
pub const STORE: &str = "evidence";

/// The one counter a record's costs are in: the structural wasm leg's
/// allocation counters, `ALMIDE_WASM_ALLOC_COUNT=1 almide run --target wasm`.
pub const COUNTER: &str = "wasm-alloc";

/// The script that measures, re-checks and attaches PMU provenance.
pub const SCRIPT: &str = "scripts/package-evidence.py";

const TOP_KEYS: &[&str] = &[
    "unit",
    "package",
    "version",
    "subject",
    "almide",
    "cost",
    "pmu",
    "signature",
];
const COST_KEYS: &[&str] = &[
    "entry",
    "counter",
    "allocs",
    "bytes",
    "limit_allocs",
    "limit_bytes",
];
const PMU_KEYS: &[&str] = &[
    "machine",
    "script",
    "script_sha256",
    "rerun",
    "output",
    "output_sha256",
];
const SIGNATURE_KEYS: &[&str] = &["key", "sig", "floors"];

/// One measured program of a package: its deterministic counts and the
/// limits they are held to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cost {
    pub entry: String,
    pub allocs: i64,
    pub bytes: i64,
    pub limit_allocs: i64,
    pub limit_bytes: i64,
}

impl Cost {
    /// The counts above their limits, as sentences; empty when the cost passes.
    pub fn over(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.allocs > self.limit_allocs {
            out.push(format!(
                "`{}` allocates {} times, over its limit of {}",
                self.entry, self.allocs, self.limit_allocs
            ));
        }
        if self.bytes > self.limit_bytes {
            out.push(format!(
                "`{}` allocates {} bytes, over its limit of {}",
                self.entry, self.bytes, self.limit_bytes
            ));
        }
        out
    }
}

/// A PMU run attached as provenance: never part of the verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pmu {
    pub machine: String,
    pub script: String,
    pub script_sha256: String,
    pub rerun: String,
    pub output: String,
    pub output_sha256: String,
}

/// An evidence record as it is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub package: String,
    pub version: String,
    pub subject: TreeSum,
    pub almide: String,
    pub costs: Vec<Cost>,
    pub pmu: Vec<Pmu>,
    pub signatures: Vec<(String, String, Vec<String>)>,
    pub table: toml::Table,
}

/// A package a build reaches, as its evidence is looked up.
#[derive(Debug, Clone)]
pub struct Reached {
    pub name: String,
    pub version: String,
    pub root: PathBuf,
}

/// The content hash of the package at `root`: the `h1:` tree hash of its
/// files, links not followed.
pub fn subject_of(root: &Path) -> Result<TreeSum, String> {
    let files = package_tree::package_files(root, Links::Skip).map_err(|e| e.to_string())?;
    let mut lines = Vec::with_capacity(files.len());
    for (rel, path) in files {
        let bytes = std::fs::read(&path).map_err(|e| format!("{rel} cannot be read: {e}"))?;
        lines.push((rel, package_tree::sha256(&bytes)));
    }
    Ok(TreeSum::of(lines.iter().map(|(p, h)| (p.as_str(), *h))))
}

/// Where the record of the package version `subject` is stored.
pub fn store_path(project_root: &Path, subject: &TreeSum) -> PathBuf {
    project_root
        .join(STORE)
        .join(format!("{}.toml", subject.hex()))
}

fn unknown(table: &toml::Table, keys: &[&str], at: &str) -> Result<(), String> {
    match table.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!(
            "{at} has the key `{k}`; it has {}",
            keys.join(", ")
        )),
        None => Ok(()),
    }
}

fn text(table: &toml::Table, key: &str, at: &str) -> Result<String, String> {
    match table.get(key).and_then(toml::Value::as_str) {
        Some(v) if !v.is_empty() => Ok(v.to_string()),
        _ => Err(format!("{at} has no `{key}` string")),
    }
}

fn count(table: &toml::Table, key: &str, at: &str) -> Result<i64, String> {
    match table.get(key).and_then(toml::Value::as_integer) {
        Some(v) if v >= 0 => Ok(v),
        _ => Err(format!("{at} has no `{key}` count (an integer, 0 or more)")),
    }
}

fn rows<'a>(table: &'a toml::Table, key: &str) -> Result<Vec<&'a toml::Table>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(v) => v
            .as_array()
            .ok_or_else(|| format!("`{key}` is a list of tables ([[{key}]])"))?
            .iter()
            .map(|r| {
                r.as_table()
                    .ok_or_else(|| format!("`{key}` is a list of tables ([[{key}]])"))
            })
            .collect(),
    }
}

/// Read a record strictly: an unknown key, a missing field or a wrong type
/// is refused, naming it.
pub fn read(source: &str) -> Result<Record, String> {
    let table: toml::Table = source
        .parse()
        .map_err(|e| format!("the record is not TOML: {e}"))?;
    unknown(&table, TOP_KEYS, "the record")?;
    if table.get("unit").and_then(toml::Value::as_str) != Some("evidence") {
        return Err("the record does not say `unit = \"evidence\"`".to_string());
    }
    let subject = TreeSum::parse(&text(&table, "subject", "the record")?)?;
    let mut costs = Vec::new();
    for (i, row) in rows(&table, "cost")?.into_iter().enumerate() {
        let at = format!("[[cost]] {}", i + 1);
        unknown(row, COST_KEYS, &at)?;
        let counter = text(row, "counter", &at)?;
        if counter != COUNTER {
            return Err(format!(
                "{at} is counted by `{counter}`; the counter is `{COUNTER}`"
            ));
        }
        costs.push(Cost {
            entry: text(row, "entry", &at)?,
            allocs: count(row, "allocs", &at)?,
            bytes: count(row, "bytes", &at)?,
            limit_allocs: count(row, "limit_allocs", &at)?,
            limit_bytes: count(row, "limit_bytes", &at)?,
        });
    }
    let mut pmu = Vec::new();
    for (i, row) in rows(&table, "pmu")?.into_iter().enumerate() {
        let at = format!("[[pmu]] {}", i + 1);
        unknown(row, PMU_KEYS, &at)?;
        let digest = |key: &str| -> Result<String, String> {
            let v = text(row, key, &at)?;
            let hex = v.strip_prefix("sha256:").unwrap_or("");
            if hex.len() != 64
                || !hex
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err(format!(
                    "{at}'s `{key}` is not `sha256:` and 64 lowercase hex digits"
                ));
            }
            Ok(v)
        };
        pmu.push(Pmu {
            machine: text(row, "machine", &at)?,
            script: text(row, "script", &at)?,
            script_sha256: digest("script_sha256")?,
            rerun: text(row, "rerun", &at)?,
            output: text(row, "output", &at)?,
            output_sha256: digest("output_sha256")?,
        });
    }
    let mut signatures = Vec::new();
    for (i, row) in rows(&table, "signature")?.into_iter().enumerate() {
        let at = format!("[[signature]] {}", i + 1);
        unknown(row, SIGNATURE_KEYS, &at)?;
        let floors: Vec<String> = row
            .get("floors")
            .and_then(toml::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|f| f.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        signatures.push((text(row, "key", &at)?, text(row, "sig", &at)?, floors));
    }
    Ok(Record {
        package: text(&table, "package", "the record")?,
        version: text(&table, "version", "the record")?,
        subject,
        almide: text(&table, "almide", "the record")?,
        costs,
        pmu,
        signatures,
        table,
    })
}

/// The signatures of `record` that verify, each for `measured`; `Err` is the
/// first one that does not.
pub fn signed(record: &Record) -> Result<Vec<Signed>, String> {
    let mut out = Vec::new();
    for (key_text, sig_text, floors) in &record.signatures {
        if floors.len() != 1 || floors[0] != MEASURED {
            return Err(format!(
                "the [[signature]] by {key_text} names floors {floors:?}; an evidence record is signed for [\"{MEASURED}\"]"
            ));
        }
        let key = crate::review_signature::public_key(key_text)?;
        let sig = crate::review_signature::signature(sig_text)?;
        let message = crate::review_signature::message(&record.table, floors)?;
        if !crate::review_signature::verifies(&key, &message, &sig)? {
            return Err(format!(
                "the [[signature]] by {key_text} does not verify: the record changed after it was signed, or the signature is not that key's"
            ));
        }
        out.push(Signed {
            key: key_text.clone(),
            floors: floors.clone(),
        });
    }
    Ok(out)
}

/// Why `--profile critical` does not accept the evidence for `reached`, and
/// what to run; `None` when a record stored under its content hash matches
/// it, was measured by this almide, passes on its counts, and is signed for
/// `measured` by a key `policy` trusts for it.
pub fn judge(reached: &Reached, project_root: &Path, policy: &Policy) -> Option<Diagnostic> {
    let label = format!("package `{}` {}", reached.name, reached.version);
    let subject = match subject_of(&reached.root) {
        Ok(s) => s,
        Err(why) => {
            return Some(refused(
                &label,
                &reached.root,
                format!("its content hash cannot be taken: {why}"),
                None,
            ));
        }
    };
    let path = store_path(project_root, &subject);
    let measure = measure_steps(reached, &path);
    let source = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(_) => {
            return Some(refused(
                &label,
                &path,
                format!("no evidence record is stored under its content hash {subject}"),
                Some(measure),
            ));
        }
    };
    let record = match read(&source) {
        Ok(r) => r,
        Err(why) => {
            return Some(refused(
                &label,
                &path,
                format!("its evidence record does not read: {why}"),
                None,
            ));
        }
    };
    if record.subject != subject {
        return Some(refused(
            &label,
            &path,
            format!(
                "its evidence record is for {}, and the package hashes to {subject}",
                record.subject
            ),
            Some(measure),
        ));
    }
    let running = env!("CARGO_PKG_VERSION");
    if record.almide != running {
        return Some(refused(
            &label,
            &path,
            format!(
                "its evidence record was measured by almide {}, and the counts are this almide's ({running}) to decide",
                record.almide
            ),
            Some(measure),
        ));
    }
    if record.costs.is_empty() {
        return Some(refused(
            &label,
            &path,
            "its evidence record measures no program ([[cost]])".to_string(),
            Some(measure),
        ));
    }
    let over: Vec<String> = record.costs.iter().flat_map(Cost::over).collect();
    if !over.is_empty() {
        return Some(refused(
            &label,
            &path,
            format!(
                "its cost fails on the deterministic counts: {}",
                over.join("; ")
            ),
            None,
        ));
    }
    let signed = match signed(&record) {
        Ok(s) => s,
        Err(why) => return Some(refused(&label, &path, why, None)),
    };
    let trusted = policy.trusted_for(MEASURED);
    if signed.iter().any(|s| trusted.contains(&s.key.as_str())) {
        return None;
    }
    let why = if signed.is_empty() {
        "its evidence record carries no [[signature]]".to_string()
    } else {
        let keys: Vec<&str> = signed.iter().map(|s| s.key.as_str()).collect();
        format!(
            "no key your policy trusts for `{MEASURED}` signed its evidence record; it is signed by {}",
            keys.join(", ")
        )
    };
    let mut fix = format!(
        "# re-check the counts yourself, then sign the record with your own key:\npython3 {SCRIPT} recheck {} --package {}\npython3 scripts/sign-review-record.py {} --key KEY.pem\n# and name the key in almide.toml:\n[[trust.signer]]\nkey = \"ed25519:<the public key>\"\nfloors = [\"{MEASURED}\"]\n",
        path.display(),
        reached.root.display(),
        path.display()
    );
    for s in &signed {
        fix.push_str(&format!("# or, only for a key you trust to measure:\n[[trust.signer]]\nkey = {:?}\nfloors = [\"{MEASURED}\"]\n", s.key));
    }
    Some(refused(&label, &path, why, Some(fix)))
}

fn measure_steps(reached: &Reached, path: &Path) -> String {
    format!(
        "# measure it (the script is in almide's repository at the tag of this almide), name a program of the package\n# and the limits you hold it to, then re-check and sign:\npython3 {SCRIPT} measure {} --out {} --entry <program.almd> --limit-allocs <N> --limit-bytes <N>\npython3 {SCRIPT} recheck {} --package {}\npython3 scripts/sign-review-record.py {} --key KEY.pem\n",
        reached.root.display(),
        path.display(),
        path.display(),
        reached.root.display(),
        path.display()
    )
}

fn refused(label: &str, at: &Path, why: String, fix: Option<String>) -> Diagnostic {
    let d = Diagnostic::error(
        format!("{label} has no evidence `--profile critical` accepts: {why}"),
        "your [trust] says `evidence = \"require\"`: every package the build fetches needs an evidence record stored under its \
         content hash (evidence/<hash>.toml), measured by this almide, whose deterministic counts are within their limits, \
         signed for `measured` by a key your policy trusts (ADR-0046 D4, D5). PMU rows in it are provenance and decide nothing",
        at.display().to_string(),
    )
    .with_code("E100");
    match fix {
        Some(fix) => d.with_try(fix),
        None => d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUBJECT: &str = "h1:tBEq/SgPPobc4H+bdeB1tLq0KcI5FikjcsspaPXzsMs=";

    fn record(extra: &str) -> String {
        format!(
            "unit = \"evidence\"\npackage = \"csv\"\nversion = \"0.1.0\"\nsubject = \"{SUBJECT}\"\nalmide = \"0.72.0\"\n\n[[cost]]\nentry = \"bench/parse.almd\"\ncounter = \"wasm-alloc\"\nallocs = 12\nbytes = 480\nlimit_allocs = 20\nlimit_bytes = 1024\n{extra}"
        )
    }

    #[test]
    fn a_record_reads_and_its_cost_passes_within_its_limits() {
        let r = read(&record("")).expect("the record reads");
        assert_eq!(r.subject.to_string(), SUBJECT);
        assert_eq!(r.costs.len(), 1);
        assert!(r.costs[0].over().is_empty());
        assert!(signed(&r).expect("no signature is no error").is_empty());
    }

    #[test]
    fn a_count_over_its_limit_fails_and_names_the_program() {
        let r = read(&record("").replace("allocs = 12", "allocs = 21")).expect("the record reads");
        let over = r.costs[0].over();
        assert_eq!(over.len(), 1, "{over:?}");
        assert!(
            over[0].contains("bench/parse.almd") && over[0].contains("21"),
            "{over:?}"
        );
    }

    #[test]
    fn a_record_is_read_strictly() {
        assert!(read(&record("").replace("unit = \"evidence\"", "unit = \"native\"")).is_err());
        assert!(
            read(&record("").replace("counter = \"wasm-alloc\"", "counter = \"wall-clock\""))
                .is_err()
        );
        assert!(read(&record("").replace("allocs = 12", "allocs = -1")).is_err());
        assert!(read(&record("trusted = true\n")).is_err());
        assert!(read(&record("").replace(SUBJECT, "h1:short")).is_err());
        let pmu = "\n[[pmu]]\nmachine = \"x86_64 c4\"\nscript = \"scripts/package-evidence.py\"\nscript_sha256 = \"sha256:00\"\nrerun = \"python3 scripts/package-evidence.py pmu\"\noutput = \"evidence/pmu.txt\"\noutput_sha256 = \"sha256:00\"\n";
        let err = read(&record(pmu)).unwrap_err();
        assert!(err.contains("script_sha256"), "{err}");
        let good = pmu.replace("sha256:00", &format!("sha256:{}", "a".repeat(64)));
        assert_eq!(read(&record(&good)).expect("a PMU row reads").pmu.len(), 1);
    }

    #[test]
    fn a_signature_for_another_floor_is_refused() {
        let row = "\n[[signature]]\nkey = \"ed25519:TqURdkTzmbrFlnVMaLIYKkB9nXyKwRXihs8gYM4rmvI=\"\nsig = \"ed25519:AA==\"\nfloors = [\"no_malice\"]\n";
        let r = read(&record(row)).expect("the record reads");
        assert!(signed(&r).unwrap_err().contains("measured"));
    }

    #[cfg(unix)]
    #[test]
    fn the_subject_is_the_tree_hash_the_script_computes_and_skips_links() {
        let dir = tempfile::tempdir().expect("a scratch dir");
        std::fs::create_dir_all(dir.path().join("a")).expect("a dir");
        std::fs::write(dir.path().join("b"), "x").expect("a file");
        std::fs::write(dir.path().join("a/c"), "xx").expect("a file");
        std::os::unix::fs::symlink(dir.path().join("b"), dir.path().join("link")).expect("a link");
        let subject = subject_of(dir.path()).expect("a subject");
        assert_eq!(
            subject.to_string(),
            "h1:bg5lhNR5s6sTkHoIvrf/yiWBqXkufslMcTC6knQAqZ4="
        );
    }

    #[test]
    fn the_store_path_is_named_by_the_content_hash() {
        let subject = TreeSum::parse(SUBJECT).expect("a tree sum");
        let p = store_path(Path::new("/p"), &subject);
        assert_eq!(
            p,
            Path::new("/p")
                .join(STORE)
                .join(format!("{}.toml", subject.hex()))
        );
    }
}
