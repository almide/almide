/// Stdlib module registry: module names, UFCS resolution, bundled module list.
///
/// Pure data with no dependencies — shared by checker (main crate) and codegen.

/// All built-in stdlib module names (hardcoded in the compiler).
pub const STDLIB_MODULES: &[&str] = &[
    "string", "list", "int", "float", "bool", "bytes", "matrix", "fs", "env", "map",
    "json", "http", "process", "math", "random", "regex", "io", "result",
    "option", "datetime", "testing", "value", "set", "deque", "heap",
    "base64", "hex", "hash", "net", "url", "zlib",
    // Arbitrary-precision integers (R-L1-03). Never auto-imported: `import bigint`.
    "bigint",
    // Never auto-imported: `import secret` is the opt-in (#4107).
    "secret",
    // Cross-request state (ADR-0020 §4). Never auto-imported: `import kv`.
    "kv",
    // TOML documents read into a Value (#5124). Never auto-imported:
    // `import toml`, as for `json`.
    "toml",
    // What a WebAssembly binary is, read without compiling it (#5125).
    // Never auto-imported: `import wasm`.
    "wasm",
    // Running a WebAssembly guest (ADR-0043). Never auto-imported: `import wasmhost`.
    "wasmhost",
    // Sized numeric types (Stage 3 of the sized-numeric-types arc).
    // Each hosts its conversions (`int32.from(x)`, ...). Auto-imported
    // alongside `int` / `float` so users never need `import int32`.
    "int8", "int16", "int32", "int64",
    "uint8", "uint16", "uint32", "uint64",
    "float32", "float64",
];

/// Bundled stdlib modules written in Almide (.almd files embedded in the compiler binary).
pub const BUNDLED_MODULES: &[&str] = &[
    "args", "path", "list", "int", "base64", "hex", "hash", "float", "bool", "bytes",
    "math", "datetime", "value", "option", "result",
    "map", "set", "string", "deque", "heap",
    "env", "io", "random", "regex", "testing",
    "process", "fs", "http", "html", "json", "matrix", "net", "url", "zlib",
    // Raw addresses at the foreign-function boundary (R-ffi-01). Never
    // auto-imported: `import ffi` is the opt-in.
    "ffi",
    // Unix-domain sockets and shared memory (R-unix-01, #3853) and RFC 9562
    // identifiers (R-uuid-01). Never auto-imported.
    "unix", "uuid",
    // Arbitrary-precision integers (R-L1-03). Never auto-imported: `import bigint`.
    "bigint",
    // A value every renderer hides (#4107). Never auto-imported: a local
    // named `secret` is common exactly where the module is used, so the
    // `import secret` line is the visible opt-in.
    "secret",
    // Cross-request state for `http.serve` handlers (ADR-0020 §4, #2699).
    // Never auto-imported: `kv` is a common local name.
    "kv",
    // TOML documents read into a Value (#5124). Never auto-imported.
    "toml",
    // What a WebAssembly binary is (#5125). Never auto-imported.
    "wasm",
    // Running a WebAssembly guest (ADR-0043). Never auto-imported.
    "wasmhost",
    "int8", "int16", "int32", "int64",
    "uint8", "uint16", "uint32", "uint64",
    "float32", "float64",
    // The v1 primitive floor (raw memory + fd_write); v1 maps `prim.*` to MIR ops.
    "prim",
];

/// Tier-1 modules every file can reach without writing an `import`: the seed
/// of `almide-frontend::import_table::ImportTable::new`. Held here, beside
/// `AUTO_IMPORT_BUNDLED`, so every consumer of the auto-import surface — the
/// resolver, the import-hint derivation, and `almide fmt`'s import editor —
/// reads ONE list. The formatter used to carry its own eleven-name copy
/// "matching types/env.rs", a file that no longer existed; the copy lacked
/// `prim`.
///
/// `prim` is here so every STDLIB source reaches its floor without an import;
/// it is not user surface (#3025) — the checker refuses a `prim.*` reference
/// from any other source with E085 (`check/intrinsic_authority.rs`).
pub const TIER1_ALWAYS_ACCESSIBLE: &[&str] = &[
    "string", "int", "float", "list", "bytes", "matrix",
    "map", "set", "option", "result", "value", "prim",
];

/// Bundled modules that should be auto-imported (Tier 1 behavior).
/// Tier-1 stdlib modules with no bundled-Almide content (option, result, etc.)
/// are auto-imported via `TIER1_ALWAYS_ACCESSIBLE` above; this list is for
/// bundled `.almd` modules that need resolve-time loading. Auto-import is a
/// NAMING rule: a module here is loaded only when a loaded source reaches it
/// (`almide_frontend::bundled_reach`, #4071), never into every program.
pub const AUTO_IMPORT_BUNDLED: &[&str] = &[
    "list", "int", "float", "bool", "bytes",
    // Stdlib modules migrated from TOML to bundled `.almd` need
    // auto-import so their signatures and dispatch reach every file
    // without requiring a redundant `import <name>`. The set mirrors
    // the auto-import behavior the generated `stdlib_sigs` previously
    // provided.
    "math", "datetime", "value", "option", "result",
    "map", "set", "string", "deque", "heap",
    "int8", "int16", "int32", "int64",
    "uint8", "uint16", "uint32", "uint64",
    "float32", "float64",
    // env / io / random / regex / testing are NOT auto-imported —
    // users still need `import env` / `import io` etc. These bundled
    // modules exist so `@inline_rust` templates are discoverable when
    // the call site explicitly imports them; auto-import would bring
    // effect-surface helpers into every file unsolicited.
];

/// Nominal types backed by runtime Rust structs, owned by a stdlib module:
/// `(module, type name)`. They appear in the module's own signatures
/// (`http.serve(port, f: (HttpRequest) -> HttpResponse)`) but have no `type`
/// declaration anywhere, so without this registry a user ANNOTATION naming
/// one is an E029 — the docs advertise a type the writer cannot spell
/// (#1053). The checker accepts the bare and `module.`-qualified spellings
/// whenever the owner module is imported. Completeness is machine-checked:
/// `runtime_backed_types_matrix` (almide-frontend tests) asserts this list
/// covers exactly the undeclared nominal leaves of every bundled signature.
pub const RUNTIME_BACKED_TYPES: &[(&str, &str)] = &[
    ("http", "HttpRequest"),
    ("http", "HttpResponse"),
    // The in-flight call of `http.start` (#2631): a shared handle whose last
    // copy going away cancels the call.
    ("http", "HttpCall"),
];

/// The owning module of a runtime-backed nominal type, accepting the bare
/// (`HttpRequest`) and qualified (`http.HttpRequest`) spellings. `None` when
/// the name is not runtime-backed (the common case).
pub fn runtime_backed_type_owner(name: &str) -> Option<&'static str> {
    let bare = name.rsplit_once('.').map(|(_, b)| b).unwrap_or(name);
    let qualifier = name.rsplit_once('.').map(|(q, _)| q);
    RUNTIME_BACKED_TYPES.iter().find_map(|(module, ty)| {
        let qualifier_ok = qualifier.map_or(true, |q| q == *module);
        (*ty == bare && qualifier_ok).then_some(*module)
    })
}

/// The function that DISPLAYS a runtime-backed type (#4204):
/// `<module>.__<type_in_snake_case>_repr` (`http.__http_request_repr`),
/// derived from the type's `RUNTIME_BACKED_TYPES` row. The owner module
/// declares it beside the type's other operations; native implements it as the
/// runtime's `AlmideRepr` impl, and a self-hosted rep (`HttpRequest` is a
/// `List[String]` on wasm) shows that same text only through it, never through
/// the generic display of its carrier — the carrier holds what the repr hides
/// (every header value). The wasm display engine calls it whenever the module
/// declares and the self-host registry links one; `None` when `name` is not
/// runtime-backed.
pub fn runtime_backed_repr_surface(name: &str) -> Option<String> {
    runtime_backed_surface(name, "repr")
}

/// The function that COMPARES two values of a runtime-backed type (#4749):
/// `<module>.__<type_in_snake_case>_eq` (`http.__http_request_eq`), derived
/// from the row like [`runtime_backed_repr_surface`]. Native implements it as
/// the runtime struct's `PartialEq` — the `==` the other render emits — so the
/// certified render's `==` over such a value is that same comparison. The wasm
/// legs compare the self-hosted rep's carrier instead and never call it.
pub fn runtime_backed_eq_surface(name: &str) -> Option<String> {
    runtime_backed_surface(name, "eq")
}

/// `<module>.__<type_in_snake_case>_<op>` for a runtime-backed `name`.
fn runtime_backed_surface(name: &str, op: &str) -> Option<String> {
    let owner = runtime_backed_type_owner(name)?;
    let bare = name.rsplit_once('.').map(|(_, b)| b).unwrap_or(name);
    let mut snake = String::new();
    for (i, c) in bare.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            snake.push('_');
        }
        snake.push(c.to_ascii_lowercase());
    }
    Some(format!("{owner}.__{snake}_{op}"))
}

/// Is `module.func` the declared repr of one of `module`'s runtime-backed
/// types ([`runtime_backed_repr_surface`])? A repr reads its value and builds
/// text: it is pure whatever module declares it.
pub fn is_runtime_backed_repr(module: &str, func: &str) -> bool {
    is_runtime_backed_surface(module, func, runtime_backed_repr_surface)
}

/// Is `module.func` the declared equality of one of `module`'s runtime-backed
/// types ([`runtime_backed_eq_surface`])? It reads its two values: pure.
pub fn is_runtime_backed_eq(module: &str, func: &str) -> bool {
    is_runtime_backed_surface(module, func, runtime_backed_eq_surface)
}

fn is_runtime_backed_surface(module: &str, func: &str, surface: fn(&str) -> Option<String>) -> bool {
    RUNTIME_BACKED_TYPES.iter().any(|(m, ty)| {
        *m == module && surface(ty).is_some_and(|s| s.split_once('.').map(|(_, f)| f) == Some(func))
    })
}

/// Nominal type names a stdlib module OWNS, `(module, type name)`: the
/// builtin dynamic `Value`, every `RUNTIME_BACKED_TYPES` row, and every
/// `type` declared in a bundled module (`fs.FileStat`, `net.IpAddr`, …).
///
/// The checker gives a stdlib type its BARE name as its canonical identity
/// (`Ty::Named("Value")` is what every `json.*` / `value.*` signature
/// carries, and what the runtimes key on). A user declaration of one of
/// these names therefore cannot share that key: it takes the #433
/// module-qualified identity instead (`self.Value` in the entry program,
/// `m.Value` in module `m`), so `json.parse(..)` keeps returning the
/// builtin whatever the program declares (#1828 — before, the user's record
/// rebound the bare key and `json.parse("{}")!.n` type-checked, printing a
/// wrong value on wasm). Completeness is machine-checked:
/// `stdlib_owned_types_matrix` (tests/runtime_backed_types_matrix.rs)
/// asserts this list is exactly `Value` + the runtime-backed rows + the
/// bundled `type` declarations. The declared part is READ from the bundled
/// sources (a top-level `type` / `mod type` / `local type` line), never kept
/// as a list: a module that declares a type owns it the day it lands.
pub fn stdlib_owned_types() -> &'static [(&'static str, &'static str)] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out: Vec<(&'static str, &'static str)> = vec![("value", "Value")];
        out.extend(RUNTIME_BACKED_TYPES.iter().copied());
        for &module in BUNDLED_MODULES {
            let Some(src) = bundled_source(module) else { continue };
            for line in src.lines() {
                let decl = line.strip_prefix("mod ").or_else(|| line.strip_prefix("local ")).unwrap_or(line);
                let Some(rest) = decl.strip_prefix("type ") else { continue };
                let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
                let name = &rest[..end];
                if !name.is_empty() && !out.iter().any(|(m, t)| *m == module && *t == name) {
                    out.push((module, name));
                }
            }
        }
        out
    })
}

/// The owning module of a stdlib-owned nominal type, by BARE name — `None`
/// for a qualified spelling and for every name a stdlib module does not own
/// (the common case).
pub fn stdlib_owned_type_owner(name: &str) -> Option<&'static str> {
    stdlib_owned_types().iter().find_map(|(module, ty)| (*ty == name).then_some(*module))
}

/// The canonical identity of a stdlib-owned type spelled THROUGH its owning
/// module: `net.IpAddr` → `IpAddr`, the bare name the checker gives the type
/// and the key its bundled declaration registers under (see
/// [`stdlib_owned_types`]). Every other name is returned unchanged — a user
/// module's `m.IpAddr` stays `m.IpAddr`, a bare name stays bare (#4383).
pub fn stdlib_owned_type_key(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((module, bare)) if stdlib_owned_type_owner(bare) == Some(module) => bare,
        _ => name,
    }
}

/// The marker a built-in protocol requirement's name starts with when one
/// stdlib module declares SEVERAL types that satisfy it (`Close`: net's
/// `TcpStream`, `TcpListener` and `UdpSocket`; `HttpMessage`: http's request
/// and response). Such a requirement cannot be one module function of its own
/// name, so it resolves per conforming type ([`requirement_fn_name`]). Every
/// other requirement of a stdlib type is its module's function of the
/// requirement's own name (`bigint.add`, `int8.__trunc`).
pub const PER_TYPE_REQUIREMENT_PREFIX: &str = "__self_";

/// A bundled module that keeps state OUTSIDE its top-lets per `test` block
/// declares an `effect fn __almd_test_enter() -> Unit`; the test runner calls
/// it before every test (`almide_driver::test_runner`), and a test build
/// keeps it live in every module it loads (`bundled_reach::live`). `kv` is
/// the one today (ADR-0020 §4.4). Read off the module's own declaration:
/// neither side names a module.
pub const MODULE_TEST_ENTER_FN: &str = "__almd_test_enter";

/// The name a type declared OUTSIDE the stdlib writes for the protocol
/// requirement `method`: the requirement with its internal per-type marker
/// dropped (`__self_media_type` → `media_type`, `__self_close` → `close`), so
/// a package or an application meets `Body`, `Close` or `HttpMessage` with
/// plain names (`fn SafeSvg.media_type(self)`) and never writes `__self_`
/// (ADR-0032 Q24). The marker stays internal to the stdlib's own per-type
/// functions ([`requirement_fn_name`]). The one place the public spelling is
/// derived: the checker's conformance lookup and monomorphization call it.
pub fn requirement_public_name(method: &str) -> &str {
    method.strip_prefix(PER_TYPE_REQUIREMENT_PREFIX).unwrap_or(method)
}

/// The function of a stdlib type's module that satisfies the protocol
/// requirement `method` for `type_name` (bare or module-qualified): for a
/// per-type requirement `__<snake type>_<verb>` (`TcpStream` and `__self_read`
/// → `__tcp_stream_read`, `HttpRequest` and `__self_header` →
/// `__http_request_header`), else `method` itself. The one place the spelling
/// is derived: the checker's conformance check, monomorphization and the
/// conformance matrix gate all call it.
pub fn requirement_fn_name(type_name: &str, method: &str) -> String {
    let Some(verb) = method.strip_prefix(PER_TYPE_REQUIREMENT_PREFIX) else {
        return method.to_string();
    };
    let bare = type_name.rsplit_once('.').map_or(type_name, |(_, b)| b);
    let mut snake = String::new();
    let mut prev_lower = false;
    for c in bare.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            snake.push('_');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        snake.push(c.to_ascii_lowercase());
    }
    format!("__{}_{}", snake, verb)
}

/// Are `a` and `b` a stdlib-owned type's own BARE name and a USER scope's
/// declaration of that name (`Value` vs `self.Value` / `m.Value`, either
/// order)? Two different types that spell alike — never the same type, so
/// no bare-name leniency applies between them (#1828).
pub fn stdlib_type_vs_user_shadow(a: &str, b: &str) -> bool {
    let shadow_of = |bare: &str, qualified: &str| {
        !bare.contains('.')
            && stdlib_owned_type_owner(bare).is_some()
            && qualified.rsplit_once('.').is_some_and(|(p, base)| base == bare && !is_bundled_module(p))
    };
    shadow_of(a, b) || shadow_of(b, a)
}

/// The identity scope of an ENTRY-program declaration that shadows a
/// stdlib-owned type name (#1828): `type Value = { n: Int }` in the main
/// file is `self.Value`, the way a module `m`'s is `m.Value`. `self` is the
/// package self-reference keyword of `import`, so no user module is ever
/// registered under it and the key cannot collide with a real `mod.Type`;
/// it is not a bundled module, so every #433 consumer (link mangling,
/// codegen, wasm) treats the key as a user-module type.
pub const ROOT_TYPE_SCOPE: &str = "self";

/// A type's SOURCE spelling for display (`repr`): the entry program's
/// `self.Value` shows as the `Value` the file declares. Every other name is
/// returned as is.
pub fn strip_root_type_scope(name: &str) -> &str {
    name.strip_prefix(ROOT_TYPE_SCOPE)
        .and_then(|rest| rest.strip_prefix('.'))
        .unwrap_or(name)
}

/// #1075 → #1078: the dynamic surface used to have two module names for one
/// concept (`json.null` / `value.null`, `value.get` / `value.field`, …). After
/// one release of E040 warnings with a mechanical `almide fix` rewrite, the
/// aliases, the RETIRED_DYNAMIC_ALIASES table, the E040 checker, and the fix
/// rewrite were all dropped together. The end state — `value.*` is the DATA
/// MODEL, `json.*` is the FORMAT over it, no fn reachable under two module
/// names — is enforced by `tests/stdlib_namespace_gate_test.rs`.

/// Check if a module name is a hardcoded stdlib module.
pub fn is_stdlib_module(name: &str) -> bool {
    STDLIB_MODULES.contains(&name)
}

/// Check if a module name is a bundled .almd module.
pub fn is_bundled_module(name: &str) -> bool {
    BUNDLED_MODULES.contains(&name)
}

/// Check if a module name is any kind of stdlib (hardcoded or bundled).
pub fn is_any_stdlib(name: &str) -> bool {
    is_stdlib_module(name) || is_bundled_module(name)
}

/// Return the embedded source text of a bundled stdlib module.
///
/// The source strings live here (not in `almide-frontend::stdlib`) so
/// that every consumer — type checker, codegen passes, tooling — can
/// reach them without gaining a dep on the frontend crate.
///
/// Both downstream consumers (`almide-frontend::bundled_sigs` for
/// FnSig extraction, `almide-codegen::pass_stdlib_lowering` for
/// `@inline_rust` template extraction) feed the returned source into
/// `almide_syntax::parse_cached`, a process-wide AST cache. A single
/// parse per source pointer backs both views, so the FnSig table the
/// type checker queries and the templates codegen emits cannot drift
/// out of step as bundled `.almd` modules evolve.
pub fn bundled_source(name: &str) -> Option<&'static str> {
    bundled_source_core(name)
        .or_else(|| bundled_source_collections(name))
        .or_else(|| bundled_source_io(name))
        .or_else(|| bundled_source_sized_numeric(name))
}

fn bundled_source_core(name: &str) -> Option<&'static str> {
    match name {
        "args" => Some(crate::embedded::SRC_ARGS),
        "path" => Some(crate::embedded::SRC_PATH),
        "list" => Some(crate::embedded::SRC_LIST),
        "int" => Some(crate::embedded::SRC_INT),
        "base64" => Some(crate::embedded::SRC_BASE64),
        "hex" => Some(crate::embedded::SRC_HEX),
        "url" => Some(crate::embedded::SRC_URL),
        "hash" => Some(crate::embedded::SRC_HASH),
        "float" => Some(crate::embedded::SRC_FLOAT),
        "bool" => Some(crate::embedded::SRC_BOOL),
        "bytes" => Some(crate::embedded::SRC_BYTES),
        "value" => Some(crate::embedded::SRC_VALUE),
        "secret" => Some(crate::embedded::SRC_SECRET),
        _ => None,
    }
}

fn bundled_source_collections(name: &str) -> Option<&'static str> {
    match name {
        "option" => Some(crate::embedded::SRC_OPTION),
        "result" => Some(crate::embedded::SRC_RESULT),
        "map" => Some(crate::embedded::SRC_MAP),
        "set" => Some(crate::embedded::SRC_SET),
        "deque" => Some(crate::embedded::SRC_DEQUE),
        "heap" => Some(crate::embedded::SRC_HEAP),
        "string" => Some(crate::embedded::SRC_STRING),
        "env" => Some(crate::embedded::SRC_ENV),
        "io" => Some(crate::embedded::SRC_IO),
        "random" => Some(crate::embedded::SRC_RANDOM),
        "regex" => Some(crate::embedded::SRC_REGEX),
        "testing" => Some(crate::embedded::SRC_TESTING),
        _ => None,
    }
}

fn bundled_source_io(name: &str) -> Option<&'static str> {
    match name {
        "process" => Some(crate::embedded::SRC_PROCESS),
        "fs" => Some(crate::embedded::SRC_FS),
        "http" => Some(crate::embedded::SRC_HTTP),
        "html" => Some(crate::embedded::SRC_HTML),
        "json" => Some(crate::embedded::SRC_JSON),
        "toml" => Some(crate::embedded::SRC_TOML),
        "wasm" => Some(crate::embedded::SRC_WASM),
        "matrix" => Some(crate::embedded::SRC_MATRIX),
        "math" => Some(crate::embedded::SRC_MATH),
        "datetime" => Some(crate::embedded::SRC_DATETIME),
        _ => None,
    }
}

fn bundled_source_sized_numeric(name: &str) -> Option<&'static str> {
    match name {
        "int8" => Some(crate::embedded::SRC_INT8),
        "int16" => Some(crate::embedded::SRC_INT16),
        "int32" => Some(crate::embedded::SRC_INT32),
        "int64" => Some(crate::embedded::SRC_INT64),
        "uint8" => Some(crate::embedded::SRC_UINT8),
        "uint16" => Some(crate::embedded::SRC_UINT16),
        "uint32" => Some(crate::embedded::SRC_UINT32),
        "uint64" => Some(crate::embedded::SRC_UINT64),
        "float32" => Some(crate::embedded::SRC_FLOAT32),
        "float64" => Some(crate::embedded::SRC_FLOAT64),
        "net" => Some(crate::embedded::SRC_NET),
        "zlib" => Some(crate::embedded::SRC_ZLIB),
        "ffi" => Some(crate::embedded::SRC_FFI),
        "unix" => Some(crate::embedded::SRC_UNIX),
        "uuid" => Some(crate::embedded::SRC_UUID),
        "bigint" => Some(crate::embedded::SRC_BIGINT),
        "kv" => Some(crate::embedded::SRC_KV),
        "wasmhost" => Some(crate::embedded::SRC_WASMHOST),
        // The v1 primitive floor (raw memory + fd_write). v1 maps `prim.*` to MIR
        // primitive ops by module name; the @intrinsic symbols are v0 placeholders.
        "prim" => Some(crate::embedded::SRC_PRIM),
        _ => None,
    }
}

#[cfg(test)]
mod bundled_source_coverage {
    /// Every declared bundled module must actually carry a source. `html` sat in
    /// `BUNDLED_MODULES` with no `bundled_source` arm, so `almide compile html`
    /// reported "no bundled source wired in stdlib_info" for a module the binary
    /// was otherwise treating as bundled (#863). The two lists are hand-written
    /// and in different functions, so nothing but this test keeps them in step.
    #[test]
    fn every_bundled_module_has_a_source() {
        let missing: Vec<&str> = super::BUNDLED_MODULES
            .iter()
            .copied()
            .filter(|m| super::bundled_source(m).is_none())
            .collect();
        assert!(missing.is_empty(), "BUNDLED_MODULES with no bundled_source arm: {missing:?}");
    }
}

/// Resolve a method name to its stdlib module (for UFCS / dot syntax).
/// For ambiguous methods, returns the first candidate as default.
pub fn resolve_ufcs_module(method: &str) -> Option<&'static str> {
    let candidates = resolve_ufcs_candidates(method);
    candidates.first().copied()
}

/// Return all stdlib modules that contain a given method name.
pub fn resolve_ufcs_candidates(method: &str) -> Vec<&'static str> {
    let r = resolve_ufcs_exclusive(method);
    if !r.is_empty() {
        return r;
    }
    let r = resolve_ufcs_ambiguous(method);
    if !r.is_empty() {
        return r;
    }
    resolve_ufcs_sized_numeric(method)
}

/// Methods owned by exactly one stdlib module (or a small closed set of
/// module-native container methods: list/map/set, list/map).
fn resolve_ufcs_exclusive(method: &str) -> Vec<&'static str> {
    match method {
        // ── string-only ──
        "trim" | "split" | "pad_start"
        | "starts_with" | "ends_with"
        | "to_upper" | "to_lower" | "capitalize"
        | "replace" | "lines"
        | "repeat"
        | "is_digit" | "is_alpha" | "is_alphanumeric"
        | "is_whitespace" | "is_upper" | "is_lower"
        | "to_codepoint" | "from_codepoint"
        | "pad_end" | "trim_start" | "trim_end"
        | "strip_prefix" | "strip_suffix"
        | "replace_first" | "last_index_of" => vec!["string"],

        // ── list-only ──
        "enumerate"
        | "sort_by" | "unique" | "unique_by"
        | "chunk" | "sum" | "product"
        | "filter_map" | "take_while" | "drop_while"
        | "reduce" | "group_by"
        | "remove_at" | "find_index"
        | "scan" | "intersperse"
        | "dedup" | "zip_with"
        | "push" | "pop"
        | "window" => vec!["list"],

        // ── list + map + set ──
        "fold" | "any" | "all" => vec!["list", "map", "set"],

        // ── list + map ──
        "find" | "partition" | "update" => vec!["list", "map"],

        // ── map-only ──
        "keys" | "values" | "merge" => vec!["map"],

        // ── set-only ──
        "union" | "intersection" | "difference" | "symmetric_difference"
        | "is_subset" | "is_disjoint" => vec!["set"],

        // ── int-only ──
        // (`to_string` is NOT here: every sized-numeric module declares one,
        // so it belongs to the sized-numeric table below — see #893.)
        "to_hex"
        | "band" | "bor" | "bxor" | "bnot" | "bshl" | "bshr"
        | "wrap_add" | "wrap_mul" | "rotate_right" | "rotate_left" => vec!["int"],

        // ── float-only ──
        "to_fixed" | "round" | "floor" | "ceil"
        | "is_nan" | "is_infinite" => vec!["float"],

        // ── option-only ──
        "is_some" | "is_none" | "to_result" | "or_else" => vec!["option"],
        "to_list" => vec!["string", "map", "set", "option"],

        // ── result-only ──
        "map_err"
        | "is_ok" | "is_err"
        | "to_err_option" | "to_option" => vec!["result"],

        _ => vec![],
    }
}

/// Methods shared by more than one stdlib module where the caller's type
/// disambiguates (string/list overlap, numeric overlap, etc).
fn resolve_ufcs_ambiguous(method: &str) -> Vec<&'static str> {
    let r = resolve_ufcs_ambiguous_string_list(method);
    if !r.is_empty() {
        return r;
    }
    resolve_ufcs_ambiguous_container(method)
}

/// Ambiguous methods where the overlap is anchored on `string` and/or `list`
/// (plus their map/set siblings for the container-shaped ones).
fn resolve_ufcs_ambiguous_string_list(method: &str) -> Vec<&'static str> {
    match method {
        // ── ambiguous: string + list ──
        "first" | "last" => vec!["string", "list"],
        "take" | "drop" | "take_end" | "drop_end" => vec!["string", "list"],
        "reverse" => vec!["string", "list"],
        "index_of" => vec!["string", "list"],
        "join" => vec!["list"],
        "slice" => vec!["string", "list"],

        // ── ambiguous: string + list + map + set ──
        "len" => vec!["string", "list", "map", "set"],
        "length" => vec!["string", "list"],
        "contains" => vec!["string", "list", "map", "set"],
        "is_empty" => vec!["string", "list", "map", "set"],

        // ── ambiguous: string + list + map ──
        "count" => vec!["string", "list", "map"],

        _ => vec![],
    }
}

/// Ambiguous methods anchored on container/numeric overlaps (list+result+
/// option, list+map+set, int+float, ...) rather than on `string`.
fn resolve_ufcs_ambiguous_container(method: &str) -> Vec<&'static str> {
    match method {
        // ── ambiguous: list + result + option ──
        "flat_map" => vec!["list", "result", "option"],
        "unwrap_or" | "unwrap_or_else" => vec!["result", "option"],
        "flatten" | "zip" => vec!["list", "option"],

        // ── ambiguous: list + map + result + option ──
        "map" | "filter" => vec!["list", "map", "set", "result", "option"],

        // ── ambiguous: list + map + set ──
        "insert" => vec!["list", "set"],
        "clear" => vec!["list", "map", "set"],
        "remove" => vec!["map", "set"],

        // ── ambiguous: string + list + map ──
        "get" => vec!["string", "list", "map"],
        "set" => vec!["list", "map"],

        // ── ambiguous: list ──
        "swap" | "sort" | "min" | "max" => vec!["list"],

        // ── ambiguous: int + float ──
        "abs" | "clamp" | "sign" => vec!["int", "float"],

        _ => vec![],
    }
}

/// Methods every sized int / float module provides. The concrete module
/// (int32, uint8, float32, ...) is picked by the receiver's type at codegen
/// (`resolve_module_from_ty`).
fn resolve_ufcs_sized_numeric(method: &str) -> Vec<&'static str> {
    match method {
        // `to_string` (#893): every sized-numeric module declares one, and
        // the UFCS resolver reaches this table when `env.functions` has no
        // entry — which is the case for an embedder that hands the renderer a
        // bare source (no resolved bundled modules), so `big.to_string()`
        // reported "undefined method" through the API while the CLI, whose
        // resolver HAD registered the bundled signatures, accepted it. The
        // candidate list is only consulted after `builtin_module_for_type`
        // has already picked the ONE module for the receiver's type, so
        // listing them together cannot make a call ambiguous.
        "to_string" => vec![
            "int", "float",
            "int8", "int16", "int32", "int64",
            "uint8", "uint16", "uint32", "uint64",
            "float32", "float64",
        ],

        _ => vec![],
    }
}

/// The targets each stdlib fn exists on, declared by `@targets(...)` on the
/// fn in its module source (owner ruling 2026-12-09).
pub mod targets;

/// Every bundled stdlib fn declared `@ordered` (ADR-0024 D3): its effect on
/// process-local state could be read by a sibling fan arm, so a fan whose
/// arm reaches one runs its arms sequentially on every target. Derived from
/// the one declaration site, the attribute in the module's `.almd`, by a
/// text scan of the bundled sources (an attribute block, then the fn it
/// annotates); built once. The third field is the fn's `@intrinsic` runtime
/// symbol when it has one, because by the time codegen asks, such a call is
/// already a `RuntimeCall` of that symbol.
pub fn ordered_stdlib_fns() -> &'static [(&'static str, String, Option<String>)] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(&'static str, String, Option<String>)>> = OnceLock::new();
    TABLE.get_or_init(|| marked_stdlib_fns("@ordered"))
}

/// Every bundled stdlib fn declared `@memory_unsafe` (#4008, R-L0-45): it
/// reads or writes memory at a raw address, or hands out the address that
/// does, outside Almide's memory-safety guarantee — `ffi.*` and the deprecated
/// `bytes` raw-pointer spellings. `--profile critical` refuses a call to one
/// (E100), and an `effect fn` carrying it in a `Pure` effect module is
/// explained by it (its effect is memory, not a host capability).
pub fn memory_unsafe_stdlib_fns() -> &'static [(&'static str, String, Option<String>)] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(&'static str, String, Option<String>)>> = OnceLock::new();
    TABLE.get_or_init(|| marked_stdlib_fns("@memory_unsafe"))
}

/// True if `module.func` is a `@memory_unsafe` stdlib fn (#4008).
pub fn is_memory_unsafe_stdlib_fn(module: &str, func: &str) -> bool {
    memory_unsafe_stdlib_fns().iter().any(|(m, f, _)| *m == module && f == func)
}

/// The import that opts a source file into the `@memory_unsafe` surface
/// (#4043): outside the stdlib, a call to a `@memory_unsafe` fn is E100
/// unless the calling file writes `import ffi`. Never auto-imported, so the
/// import line is the one visible place a reader finds raw memory in a file.
pub const MEMORY_UNSAFE_OPT_IN: &str = "ffi";

/// The `ffi` module's bounds-checked memory view (ADR-0031 D1), declared in
/// stdlib/ffi.almd. An `@extern(c)` parameter of this type crosses as
/// (pointer, `size_t` length) and a wasm `@extern` one as (pointer, length);
/// a return of it needs `@region(len = …, release = "…")`.
pub const FFI_REGION_TYPE: &str = "Region";

/// The attribute that states a foreign Region's length and release function
/// on an `@extern` declaration (ADR-0031 D2, D6).
pub const REGION_ATTR: &str = "region";

/// Every bundled stdlib fn declared `@signals_process` (#4125): it starts no
/// child but signals or probes a pid, so `[permissions] proc` bounds it as the
/// `kill` command it used to run. Derived from the one declaration site.
pub fn signals_process_stdlib_fns() -> &'static [(&'static str, String, Option<String>)] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(&'static str, String, Option<String>)>> = OnceLock::new();
    TABLE.get_or_init(|| marked_stdlib_fns("@signals_process"))
}

/// True if `module.func` is a `@signals_process` stdlib fn (#4125).
pub fn is_signals_process_stdlib_fn(module: &str, func: &str) -> bool {
    signals_process_stdlib_fns().iter().any(|(m, f, _)| *m == module && f == func)
}

/// The bundled stdlib fns an attribute `mark` (`"@ordered"`) annotates, by a
/// text scan of the bundled sources (an attribute block, then the fn it
/// annotates), with each fn's `@intrinsic` runtime symbol when it has one.
fn marked_stdlib_fns(mark: &str) -> Vec<(&'static str, String, Option<String>)> {
    let mut out = Vec::new();
    for &module in BUNDLED_MODULES {
        let Some(src) = bundled_source(module) else { continue };
        if !src.contains(mark) {
            continue;
        }
        let mut pending = false;
        let mut intrinsic: Option<String> = None;
        for line in src.lines() {
            let line = line.trim_start();
            // `@ordered`, `@ordered(..)` — not a longer attribute name that
            // merely starts with the mark
            let marked = line
                .strip_prefix(mark)
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
            if marked {
                pending = true;
            } else if let Some(rest) = line.strip_prefix("@intrinsic(\"") {
                intrinsic = rest.split('"').next().map(str::to_string);
            } else if line.starts_with('@') || line.starts_with("///") {
                // another attribute or a doc line between the mark and its fn
            } else if pending {
                pending = false;
                // A module-private fn (`local fn`, `mod fn`) carries its mark too.
                let decl = line.strip_prefix("local ").or_else(|| line.strip_prefix("mod ")).unwrap_or(line);
                let decl = decl.strip_prefix("effect ").unwrap_or(decl);
                if let Some(rest) = decl.strip_prefix("fn ") {
                    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !name.is_empty() {
                        out.push((module, name, intrinsic.take()));
                    }
                }
                intrinsic = None;
            } else {
                intrinsic = None;
            }
        }
    }
    out
}

/// The effect-bearing declarations of a stdlib surface (#4855): an
/// `effect fn`, or a fn marked `@ordered`, `@memory_unsafe` or
/// `@signals_process`. A module whose source declares one of these does
/// something besides compute its result.
pub fn source_declares_effect(src: &str) -> bool {
    src.lines().any(|line| {
        let t = line.trim_start();
        let decl = t.strip_prefix("local ").or_else(|| t.strip_prefix("mod ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        let marked = ["@ordered", "@memory_unsafe", "@signals_process"].iter().any(|m| {
            t.strip_prefix(m).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        });
        decl.starts_with("effect fn ") || marked
    })
}

/// Does bundled `module`'s source declare an effect ([`source_declares_effect`])?
/// `None` when there is no bundled source to read (#4855): the caller that
/// needs "pure" treats that as not known, never as pure.
pub fn bundled_module_declares_effect(module: &str) -> Option<bool> {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(&'static str, bool)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        BUNDLED_MODULES
            .iter()
            .filter_map(|&m| bundled_source(m).map(|src| (m, source_declares_effect(src))))
            .collect()
    });
    table.iter().find(|(m, _)| *m == module).map(|(_, e)| *e)
}

/// True if `module.func` is an `@ordered` stdlib fn (ADR-0024 D3).
pub fn is_ordered_stdlib_fn(module: &str, func: &str) -> bool {
    ordered_stdlib_fns().iter().any(|(m, f, _)| *m == module && f == func)
}

/// True if the runtime symbol (`almide_rt_env___set`) is the declared
/// `@intrinsic` of an `@ordered` stdlib fn — the shape a lowered intrinsic call
/// has in codegen. A bodied fn's call symbol is not read here: codegen records
/// the fn it names where the symbol is minted (`minted_call_symbols`).
pub fn is_ordered_runtime_symbol(symbol: &str) -> bool {
    ordered_stdlib_fns().iter().any(|(_, _, i)| i.as_deref() == Some(symbol))
}

#[cfg(test)]
mod ordered_tests {
    #[test]
    fn the_ordered_table_is_the_d3_set() {
        let t = super::ordered_stdlib_fns();
        assert!(super::is_ordered_stdlib_fn("env", "set"));
        assert!(super::is_ordered_stdlib_fn("env", "remove"));
        assert!(super::is_ordered_stdlib_fn("fs", "write_text"));
        assert!(super::is_ordered_stdlib_fn("io", "read_line"));
        assert!(super::is_ordered_stdlib_fn("process", "start"));
        assert!(super::is_ordered_stdlib_fn("io", "read"));
        assert!(super::is_ordered_runtime_symbol("almide_rt_env___set"));
        assert!(!super::is_ordered_runtime_symbol("almide_rt_env_set"), "a bodied fn's minted symbol is not a declared intrinsic");
        assert!(super::is_ordered_runtime_symbol("almide_rt_process___os_start"));
        // A shared-memory file is state a sibling arm reads (#4618).
        assert!(super::is_ordered_stdlib_fn("unix", "shm_write"));
        assert!(super::is_ordered_stdlib_fn("unix", "shm_resize"));
        // reads, output and the clock are not ordered (D3), nor are sockets
        // between arms (#4618: ω, no ordering promise)
        assert!(!super::is_ordered_stdlib_fn("env", "get"));
        assert!(!super::is_ordered_stdlib_fn("env", "vars"));
        assert!(!super::is_ordered_stdlib_fn("fs", "read_text"));
        assert!(!super::is_ordered_stdlib_fn("io", "print"));
        assert!(!super::is_ordered_stdlib_fn("unix", "shm_read"));
        assert!(!super::is_ordered_stdlib_fn("unix", "connect"));
        assert!(!super::is_ordered_runtime_symbol("almide_rt_env_get"));
        // Every `kv` function that reads or writes a store is ordered, a read
        // included: it can observe a sibling arm's write (ADR-0020 §4).
        // Naming a store reaches nothing.
        for f in ["get", "set", "delete", "take", "update", "incr", "get_secret", "set_secret", "delete_secret", "take_secret", "update_secret"] {
            assert!(super::is_ordered_stdlib_fn("kv", f), "kv.{f}");
        }
        assert!(super::is_ordered_runtime_symbol("almide_rt_kv___commit"));
        assert!(!super::is_ordered_stdlib_fn("kv", "store"));
        assert!(!super::is_ordered_stdlib_fn("kv", "limits"));
        assert!(super::is_ordered_stdlib_fn("process", "run_code"));
        // A guest can write what its directories open to it (ADR-0043).
        assert!(super::is_ordered_stdlib_fn("wasmhost", "run"));
        assert!(super::is_ordered_stdlib_fn("wasmhost", "run_with"));
        assert!(super::is_ordered_stdlib_fn("wasmhost", "prepare"));
        assert!(super::is_ordered_stdlib_fn("wasmhost", "invoke"));
        assert!(super::is_ordered_stdlib_fn("wasmhost", "invoke_with"));
        assert!(super::is_ordered_stdlib_fn("wasmhost", "listen"));
        assert!(super::is_ordered_stdlib_fn("wasmhost", "serve"));
        assert!(super::is_ordered_runtime_symbol("almide_rt_wasmhost___os_run"));
        assert!(super::is_ordered_runtime_symbol("almide_rt_wasmhost___os_run_with"));
        // A child started with bytes on its stdin, a detached child that
        // appends to its log (#5129, #5128), and an append that waits for the
        // disk (#5132) write state a sibling arm can observe.
        assert!(super::is_ordered_stdlib_fn("process", "output_bytes"));
        assert!(super::is_ordered_stdlib_fn("process", "spawn_detached"));
        assert!(super::is_ordered_runtime_symbol("almide_rt_process___os_output_bytes"));
        assert!(super::is_ordered_runtime_symbol("almide_rt_process___os_spawn_detached"));
        assert!(super::is_ordered_stdlib_fn("fs", "append_text_synced"));
        assert_eq!(t.len(), 70, "{t:?}");
    }

    #[test]
    fn the_memory_unsafe_table_is_the_ffi_surface() {
        let mut t: Vec<String> = super::memory_unsafe_stdlib_fns().iter().map(|(m, f, _)| format!("{m}.{f}")).collect();
        t.sort();
        assert_eq!(
            t,
            [
                "ffi.__address", "ffi.__block", "ffi.__block_load", "ffi.__block_store",
                "ffi.__export_view", "ffi.__lend", "ffi.__load", "ffi.__store",
                "ffi.alloc", "ffi.is_writable", "ffi.len", "ffi.read", "ffi.region", "ffi.slice", "ffi.to_bytes", "ffi.write",
            ]
        );
        assert!(!super::is_memory_unsafe_stdlib_fn("bytes", "get"));
    }

    /// A per-type requirement names its type in snake case; any other
    /// requirement is the module function of its own name.
    #[test]
    fn a_per_type_requirement_names_its_type() {
        assert_eq!(super::requirement_fn_name("TcpStream", "__self_read"), "__tcp_stream_read");
        assert_eq!(super::requirement_fn_name("net.UdpSocket", "__self_close"), "__udp_socket_close");
        assert_eq!(super::requirement_fn_name("HttpRequest", "__self_set_body_bytes"), "__http_request_set_body_bytes");
        assert_eq!(super::requirement_fn_name("Fd", "__self_write"), "__fd_write");
        assert_eq!(super::requirement_fn_name("BigInt", "add"), "add");
        assert_eq!(super::requirement_fn_name("Int8", "__trunc"), "__trunc");
    }

    /// #4043: the opt-in is an import a file must WRITE — a module every file
    /// sees without one would make the gate vacuous.
    #[test]
    fn the_memory_unsafe_opt_in_is_never_auto_imported() {
        let m = super::MEMORY_UNSAFE_OPT_IN;
        assert!(!super::TIER1_ALWAYS_ACCESSIBLE.contains(&m));
        assert!(!super::AUTO_IMPORT_BUNDLED.contains(&m));
        assert!(super::memory_unsafe_stdlib_fns().iter().any(|(module, _, _)| *module == m));
    }
}
