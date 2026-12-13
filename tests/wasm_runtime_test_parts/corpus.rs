#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Legs {
    native: bool,
    wasm_opt: bool,
    interp: bool,
}

struct FixtureLegs {
    name: String,
    /// `// @xt-allow: <reason>` — a KNOWN, tracked native/wasm divergence.
    allow: Option<String>,
    native: Option<(i32, String, String)>,
    wasm: (i32, String, String),
    wasm_opt: Option<(i32, String, String)>,
    interp: Option<InterpLeg>,
}

impl FixtureLegs {
    fn native(&self) -> &(i32, String, String) {
        self.native
            .as_ref()
            .unwrap_or_else(|| self.undeclared("native"))
    }

    fn wasm_opt(&self) -> Option<&(i32, String, String)> {
        if !NEEDED_LEGS.wasm_opt {
            self.undeclared("wasm-opt");
        }
        self.wasm_opt.as_ref()
    }

    fn interp(&self) -> &InterpLeg {
        self.interp
            .as_ref()
            .unwrap_or_else(|| self.undeclared("interp"))
    }

    fn undeclared(&self, leg: &str) -> ! {
        panic!(
            "{}: the {leg} leg was not built — this binary's NEEDED_LEGS = {:?} does not declare it",
            self.name, NEEDED_LEGS
        )
    }
}

fn corpus() -> Option<&'static Vec<FixtureLegs>> {
    static CORPUS: std::sync::OnceLock<Option<Vec<FixtureLegs>>> = std::sync::OnceLock::new();
    CORPUS.get_or_init(build_corpus).as_ref()
}

fn build_corpus() -> Option<Vec<FixtureLegs>> {
    let bin = almide_bin();
    if Command::new(&bin).arg("--version").output().is_err() {
        return None;
    }
    if Command::new("wasmtime").arg("--version").output().is_err() {
        return None;
    }
    let have_wasm_opt =
        NEEDED_LEGS.wasm_opt && Command::new("wasm-opt").arg("--version").output().is_ok();

    let spec_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/wasm_cross");
    if !spec_dir.exists() {
        return None;
    }
    let mut entries: Vec<_> = std::fs::read_dir(&spec_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "almd").unwrap_or(false))
        .collect();
    entries.sort_by_key(|e| e.path());
    entries = almide_corpus::select(entries, env!("CARGO_CRATE_NAME"), |e| {
        format!("spec/wasm_cross/{}", e.file_name().to_string_lossy())
    });
    if let Some(shard) = almide_corpus::corpus_shard() {
        let gate = env!("CARGO_CRATE_NAME");
        shard.require_slice(gate);
        entries = shard.apply(entries, gate, |e| e.path().file_stem().unwrap().to_str().unwrap().to_string());
        let walked: Vec<String> = entries
            .iter()
            .map(|e| e.path().file_stem().unwrap().to_str().unwrap().to_string())
            .collect();
        almide_corpus::write_partial(shard, gate, "fixtures", &walked);
    }
    if let Ok(filter) = std::env::var("ALMIDE_CORPUS_FILTER") {
        entries.retain(|e| {
            e.path()
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.contains(filter.as_str()))
        });
    }
    if entries.is_empty() {
        return None;
    }

    let sources: Vec<String> = entries
        .iter()
        .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
        .collect();

    let stems: Vec<String> = entries.iter().map(|e| e.path().file_stem().unwrap().to_str().unwrap().to_string()).collect();
    let (built, interps) = std::thread::scope(|scope| {
        let sweep = NEEDED_LEGS
            .interp
            .then(|| scope.spawn(|| interp_sweep_parallel(&sources, &stems)));
        let built = build_backend_legs(&entries, &sources, have_wasm_opt);
        let interps: Vec<Option<InterpLeg>> = match sweep {
            Some(handle) => handle
                .join()
                .expect("interp sweep panicked")
                .into_iter()
                .map(|(leg, _fallbacks)| Some(leg))
                .collect(),
            None => entries.iter().map(|_| None).collect(),
        };
        (built, interps)
    });
    let n_interp = interps.iter().filter(|i| i.is_some()).count();
    let (n_native, n_wasm, n_wasm_opt) = (
        built.iter().filter(|b| b.2.is_some()).count(),
        built.len(),
        built.iter().filter(|b| b.4.is_some()).count(),
    );
    let legs: Vec<FixtureLegs> = built
        .into_iter()
        .zip(interps)
        .map(|((name, allow, native, wasm, wasm_opt), interp)| FixtureLegs {
            name,
            allow,
            native,
            wasm,
            wasm_opt,
            interp,
        })
        .collect();
    eprintln!(
        "corpus: {} fixture(s) — built {n_native} native / {n_wasm} wasm / {n_wasm_opt} wasm-opt / {n_interp} interp leg(s) \
         (NEEDED_LEGS: native={} wasm_opt={} interp={})",
        legs.len(),
        NEEDED_LEGS.native,
        NEEDED_LEGS.wasm_opt,
        NEEDED_LEGS.interp
    );
    Some(legs)
}

#[test]
fn corpus_legs_declared_match_reads() {
    for (leg, declared, marker) in [
        ("native", NEEDED_LEGS.native, ".native"),
        ("wasm-opt", NEEDED_LEGS.wasm_opt, ".wasm_opt"),
        ("interp", NEEDED_LEGS.interp, ".interp"),
    ] {
        let read = GATE_SOURCE.contains(marker);
        assert_eq!(
            declared, read,
            "{leg} leg: NEEDED_LEGS declares it = {declared}, the gate body reads it = {read} \
             (marker {marker:?} in GATE_SOURCE)"
        );
    }
}

type BackendLegs = (String, Option<String>, Option<(i32, String, String)>, (i32, String, String), Option<(i32, String, String)>);

fn build_backend_legs(entries: &[std::fs::DirEntry], sources: &[String], have_wasm_opt: bool) -> Vec<BackendLegs> {
    let mut legs = Vec::with_capacity(entries.len());
    let mut walls: Vec<(String, std::time::Duration)> = Vec::with_capacity(entries.len());
    for (entry, source) in entries.iter().zip(sources) {
        let path = entry.path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_string();
        let t0 = std::time::Instant::now();
        let allow = source
            .lines()
            .find_map(|l| l.trim().strip_prefix("// @xt-allow:").map(|r| r.trim().to_string()));

        let native = NEEDED_LEGS.native.then(|| run_native_capture(source));
        let wasm = match std::panic::catch_unwind(|| run_wasm_capture(source)) {
            Ok(Some(w)) => w,
            Ok(None) => (i32::MIN, "<wasmtime-spawn-failed>".to_string(), "<wasmtime-spawn-failed>".to_string()),
            Err(_) => (i32::MIN, "<panicked>".to_string(), "<panicked>".to_string()),
        };
        let wasm_opt = if have_wasm_opt {
            match std::panic::catch_unwind(|| run_wasm_opt_capture(source)) {
                Ok(Some(o)) => Some(o),
                Ok(None) => Some((i32::MIN, "<wasmtime-spawn-failed>".to_string(), "<wasmtime-spawn-failed>".to_string())),
                Err(_) => Some((i32::MIN, "<panicked>".to_string(), "<panicked>".to_string())),
            }
        } else {
            None
        };
        walls.push((name.clone(), t0.elapsed()));
        legs.push((name, allow, native, wasm, wasm_opt));
    }
    almide_corpus::record_weights("build", env!("CARGO_CRATE_NAME"), &walls);
    legs
}

fn run_wasm_opt_capture(source: &str) -> Option<(i32, String, String)> {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("test.almd");
    let wasm_path = dir.path().join("opt.wasm");
    std::fs::write(&src_path, source).unwrap();
    let build = Command::new(almide_bin())
        .args([
            "build",
            src_path.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            wasm_path.to_str().unwrap(),
            "--wasm-opt",
        ])
        .output()
        .expect("failed to build wasm");
    assert!(
        build.status.success(),
        "wasm build failed (--wasm-opt):\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    match Command::new("wasmtime")
        .arg("--dir=/")
        .arg("-S")
        .arg("inherit-env=y")
        .arg(wasm_path.to_str().unwrap())
        .output()
    {
        Ok(o) => Some((
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).trim().to_string(),
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )),
        Err(_) => None,
    }
}
