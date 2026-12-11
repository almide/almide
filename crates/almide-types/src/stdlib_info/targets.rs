//! Declared target availability (owner ruling 2026-12-09).
//!
//! A stdlib function states the targets it exists on with an attribute on its
//! declaration in `stdlib/<module>.almd`:
//!
//! ```text
//! @targets(native, embedded)
//! @intrinsic("almide_rt_wasmhost_run")
//! effect fn run(module: Bytes, args: List[String]) -> Result[Int, String]
//! ```
//!
//! The words, one per target:
//!
//! - `native`   the native build (`almide build`, `almide run`, `--target rust`),
//!   for every operating system
//! - `linux`    the native build for Linux, and no other native build
//!   (ADR-0044): a function over something only the Linux kernel has. `native`
//!   includes it
//! - `embedded` Almide's own wasm host: `almide run --target wasm`,
//!   `almide test --target wasm` (the matrix's `embedded` leg)
//! - `wasm`     every wasm target: Almide's host and every stock artifact
//!   (`almide build --target wasm` run by a stock runtime, the p3 component,
//!   `--target wasi`), so it includes `embedded`
//!
//! A function with no `@targets` exists on every target (`native, wasm`). A
//! call reached from a program built for a target outside the declared set is
//! refused before the program runs (E081, src/cli/wasm_compile.rs and
//! src/cli/native_extern_gate.rs), with [`Targets::reason`] as its reason.
//!
//! The same declaration sets what the stdlib inspection ledger and the test
//! coverage ledger require: evidence and tests on every declared target and
//! on none outside it (tests/stdlib_inspection_test.rs,
//! tests/stdlib_test_coverage_test.rs).
//!
//! `proofs/target-availability.toml` stays the record of what each leg
//! measures. A leg outside a declared set is refused, so the matrix has a row
//! for it on that leg, of the class `native-only-forever` or
//! `host-capability` (tests/declared_targets_test.rs checks the agreement).

/// The wasm targets a declaration includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wasm {
    /// No wasm target.
    None,
    /// Almide's own host only (`embedded`).
    Embedded,
    /// Every wasm target, Almide's host and the stock artifacts (`wasm`).
    All,
}

/// The native targets a declaration includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Native {
    /// No native target.
    None,
    /// The native build for Linux only (`linux`).
    Linux,
    /// The native build for every operating system (`native`).
    All,
}

impl Native {
    /// Whether the native build for the operating system `os` is included.
    /// `os` is spelled as `std::env::consts::OS` spells it.
    pub fn includes(self, os: &str) -> bool {
        match self {
            Native::None => false,
            Native::Linux => os == "linux",
            Native::All => true,
        }
    }
}

/// The targets a stdlib function exists on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Targets {
    pub native: Native,
    pub wasm: Wasm,
}

/// The words `@targets(...)` takes.
const WORDS: &str = "native, linux, embedded, wasm";

impl Targets {
    /// The default: every target.
    pub const ALL: Targets = Targets { native: Native::All, wasm: Wasm::All };

    /// Read the words of one `@targets(...)` declaration.
    pub fn parse<'a>(words: impl IntoIterator<Item = &'a str>) -> Result<Targets, String> {
        let mut out = Targets { native: Native::None, wasm: Wasm::None };
        let mut seen: Vec<&str> = Vec::new();
        for w in words {
            let w = w.trim();
            if seen.contains(&w) {
                return Err(format!("`@targets` names `{w}` twice"));
            }
            seen.push(w);
            match w {
                "native" => out.native = Native::All,
                "linux" => out.native = out.native.max(Native::Linux),
                "embedded" => out.wasm = out.wasm.max(Wasm::Embedded),
                "wasm" => out.wasm = Wasm::All,
                other => {
                    return Err(format!("`@targets` has no target `{other}`; it takes {}", WORDS));
                }
            }
        }
        if seen.is_empty() {
            return Err(format!("`@targets` names no target; it takes {}", WORDS));
        }
        if seen.contains(&"embedded") && seen.contains(&"wasm") {
            return Err("`@targets` names `embedded` and `wasm`; `wasm` already includes `embedded`".into());
        }
        if seen.contains(&"linux") && seen.contains(&"native") {
            return Err("`@targets` names `linux` and `native`; `native` already includes `linux`".into());
        }
        Ok(out)
    }

    /// Read the text between the parentheses of `@targets(...)`.
    pub fn parse_args(text: &str) -> Result<Targets, String> {
        Targets::parse(text.split(',').filter(|w| !w.trim().is_empty()))
    }

    pub fn is_all(&self) -> bool {
        *self == Targets::ALL
    }

    /// Whether the declaration includes the service leg `leg`: `native`, or
    /// one of the legs of proofs/target-availability.toml (`embedded`,
    /// `structural`, `stock-p1`, `p3-component`, `rustc-wasip1`). The native
    /// leg of a `linux` function is the native build for Linux: its tests and
    /// its inspection run there. Whether one native build may call it is
    /// [`Native::includes`].
    pub fn on_leg(&self, leg: &str) -> bool {
        match leg {
            "native" => self.native != Native::None,
            "embedded" => self.wasm != Wasm::None,
            _ => self.wasm == Wasm::All,
        }
    }

    /// The canonical spelling of the declaration: `native, embedded`.
    pub fn spelling(&self) -> String {
        let mut words = Vec::new();
        match self.native {
            Native::None => {}
            Native::Linux => words.push("linux"),
            Native::All => words.push("native"),
        }
        match self.wasm {
            Wasm::None => {}
            Wasm::Embedded => words.push("embedded"),
            Wasm::All => words.push("wasm"),
        }
        words.join(", ")
    }

    /// The reason a call of `key` is refused on a target outside the
    /// declaration.
    pub fn reason(&self, key: &str) -> String {
        const HOST: &str = "Almide's host (`almide run --target wasm`, `almide test --target wasm`)";
        match (self.native, self.wasm) {
            (Native::Linux, Wasm::None) => format!("`{key}` exists only on the native target for Linux"),
            (Native::Linux, Wasm::Embedded) => format!("`{key}` exists only on the native target for Linux and on {HOST}"),
            (Native::Linux, Wasm::All) => format!("`{key}` exists only on the native target for Linux and on the wasm targets"),
            (Native::All, Wasm::Embedded) => format!("`{key}` needs Almide's host: it runs on the native target and under {HOST}"),
            (Native::All, Wasm::None) => format!("`{key}` exists only on the native target"),
            (Native::None, Wasm::Embedded) => format!("`{key}` exists only on {HOST}"),
            (Native::None, Wasm::All) => format!("`{key}` exists only on the wasm targets"),
            (Native::All, Wasm::All) => format!("`{key}` exists on every target"),
            (Native::None, Wasm::None) => format!("`{key}` exists on no target"),
        }
    }

    /// The note under a refusal: where the declaration is written.
    pub fn note(&self, key: &str) -> String {
        let module = key.split('.').next().unwrap_or(key);
        format!("stdlib/{module}.almd declares it `@targets({})`", self.spelling())
    }
}

/// One stdlib function's declaration: its module, its name, and the
/// declaration as parsed (or why it does not parse).
pub(crate) type DeclaredTargets = (&'static str, String, Result<Targets, String>);

/// Every bundled stdlib function that declares `@targets(...)`, as
/// `(module, fn, declaration)`, read from the module sources the compiler
/// embeds: an attribute block, then the fn it annotates. A declaration that
/// does not parse keeps its error (`every_shipped_declaration_parses` pins
/// that each one the stdlib ships parses).
pub fn declared_stdlib_targets() -> &'static [DeclaredTargets] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<DeclaredTargets>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = Vec::new();
        for &module in super::BUNDLED_MODULES {
            if let Some(src) = super::bundled_source(module) {
                out.extend(declarations_in(src).into_iter().map(|(f, t)| (module, f, t)));
            }
        }
        out
    })
}

/// The `@targets(...)` declarations of one module source, by fn name.
pub fn declarations_in(src: &str) -> Vec<(String, Result<Targets, String>)> {
    let mut out = Vec::new();
    let mut pending: Option<Result<Targets, String>> = None;
    for line in src.lines() {
        let line = line.trim_start();
        let mark = line.strip_prefix("@targets").filter(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        if let Some(rest) = mark {
            pending = Some(match rest.trim().strip_prefix('(').and_then(|r| r.split_once(')')) {
                Some((args, _)) => Targets::parse_args(args),
                None => Err("`@targets` needs its targets in parentheses: `@targets(native)`".into()),
            });
        } else if line.starts_with('@') || line.starts_with("//") || line.is_empty() {
            // another attribute, a doc or comment line between the mark and its fn
        } else if let Some(decl) = pending.take() {
            let rest = ["pub ", "local ", "mod "].iter().find_map(|v| line.strip_prefix(v)).unwrap_or(line);
            let rest = rest.strip_prefix("effect ").unwrap_or(rest);
            if let Some(rest) = rest.strip_prefix("fn ") {
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    out.push((name, decl));
                }
            }
        }
    }
    out
}

/// The targets bundled `module.func` exists on: its `@targets(...)`, else
/// every target. A declaration that does not parse reads as every target
/// here; the compiler refuses the call with the parse error instead.
pub fn stdlib_fn_targets(module: &str, func: &str) -> Targets {
    declared_stdlib_targets()
        .iter()
        .find(|(m, f, _)| *m == module && f == func)
        .and_then(|(_, _, t)| t.clone().ok())
        .unwrap_or(Targets::ALL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_read_as_their_targets() {
        let t = Targets::parse_args("native, embedded").unwrap();
        assert_eq!(t, Targets { native: Native::All, wasm: Wasm::Embedded });
        assert!(t.on_leg("native") && t.on_leg("embedded"));
        for leg in ["structural", "stock-p1", "p3-component", "rustc-wasip1"] {
            assert!(!t.on_leg(leg), "{leg}");
        }
        let native = Targets::parse_args("native").unwrap();
        assert!(native.on_leg("native") && !native.on_leg("embedded") && !native.on_leg("stock-p1"));
        assert!(Targets::parse_args("wasm, native").unwrap().is_all());
        assert_eq!(Targets::parse_args("embedded").unwrap().spelling(), "embedded");
        assert_eq!(Targets::ALL.spelling(), "native, wasm");
    }

    #[test]
    fn linux_is_the_native_build_for_linux_alone() {
        let t = Targets::parse_args("linux").unwrap();
        assert_eq!(t, Targets { native: Native::Linux, wasm: Wasm::None });
        assert!(t.native.includes("linux") && !t.native.includes("macos") && !t.native.includes("windows") && !t.native.includes("android"));
        assert!(t.on_leg("native") && !t.on_leg("embedded") && !t.on_leg("rustc-wasip1"));
        assert_eq!(t.spelling(), "linux");
        assert_eq!(t.reason("linux.mount"), "`linux.mount` exists only on the native target for Linux");
        assert!(Targets::parse_args("native").unwrap().native.includes("macos"));
        assert!(!Targets::parse_args("wasm").unwrap().native.includes("linux"));
        assert_eq!(Targets::parse_args("linux, embedded").unwrap().spelling(), "linux, embedded");
        assert!(Targets::parse_args("native, linux").unwrap_err().contains("already includes `linux`"));
    }

    #[test]
    fn a_malformed_declaration_is_an_error() {
        assert!(Targets::parse_args("").is_err());
        assert!(Targets::parse_args("native, nativ").unwrap_err().contains("no target `nativ`"));
        assert!(Targets::parse_args("native, native").is_err());
        assert!(Targets::parse_args("embedded, wasm").is_err());
    }

    #[test]
    fn the_reasons_say_where_the_function_runs() {
        let host = Targets::parse_args("native, embedded").unwrap();
        assert!(host.reason("wasmhost.run").starts_with("`wasmhost.run` needs Almide's host"));
        let native = Targets::parse_args("native").unwrap();
        assert_eq!(native.reason("os.reap"), "`os.reap` exists only on the native target");
        assert_eq!(native.note("os.reap"), "stdlib/os.almd declares it `@targets(native)`");
    }

    #[test]
    fn a_declaration_annotates_the_fn_below_it() {
        let src = "/// doc\n@targets(native, embedded)\n@intrinsic(\"x\")\neffect fn run(a: Int) -> Int\n\nfn other() -> Int = 1\n@targets(native)\n// note\nfn only() -> Int = 2\n@targets native\nfn bad() -> Int = 3\n";
        let got = declarations_in(src);
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[0], ("run".into(), Ok(Targets { native: Native::All, wasm: Wasm::Embedded })));
        assert_eq!(got[1], ("only".into(), Ok(Targets { native: Native::All, wasm: Wasm::None })));
        assert!(got[2].1.is_err());
    }

    /// Every declaration the stdlib ships parses, and names a fn.
    #[test]
    fn every_shipped_declaration_parses() {
        for (m, f, t) in declared_stdlib_targets() {
            assert!(t.is_ok(), "{m}.{f}: {t:?}");
        }
        for &m in super::super::BUNDLED_MODULES {
            let src = super::super::bundled_source(m).unwrap_or("");
            let marks = src.lines().filter(|l| l.trim_start().starts_with("@targets")).count();
            assert_eq!(marks, declarations_in(src).len(), "{m}: a `@targets` annotates no fn");
        }
    }
}
