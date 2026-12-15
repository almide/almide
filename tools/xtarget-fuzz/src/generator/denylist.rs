/// The denied surface, named so every entry documents *why* it is denied.
pub struct NamedDenylist;

const DENIED_MODULES: &[&str] = &[
    "fs",
    "process",
    "http",
    "net",
    "io",
    "env",
    "clock",
    "random",
];

const NONDETERMINISTIC_FUNCTIONS: &[(&str, &str)] = &[
    ("list", "sample"),
    ("fan", "min"),
    ("fan", "timeout"),
    ("datetime", "now"),
    ("datetime", "now_ms"),
    ("datetime", "monotonic_ns"),
    ("env", "cwd"),
    ("env", "os"),
    ("fs", "temp_dir"),
    ("env", "sleep_ms"),
    ("fs", "create_temp_dir"),
    ("fs", "create_temp_file"),
];

const HOST_ADDRESS_FUNCTIONS: &[(&str, &str)] = &[];

#[cfg(test)]
const ADDRESS_UNIT_PINNED_BY_CONTRACT: &[(&str, &str, &str)] = &[];

const NONDETERMINISTIC_TOKENS: &[&str] = &["shuffle", "sample"];

impl NamedDenylist {
    /// `true` if `(module, func)` is a denied nondeterministic function.
    pub fn is_denied_function(module: &str, func: &str) -> bool {
        NONDETERMINISTIC_FUNCTIONS
            .iter()
            .chain(HOST_ADDRESS_FUNCTIONS)
            .any(|(m, f)| *m == module && *f == func)
    }

    /// Screen a corpus file's **source text** for any reference to the
    /// denied surface. Returns the first matched surface name (for a
    /// triage log) or `None` if the file is clean.
    ///
    /// The match is on call-prefix form `module.` so an effectful module
    /// used as a *receiver* (`fs.read_text(…)`, `http.serve(…)`,
    /// `fan.timeout(…)`) is caught, while an incidental substring in a
    /// comment or string literal that is not a call prefix is not. The
    /// bare nondeterministic tokens are matched on a word boundary to
    /// catch method-call / re-export forms.
    pub fn source_references_denied_surface(src: &str) -> Option<&'static str> {
        for &m in DENIED_MODULES {
            if contains_call_prefix(src, m) {
                return Some(m);
            }
        }
        for &(m, f) in NONDETERMINISTIC_FUNCTIONS {
            if !DENIED_MODULES.contains(&m) && contains_token_call(src, &format!("{m}.{f}")) {
                return Some(m);
            }
        }
        for &tok in NONDETERMINISTIC_TOKENS {
            if contains_word(src, tok) {
                return Some(tok);
            }
        }
        for &(_, f) in HOST_ADDRESS_FUNCTIONS {
            if contains_word(src, f) {
                return Some(f);
            }
        }
        None
    }
}

fn contains_call_prefix(src: &str, module: &str) -> bool {
    let needle = format!("{module}.");
    let bytes = src.as_bytes();
    let mut from = 0;
    while let Some(rel) = src[from..].find(&needle) {
        let at = from + rel;
        let after = at + needle.len();
        let ok_left = at == 0 || !is_ident_byte(bytes[at - 1]);
        let ok_right = bytes.get(after).is_some_and(|&b| is_ident_start_byte(b));
        if ok_left && ok_right {
            return true;
        }
        from = at + 1;
    }
    false
}

fn contains_token_call(src: &str, prefix: &str) -> bool {
    let needle = format!("{prefix}(");
    let bytes = src.as_bytes();
    let mut from = 0;
    while let Some(rel) = src[from..].find(&needle) {
        let at = from + rel;
        let ok_left = at == 0 || !is_ident_byte(bytes[at - 1]);
        if ok_left {
            return true;
        }
        from = at + 1;
    }
    false
}

fn contains_word(src: &str, tok: &str) -> bool {
    let bytes = src.as_bytes();
    let mut from = 0;
    while let Some(rel) = src[from..].find(tok) {
        let at = from + rel;
        let end = at + tok.len();
        let ok_left = at == 0 || !is_ident_byte(bytes[at - 1]);
        let ok_right = end >= bytes.len() || !is_ident_byte(bytes[end]);
        if ok_left && ok_right {
            return true;
        }
        from = at + 1;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_effectful_call_prefixes() {
        assert!(NamedDenylist::source_references_denied_surface("fs.read_text(p)").is_some());
        assert!(NamedDenylist::source_references_denied_surface("http.serve(3000, h)").is_some());
        assert!(NamedDenylist::source_references_denied_surface("process.exec(c)").is_some());
        assert!(NamedDenylist::source_references_denied_surface("net.connect(a)").is_some());
        assert!(NamedDenylist::source_references_denied_surface("env.get(\"X\")").is_some());
        assert!(NamedDenylist::source_references_denied_surface("datetime.now()").is_some());
        assert!(NamedDenylist::source_references_denied_surface("random.int(0, 9)").is_some());
        assert!(
            NamedDenylist::source_references_denied_surface("datetime.monotonic_ns()").is_some()
        );
        assert!(NamedDenylist::source_references_denied_surface("datetime.year(0)").is_none());
    }

    #[test]
    fn denies_nondeterministic_functions_and_tokens() {
        assert!(NamedDenylist::source_references_denied_surface("xs.shuffle()").is_some());
        assert!(NamedDenylist::source_references_denied_surface("xs.sample(3)").is_some());
        assert!(NamedDenylist::source_references_denied_surface("fan.timeout(100, t)").is_some());
        assert!(NamedDenylist::source_references_denied_surface("fan.min(a, b)").is_some());
    }

    #[test]
    fn allows_clean_and_deterministic_surface() {
        assert!(NamedDenylist::source_references_denied_surface(
            "let r = string.to_upper(\"hi\")\nlist.map(xs, f)"
        )
        .is_none());
        assert!(NamedDenylist::source_references_denied_surface("fan.map(xs, f)").is_none());
        assert!(NamedDenylist::source_references_denied_surface("fan { a(); b() }").is_none());
        assert!(
            NamedDenylist::source_references_denied_surface("let prefs = 1\nreshuffled").is_none()
        );
        assert!(NamedDenylist::source_references_denied_surface("let fsx = io_free()").is_none());
        assert!(NamedDenylist::source_references_denied_surface(
            "// the Nth in a process. Then continue.\nlet r = list.map(xs, f)"
        )
        .is_none());
    }

    #[test]
    fn function_predicate_agrees_with_table() {
        assert!(NamedDenylist::is_denied_function("list", "sample"));
        assert!(!NamedDenylist::is_denied_function("list", "map"));
    }

    #[test]
    fn address_unit_matrix_matches_the_semantics_manifest() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/stdlib/semantics-manifest.toml"
        );
        let text = std::fs::read_to_string(path).expect("read semantics-manifest.toml");
        let mut manifest: Vec<(String, String)> = Vec::new();
        let (mut module, mut name) = (String::new(), String::new());
        let mut fns_parsed = 0usize;
        for line in text.lines().map(str::trim) {
            if let Some(m) = line
                .strip_prefix("[[")
                .and_then(|l| l.strip_suffix(".fn]]"))
            {
                module = m.to_string();
                name.clear();
            } else if let Some(n) = line
                .strip_prefix("name = \"")
                .and_then(|l| l.strip_suffix('"'))
            {
                name = n.to_string();
                fns_parsed += 1;
            } else if line == "index_unit = \"address\"" {
                manifest.push((module.clone(), name.clone()));
            }
        }
        let mut tables: Vec<(String, String)> = HOST_ADDRESS_FUNCTIONS
            .iter()
            .map(|&(m, f)| (m, f))
            .chain(
                ADDRESS_UNIT_PINNED_BY_CONTRACT
                    .iter()
                    .map(|&(m, f, _)| (m, f)),
            )
            .map(|(m, f)| (m.to_string(), f.to_string()))
            .collect();
        manifest.sort();
        tables.sort();
        assert!(fns_parsed > 0, "no fn parsed from {path}");
        assert_eq!(
            manifest, tables,
            "address-unit fns vs HOST_ADDRESS_FUNCTIONS + ADDRESS_UNIT_PINNED_BY_CONTRACT"
        );
    }
}

/// Known open issue #4758: an ordering behind a generic wrapper with no
/// declared bound. `deque.max[A]` (`= list.max(to_list(d))`) and the heap's
/// natural order (`heap.__natural[A]`) pass `almide check` at an element type
/// with no order (`Set`, `Secret`, a `Heap`, a `Result`), and the native build
/// then fails with E0277 while wasm walls. That is #4758's finding, not
/// the function a campaign is focused on, so until #4758 closes:
/// - a `Heap[A]` holds only an ordered `A` ([`issue_4758_ord_elem`]): every
///   heap carries the natural comparator, whatever op touches it;
/// - each deque op that orders a type variable ([`ISSUE_4758_ORDERED_VARS`])
///   takes only an ordered type there.
///
/// REMOVE this block (and its two call sites, `sig_type.rs`'s Heap arm and
/// `catalogue.rs`'s bound) when #4758 closes.
pub const ISSUE_4758_ORDERED_VARS: &[(&str, &str)] = &[
    ("deque.max", "A"),
    ("deque.min", "A"),
    ("deque.sort", "A"),
    ("deque.max_by", "K"),
    ("deque.min_by", "K"),
    ("deque.sort_by", "B"),
    ("heap.new_by", "K"),
];

/// #4758: the scalars every leg orders, the ones an ordered variable takes.
pub fn issue_4758_ordered_types() -> Vec<super::types::GenType> {
    use super::types::GenType;
    vec![GenType::Int, GenType::String, GenType::Bool, GenType::Float]
}

/// #4758: `g` has an order the checker would also demand of `list.max`
/// (E030): a scalar, or a list / option / pair of non-Float scalars.
pub fn issue_4758_ord_elem(g: &super::types::GenType) -> bool {
    use super::types::GenType;
    let scalar = |t: &GenType| match t {
        GenType::Int | GenType::String | GenType::Bool => true,
        GenType::Sized(n) => !n.starts_with("Float"),
        _ => false,
    };
    match g {
        GenType::Float => true,
        GenType::List(e) | GenType::Option(e) => scalar(e),
        GenType::Tuple2(a, b) => scalar(a) && scalar(b),
        t => scalar(t),
    }
}
