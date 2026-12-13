use almide_base::diagnostic::Diagnostic;
use almide_lang::ast;

/// Every attribute name the compiler reads somewhere. Adding an attribute
/// means adding it here — the list is what makes "unknown" mean anything.
///
/// Ordered by area so a reader can tell what each group is for; the lookup
/// is a linear scan over a handful of entries and never shows up in a
/// profile.
pub const KNOWN_ATTRS: &[&str] = &[
    "extern",
    "export",
    "intrinsic",
    "wasm_intrinsic",
    "inline_rust",
    "bounded",
    "sized_by",
    "mutating",
    "consume",
    "borrow_ref",
    "reuse",
    "appends",
    "writes_within",
    "reads_only",
    "implements",
    "specializes",
    "scalar_text",
    "value_op",
    "prim_op",
    "concurrent",
    "instance_closed",
    "instance_factory",
    "spread_record",
    "ordered",
    "pure",
    "category",
    "halts",
    "memory_unsafe",
    "region",
    "signals_process",
    "spawns_process",
    "fs_path",
    "env_name",
    "net_host",
    "net_url",
    "placed_by",
    "place_judge",
    "fs_reads",
    "fs_rooted",
    "fs_glob",
    "fs_temp",
    "fs_root",
    "fs_shm_dir",
    "input_sink",
    "header_write",
    "literal_media",
    "media_table",
    "media_owns",
    "script_capable",
    "store_name",
    "caller_package",
    "key_read",
    "key_overwrite",
    "targets",
    "schedule",
    "location",
    "derived",
    "codec_slots",
    "main",
    "deprecated",
    "dialect",
    "rewrite",
];

/// Attributes the grammar accepts and NO code reads.
///
/// Kept out of `KNOWN_ATTRS` so the distinction stays visible, and kept out
/// of the warning so the existing corpus is not noisy — but written down,
/// because "accepted and inert" is exactly the state this module exists to
/// make impossible to hold accidentally.
///
/// Currently empty. `@rewrite` sat here from this check's first corpus run
/// until almide#1450 corrected the record: the attribute has been read since
/// 6d2bee82f retired `MatrixFusionPass` for the egg saturation driver, and
/// 0fbfb6c29 added the reverse desugar generator — both at build time, so no
/// runtime code ever matches on the name.
pub const DECLARED_BUT_UNREAD: &[&str] = &[];

/// A declaration's `@targets(...)` read as the set of targets it exists on
/// (crates/almide-types `stdlib_info::targets`), `None` when it has none.
/// Each argument is one bare word; any other argument is part of the error.
pub fn declared_targets(attrs: &[ast::Attribute]) -> Option<Result<almide_lang::stdlib_info::targets::Targets, String>> {
    use ast::AttrValue;
    let attr = attrs.iter().find(|a| a.name.as_str() == "targets")?;
    let words: Vec<String> = attr
        .args
        .iter()
        .map(|a| {
            let value = match &a.value {
                AttrValue::Ident { name } => name.to_string(),
                AttrValue::String { value } => format!("\"{value}\""),
                AttrValue::Int { value } => value.to_string(),
                AttrValue::Bool { value } => value.to_string(),
            };
            match &a.name {
                Some(n) => format!("{n} = {value}"),
                None => value,
            }
        })
        .collect();
    Some(almide_lang::stdlib_info::targets::Targets::parse(words.iter().map(String::as_str)))
}

fn nearest(name: &str) -> Option<&'static str> {
    let mut best: Option<(usize, &'static str)> = None;
    for cand in KNOWN_ATTRS {
        let d = edit_distance(name, cand);
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, cand));
        }
    }
    best.filter(|(d, _)| *d * 3 <= name.len().max(3)).map(|(_, c)| c)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

pub fn check_attrs(attrs: &[ast::Attribute], diagnostics: &mut Vec<Diagnostic>) {
    for attr in attrs {
        let name = attr.name.as_str();
        if KNOWN_ATTRS.contains(&name) || DECLARED_BUT_UNREAD.contains(&name) {
            continue;
        }
        let hint = match nearest(name) {
            Some(c) => format!(
                "Did you mean `@{c}`? An attribute the compiler does not read is dropped, \
                 so nothing it was meant to do happens."
            ),
            None => format!(
                "Almide reads these attributes: {}. An attribute outside that list is dropped, \
                 so nothing it was meant to do happens.",
                KNOWN_ATTRS.join(", ")
            ),
        };
        let mut diag =
            Diagnostic::warning(format!("unknown attribute `@{name}`"), hint, format!("@{name}"))
                .with_code("E053");
        if let Some(s) = &attr.span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        diagnostics.push(diag);
    }
}

/// What the Codec derive does with a field: read it from input (`decode`),
/// write it to output (`encode`). The ONE declaration both derive halves and
/// the family gate read (`tests::the_codec_skip_family_is_complete`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodecFieldUse {
    pub decoded: bool,
    pub encoded: bool,
}

/// The Codec field-skip family {decode, encode} × {kept, skipped}: one row per
/// attribute. A field with none of these is decoded and encoded. The
/// intentional omission is the output-only cell (`@skip_encode`): hiding a
/// field from output is the `Secret[A]` type or a separate output type.
pub const CODEC_FIELD_SKIPS: &[(&str, CodecFieldUse)] = &[
    ("skip", CodecFieldUse { decoded: false, encoded: false }),
    ("skip_decode", CodecFieldUse { decoded: false, encoded: true }),
];

/// Every attribute name the compiler reads on a record field.
pub const KNOWN_FIELD_ATTRS: &[&str] = &[
    "builtin",
    "location",
    "skip",
    "skip_decode",
];

/// The derive's view of one field. `ALMIDE_CONTROL_IGNORE_SKIP_DECODE=1` is
/// the negative control of the #4108 matrix gate: it makes the derive read a
/// `@skip_decode` field from input again, which must flip the fixture's
/// `admin=false` cell to `admin=true` and fail it. Never set it otherwise.
pub(crate) fn codec_field_use(attrs: &[ast::Attribute]) -> CodecFieldUse {
    let ignore_skip_decode = almide_base::env::flag("ALMIDE_CONTROL_IGNORE_SKIP_DECODE");
    let mut out = CodecFieldUse { decoded: true, encoded: true };
    for a in attrs {
        if let Some((name, u)) = CODEC_FIELD_SKIPS.iter().find(|(n, _)| *n == a.name.as_str()) {
            if ignore_skip_decode && *name == "skip_decode" { continue; }
            out.decoded &= u.decoded;
            out.encoded &= u.encoded;
        }
    }
    out
}

fn field_attr_hint(attr: &ast::Attribute) -> Option<&'static str> {
    let arg_text: Vec<String> = attr.args.iter().map(|a| {
        let v = match &a.value {
            ast::AttrValue::String { value } => value.clone(),
            ast::AttrValue::Ident { name } => name.to_string(),
            _ => String::new(),
        };
        format!("{}{}", a.name.map(|n| n.to_string()).unwrap_or_default(), v)
    }).collect();
    let mentions = |s: &str| arg_text.iter().any(|t| t.contains(s));
    const USE_SKIP: &str = "Did you mean `@skip`? It keeps the field out of both `T.decode` and `T.encode`; the field needs a default (`= value`).";
    const USE_SKIP_DECODE: &str = "Did you mean `@skip_decode`? It keeps the field out of `T.decode` (input can never set it) and still writes it in `T.encode`; the field needs a default (`= value`).";
    const USE_SECRET: &str = "Almide hides a value with its TYPE, not a field attribute: write the field as `Secret[String]` (`import secret`); it prints as `Secret(***)` everywhere and `secret.reveal(x)` reads it.";
    match attr.name.as_str() {
        "serde" | "json" | "codec" if mentions("skip_deserializing") || mentions("skip_decode") => Some(USE_SKIP_DECODE),
        "serde" | "json" | "codec" if mentions("skip") || mentions("ignore") => Some(USE_SKIP),
        "json_ignore" | "jsonignore" | "transient" | "ignore" | "skip_serializing" | "exclude" | "omit" => Some(USE_SKIP),
        "skip_deserializing" | "readonly" | "read_only" | "skip_deserialize" | "no_decode" => Some(USE_SKIP_DECODE),
        "redact" | "redacted" | "sensitive" | "secret" | "private" | "hidden" | "mask" => Some(USE_SECRET),
        _ => None,
    }
}

/// E053 for a record field's attributes, plus E104 for a skip attribute on a
/// field without a default. `field` is the field's name, for the context line.
pub(crate) fn check_field_attrs(field: &ast::FieldType, diagnostics: &mut Vec<Diagnostic>) {
    for attr in &field.attrs {
        let name = attr.name.as_str();
        if KNOWN_FIELD_ATTRS.contains(&name) { continue; }
        let hint = match field_attr_hint(attr) {
            Some(h) => h.to_string(),
            None => {
                let close = KNOWN_FIELD_ATTRS.iter()
                    .map(|c| (edit_distance(name, c), *c))
                    .min()
                    .filter(|(d, _)| *d * 3 <= name.len().max(3));
                match close {
                    Some((_, c)) => format!("Did you mean `@{c}`? An attribute the compiler does not read on a record field would protect nothing."),
                    None => format!(
                        "A record field reads these attributes: {}. Any other attribute would protect nothing, so it is refused.",
                        KNOWN_FIELD_ATTRS.iter().map(|a| format!("@{a}")).collect::<Vec<_>>().join(", ")
                    ),
                }
            }
        };
        let mut diag = Diagnostic::error(
            format!("unknown attribute `@{name}` on record field '{}'", field.name),
            hint,
            format!("@{name} {}", field.name),
        ).with_code("E053");
        if let Some(s) = &attr.span { diag.line = Some(s.line); diag.col = Some(s.col); }
        diagnostics.push(diag);
    }
    if field.default.is_none()
        && let Some(attr) = field.attrs.iter().find(|a| CODEC_FIELD_SKIPS.iter().any(|(n, _)| *n == a.name.as_str()))
    {
        let name = attr.name.as_str();
        let mut diag = Diagnostic::error(
            format!("field '{}' is `@{name}` but has no default", field.name),
            format!(
                "A skipped field is never read from input, so `T.decode` needs a value for it. Give it one: `@{name} {}: <Type> = <default>`.",
                field.name
            ),
            format!("@{name} {}", field.name),
        ).with_code("E104");
        if let Some(s) = &attr.span { diag.line = Some(s.line); diag.col = Some(s.col); }
        diagnostics.push(diag);
    }
}

/// R4 of row 22 (C-435): on an INPUT type — `: Decode` and not `Encode` —
/// every field is input, so a field-skip attribute contradicts the
/// declaration: the field could never be set. E053, the field-attribute
/// family. `@skip` / `@skip_decode` stay for two-way types (C-428).
pub fn check_input_type_field_skips(type_name: &str, field: &ast::FieldType, diagnostics: &mut Vec<Diagnostic>) {
    let Some(attr) = field.attrs.iter().find(|a| CODEC_FIELD_SKIPS.iter().any(|(n, _)| *n == a.name.as_str())) else { return };
    let name = attr.name.as_str();
    let mut diag = Diagnostic::error(
        format!("field '{}' of input type '{type_name}' is `@{name}`, but every field of a `: Decode` type is input", field.name),
        format!(
            "An input type lists what the client may set. Move '{}' to the type you build from it, or declare '{type_name}' `: Codec` if it is also written out.",
            field.name
        ),
        format!("@{name} {}", field.name),
    ).with_code("E053");
    if let Some(s) = &attr.span { diag.line = Some(s.line); diag.col = Some(s.col); }
    diagnostics.push(diag);
}

/// Every record field an `ast::TypeExpr` declares: a record's own fields and
/// each variant case's record payload.
pub fn declared_fields(ty: &ast::TypeExpr) -> Vec<&ast::FieldType> {
    match ty {
        ast::TypeExpr::Record { fields } | ast::TypeExpr::OpenRecord { fields } => fields.iter().collect(),
        ast::TypeExpr::Variant { cases, .. } => cases.iter().flat_map(|c| match c {
            ast::VariantCase::Record { fields, .. } => fields.iter().collect::<Vec<_>>(),
            _ => Vec::new(),
        }).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_base::intern::sym;

    fn attrs(names: &[&str]) -> Vec<ast::Attribute> {
        names
            .iter()
            .map(|n| ast::Attribute { name: sym(n), args: vec![], span: None })
            .collect()
    }

    fn diags(names: &[&str]) -> Vec<Diagnostic> {
        let mut d = Vec::new();
        check_attrs(&attrs(names), &mut d);
        d
    }

    #[test]
    fn every_known_attribute_is_silent() {
        assert!(diags(KNOWN_ATTRS).is_empty(), "a known attribute must never warn");
    }

    #[test]
    fn every_stdlib_only_attribute_is_a_known_one() {
        for a in crate::check::STDLIB_ONLY_ATTRS {
            assert!(KNOWN_ATTRS.contains(a), "`@{a}` is refused outside the stdlib but is not in KNOWN_ATTRS");
        }
    }

    #[test]
    fn the_read_and_unread_vocabularies_are_disjoint() {
        for a in DECLARED_BUT_UNREAD {
            assert!(!KNOWN_ATTRS.contains(a), "`{a}` is in both vocabularies");
        }
        assert!(diags(DECLARED_BUT_UNREAD).is_empty(), "an accepted-but-inert attribute must not warn");
    }

    #[test]
    fn an_unknown_attribute_warns() {
        let d = diags(&["totally_made_up_thing"]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].code, Some("E053"));
    }

    #[test]
    fn a_near_miss_suggests_the_real_one() {
        let d = diags(&["deprecatd"]);
        assert_eq!(d.len(), 1);
        assert!(d[0].hint.contains("`@deprecated`"), "hint was: {}", d[0].hint);
    }

    fn suggests_nothing(name: &str) -> bool {
        !diags(&[name])[0].hint.contains("Did you mean")
    }

    #[test]
    fn a_distant_name_gets_the_vocabulary_not_a_guess() {
        assert!(suggests_nothing("qqqqqqqqqqqq"));
        assert!(diags(&["qqqqqqqqqqqq"])[0].hint.contains("deprecated"));
    }

    #[test]
    fn each_unknown_attribute_is_reported_once() {
        assert_eq!(diags(&["one_bogus", "another_bogus", "deprecated"]).len(), 2);
    }

    fn field(attrs: Vec<ast::Attribute>, has_default: bool) -> ast::FieldType {
        ast::FieldType {
            name: sym("is_admin"),
            ty: ast::TypeExpr::Simple { name: sym("Bool") },
            default: if has_default { Some(ast::Expr::new(ast::ExprId::default(), None, ast::ExprKind::Bool { value: false })) } else { None },
            alias: None,
            attrs,
            comments: vec![],
            trailing_comments: vec![],
        }
    }

    fn field_diags(attr: ast::Attribute, has_default: bool) -> Vec<Diagnostic> {
        let mut d = Vec::new();
        check_field_attrs(&field(vec![attr], has_default), &mut d);
        d
    }

    fn named(n: &str, args: &[&str]) -> ast::Attribute {
        ast::Attribute {
            name: sym(n),
            args: args.iter().map(|a| ast::AttrArg { name: None, value: ast::AttrValue::Ident { name: sym(a) } }).collect(),
            span: None,
        }
    }

    #[test]
    fn an_unknown_field_attribute_is_an_error_with_the_almide_spelling() {
        for a in KNOWN_FIELD_ATTRS { assert!(field_diags(named(a, &[]), true).is_empty(), "@{a}"); }
        for (n, args, want) in [
            ("serde", &["skip"][..], "`@skip`"), ("json_ignore", &[][..], "`@skip`"), ("transient", &[][..], "`@skip`"),
            ("serde", &["skip_deserializing"][..], "`@skip_decode`"), ("readonly", &[][..], "`@skip_decode`"),
            ("redact", &[][..], "Secret[String]"), ("sensitive", &[][..], "Secret[String]"), ("secret", &[][..], "Secret[String]"),
        ] {
            let d = field_diags(named(n, args), true);
            assert_eq!(d.len(), 1, "@{n}");
            assert_eq!(d[0].code, Some("E053"));
            assert!(matches!(d[0].level, almide_base::diagnostic::Level::Error), "@{n} must be an error");
            assert!(d[0].hint.contains(want), "@{n}: hint was {}", d[0].hint);
        }
    }

    #[test]
    fn a_skip_without_a_default_is_e104() {
        for (n, _) in CODEC_FIELD_SKIPS {
            let d = field_diags(named(n, &[]), false);
            assert_eq!(d.len(), 1);
            assert_eq!(d[0].code, Some("E104"));
            assert!(field_diags(named(n, &[]), true).is_empty());
        }
    }

}
