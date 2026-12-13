//! The stdlib signature catalogue — the surface the type-directed
//! generator draws calls from.
//!
//! # Provenance
//!
//! Signatures are extracted from a **machine source**: the bundled
//! `stdlib/*.almd` declaration files (the same files the compiler's
//! `bundled_sigs` resolver parses). Each file declares its functions as
//! `fn name[generics](params) -> ret = _`, which the Almide parser
//! turns into `Decl::Fn` nodes we read directly. This guarantees the
//! catalogue tracks the real stdlib: a signature change in the compiler
//! is picked up the next time the fuzzer runs, with no hand-maintained
//! copy to drift.
//!
//! We embed the `.almd` sources with `include_str!` so the fuzzer is a
//! self-contained binary (no runtime dependence on a checkout layout) —
//! the paths are resolved at *build* time relative to this crate.
//!
//! # What we keep
//!
//! A signature is admitted only if every parameter and the return type
//! maps onto a `SigType` the generator understands (concrete or a
//! single-letter type variable). Effectful functions, mutating (`mut`)
//! parameters, and shapes outside the generator's universe (records,
//! variants, bytes/matrix, the integer-width family) are skipped — they
//! belong to the mutation path, not type-directed synthesis.
//!
//! # Weighting
//!
//! On top of the parsed surface we overlay a curated *weight table*
//! that biases selection toward the historic divergence clusters
//! (string/Unicode, float formatting, closures/HOFs). Functions absent
//! from the table get `DEFAULT_WEIGHT`. The weights are the only place
//! detection priorities live — the signatures themselves are neutral.

use std::collections::HashMap;

use almide::ast::{Decl, ExprKind, Program};
use almide::intern::Sym;

use super::denylist::NamedDenylist;
use super::sig_type::SigType;
use super::types::GenType;

/// A catalogued stdlib function the generator can call.
#[derive(Debug, Clone)]
pub struct Signature {
    /// Module name, e.g. `"string"`.
    pub module: &'static str,
    /// Function name, e.g. `"to_upper"`.
    pub func: String,
    /// Parameter names (in order), parallel to `params`. Used to detect
    /// count/size positions so the generator can feed them small,
    /// non-pathological values (a `repeat`/`pad` count of `u32::MAX`
    /// would exhaust memory, manufacturing a noise "hang").
    pub param_names: Vec<String>,
    /// Parameter types (in order). A `SigType::Var` marks a generic
    /// position the generator must instantiate consistently.
    pub params: Vec<SigType>,
    /// Return type (may reference the same type variables as `params`).
    pub ret: SigType,
    /// Selection weight (relative). Higher ⇒ generated more often.
    pub weight: u32,
    /// The one `mut` parameter, if any: the call needs a `var` there, and a
    /// `Unit` return means the mutated value is the call's observable
    /// result ([`Signature::effective_ret`]).
    pub mut_param: Option<usize>,
    /// An `effect fn` from a module the sandbox makes reproducible
    /// ([`SANDBOXED_EFFECT_MODULES`]): the program's `main` becomes an
    /// `effect fn`, and its arguments name things the sandbox holds.
    pub effect: bool,
    /// An effect fn with an Almide body: its call is lifted to
    /// `Result[T, String]` (the checker's view; the ledger writes the
    /// signature `-> T ! String`). An `= _` intrinsic keeps its declared type.
    pub lifted: bool,
    /// The decoder a call's result is observed through
    /// ([`LEG_DEPENDENT_ENCODERS`]): the bytes differ by leg by contract, the
    /// decoded payload does not.
    pub observed_through: Option<&'static str>,
    /// A host-decided result ([`super::verdicts`]): each call is checked
    /// against its properties and stands for a fixed value after.
    pub verdict: Option<&'static super::verdicts::Verdict>,
    /// Each bounded type variable (`[B: Body]`) with the types it may take:
    /// every type the grammar builds that conforms to all of its bounds
    /// ([`conformers`]). An unbounded variable is not listed.
    pub bounds: Vec<(String, Vec<GenType>)>,
    /// Parameters the checker takes only as a literal (`@literal_media(p)`,
    /// E117), with the literals the grammar writes there ([`LITERAL_ATTRS`]).
    pub literal_params: Vec<(usize, &'static [&'static str])>,
}

/// The attributes that make a parameter literal-only, with the literals a
/// generated call writes there: well-formed media types no stdlib `Body`
/// type owns and no browser runs script in (ADR-0032, E117).
pub const LITERAL_ATTRS: &[(&str, &[&str])] = &[(
    "literal_media",
    &[
        "\"text/csv\"",
        "\"text/csv; charset=utf-8\"",
        "\"application/octet-stream\"",
        "\"image/png\"",
        "\"application/pdf\"",
    ],
)];

/// The types the grammar builds that conform to `protocol`, read off the
/// compiler: the scalars a structural bound (`Eq`, `Ord`) admits by
/// `TypeEnv::structural_bound_admits`, the builtin-protocol table (its
/// conformers and named conformers), then every stdlib type that names the
/// protocol where it is declared (`mod type SafeHtml: Body = String`), in
/// module order.
pub fn conformers(protocol: &str) -> Vec<GenType> {
    use almide::types::Ty;
    let env = almide::types::TypeEnv::new();
    let proto = almide::intern::sym(protocol);
    let mut names: Vec<String> = [(Ty::Int, "Int"), (Ty::String, "String"), (Ty::Float, "Float"), (Ty::Bool, "Bool")]
        .iter()
        .filter(|(t, _)| env.structural_bound_admits(proto, t) == Some(true))
        .map(|(_, n)| n.to_string())
        .collect();
    if let Some(p) = almide::canonicalize::protocols::builtin_protocol(protocol) {
        names.extend(p.conformers.iter().map(|t| t.display()));
        names.extend(p.named_conformers.iter().map(|n| n.to_string()));
    }
    names.extend(
        declared_conformances()
            .iter()
            .filter(|(_, ps)| ps.iter().any(|p| p == protocol))
            .map(|(t, _)| t.clone()),
    );
    let none = HashMap::new();
    let mut out: Vec<GenType> = Vec::new();
    for n in names {
        let t = almide::ast::TypeExpr::Simple {
            name: almide::intern::sym(&n),
        };
        let g = SigType::from_type_expr(&t)
            .filter(|s| !matches!(s, SigType::Var(_)))
            .and_then(|s| s.instantiate(&none));
        if let Some(g) = g.filter(|g| !out.contains(g)) {
            out.push(g);
        }
    }
    out
}

/// Every stdlib type declaration with the protocols it declares.
fn declared_conformances() -> &'static [(String, Vec<String>)] {
    static TABLE: std::sync::OnceLock<Vec<(String, Vec<String>)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = Vec::new();
        for &(_, source, _) in BUNDLED_MODULES {
            let Some(program) = parse(source) else {
                continue;
            };
            for d in &program.decls {
                if let Decl::Type {
                    name,
                    deriving: Some(ps),
                    ..
                } = d
                {
                    out.push((
                        sym_str(*name).to_string(),
                        ps.iter().map(|p| sym_str(*p).to_string()).collect(),
                    ));
                }
            }
        }
        out
    })
}

/// Effect modules whose functions are reproducible inside the fuzzer's
/// sandbox (`oracle/sandbox.rs`: a seeded tree, fixed argv, env and stdin),
/// so their effect functions are catalogued (tier E1,
/// docs/roadmap/active/effect-inspection-harness.md). Every other effect
/// function stays out.
pub const SANDBOXED_EFFECT_MODULES: &[&str] =
    &["fs", "env", "io", "args", "process", "net", "http", "unix"];

/// Modules whose functions the stock runtime cannot serve but the embedded
/// host does (`target-availability.toml` rows whose only leg is stock-p1):
/// a program calling one runs its wasm leg on the embedded host
/// ([`needs_embedded`], ADR-0027 D1). `process` runs a fixed command set
/// (D4, `term.rs`).
pub const EMBEDDED_ROUTED_MODULES: &[&str] = &["process", "net", "http", "unix"];

/// Conformers a bounded variable does not take in one function: a call on
/// one of them waits on the host forever. `io.read_to_end` of a stream to the
/// echo fixture (the only `TcpStream` the grammar builds) never sees its end,
/// since the echo never closes; it reads stdin and a shared-memory file.
const BOUND_EXCLUDES: &[(&str, &str)] = &[("io.read_to_end", "TcpStream")];

/// The functions that never return (`-> Never`), each with the domain its
/// arguments are brought into: a program calls one only as its last
/// statement (`program.rs`), after printing everything it observed, so the
/// comparison is the stdout before the call and the exit the call makes.
/// `process.exit`'s code is brought into 0..=125, the exit codes every leg
/// reports alike (C-350; the declaration's 0..=255 holds on native only).
/// Every catalogued `-> Never` function has a row here
/// (`every_never_returning_function_is_classified`).
pub const NEVER_RETURNING: &[(&str, &[(&str, &str)])] =
    &[("process.exit", &[("code", "({code} % 126 + 126) % 126")])];

/// The [`NEVER_RETURNING`] row of `module.func`.
pub fn never_domain(module: &str, func: &str) -> Option<&'static [(&'static str, &'static str)]> {
    NEVER_RETURNING
        .iter()
        .find(|(f, _)| f.split_once('.') == Some((module, func)))
        .map(|(_, d)| *d)
}

/// `src` calls a [`NEVER_RETURNING`] function: it ends without unwinding,
/// on every leg, so what is live when it ends was released by no one —
/// the live-heap rung has no leak to judge there.
pub fn ends_without_unwinding(src: &str) -> bool {
    NEVER_RETURNING
        .iter()
        .any(|(f, _)| src.contains(&format!("{f}(")))
}

/// Effect modules that reach no host: a computation that can fail, the same
/// on every run and every leg, so their effect functions are catalogued with
/// no sandbox (`zlib`: its codecs return `err` on a corrupt stream; `ffi`:
/// an access outside a Region is an `err`, ADR-0031 D5). The flag says the
/// module's effect functions encode bytes that differ by leg by contract:
/// each is then an encoder of [`LEG_DEPENDENT_ENCODERS`] or the decoder of
/// one (`every_hostless_effect_function_is_an_encoder_or_its_decoder`).
pub const HOSTLESS_EFFECT_MODULES: &[(&str, bool)] = &[("zlib", true), ("ffi", false)];

/// `module` is a [`HOSTLESS_EFFECT_MODULES`] row.
fn hostless(module: &str) -> bool {
    HOSTLESS_EFFECT_MODULES.iter().any(|(m, _)| *m == module)
}

/// Encoders whose output bytes differ by leg BY CONTRACT, each with the
/// decoder that undoes it: C-331 keeps flate2's LZ77 on native and emits
/// stored blocks on wasm, pinned by round trip, never by encoded bytes. A
/// call is observed through its decoder, so a difference in what decodes is
/// still a divergence. Every zlib effect function is an encoder here or the
/// decoder of one (`every_hostless_effect_function_is_an_encoder_or_its_decoder`).
pub const LEG_DEPENDENT_ENCODERS: &[(&str, &str)] = &[
    ("zlib.compress", "zlib.decompress"),
    ("zlib.compress_level", "zlib.decompress"),
    ("zlib.deflate", "zlib.inflate"),
    ("zlib.deflate_level", "zlib.inflate"),
    ("zlib.gzip", "zlib.gunzip"),
];

impl Signature {
    /// The type a call yields to the generator: a `Unit`-returning mutator
    /// yields its mutated `var`; a bodied effect function ([`Self::lifted`])
    /// yields `Result[T, String]` (its declared `T` unless that is already a
    /// Result); every other function its declared return.
    pub fn effective_ret(&self) -> SigType {
        match self.mut_param {
            Some(m) if self.ret == SigType::Unit => return self.params[m].clone(),
            _ => {}
        }
        match &self.ret {
            SigType::Result(..) => self.ret.clone(),
            r if self.lifted => SigType::Result(Box::new(r.clone()), Box::new(SigType::String)),
            r => r.clone(),
        }
    }

    /// The type-variable bindings the value grammar *pins* regardless of
    /// the goal: every `Map` key slot and `Result` error slot lowers to
    /// `String` in [`SigType::instantiate`]. Seeding these into the
    /// substitution before goal unification keeps the generator from
    /// binding a pinned variable to a non-`String` type it cannot
    /// actually construct a value of (see `gen_call`).
    /// Every bounded type variable `subst` binds is bound to a conforming type.
    pub fn admits(&self, subst: &HashMap<String, GenType>) -> bool {
        self.bounds
            .iter()
            .all(|(v, allowed)| subst.get(v).is_none_or(|t| allowed.contains(t)))
    }

    /// The types bounded variable `v` may take; `None` when it is unbounded.
    pub fn bound_of(&self, v: &str) -> Option<&[GenType]> {
        self.bounds
            .iter()
            .find(|(n, _)| n == v)
            .map(|(_, a)| a.as_slice())
    }

    /// The literals parameter `i` is written as, when it is literal-only.
    pub fn literal_at(&self, i: usize) -> Option<&'static [&'static str]> {
        self.literal_params
            .iter()
            .find(|(j, _)| *j == i)
            .map(|(_, l)| *l)
    }

    pub fn forced_bindings(&self) -> HashMap<String, GenType> {
        let mut forced = HashMap::new();
        for p in &self.params {
            p.collect_forced_bindings(&mut forced);
        }
        self.ret.collect_forced_bindings(&mut forced);
        forced
    }
}

/// Bundled stdlib modules the generator draws from, paired with their
/// embedded source. Only the deterministic, side-effect-free, in-scope
/// modules are listed — no `process`/`random`/`net`
/// (effects or non-determinism). `http` is in for its pure surface only —
/// the response and request builders and readers over
/// `GenType::HttpResponse` / `HttpRequest`; its effect functions (the
/// network) are dropped like every non-sandboxed module's. `datetime` is in: a calendar over Int
/// timestamps, its two clocks (`now`, `monotonic_ns`) denied by name. The fixed-width numbers, `bytes`, `matrix`
/// and `value` are in: the value grammar builds them (`GenType::Sized`,
/// `Bytes`, `Matrix`, `Value`).
///
/// `base64` / `hex` / `hash` / `zlib` / `path` / `url` / `regex` are pure but
/// not auto-imported: a program that calls one starts with `import <module>`
/// ([`imports_for`]); so is `json`, whose functions over a `Value` or a
/// `String` the grammar reaches. `value` is auto-imported.
///
/// `(module_name, source_text, needs_import)`.
const BUNDLED_MODULES: &[(&str, &str, bool)] = &[
    (
        "string",
        include_str!("../../../../stdlib/string.almd"),
        false,
    ),
    ("int", include_str!("../../../../stdlib/int.almd"), false),
    (
        "float",
        include_str!("../../../../stdlib/float.almd"),
        false,
    ),
    ("list", include_str!("../../../../stdlib/list.almd"), false),
    ("map", include_str!("../../../../stdlib/map.almd"), false),
    ("set", include_str!("../../../../stdlib/set.almd"), false),
    (
        "option",
        include_str!("../../../../stdlib/option.almd"),
        false,
    ),
    (
        "result",
        include_str!("../../../../stdlib/result.almd"),
        false,
    ),
    ("math", include_str!("../../../../stdlib/math.almd"), false),
    ("int8", include_str!("../../../../stdlib/int8.almd"), false),
    (
        "int16",
        include_str!("../../../../stdlib/int16.almd"),
        false,
    ),
    (
        "int32",
        include_str!("../../../../stdlib/int32.almd"),
        false,
    ),
    (
        "int64",
        include_str!("../../../../stdlib/int64.almd"),
        false,
    ),
    (
        "uint8",
        include_str!("../../../../stdlib/uint8.almd"),
        false,
    ),
    (
        "uint16",
        include_str!("../../../../stdlib/uint16.almd"),
        false,
    ),
    (
        "uint32",
        include_str!("../../../../stdlib/uint32.almd"),
        false,
    ),
    (
        "uint64",
        include_str!("../../../../stdlib/uint64.almd"),
        false,
    ),
    (
        "float32",
        include_str!("../../../../stdlib/float32.almd"),
        false,
    ),
    (
        "float64",
        include_str!("../../../../stdlib/float64.almd"),
        false,
    ),
    (
        "bytes",
        include_str!("../../../../stdlib/bytes.almd"),
        false,
    ),
    // Bounds-checked Regions (ADR-0031), built by the `Region` nominal
    // (`nominal.rs`); hostless, so its effect fns are drawn too.
    ("ffi", include_str!("../../../../stdlib/ffi.almd"), true),
    (
        "matrix",
        include_str!("../../../../stdlib/matrix.almd"),
        false,
    ),
    (
        "value",
        include_str!("../../../../stdlib/value.almd"),
        false,
    ),
    (
        "base64",
        include_str!("../../../../stdlib/base64.almd"),
        true,
    ),
    ("hex", include_str!("../../../../stdlib/hex.almd"), true),
    ("hash", include_str!("../../../../stdlib/hash.almd"), true),
    ("zlib", include_str!("../../../../stdlib/zlib.almd"), true),
    ("path", include_str!("../../../../stdlib/path.almd"), true),
    ("toml", include_str!("../../../../stdlib/toml.almd"), true),
    ("url", include_str!("../../../../stdlib/url.almd"), true),
    ("wasm", include_str!("../../../../stdlib/wasm.almd"), true),
    ("regex", include_str!("../../../../stdlib/regex.almd"), true),
    ("json", include_str!("../../../../stdlib/json.almd"), true),
    ("fs", include_str!("../../../../stdlib/fs.almd"), true),
    ("env", include_str!("../../../../stdlib/env.almd"), true),
    ("io", include_str!("../../../../stdlib/io.almd"), true),
    ("args", include_str!("../../../../stdlib/args.almd"), true),
    (
        "datetime",
        include_str!("../../../../stdlib/datetime.almd"),
        false,
    ),
    ("http", include_str!("../../../../stdlib/http.almd"), true),
    ("html", include_str!("../../../../stdlib/html.almd"), true),
    // An opaque holder whose renderers all print `Secret(***)` (#4107).
    (
        "secret",
        include_str!("../../../../stdlib/secret.almd"),
        true,
    ),
    // The asserts abort the same way on every leg outside a test block
    // (C-381, C-339), so a failing one is an observable, comparable outcome.
    (
        "testing",
        include_str!("../../../../stdlib/testing.almd"),
        true,
    ),
    // Host-decided results only (`verdicts.rs`): every other function of
    // these is an effect a sandbox does not reproduce.
    (
        "random",
        include_str!("../../../../stdlib/random.almd"),
        true,
    ),
    (
        "process",
        include_str!("../../../../stdlib/process.almd"),
        true,
    ),
    // Over the loopback fixtures only (`oracle/fixture.rs`, `term.rs`).
    ("net", include_str!("../../../../stdlib/net.almd"), true),
    // Unix-domain sockets and shared memory over the fixture's sink and
    // descriptors of the program's own (`net_unix_args.rs`).
    ("unix", include_str!("../../../../stdlib/unix.almd"), true),
    ("bool", include_str!("../../../../stdlib/bool.almd"), false),
    // The generic collections (`GenType::Coll`).
    ("deque", include_str!("../../../../stdlib/deque.almd"), false),
    ("heap", include_str!("../../../../stdlib/heap.almd"), false),
    ("bigint", include_str!("../../../../stdlib/bigint.almd"), true),
    // `v4` / `v7` are host-decided (`verdicts.rs`).
    ("uuid", include_str!("../../../../stdlib/uuid.almd"), true),
];

/// The ADR-0001 clock constructors (`duration.ms(n)`, `compute.s(n)`, …):
/// resolved by the checker from `time_units`, with no `.almd` declaration
/// to parse, so their signatures come from the same table — 2 clocks × 6
/// units. Their values are observed through `Repr` (ADR-0001 S7 omits
/// accessors; `nominal.rs`).
fn clock_constructors() -> Vec<Signature> {
    let mut out = Vec::new();
    for (module, ty) in almide::time_units::TIME_MODULES {
        let Some(nominal) = super::nominal::get(ty) else {
            continue;
        };
        for (unit, _) in almide::time_units::TIME_UNITS {
            out.push(Signature {
                module,
                func: unit.to_string(),
                param_names: vec!["n".to_string()],
                params: vec![SigType::Int],
                ret: SigType::Nominal(nominal.name),
                weight: weight_for(module, unit),
                mut_param: None,
                effect: false,
                lifted: false,
                observed_through: None,
                verdict: None,
                bounds: Vec::new(),
                literal_params: Vec::new(),
            });
        }
    }
    out
}

/// Default selection weight for a function not named in
/// [`WEIGHT_OVERRIDES`].
const DEFAULT_WEIGHT: u32 = 4;

/// Curated weight overrides — the detection-priority table.
///
/// `(module, function, weight)`. Weights are relative; the divergence
/// clusters that have historically hidden native↔WASM bugs are boosted
/// so the campaign spends its budget where the payoff is highest:
///
/// - **string/Unicode** case-fold & offset ops: the known ASCII-only
///   WASM case bug lives here, and any new string op is high-risk.
/// - **float formatting** (`to_string`, `to_fixed`, `parse`): Dragon4 /
///   dec2flt clusters.
/// - **closures/HOFs** (`map`, `filter`, `fold`, …): the `fan.map`-class
///   boxing bugs surface through inline lambdas.
const WEIGHT_OVERRIDES: &[(&str, &str, u32)] = &[
    // ── string / Unicode (highest priority) ──
    ("string", "to_upper", 12),
    ("string", "to_lower", 12),
    ("string", "capitalize", 12),
    ("string", "reverse", 9),
    ("string", "slice", 9),
    ("string", "to_list", 9),
    ("string", "len", 8),
    ("string", "index_of", 8),
    ("string", "to_codepoint", 8),
    ("string", "from_codepoint", 8),
    ("string", "count", 7),
    ("string", "replace", 7),
    ("string", "split", 7),
    ("string", "pad_start", 6),
    ("string", "pad_end", 6),
    ("string", "trim", 6),
    // ── float formatting / rounding ──
    ("float", "to_string", 11),
    ("float", "to_fixed", 10),
    ("float", "parse", 9),
    ("float", "round", 7),
    ("float", "abs", 5),
    // ── int width / conversion ──
    ("int", "to_string", 7),
    ("int", "parse", 7),
    ("int", "to_hex", 6),
    ("int", "abs", 5),
    // ── higher-order functions (closure surface) ──
    ("list", "map", 9),
    ("list", "filter", 8),
    ("list", "fold", 8),
    ("list", "filter_map", 8),
    ("list", "flat_map", 7),
    ("list", "find", 6),
    ("list", "sort", 6),
    ("list", "sort_by", 6),
    ("option", "map", 7),
    ("option", "filter", 6),
    ("result", "map", 7),
    ("map", "map", 6),
    ("set", "map", 6),
];

/// Build the full catalogue: parse every bundled module, admit the
/// usable signatures, attach weights. Done once at startup. A function no
/// wasm build path serves is left out: a program that calls it fails the
/// wasm build with the documented E081 every time, which is a finding about
/// the generator, not about either leg.
pub fn build() -> Vec<Signature> {
    let unavailable = wasm_unavailable(TARGET_AVAILABILITY);
    let mut out = clock_constructors();
    for &(module, source, _) in BUNDLED_MODULES {
        let program = match parse(source) {
            Some(p) => p,
            None => continue, // a malformed bundled file is a stdlib bug, not ours
        };
        for decl in &program.decls {
            if let Some(sig) = signature_from_decl(module, decl) {
                let name = format!("{}.{}", sig.module, sig.func);
                if !unavailable.contains(&name)
                    || (EMBEDDED_ROUTED_MODULES.contains(&sig.module)
                        && embedded_only().contains(&name))
                {
                    out.push(sig);
                }
            }
        }
    }
    out
}

/// The `import` lines a generated program needs: one per catalogue module
/// that is not auto-imported and that `src` calls (`<module>.` after a
/// non-identifier character).
/// `src` spells the type `name` as a whole word (`HttpRequest`, not
/// `HttpRequestX`).
fn names_type(src: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    src.match_indices(name).any(|(i, _)| {
        !src[..i].chars().next_back().is_some_and(word)
            && !src[i + name.len()..].chars().next().is_some_and(word)
    })
}

pub fn imports_for(src: &str) -> String {
    let mut out = String::new();
    for &(module, _, needs_import) in BUNDLED_MODULES {
        if !needs_import {
            continue;
        }
        let call = format!("{module}.");
        let used = src.match_indices(&call).any(|(i, _)| {
            !src[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
        }) || super::nominal::NOMINALS
            .iter()
            .any(|n| n.module == module && names_type(src, n.name));
        if used {
            out.push_str(&format!("import {module}\n"));
        }
    }
    // The deprecated raw-pointer `bytes` spellings are outside the
    // memory-safety guarantee: a file calling one must `import ffi` (E100).
    let raw_ptr = [
        "bytes.as_ptr(",
        "bytes.as_mut_ptr(",
        "bytes.data_ptr(",
        "bytes.copy_to_ptr(",
        "bytes.from_raw_ptr(",
    ];
    if raw_ptr.iter().any(|c| src.contains(c)) && !out.contains("import ffi\n") {
        out.push_str("import ffi\n");
    }
    out
}

/// The declared availability matrix (#1423), the same file the E081
/// check-time diagnostic reads.
const TARGET_AVAILABILITY: &str = include_str!("../../../../proofs/target-availability.toml");

/// `module.fn` of every row whose `legs` include `stock-p1`: the default
/// `build --target wasm` serves it on no path (E081).
fn wasm_unavailable(toml: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut current: Option<String> = None;
    for line in toml.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("fn = ") {
            current = Some(v.trim_matches('"').to_string());
        } else if line.starts_with("legs = ") && line.contains("\"stock-p1\"") {
            if let Some(f) = current.take() {
                out.insert(f);
            }
        } else if line.starts_with('[') {
            current = None;
        }
    }
    out
}

/// `module.fn` of every row whose ONLY unavailable leg is stock-p1: the
/// embedded host serves it.
fn embedded_only() -> &'static std::collections::HashSet<String> {
    static SET: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        let mut out = std::collections::HashSet::new();
        let mut current: Option<String> = None;
        for line in TARGET_AVAILABILITY.lines().map(str::trim) {
            if let Some(v) = line.strip_prefix("fn = ") {
                current = Some(v.trim_matches('"').to_string());
            } else if line.starts_with("legs = ") && line == "legs = [\"stock-p1\"]" {
                if let Some(f) = current.take() {
                    out.insert(f);
                }
            } else if line.starts_with('[') {
                current = None;
            }
        }
        out
    })
}

/// `src` calls a function only the embedded host serves: its wasm leg runs
/// there (`almide run --target wasm`), not on a stock runtime.
pub fn needs_embedded(src: &str) -> bool {
    embedded_only()
        .iter()
        .filter(|f| {
            EMBEDDED_ROUTED_MODULES
                .iter()
                .any(|m| f.starts_with(&format!("{m}.")))
        })
        .any(|f| src.contains(&format!("{f}(")))
}

#[cfg(test)]
mod availability_tests {
    use super::*;

    #[test]
    fn native_only_functions_are_left_out_of_the_catalogue() {
        let unavailable = wasm_unavailable(TARGET_AVAILABILITY);
        // Since ADR-0023 §4.3 the http client builds as the WASI 0.3
        // component, so its rows lost the stock-p1 leg: its wasm leg runs on
        // stock wasmtime with the grants the artifact imports (#4471).
        assert!(!unavailable.contains("http.start"));
        assert!(!needs_embedded("let x = http.start(r, l)"));
        let cat = build();
        // A row the embedded host serves stays, its wasm leg run there.
        let unserved = |n: &String| unavailable.contains(n) && !embedded_only().contains(n);
        assert!(!cat
            .iter()
            .any(|s| unserved(&format!("{}.{}", s.module, s.func))));
        assert!(
            cat.iter().any(|s| s.module == "http" && s.func == "start"),
            "a row the stock component serves stays"
        );
        assert!(
            cat.iter()
                .any(|s| s.module == "matrix" && s.func == "dot_row"),
            "a served matrix fn stays"
        );
    }

    #[test]
    fn value_and_json_functions_over_the_grammar_are_catalogued() {
        let names: Vec<String> = build()
            .iter()
            .map(|s| format!("{}.{}", s.module, s.func))
            .collect();
        for want in [
            "value.get",
            "value.pick",
            "value.as_object",
            "json.parse",
            "json.stringify",
        ] {
            assert!(
                names.iter().any(|n| n == want),
                "{want} is not in the catalogue"
            );
        }
        let src = "fn main() -> Unit = {\n  let s = json.stringify(value.null())\n}\n";
        assert_eq!(imports_for(src), "import json\n");
    }

    #[test]
    fn private_helpers_are_left_out_of_the_catalogue() {
        let private: Vec<String> = build()
            .iter()
            .filter(|s| s.func.starts_with("__"))
            .map(|s| format!("{}.{}", s.module, s.func))
            .collect();
        assert!(
            private.is_empty(),
            "private helpers in the catalogue: {private:?}"
        );
    }

    #[test]
    fn a_program_calling_an_import_only_module_gets_its_import() {
        let src = "fn main() -> Unit = {\n  let a = base64.encode(bytes.zeros(2))\n  let b = regex.is_match(\"a\", \"a\")\n}\n";
        assert_eq!(imports_for(src), "import base64\nimport regex\n");
        // auto-imported modules and look-alike identifiers need none
        assert_eq!(imports_for("let x = list.len([1])\nlet y = mypath.x"), "");
        // A match inside a string literal still imports: an unused import is
        // only a warning, while a call inside an interpolation
        // (`"${base64.encode(b)}"`) that the scan skipped would be an E003.
        assert_eq!(imports_for("let z = string.len(\"url.\")"), "import url\n");
        let cat = build();
        for m in ["base64", "hex", "hash", "zlib", "path", "url", "regex"] {
            assert!(
                cat.iter().any(|s| s.module == m),
                "{m} has a synthesizable function in the catalogue"
            );
        }
    }

    #[test]
    fn every_hostless_effect_function_is_an_encoder_or_its_decoder() {
        let cat = build();
        let effects: Vec<String> = cat
            .iter()
            .filter(|s| s.effect && HOSTLESS_EFFECT_MODULES.contains(&(s.module, true)))
            .map(|s| format!("{}.{}", s.module, s.func))
            .collect();
        // Five since wave 4A made zlib's decoders (decompress / inflate /
        // gunzip) plain fns returning Result: only the encoders stay effects.
        assert!(effects.len() >= 5, "{effects:?}");
        for f in &effects {
            let known = LEG_DEPENDENT_ENCODERS.iter().any(|(e, d)| e == f || d == f);
            assert!(known, "{f}: a hostless effect function neither an encoder nor a decoder of one — classify it in LEG_DEPENDENT_ENCODERS");
        }
        for (e, d) in LEG_DEPENDENT_ENCODERS {
            // The decoder is a plain fn since wave 4A: catalogued, not an effect.
            assert!(
                effects.contains(&e.to_string())
                    && cat.iter().any(|s| format!("{}.{}", s.module, s.func) == *d),
                "{e} / {d} not catalogued"
            );
            let s = cat
                .iter()
                .find(|s| format!("{}.{}", s.module, s.func) == *e)
                .unwrap();
            assert_eq!(s.observed_through, Some(*d));
        }
    }

    /// Every public fn of `ffi` is drawn once the grammar builds a `Region`
    /// (#4298): a pure one, and an effect one through the hostless row.
    /// A bounded type variable takes only its conformers, read off the
    /// declarations: `[B: Body]` is String, Bytes, Value and the stdlib types
    /// that declare `Body` (SafeHtml, TypedBody), never Int.
    #[test]
    fn a_bounded_type_variable_takes_only_its_conformers() {
        let cat = build();
        for f in ["response", "with_headers", "with_body"] {
            let sig = cat
                .iter()
                .find(|s| s.module == "http" && s.func == f)
                .unwrap_or_else(|| panic!("http.{f} is not in the catalogue"));
            let b = sig
                .bound_of("B")
                .unwrap_or_else(|| panic!("http.{f}: B is unbounded"));
            for t in [
                GenType::String,
                GenType::Bytes,
                GenType::Value,
                GenType::Nominal("SafeHtml"),
                GenType::Nominal("TypedBody"),
            ] {
                assert!(
                    b.contains(&t),
                    "http.{f}: {t:?} is not a Body conformer in {b:?}"
                );
            }
            assert!(!b.contains(&GenType::Int), "http.{f}: Int is not a Body");
            let mut subst = HashMap::new();
            subst.insert("B".to_string(), GenType::Int);
            assert!(!sig.admits(&subst));
        }
        let join = cat
            .iter()
            .find(|s| s.module == "list" && s.func == "join")
            .expect("list.join");
        assert_eq!(
            join.bound_of("T"),
            Some(&[GenType::String, GenType::Bytes][..])
        );
    }

    /// `@literal_media(media_type)` makes `http.typed`'s first parameter
    /// literal-only, and every literal written there passes E117's rule.
    #[test]
    fn a_literal_only_parameter_is_read_off_its_attribute() {
        let cat = build();
        let typed = cat
            .iter()
            .find(|s| s.module == "http" && s.func == "typed")
            .expect("http.typed");
        let lits = typed.literal_at(0).expect("media_type is literal-only");
        assert!(typed.literal_at(1).is_none());
        for l in lits {
            let t = l
                .trim_matches('"')
                .split(';')
                .next()
                .unwrap()
                .trim()
                .to_ascii_lowercase();
            assert!(
                !almide::media_owners::script_capable()
                    .iter()
                    .any(|p| almide::media_owners::matches(&t, p)),
                "{l} is script-capable"
            );
            assert!(
                !almide::media_owners::stdlib_owners()
                    .iter()
                    .any(|(p, _)| almide::media_owners::matches(&t, p)),
                "{l} is owned"
            );
        }
    }

    #[test]
    fn every_public_ffi_function_is_catalogued() {
        let src = BUNDLED_MODULES
            .iter()
            .find(|(m, _, _)| *m == "ffi")
            .unwrap()
            .1;
        let public: Vec<String> = parse(src)
            .unwrap()
            .decls
            .iter()
            .filter_map(|d| match d {
                Decl::Fn {
                    name,
                    visibility: almide::ast::Visibility::Public,
                    ..
                } if !sym_str(*name).starts_with("__") => Some(sym_str(*name).to_string()),
                _ => None,
            })
            .collect();
        assert!(!public.is_empty(), "the ffi module declares no public fn");
        let cat = build();
        for f in &public {
            assert!(
                cat.iter().any(|s| s.module == "ffi" && s.func == *f),
                "ffi.{f} is not in the catalogue"
            );
        }
        assert!(
            cat.iter().any(|s| s.module == "ffi" && s.effect),
            "no ffi effect fn is drawn"
        );
    }

    #[test]
    fn every_never_returning_function_is_classified() {
        let cat = build();
        let never: Vec<String> = cat
            .iter()
            .filter(|s| s.ret == SigType::Never)
            .map(|s| format!("{}.{}", s.module, s.func))
            .collect();
        assert!(never.contains(&"process.exit".to_string()), "{never:?}");
        for f in &never {
            let (m, n) = f.split_once('.').unwrap();
            assert!(
                never_domain(m, n).is_some(),
                "{f}: a `-> Never` function with no NEVER_RETURNING row"
            );
        }
        for (f, domain) in NEVER_RETURNING {
            let s = cat
                .iter()
                .find(|s| format!("{}.{}", s.module, s.func) == *f)
                .unwrap_or_else(|| panic!("{f} is not catalogued"));
            for (p, _) in *domain {
                assert!(
                    s.param_names.iter().any(|q| q == p),
                    "{f}: domain names `{p}`, not a parameter"
                );
            }
        }
    }

    #[test]
    fn a_structural_bound_takes_the_scalars_the_compiler_admits() {
        let eq = conformers("Eq");
        assert_eq!(&eq[..2], &[GenType::Int, GenType::String], "{eq:?}");
        let cat = build();
        for f in ["bytes.unique_by", "string.unique_by", "deque.unique_by"] {
            assert!(
                cat.iter().any(|s| format!("{}.{}", s.module, s.func) == f),
                "{f} is not catalogued"
            );
        }
    }

    #[test]
    fn only_stock_p1_rows_count() {
        let t = "[[unavailable]]\nfn = \"a.x\"\nlegs = [\"structural\"]\n[[unavailable]]\nfn = \"a.y\"\nlegs = [\"structural\", \"stock-p1\"]\n";
        let u = wasm_unavailable(t);
        assert!(!u.contains("a.x") && u.contains("a.y"));
    }
}

/// Parse `.almd` source into a `Program`, tolerating the parser's
/// `Result` contract. Returns `None` on hard parse failure.
fn parse(source: &str) -> Option<Program> {
    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens);
    parser.parse().ok()
}

/// Convert one declaration into a catalogue `Signature`, or `None` if
/// it is not a usable, deterministic, in-universe function.
fn signature_from_decl(module: &'static str, decl: &Decl) -> Option<Signature> {
    let Decl::Fn {
        name,
        effect,
        body,
        params,
        return_type,
        attrs,
        visibility,
        generics,
        ..
    } = decl
    else {
        return None;
    };
    // A `local fn` / `mod fn` is not public surface either.
    if !matches!(visibility, almide::ast::Visibility::Public) {
        return None;
    }

    // Effect functions only from the sandboxed modules: a clock, a socket or
    // a process is not reproducible across legs.
    let effect = effect.unwrap_or(false);
    let func = sym_str(*name).to_string();
    // A host-decided result is admitted past both filters below: its calls
    // are checked and replaced by a fixed value (`verdicts.rs`).
    let verdict = super::verdicts::verdict_for(module, &func);
    if verdict.is_none()
        && effect
        && !SANDBOXED_EFFECT_MODULES.contains(&module)
        && !hostless(module)
    {
        return None;
    }

    // A `__`-prefixed fn is a module's private helper (the stdlib inspection
    // ledger's rule, tests/stdlib_inspection_test.rs): not public surface, so
    // a program calling it is a finding about the generator.
    if func.starts_with("__") {
        return None;
    }

    // An `@input_sink` (`http.decode_json[T: Decode]`) takes only a
    // user-declared input type for its type parameter (row 22, E110); the
    // generator's universe holds no user record type, so no call it could
    // write would check. Read off the declaration, like `mut` below.
    if attrs.iter().any(|a| sym_str(a.name) == "input_sink") {
        return None;
    }

    // Skip non-deterministic functions (the `effect` flag misses these).
    // Sourced from the shared `NamedDenylist` so the synthesis and
    // mutation paths deny the same surface.
    if verdict.is_none() && NamedDenylist::is_denied_function(module, &func) {
        return None;
    }

    // A `mut` parameter needs a `var` at the call: the generator hoists one
    // (term.rs). Two `mut` parameters are left to the mutation path. The
    // positions are the compiler's own answer (`mut p` and `@mutating`), so a
    // `@mutating` receiver gets its `var` too (E032).
    let muts: Vec<usize> = almide::ir::mut_args::declared_mut_positions(params, attrs);
    if muts.len() > 1 {
        return None;
    }
    let mut_param = muts.first().copied();
    // Skip functions with default parameters in non-trailing form is
    // unnecessary — Almide allows omitting trailing defaults — but we
    // require *every* parameter to be a synthesizable type regardless.
    let mut param_types = Vec::with_capacity(params.len());
    let mut param_names = Vec::with_capacity(params.len());
    for p in params {
        let st = SigType::from_type_expr(&p.ty)?;
        param_types.push(st);
        param_names.push(sym_str(p.name).to_string());
    }
    let ret = SigType::from_type_expr(return_type)?;
    // A bounded type variable the signature uses takes only the types that
    // conform to its bounds; one with no buildable conformer has no call the
    // grammar could write.
    let mut used = Vec::new();
    for p in &param_types {
        p.collect_vars(&mut used);
    }
    ret.collect_vars(&mut used);
    let mut bounds = Vec::new();
    for g in generics
        .iter()
        .flatten()
        .filter(|g| used.contains(&sym_str(g.name).to_string()))
    {
        let Some(bs) = g.bounds.as_ref().filter(|bs| !bs.is_empty()) else {
            continue;
        };
        let mut allowed = conformers(sym_str(bs[0]));
        for b in &bs[1..] {
            let more = conformers(sym_str(*b));
            allowed.retain(|t| more.contains(t));
        }
        allowed.retain(|t| {
            !BOUND_EXCLUDES
                .iter()
                .any(|(f, k)| *f == format!("{module}.{func}") && *t == GenType::Nominal(k))
        });
        if allowed.is_empty() {
            return None;
        }
        bounds.push((sym_str(g.name).to_string(), allowed));
    }
    // #4758 (`denylist.rs`): the deque op's ordered variable takes an ordered type.
    for (_, v) in super::denylist::ISSUE_4758_ORDERED_VARS
        .iter()
        .filter(|(f, v)| *f == format!("{module}.{func}") && used.iter().any(|u| u == v))
    {
        let ord = super::denylist::issue_4758_ordered_types();
        match bounds.iter_mut().find(|(n, _)| n == v) {
            Some((_, allowed)) => allowed.retain(|t| ord.contains(t)),
            None => bounds.push((v.to_string(), ord)),
        }
    }
    let literal_params: Vec<(usize, &'static [&'static str])> = attrs
        .iter()
        .filter_map(|a| {
            LITERAL_ATTRS
                .iter()
                .find(|(n, _)| *n == sym_str(a.name))
                .map(|(_, l)| (a, *l))
        })
        .flat_map(|(a, l)| {
            a.args
                .iter()
                .filter(|x| x.name.is_none())
                .filter_map(move |x| match &x.value {
                    almide::ast::AttrValue::Ident { name } => {
                        params.iter().position(|p| p.name == *name).map(|i| (i, l))
                    }
                    _ => None,
                })
        })
        .collect();

    // Weight 0: only a campaign focused on it draws a host-decided call.
    let weight = if verdict.is_some() {
        0
    } else {
        weight_for(module, &func)
    };
    let observed_through = LEG_DEPENDENT_ENCODERS
        .iter()
        .find(|(e, _)| *e == format!("{module}.{func}"))
        .map(|(_, d)| *d);

    Some(Signature {
        module,
        func,
        param_names,
        params: param_types,
        ret,
        weight,
        mut_param,
        effect,
        lifted: effect && !matches!(body.as_ref().map(|b| &b.kind), None | Some(ExprKind::Hole)),
        observed_through,
        verdict,
        bounds,
        literal_params,
    })
}

/// Look up the curated weight for a function, falling back to
/// [`DEFAULT_WEIGHT`].
fn weight_for(module: &str, func: &str) -> u32 {
    WEIGHT_OVERRIDES
        .iter()
        .find(|(m, f, _)| *m == module && *f == func)
        .map(|(_, _, w)| *w)
        .unwrap_or(DEFAULT_WEIGHT)
}

/// Resolve an interned symbol to its string. Centralized so the call
/// sites read cleanly.
fn sym_str(s: Sym) -> &'static str {
    s.as_str()
}
