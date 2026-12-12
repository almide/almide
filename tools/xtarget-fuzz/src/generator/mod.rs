//! The generative engine: type-directed synthesis + corpus mutation +
//! the self-checking identity family.
//!
//! Public entry point is [`Engine::generate`], which deterministically
//! produces one Almide program from `(seed, index)`. The split between the
//! families is a named weight table so the campaign can be re-tuned
//! without touching call sites.
//!
//! The three families differ in what ORACLE judges them:
//!
//! | family     | oracle |
//! |------------|--------|
//! | synthesis  | differential (native ⇄ wasm), plus the interp when it votes |
//! | mutation   | same |
//! | identity   | **by construction** — the program's expected stdout is a literal in its own source (#1332) |
//!
//! Only the third can catch a bug that both backends share, because only
//! it needs no second execution to know the right answer.

pub mod aborts_gen;
mod catalogue;
pub mod composition;
pub mod declared_gen;
mod declared_process;
mod declared_http;
pub mod declared_wasmhost;
mod declared_linux;
mod declared_fs;
mod denylist;
pub mod identity;
pub mod inspect_gen;
mod mutate;
mod net_unix_args;
mod nominal;
mod pools;
mod program;
pub mod serve_gen;
/// The shape vocabulary of the multi-module matrix gate (#3309), shared
/// verbatim with `tests/shape_matrix_test.rs` so the random hunt and the
/// deterministic gate never drift apart.
#[path = "../../../../tests/shape_matrix/gen.rs"]
pub mod shape;
mod sig_type;
mod term;
mod types;
pub mod verdicts;

/// The largest k an inspection probe of `name` may run ([`inspect_gen::effect_recipes::max_k`]).
pub fn inspect_max_k(name: &str, effect: bool) -> Option<u64> {
    inspect_gen::effect_recipes::max_k(name, effect)
}

pub use catalogue::{
    build as build_catalogue, ends_without_unwinding, needs_embedded, Signature,
    SANDBOXED_EFFECT_MODULES,
};

use crate::rng::SplitMix64;

/// Relative weight of type-directed synthesis.
const SYNTHESIS_WEIGHT: u32 = 7;
/// Relative weight of corpus mutation.
const MUTATION_WEIGHT: u32 = 3;
/// Relative weight of the self-checking identity family (#1332), against
/// the OTHER two combined — i.e. `3 / (10 + 3)` ≈ 23% of a mixed campaign.
const IDENTITY_WEIGHT: u32 = 3;
/// Weight of the composition family among the NON-identity draws: with
/// synthesis + mutation at 10, roughly one program in four of that share.
const COMPOSITION_WEIGHT: u32 = 3;
/// Weight of the shape family (#3309) among the draws neither identity nor
/// composition claimed: with synthesis + mutation at 10, one in six.
const SHAPE_WEIGHT: u32 = 2;

/// Salt for the shape family's own sub-stream — the composition family's
/// discipline: its roll touches no other family's stream, so every archived
/// identity / composition seed keeps replaying, and only some former
/// synthesis / mutation indices now belong to this family.
const SHAPE_STREAM_SALT: u64 = 0x3309_0AC1_E5EE_D503;

/// Salt for the composition family's own RNG sub-stream, split off exactly
/// like the identity family's: the family roll must not touch the main
/// stream (archived synthesis/mutation seeds keep replaying), and it must
/// not touch the identity stream either (archived identity seeds keep
/// replaying). The only indices that change meaning are the ones this
/// family now claims.
const COMPOSITION_STREAM_SALT: u64 = 0xC0DE_0AC1_E5EE_D502;

/// Salt for the identity family's own RNG sub-stream.
///
/// The family decision is drawn from `for_program(seed ^ SALT, index)`,
/// NOT from the program's main stream, for one reason: every draw added
/// to the main stream re-keys it, so `(seed, index)` would stop
/// regenerating the program a previously recorded finding was minimized
/// from. Splitting the decision off keeps the pre-#1332 synthesis and
/// mutation streams byte-identical, so archived seeds still replay.
const IDENTITY_STREAM_SALT: u64 = 0x1332_0AC1_E5EE_D501;

/// Which families a campaign draws from. Recorded in every finding's
/// `meta.txt`, because `(seed, index)` only reproduces a program under
/// the SAME family setting: `All` spends one draw on the family roll
/// before generating, `Identity` spends none, so the two disagree from
/// the first byte at the same index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Every family, at the weights above (the nightly default).
    All,
    /// The self-checking identity family only — a campaign run entirely
    /// under the by-construction oracle.
    Identity,
    /// Type-directed synthesis only.
    Synthesis,
    /// The self-checking composition family only: operator interleavings
    /// (`??` `!` `?` `|>` match, tuple extract) over Int / String / tuple /
    /// record payloads in tail / let / call-argument positions, judged
    /// by construction like the identity family.
    Composition,
    /// The self-checking multi-module shape family (#3309): projects of
    /// sibling modules and path-dependency packages whose top-level lets,
    /// module vars and mutation sites carry adversarial names.
    Shape,
}

impl Family {
    pub fn parse(s: &str) -> Option<Family> {
        match s {
            "all" => Some(Family::All),
            "identity" => Some(Family::Identity),
            "synthesis" => Some(Family::Synthesis),
            "composition" => Some(Family::Composition),
            "shape" => Some(Family::Shape),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Family::All => "all",
            Family::Identity => "identity",
            Family::Synthesis => "synthesis",
            Family::Composition => "composition",
            Family::Shape => "shape",
        }
    }
}

/// A generated program plus the metadata needed to reproduce and triage
/// it.
pub struct Generated {
    /// The Almide source text.
    pub source: String,
    /// How it was produced (for the findings report).
    pub origin: Origin,
    /// The stdout this program MUST produce, known by construction.
    /// `Some` only for the identity family; every other family is judged
    /// differentially and leaves this `None`.
    pub expected_stdout: Option<String>,
    /// The structured plan behind a self-checking program, so a finding can
    /// be shrunk WITHIN its family (text-level shrinking would break the
    /// by-construction invariant and invalidate the oracle).
    pub plan: Option<FamilyPlan>,
    /// A multi-file program (the shape family): every file of the project
    /// and the entry the ladder is pointed at. `source` then holds a
    /// readable bundle of all the files, for the findings record.
    pub project: Option<Project>,
}

/// A generated project: `(path relative to its root, text)` per file, and
/// the entry file.
#[derive(Debug, Clone)]
pub struct Project {
    pub files: Vec<(String, String)>,
    pub entry: String,
}

pub fn harness_manifest(table: &str) -> String {
    format!(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[{table}]\nallow = []\nfs = {{ read = [\"*\"], write = [\"*\"] }}\nnet = [\"*\"]\nenv = [\"*\"]\nproc = [\"*\"]\n"
    )
}

impl Project {
    /// The entry file's text (what the fmt and interp rungs see).
    pub fn entry_source(&self) -> &str {
        self.files
            .iter()
            .find(|(p, _)| *p == self.entry)
            .map(|(_, t)| t.as_str())
            .unwrap_or("")
    }

    /// Write every file under `root` (emptied first).
    pub fn write_to(&self, root: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
        let _ = std::fs::remove_dir_all(root);
        for (rel, text) in &self.files {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap_or(root))?;
            std::fs::write(&p, text)?;
        }
        Ok(root.join(&self.entry))
    }

    pub fn write_granted(
        &self,
        root: &std::path::Path,
        almide: &std::path::Path,
    ) -> Result<std::path::PathBuf, String> {
        let entry = self
            .write_to(root)
            .map_err(|e| format!("scratch write failed: {e}"))?;
        for (rel, _) in self.files.iter().filter(|(rel, _)| rel.ends_with("almide.toml")) {
            let manifest = root.join(rel);
            let out = std::process::Command::new(almide)
                .arg("grant")
                .current_dir(manifest.parent().unwrap_or(root))
                .env("NO_COLOR", "1")
                .output()
                .map_err(|e| format!("could not run almide grant: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "almide grant left {rel} unwritten: {}",
                    String::from_utf8_lossy(&out.stderr).trim().replace('\n', " | ")
                ));
            }
        }
        Ok(entry)
    }

    /// Every file, each under a `// ==== <path> ====` header.
    pub fn bundle(&self) -> String {
        self.files
            .iter()
            .map(|(p, t)| format!("// ==== {p} ====\n{t}\n"))
            .collect()
    }
}

/// The plan of a self-checking program, per family. The minimizer shrinks
/// through the family's own `shrink`/`render`, never through the text.
#[derive(Debug, Clone)]
pub enum FamilyPlan {
    Identity(identity::Plan),
    Composition(composition::Plan),
}

impl Generated {
    fn plain(source: String, origin: Origin) -> Self {
        Generated {
            source,
            origin,
            expected_stdout: None,
            plan: None,
            project: None,
        }
    }
}

/// Provenance of a generated program.
#[derive(Debug, Clone)]
pub enum Origin {
    /// Built from scratch by the type-directed term generator.
    Synthesis,
    /// Produced by mutating a corpus file (path recorded for triage).
    Mutation { corpus_file: String },
    /// Built backwards from a known answer by the identity family.
    Identity { blocks: usize },
    /// Operator round trips over a known literal by the composition family.
    Composition { probes: usize },
    /// A multi-module project of the shape family (#3309).
    Shape { files: usize },
}

/// The weight multiplier `--focus` applies to its function.
pub const FOCUS_BOOST: u32 = 100;

/// Everything the generator needs that is constant across the campaign.
pub struct Engine {
    catalogue: Vec<Signature>,
    corpus: Vec<mutate::CorpusEntry>,
    family: Family,
    /// `--focus`: the catalogue index every synthesized program calls first.
    focus: Option<usize>,
}

impl Engine {
    /// Build the engine once: parse the stdlib catalogue and load the
    /// mutation corpus from `spec/`.
    pub fn new(corpus_root: &std::path::Path) -> Self {
        Engine::with_family(corpus_root, Family::All)
    }

    /// Build the engine restricted to one family.
    pub fn with_family(corpus_root: &std::path::Path, family: Family) -> Self {
        Engine {
            catalogue: build_catalogue(),
            corpus: mutate::load_corpus(corpus_root),
            family,
            focus: None,
        }
    }

    pub fn family(&self) -> Family {
        self.family
    }

    /// The inspection target for `module.fn` (`xtarget-fuzz inspect`).
    pub fn inspect_target(&self, name: &str) -> Result<inspect_gen::Target, String> {
        self.inspect_target_filled(name, types::GenType::Int)
    }

    /// [`Self::inspect_target`] with every free type variable at String, the
    /// heap instantiation a generic function is also inspected at.
    pub fn inspect_target_heap(&self, name: &str) -> Result<inspect_gen::Target, String> {
        self.inspect_target_filled(name, types::GenType::String)
    }

    fn inspect_target_filled(
        &self,
        name: &str,
        fill: types::GenType,
    ) -> Result<inspect_gen::Target, String> {
        let sig = self
            .catalogue
            .iter()
            .find(|s| format!("{}.{}", s.module, s.func) == name)
            .ok_or_else(|| format!("{name}: not in the generator's catalogue"))?;
        inspect_gen::Target::new_filled(sig, &self.catalogue, fill)
    }

    /// Centre the campaign on one stdlib function (`module.fn`, the stdlib
    /// inspection ledger's criterion 4): its selection weight is multiplied
    /// by [`FOCUS_BOOST`], so most synthesized and composed programs call it
    /// beside the functions they draw around it. `Err` names a function the
    /// catalogue does not hold — a focus run must not silently fuzz nothing.
    pub fn focus(mut self, focus: &str) -> Result<Self, String> {
        for (i, sig) in self.catalogue.iter_mut().enumerate() {
            if format!("{}.{}", sig.module, sig.func) == focus {
                // A weight-0 function (a host-decided result) is drawn only here.
                sig.weight = sig.weight.max(1).saturating_mul(FOCUS_BOOST);
                self.focus.get_or_insert(i);
            }
        }
        if self.focus.is_some() {
            Ok(self)
        } else {
            Err(format!("--focus {focus}: not in the generator's catalogue"))
        }
    }

    /// `module.fn` of every catalogued signature — the functions `--focus`
    /// and `inspect` can reach (the inspection ledger's coverage).
    pub fn catalogue_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .catalogue
            .iter()
            .map(|s| format!("{}.{}", s.module, s.func))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// A generated `http.serve` handler for program `index` of a campaign
    /// seeded `seed` ([`serve_gen::synthesize_handler`]).
    pub fn serve_handler(&self, seed: u64, index: u64) -> String {
        let cat = serve_gen::handler_catalogue(&self.catalogue);
        serve_gen::synthesize_handler(&mut crate::rng::SplitMix64::for_program(seed, index), &cat)
    }

    /// Test file `index` of the `testing.assert_aborts` parity campaign
    /// `seed` (`aborts_gen::synthesize_test`).
    pub fn abort_test(&self, seed: u64, index: u64) -> String {
        let cat = aborts_gen::abort_catalogue(&self.catalogue);
        aborts_gen::synthesize_test(&mut crate::rng::SplitMix64::for_program(seed, index), &cat)
    }

    /// Number of catalogued stdlib signatures (diagnostics).
    pub fn catalogue_len(&self) -> usize {
        self.catalogue.len()
    }

    /// Number of parseable corpus programs available for mutation.
    pub fn corpus_len(&self) -> usize {
        self.corpus.len()
    }

    /// Deterministically generate program `index` of campaign `seed`.
    pub fn generate(&self, seed: u64, index: u64) -> Generated {
        // The identity family draws from its OWN sub-stream — see
        // IDENTITY_STREAM_SALT for why the main stream must stay untouched.
        let mut alt = SplitMix64::for_program(seed ^ IDENTITY_STREAM_SALT, index);

        let mut comp = SplitMix64::for_program(seed ^ COMPOSITION_STREAM_SALT, index);

        let mut shape_rng = SplitMix64::for_program(seed ^ SHAPE_STREAM_SALT, index);

        match self.family {
            Family::Identity => return self.identity(&mut alt),
            Family::Composition => return self.composition(&mut comp),
            Family::Shape => return Self::shape(&mut shape_rng, seed, index),
            Family::Synthesis => {
                let mut rng = SplitMix64::for_program(seed, index);
                return program::synthesize_focused(&mut rng, &self.catalogue, self.focus);
            }
            Family::All => {
                if alt.pick_weighted(&[SYNTHESIS_WEIGHT + MUTATION_WEIGHT, IDENTITY_WEIGHT]) == 1 {
                    return self.identity(&mut alt);
                }
                // The composition roll comes AFTER the identity roll and
                // from its own stream, so every identity index keeps its
                // program; only some former synthesis/mutation indices
                // now belong to this family.
                if comp.pick_weighted(&[SYNTHESIS_WEIGHT + MUTATION_WEIGHT, COMPOSITION_WEIGHT])
                    == 1
                {
                    return self.composition(&mut comp);
                }
                // Same discipline again, one roll later and on its own stream.
                if shape_rng.pick_weighted(&[SYNTHESIS_WEIGHT + MUTATION_WEIGHT, SHAPE_WEIGHT]) == 1
                {
                    return Self::shape(&mut shape_rng, seed, index);
                }
            }
        }

        // Byte-for-byte what it was before #1332: the synthesis / mutation
        // split reads the main stream in exactly the same order, so an
        // archived `(seed, index)` still regenerates its program.
        let mut rng = SplitMix64::for_program(seed, index);
        let use_mutation =
            !self.corpus.is_empty() && rng.pick_weighted(&[SYNTHESIS_WEIGHT, MUTATION_WEIGHT]) == 1;

        if use_mutation {
            if let Some(g) = mutate::mutate_one(&mut rng, &self.corpus, &self.catalogue) {
                return g;
            }
            // Fall through to synthesis on mutation failure.
        }

        program::synthesize_focused(&mut rng, &self.catalogue, self.focus)
    }

    /// One program of the self-checking identity family, carrying both its
    /// by-construction oracle and the plan the shrinker needs.
    fn identity(&self, rng: &mut SplitMix64) -> Generated {
        let plan = identity::plan(rng);
        let (source, expected) = identity::render(&plan);
        Generated {
            source,
            origin: Origin::Identity {
                blocks: plan.size(),
            },
            expected_stdout: Some(expected),
            plan: Some(FamilyPlan::Identity(plan)),
            project: None,
        }
    }

    /// One program of the self-checking composition family.
    fn composition(&self, rng: &mut SplitMix64) -> Generated {
        let plan = composition::plan(rng);
        let (source, expected) = composition::render(&plan);
        Generated {
            source,
            origin: Origin::Composition {
                probes: plan.size(),
            },
            expected_stdout: Some(expected),
            plan: Some(FamilyPlan::Composition(plan)),
            project: None,
        }
    }

    /// One project of the shape family, judged by construction.
    fn shape(rng: &mut SplitMix64, seed: u64, index: u64) -> Generated {
        let mut next = || rng.next_u64();
        let cell = shape::random_cell(&mut next, &format!("shape/{seed}/{index}"));
        let project = Project {
            files: cell.files,
            entry: cell.entry,
        };
        Generated {
            source: project.bundle(),
            origin: Origin::Shape {
                files: project.files.len(),
            },
            expected_stdout: Some(cell.expected),
            plan: None,
            project: Some(project),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Re-parse a generated program; returns whether the parser accepted
    /// it. (Full type-checking is exercised by the oracle's `check` rung,
    /// not in a unit test — the parser gate alone catches the bulk of
    /// generator syntax bugs.)
    fn parses(src: &str) -> bool {
        let tokens = almide::lexer::Lexer::tokenize(src);
        let mut parser = almide::parser::Parser::new(tokens);
        parser.parse().is_ok()
    }

    /// The catalogue must extract a substantial signature surface from
    /// the bundled stdlib — a regression to near-zero would silently
    /// gut detection power.
    #[test]
    fn catalogue_is_populated() {
        let catalogue = build_catalogue();
        assert!(
            catalogue.len() > 100,
            "catalogue unexpectedly small: {}",
            catalogue.len()
        );
        // Spot-check a divergence-prone signature is present and weighted.
        let to_upper = catalogue
            .iter()
            .find(|s| s.module == "string" && s.func == "to_upper")
            .expect("string.to_upper missing from catalogue");
        assert!(to_upper.weight > 1, "to_upper should be boosted");
    }

    /// An `@input_sink` (`http.decode_json`) is not catalogued: its type
    /// parameter takes only a user-declared input type (row 22, E110), which
    /// the generator's universe does not hold.
    #[test]
    fn an_input_sink_is_not_catalogued() {
        let catalogue = crate::generator::catalogue::build();
        assert!(!catalogue
            .iter()
            .any(|s| s.module == "http" && s.func == "decode_json"));
    }

    /// Synthesis-only generation must always emit parseable source. This
    /// runs against a catalogue but an empty corpus so only the
    /// type-directed path is exercised.
    #[test]
    fn synthesized_programs_parse() {
        let catalogue = build_catalogue();
        for index in 0..200u64 {
            let mut rng = SplitMix64::for_program(0xF00D, index);
            let g = program::synthesize(&mut rng, &catalogue);
            assert!(
                parses(&g.source),
                "synthesized program {index} did not parse:\n{}",
                g.source
            );
        }
    }

    /// The mixed campaign must actually draw the self-checking family at
    /// roughly its declared weight. A regression to zero would leave the
    /// nightly differential-only again — green, and blind to exactly the
    /// class #1332 exists to catch — with nothing else failing.
    #[test]
    fn the_mixed_campaign_draws_the_identity_family() {
        // No corpus root ⇒ mutation is unavailable, which is fine: the
        // question is only whether the identity interception fires, and it
        // is decided before the corpus is ever consulted.
        let engine = Engine::with_family(std::path::Path::new("/nonexistent"), Family::All);
        const N: u64 = 600;
        let mut identity = 0usize;
        let mut composition = 0usize;
        let mut shape = 0usize;
        for index in 0..N {
            let g = engine.generate(1332, index);
            if matches!(g.origin, Origin::Identity { .. }) {
                identity += 1;
                assert!(
                    g.expected_stdout.is_some() && g.plan.is_some(),
                    "an identity program must carry its oracle AND its plan"
                );
            } else if matches!(g.origin, Origin::Composition { .. }) {
                composition += 1;
                assert!(
                    g.expected_stdout.is_some() && g.plan.is_some(),
                    "a composition program must carry its oracle AND its plan"
                );
            } else if matches!(g.origin, Origin::Shape { .. }) {
                shape += 1;
                assert!(
                    g.expected_stdout.is_some() && g.project.is_some(),
                    "a shape program must carry its oracle AND its project"
                );
            } else {
                assert!(
                    g.expected_stdout.is_none(),
                    "only the self-checking families may claim a by-construction oracle"
                );
            }
        }
        // The composition roll happens on the non-identity share only.
        let comp_share = composition as f64 / (N as usize - identity) as f64;
        let comp_declared = COMPOSITION_WEIGHT as f64
            / (SYNTHESIS_WEIGHT + MUTATION_WEIGHT + COMPOSITION_WEIGHT) as f64;
        assert!(
            (comp_share - comp_declared).abs() < 0.06,
            "composition share {comp_share:.3} strayed from the declared {comp_declared:.3}"
        );
        // The shape roll happens on what neither identity nor composition took.
        let shape_share = shape as f64 / (N as usize - identity - composition) as f64;
        let shape_declared =
            SHAPE_WEIGHT as f64 / (SYNTHESIS_WEIGHT + MUTATION_WEIGHT + SHAPE_WEIGHT) as f64;
        assert!(
            (shape_share - shape_declared).abs() < 0.07,
            "shape share {shape_share:.3} strayed from the declared {shape_declared:.3}"
        );
        let share = identity as f64 / N as f64;
        let declared =
            IDENTITY_WEIGHT as f64 / (SYNTHESIS_WEIGHT + MUTATION_WEIGHT + IDENTITY_WEIGHT) as f64;
        assert!(
            (share - declared).abs() < 0.06,
            "identity share {share:.3} strayed from the declared {declared:.3}"
        );
    }

    /// The shape family regenerates byte-identically from `(seed, index)`,
    /// and its projects are multi-file often enough to be worth the family.
    #[test]
    fn shape_projects_are_deterministic_and_multi_module() {
        let engine = Engine::with_family(std::path::Path::new("/nonexistent"), Family::Shape);
        let mut multi = 0;
        for index in 0..100u64 {
            let a = engine.generate(3309, index);
            let b = engine.generate(3309, index);
            assert_eq!(
                a.source, b.source,
                "non-deterministic shape program at index {index}"
            );
            let p = a.project.as_ref().expect("a shape program is a project");
            assert!(
                p.files.iter().any(|(f, _)| *f == p.entry),
                "the entry is one of the files"
            );
            if p.files.len() > 1 {
                multi += 1;
            }
            for (path, text) in &p.files {
                if path.ends_with(".almd") {
                    assert!(
                        parses(text),
                        "shape program {index}: {path} did not parse:\n{text}"
                    );
                }
            }
        }
        assert!(
            multi > 50,
            "only {multi}/100 shape programs had more than one file"
        );
    }

    /// `(seed, index)` must map to a byte-identical program every time —
    /// the reproducibility contract the whole findings pipeline rests on.
    #[test]
    fn generation_is_deterministic() {
        let catalogue = build_catalogue();
        for index in [0u64, 1, 7, 99] {
            let mut a = SplitMix64::for_program(123, index);
            let mut b = SplitMix64::for_program(123, index);
            let pa = program::synthesize(&mut a, &catalogue);
            let pb = program::synthesize(&mut b, &catalogue);
            assert_eq!(pa.source, pb.source, "non-deterministic at index {index}");
        }
    }
}
