use crate::render_native::NTy;
use std::cell::RefCell;

#[derive(Clone, Debug, Default)]
pub(crate) struct RecDecl {
    pub name: String,
    /// Source types prove Rust structural equality preserves language equality.
    pub eq_safe: bool,
    /// A struct or enum whose fields all compare by their source types
    /// although Rust structural equality does not (a Float rides an i64 bit
    /// lane): how each case's fields compare, rendered as its own `impl PartialEq`.
    pub eq_fields: Option<Vec<Vec<FieldEq>>>,
    /// Source tuple fields establish the same lexicographic order as Rust.
    pub ord_safe: bool,
    pub fields: Vec<NTy>,
    /// Checked record field labels, in slot order; true marks a structural record.
    pub record_labels: Option<(bool, Vec<String>)>,
    pub cases: Option<Vec<(u32, Vec<NTy>)>>,
    /// A list type of generated or nested-list elements: `Vec<elem>`.
    pub list_of: Option<NTy>,
    /// A builtin with a fixed runtime spelling (`Bytes` is `Vec<u8>`, the v0
    /// runtime's own representation, so floor bodies take it as is).
    pub alias: Option<&'static str>,
    /// An enum's Default constructor: one whose aggregate fields are all
    /// finite without it, so `Default` terminates.
    pub default_tag: Option<u32>,
    /// An `Option` of a heap payload: `Option<payload>` (a scalar payload
    /// rides the `NTy::Opt` carrier and is never registered here).
    pub option_of: Option<NTy>,
    /// A `Result` outside the `NTy::Res` / `NTy::ResStr` carriers:
    /// `Result<ok, err>`. It has no `Default`, so no struct or enum holds one.
    pub result_of: Option<(NTy, NTy)>,
    /// A `Map[K, V]`: v0's runtime `AlmideMap<key, value>`, so the declared
    /// floor's map bodies take it as is.
    pub map_of: Option<(NTy, NTy)>,
    /// A `Set[A]`: v0's runtime `AlmideSet<elem>`, so the declared floor's
    /// set bodies take it as is.
    pub set_of: Option<NTy>,
    /// A checked callable signature. All closure values share the native
    /// environment representation; this identity retains their call types.
    pub closure_of: Option<(Vec<NTy>, Option<NTy>)>,
    /// A shared captured variable; cloning its handle preserves storage identity.
    pub cell_of: Option<NTy>,
}

pub(crate) fn is_lane_scalar(t: &almide_lang::types::Ty) -> bool {
    matches!(crate::lower::repr_of(t), Ok(crate::Repr::Scalar { .. }))
}

pub(crate) fn is_f64_scalar(t: &almide_lang::types::Ty) -> bool {
    matches!(t, almide_lang::types::Ty::Float | almide_lang::types::Ty::Float64)
}

pub(crate) fn is_matrix_ty(t: &almide_lang::types::Ty) -> bool {
    matches!(t, almide_lang::types::Ty::Matrix | almide_lang::types::Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
}

fn is_heap_carrier(t: &almide_lang::types::Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    let scalar = |t: &Ty| is_lane_scalar(t) || matches!(t, Ty::Unit);
    match t {
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => !scalar(&a[0]) && !matches!(a[0], Ty::Unit),
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
            !(matches!(a[1], Ty::String) && (scalar(&a[0]) || matches!(a[0], Ty::String)))
        }
        _ => false,
    }
}

pub(crate) fn map_kinds(i: u16) -> Option<(NTy, NTy)> {
    RECS.with(|r| r.borrow().get(i as usize).and_then(|d| d.map_of))
}

pub(crate) fn is_empty_collection(i: u16) -> bool {
    list_elem(i).is_some() || map_kinds(i).is_some() || set_elem(i).is_some()
}

pub(crate) fn set_elem(i: u16) -> Option<NTy> {
    RECS.with(|r| r.borrow().get(i as usize).and_then(|d| d.set_of))
}

pub(crate) fn is_native_set(t: &almide_lang::types::Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    matches!(t, Ty::Applied(TypeConstructorId::Set, a) if a.len() == 1 && (matches!(a[0], Ty::Float32 | Ty::Float | Ty::Bool) || native_set_element_type(&a[0]).is_ok()))
}

fn intern(same: &dyn Fn(&RecDecl) -> bool, decl: RecDecl) -> u16 {
    RECS.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(i) = r.iter().position(same) {
            return i as u16;
        }
        r.push(decl);
        (r.len() - 1) as u16
    })
}

pub(crate) fn set_type_of(e: NTy) -> u16 {
    intern(&|d| d.set_of == Some(e), RecDecl { name: format!("Set<{e:?}>"), set_of: Some(e), ..RecDecl::default() })
}

pub(crate) fn option_payload(i: u16) -> Option<NTy> {
    RECS.with(|r| r.borrow().get(i as usize).and_then(|d| d.option_of))
}

pub(crate) fn result_payloads(i: u16) -> Option<(NTy, NTy)> {
    RECS.with(|r| r.borrow().get(i as usize).and_then(|d| d.result_of))
}

include!("render_native_env_types.rs");

include!("render_native_defaults.rs");

pub(crate) const BYTES_KEY: &str = "Ty::Bytes";

pub(crate) fn is_scalar_instance(t: &almide_lang::types::Ty) -> bool {
    SCALAR_INSTANCES.with(|si| si.borrow().contains(&tuple_key(t)))
}

pub(crate) fn bytes_index() -> u16 {
    intern(&|d| d.name == BYTES_KEY, RecDecl { name: BYTES_KEY.into(), alias: Some("AlmideList<u8>"), ..RecDecl::default() })
}

pub(crate) fn runtime_type_index(t: crate::native_runtime_types::RuntimeType) -> u16 {
    intern(&|d| d.alias == Some(t.rust()), RecDecl {
        name: t.0.into(), alias: Some(t.rust()), ..RecDecl::default()
    })
}

pub(crate) fn runtime_type_of(i: u16) -> Option<crate::native_runtime_types::RuntimeType> {
    RECS.with(|r| {
        let r = r.borrow();
        let d = r.get(i as usize)?;
        let t = crate::native_runtime_types::RuntimeType::of(&d.name)?;
        (d.alias == Some(t.rust())).then_some(t)
    })
}

pub(crate) const VALUE_KEY: &str = "Ty::Value";

pub(crate) fn value_index() -> u16 {
    intern(&|d| d.name == VALUE_KEY, RecDecl { name: VALUE_KEY.into(), alias: Some("AlmideValue"), eq_safe: true, ..RecDecl::default() })
}

pub(crate) fn is_value(t: NTy) -> bool {
    matches!(t, NTy::Rec(i) | NTy::RecRef(i) if rec_index(VALUE_KEY) == Some(i))
}

pub(crate) const MATRIX_KEY: &str = "Ty::Matrix";

pub(crate) fn matrix_index() -> u16 {
    intern(&|d| d.name == MATRIX_KEY, RecDecl { name: MATRIX_KEY.into(), alias: Some("AlmideMatrix"), ..RecDecl::default() })
}

pub(crate) fn is_matrix(t: NTy) -> bool {
    matches!(t, NTy::Rec(i) | NTy::RecRef(i) if rec_index(MATRIX_KEY) == Some(i))
}

pub(crate) fn result_type_of(ok: NTy, err: NTy) -> u16 {
    intern(&|d| d.result_of == Some((ok, err)), RecDecl { name: format!("Result<{ok:?}, {err:?}>"), result_of: Some((ok, err)), ..RecDecl::default() })
}

thread_local! {
    static DECLARED_MAPS: std::cell::RefCell<std::collections::BTreeMap<crate::ValueId, u16>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

pub(crate) fn set_declared(m: std::collections::BTreeMap<crate::ValueId, u16>) {
    DECLARED_MAPS.with(|d| *d.borrow_mut() = m);
}

pub(crate) fn declared_map(v: crate::ValueId) -> Option<u16> {
    DECLARED_MAPS.with(|d| d.borrow().get(&v).copied())
}

pub(crate) fn map_type_of(key: NTy, value: NTy) -> u16 {
    intern(&|d| d.map_of == Some((key, value)), RecDecl { name: format!("Map<{key:?}, {value:?}>"), map_of: Some((key, value)), ..RecDecl::default() })
}

pub(crate) fn option_type_of(payload: NTy) -> u16 {
    intern(&|d| d.option_of == Some(payload), RecDecl { name: format!("Option<{payload:?}>"), option_of: Some(payload), ..RecDecl::default() })
}

pub(crate) fn list_type_of(e: NTy) -> u16 {
    intern(&|d| d.list_of == Some(e), RecDecl { name: format!("List<{e:?}>"), list_of: Some(e), ..RecDecl::default() })
}

pub(crate) fn slots_type_of(fields: &[NTy]) -> u16 {
    let name = format!("slots {fields:?}");
    intern(&|d| d.name == name, RecDecl { fields: fields.to_vec(), name: name.clone(), ..RecDecl::default() })
}

pub(crate) fn is_bytes(t: NTy) -> bool {
    matches!(t, NTy::Rec(i) | NTy::RecRef(i) if rec_index(BYTES_KEY) == Some(i))
}

type Inputs = (crate::lower::RecordLayouts, crate::lower::VariantLayouts, Vec<almide_lang::types::Ty>);

thread_local! {
    static SCALAR_INSTANCES: RefCell<std::collections::BTreeSet<String>> = const { RefCell::new(std::collections::BTreeSet::new()) };
    static RECS: RefCell<Vec<RecDecl>> = const { RefCell::new(Vec::new()) };
    static INPUTS: RefCell<Option<Inputs>> = const { RefCell::new(None) };
}

pub(crate) fn install_derived(
    layouts: &crate::lower::RecordLayouts,
    variants: &crate::lower::VariantLayouts,
    tuples: Vec<almide_lang::types::Ty>,
    region_names: std::collections::BTreeSet<String>,
) -> RecGuard {
    REGION_NAMES.with(|n| *n.borrow_mut() = region_names);
    let recs = derive_records(layouts, variants, &tuples);
    INPUTS.with(|i| *i.borrow_mut() = Some((layouts.clone(), variants.clone(), tuples)));
    install(recs)
}

pub(crate) fn extend_with(more: &[almide_lang::types::Ty]) {
    let recs = INPUTS.with(|i| {
        let mut i = i.borrow_mut();
        let (l, v, ts) = i.as_mut()?;
        let mut grew = false;
        for t in more {
            let mut found = Vec::new();
            collect_tuples(t, &mut found);
            for f in found {
                if !ts.contains(&f) {
                    ts.push(f);
                    grew = true;
                }
            }
        }
        grew.then(|| derive_records(l, v, ts))
    });
    if let Some(recs) = recs {
        RECS.with(|r| *r.borrow_mut() = recs);
    }
}

pub(crate) struct RecGuard;
impl Drop for RecGuard {
    fn drop(&mut self) {
        RECS.with(|r| r.borrow_mut().clear());
        INPUTS.with(|i| *i.borrow_mut() = None);
        SCALAR_INSTANCES.with(|si| si.borrow_mut().clear());
        REGION_NAMES.with(|n| n.borrow_mut().clear());
    }
}

pub(crate) fn install(recs: Vec<RecDecl>) -> RecGuard {
    CAPTURE_KINDS.with(|k| k.borrow_mut().clear());
    RECS.with(|r| *r.borrow_mut() = recs);
    RecGuard
}

pub(crate) fn rec_index(name: &str) -> Option<u16> {
    RECS.with(|r| r.borrow().iter().position(|d| d.name == name).map(|i| i as u16))
}

pub(crate) fn rec_field(i: u16, k: usize) -> Option<NTy> {
    RECS.with(|r| r.borrow().get(i as usize).filter(|d| d.cases.is_none() && d.list_of.is_none() && d.alias.is_none()).and_then(|d| d.fields.get(k).copied()))
}

pub(crate) fn all_scalar_struct(i: u16) -> bool {
    RECS.with(|r| {
        r.borrow().get(i as usize).is_some_and(|d| {
            d.cases.is_none() && d.list_of.is_none() && d.alias.is_none() && d.option_of.is_none() && d.result_of.is_none()
                && !d.fields.is_empty() && d.fields.iter().all(|f| *f == NTy::I64)
        })
    })
}

pub(crate) fn field_count(i: u16) -> usize {
    RECS.with(|r| r.borrow().get(i as usize).map_or(0, |d| d.fields.len()))
}

pub(crate) fn holds_no_closure(t: NTy) -> bool {
    fn go(t: NTy, seen: &mut std::collections::BTreeSet<u16>) -> bool {
        let (NTy::Rec(i) | NTy::RecRef(i)) = t else { return true };
        if !seen.insert(i) {
            return true;
        }
        let Some(d) = RECS.with(|r| r.borrow().get(i as usize).cloned()) else { return false };
        if d.closure_of.is_some() || d.cell_of.is_some() {
            return false;
        }
        let mut parts: Vec<NTy> = d.fields.clone();
        parts.extend(d.cases.iter().flatten().flat_map(|(_, p)| p.iter().copied()));
        parts.extend(d.list_of.into_iter().chain(d.option_of).chain(d.set_of));
        parts.extend(d.result_of.into_iter().chain(d.map_of).flat_map(|(a, b)| [a, b]));
        parts.into_iter().all(|p| go(p, seen))
    }
    go(t, &mut std::collections::BTreeSet::new())
}

pub(crate) fn list_elem(i: u16) -> Option<NTy> {
    RECS.with(|r| r.borrow().get(i as usize).and_then(|d| d.list_of))
}

pub(crate) fn enum_cases(i: u16) -> Option<Vec<(u32, Vec<NTy>)>> {
    RECS.with(|r| r.borrow().get(i as usize).and_then(|d| d.cases.clone()))
}

pub(crate) fn kind_suffix(t: NTy) -> String {
    match t {
        NTy::I64 => "i".into(),
        NTy::Str => "s".into(),
        NTy::Vec => "v".into(),
        NTy::VecStr => "vs".into(),
        NTy::Rec(j) => format!("r{j}"),
        _ => "x".into(),
    }
}

pub(crate) fn enum_slot_kinds(i: u16, k: usize) -> Vec<NTy> {
    let mut out: Vec<NTy> = Vec::new();
    for (_, fs) in enum_cases(i).unwrap_or_default() {
        if let Some(f) = k.checked_sub(1).and_then(|j| fs.get(j)) {
            if !out.contains(f) {
                out.push(*f);
            }
        }
    }
    out
}

pub(crate) fn enum_field_boxed(i: u16, f: NTy) -> bool {
    let NTy::Rec(j) = f else { return false };
    RECS.with(|r| {
        let r = r.borrow();
        let inline = |k: u16| -> Vec<u16> {
            let Some(d) = r.get(k as usize) else { return Vec::new() };
            let mut ks: Vec<NTy> = d.fields.clone();
            if let Some(cs) = &d.cases {
                ks.extend(cs.iter().flat_map(|(_, fs)| fs.iter().copied()));
            }
            ks.extend(d.option_of);
            if let Some((o, e)) = d.result_of {
                ks.extend([o, e]);
            }
            ks.into_iter().filter_map(|t| match t {
                NTy::Rec(x) => Some(x),
                _ => None,
            }).collect()
        };
        let mut stack = vec![j];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(k) = stack.pop() {
            if k == i {
                return true;
            }
            if seen.insert(k) {
                stack.extend(inline(k));
            }
        }
        false
    })
}

fn enum_field_ty(i: u16, f: &NTy) -> String {
    let boxed = if is_region(i) { "AlmideRgn" } else { "Box" };
    if enum_field_boxed(i, *f) { format!("{boxed}<{}>", owned_ty(*f)) } else { owned_ty(*f) }
}


fn enum_def(i: u16, d: &RecDecl, cases: &[(u32, Vec<NTy>)]) -> String {
    let n = struct_name(i);
    let derive = if is_region(i) { "Clone, Copy" } else if native_order_safe(i) { "Clone, PartialEq, Eq, PartialOrd, Ord" } else if d.eq_safe { "Clone, PartialEq" } else { "Clone" };
    let own: Vec<crate::render_native_spine_clone::Case> = cases.iter()
        .map(|(t, fs)| crate::render_native_spine_clone::Case { tag: *t, own_box: fs.iter().map(|f| *f == NTy::Rec(i) && enum_field_boxed(i, *f)).collect() })
        .collect();
    let spine = if is_region(i) { None } else { crate::render_native_spine_clone::clone_impl(&n, &own) };
    let derive = if spine.is_some() { derive.strip_prefix("Clone").unwrap_or(derive).trim_start_matches(", ") } else { derive };
    let attr = if derive.is_empty() { String::new() } else { format!("#[derive({derive})]\n") };
    let mut out = format!("/// variant `{}`\n{attr}enum {n} {{\n", d.name);
    for (t, fs) in cases {
        if fs.is_empty() {
            out.push_str(&format!("    C{t},\n"));
        } else {
            out.push_str(&format!("    C{t}({}),\n", fs.iter().map(|f| enum_field_ty(i, f)).collect::<Vec<_>>().join(", ")));
        }
    }
    out.push_str("}\n");
    out.push_str(spine.as_deref().unwrap_or(""));
    out.push_str(&source_eq_impl(i, d));
    let leaf = d.default_tag.unwrap_or(cases[0].0);
    if has_default(NTy::Rec(i)) {
        out.push_str(&format!("impl Default for {n} {{\n    fn default() -> Self {{ Self::with_tag({leaf}) }}\n}}\n"));
    }
    out.push_str(&format!("#[allow(unused_variables, unreachable_patterns)]\nimpl {n} {{\n"));
    out.push_str(&enum_tag_fns(i, cases));
    let width = cases.iter().map(|(_, fs)| fs.len()).max().unwrap_or(0);
    for k in 1..=width {
        for kind in enum_slot_kinds(i, k) {
            out.push_str(&enum_slot_fns(i, k, kind, cases));
        }
    }
    out.push_str("    fn from_slots(s: &[i64]) -> Self {\n        let mut v = Self::with_tag(s[0]);\n");
    for k in 1..=width {
        if enum_slot_kinds(i, k).contains(&NTy::I64) {
            out.push_str(&format!("        if s.len() > {k} {{ v.set_s{k}_i(s[{k}]); }}\n"));
        }
    }
    out.push_str("        v\n    }\n}\n\n");
    out
}

fn enum_tag_fns(i: u16, cases: &[(u32, Vec<NTy>)]) -> String {
    let mut out = String::new();
    let region = is_region(i);
    out.push_str("    fn with_tag(t: i64) -> Self {\n        match t {\n");
    for (t, fs) in cases {
        if !fs.iter().all(|f| has_default(*f)) { continue; }
        if fs.is_empty() {
            out.push_str(&format!("            {t} => Self::C{t},\n"));
        } else {
            let defs = fs
                .iter()
                .map(|f| if region && enum_field_boxed(i, *f) { "almide_rgn_alloc(Default::default())" } else { "Default::default()" })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("            {t} => Self::C{t}({defs}),\n"));
        }
    }
    out.push_str("            _ => { almide_abort(\"variant tag out of range\") }\n        }\n    }\n");
    out.push_str("    fn tag(&self) -> i64 {\n        match self {\n");
    for (t, fs) in cases {
        let pat = if fs.is_empty() { String::new() } else { "(..)".into() };
        out.push_str(&format!("            Self::C{t}{pat} => {t},\n"));
    }
    out.push_str("        }\n    }\n");
    out
}

fn slot_binds(len: usize, k: usize) -> String {
    let binds: Vec<String> = (0..len).map(|j| if j == k - 1 { "f".into() } else { "_".into() }).collect();
    binds.join(", ")
}

fn enum_slot_fns(i: u16, k: usize, kind: NTy, cases: &[(u32, Vec<NTy>)]) -> String {
    let mut out = String::new();
    let suf = kind_suffix(kind);
    let ty = owned_ty(kind);
    let mut get = format!("    fn s{k}_{suf}(&self) -> {ty} {{\n        match self {{\n");
    let mut set = format!("    fn set_s{k}_{suf}(&mut self, x: {ty}) {{\n        match self {{\n");
    for (t, fs) in cases {
        if fs.get(k - 1) != Some(&kind) {
            continue;
        }
        let pat = format!("Self::C{t}({})", slot_binds(fs.len(), k));
        let (rd, wr) = match kind {
            NTy::I64 => ("*f".to_string(), "*f = x".to_string()),
            NTy::Rec(_) if enum_field_boxed(i, kind) => ("(**f).clone()".to_string(), format!("*f = {}(x)", box_new(i))),
            _ => ("f.clone()".to_string(), "*f = x".to_string()),
        };
        get.push_str(&format!("            {pat} => {rd},\n"));
        set.push_str(&format!("            {pat} => {wr},\n"));
    }
    let absent = if has_default(kind) { "Default::default()" }
        else { "almide_abort(\"variant payload outside its case\")" };
    get.push_str(&format!("            _ => {absent},\n        }}\n    }}\n"));
    set.push_str("            _ => {}\n        }\n    }\n");
    out.push_str(&get);
    out.push_str(&set);
    if let Some(view) = match kind {
        NTy::Vec => Some("[i64]"),
        NTy::VecStr => Some("[AlmideString]"),
        _ => None,
    } {
        let mut get_ref = format!("    fn s{k}_{suf}_ref(&self) -> Option<&{view}> {{\n        match self {{\n");
        for (t, fs) in cases {
            if fs.get(k - 1) != Some(&kind) {
                continue;
            }
            get_ref.push_str(&format!("            Self::C{t}({}) => Some(&f[..]),\n", slot_binds(fs.len(), k)));
        }
        get_ref.push_str("            _ => None,\n        }\n    }\n");
        out.push_str(&get_ref);
    }
    if let NTy::Rec(_) = kind {
        let mut get_ref = format!("    fn s{k}_{suf}_ref(&self) -> Option<&{ty}> {{\n        match self {{\n");
        for (t, fs) in cases {
            if fs.get(k - 1) != Some(&kind) {
                continue;
            }
            let r = if enum_field_boxed(i, kind) { "&**f" } else { "f" };
            get_ref.push_str(&format!("            Self::C{t}({}) => Some({r}),\n", slot_binds(fs.len(), k)));
        }
        get_ref.push_str("            _ => None,\n        }\n    }\n");
        out.push_str(&get_ref);
        if has_default(kind) && !is_region(i) {
            let mut take = format!("    fn take_s{k}_{suf}(&mut self) -> {ty} {{\n        match self {{\n");
            for (t, fs) in cases {
                if fs.get(k - 1) != Some(&kind) {
                    continue;
                }
                let r = if enum_field_boxed(i, kind) { "&mut **f" } else { "f" };
                take.push_str(&format!("            Self::C{t}({}) => std::mem::take({r}),\n", slot_binds(fs.len(), k)));
            }
            take.push_str("            _ => Default::default(),\n        }\n    }\n");
            out.push_str(&take);
        }
    }
    out
}

pub(crate) fn struct_name(i: u16) -> String {
    format!("AlmdRec{i}")
}

pub(crate) fn owned_ty(t: NTy) -> String {
    match t {
        NTy::Never => "std::convert::Infallible".into(),
        NTy::I64 => "i64".into(),
        NTy::F64 => "f64".into(),
        NTy::F32 => "f32".into(),
        NTy::Bool => "bool".into(),
        NTy::Str | NTy::StrRef => "AlmideString".into(),
        NTy::Vec | NTy::VecRef => "AlmideList<i64>".into(),
        NTy::VecStr | NTy::VecStrRef => "AlmideList<AlmideString>".into(),
        NTy::Res => "Result<i64, AlmideString>".into(),
        NTy::Opt => "Option<i64>".into(),
        NTy::ResStr => "Result<AlmideString, AlmideString>".into(),
        NTy::Rec(i) | NTy::RecRef(i) => struct_name(i),
    }
}

pub(crate) fn runtime_default_impls() -> String {
    const IMPLS: [(&str, &str); 2] = [
        (VALUE_KEY, "impl Default for AlmideValue {\n    fn default() -> Self {\n        AlmideValue::Null\n    }\n}\n"),
        (MATRIX_KEY, "impl Default for AlmideMatrix {\n    fn default() -> Self {\n        AlmideMatrix { rows: 0, cols: 0, data: ::std::vec::Vec::new() }\n    }\n}\n"),
    ];
    RECS.with(|r| {
        let r = r.borrow();
        IMPLS.iter().filter(|(k, _)| r.iter().any(|d| d.name == *k)).map(|(_, i)| *i).collect()
    })
}

include!("render_native_defs.rs");
include!("render_native_key_encode.rs");
include!("render_native_deep_drop.rs");

pub(crate) fn tuple_key(t: &almide_lang::types::Ty) -> String {
    format!("{t:?}")
}

pub(crate) fn block_key(t: &almide_lang::types::Ty) -> String {
    match t {
        t if crate::lower::is_value_ty(t) => VALUE_KEY.to_string(),
        t if is_matrix_ty(t) => MATRIX_KEY.to_string(),
        almide_lang::types::Ty::Named(n, args) if args.is_empty() => n.as_str().to_string(),
        t => tuple_key(t),
    }
}

pub(crate) fn declared_kind(key: &str) -> Option<NTy> {
    use almide_lang::types::Ty;
    if let Some(kind) = declared_scalar_carriers().get(key) { return Some(*kind); }
    if key == block_key(&Ty::String) { return Some(NTy::Str); }
    if key == block_key(&Ty::Bytes) { return rec_index(BYTES_KEY).map(NTy::Rec); }
    for t in [Ty::Int, Ty::Float, Ty::Bool] {
        if key == block_key(&Ty::list(t)) { return Some(NTy::Vec); }
    }
    if key == block_key(&Ty::list(Ty::String)) { return Some(NTy::VecStr); }
    rec_index(key).map(NTy::Rec)
}

fn push_new(out: &mut Vec<almide_lang::types::Ty>, t: &almide_lang::types::Ty) {
    if !out.contains(t) {
        out.push(t.clone());
    }
}

pub(crate) fn collect_tuples(t: &almide_lang::types::Ty, out: &mut Vec<almide_lang::types::Ty>) {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    match t {
        Ty::Tuple(es) => {
            push_new(out, t);
            es.iter().for_each(|e| collect_tuples(e, out));
        }
        Ty::Record { fields } => {
            push_new(out, t);
            fields.iter().for_each(|(_, e)| collect_tuples(e, out));
        }
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => {
            if !(is_lane_scalar(&a[0]) || matches!(a[0], Ty::String)) && !out.contains(t) {
                out.push(t.clone());
            }
            a.iter().for_each(|e| collect_tuples(e, out));
        }
        Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2 && !matches!(a[0], Ty::Float) => {
            push_new(out, t);
            a.iter().for_each(|e| collect_tuples(e, out));
        }
        Ty::Applied(TypeConstructorId::Set, a) if a.len() == 1 => {
            push_new(out, t);
            if let Ty::Applied(_, a) = t { a.iter().for_each(|e| collect_tuples(e, out)); }
        }
        Ty::Applied(_, a) if is_heap_carrier(t) => {
            push_new(out, t);
            a.iter().for_each(|e| collect_tuples(e, out));
        }
        t if is_matrix_ty(t) => push_new(out, &Ty::Matrix),
        Ty::Applied(_, a) => a.iter().for_each(|e| collect_tuples(e, out)),
        Ty::Fn { params, ret, .. } => {
            push_new(out, t);
            params.iter().for_each(|p| collect_tuples(p, out));
            collect_tuples(ret, out);
        }
        Ty::Bytes | Ty::Matrix if !out.contains(t) => out.push(t.clone()),
        t if crate::lower::is_value_ty(t) => {
            push_new(out, t);
        }
        Ty::Named(n, args) if args.is_empty() && crate::native_runtime_types::RuntimeType::of(n.as_str()).is_some() => push_new(out, t),
        Ty::Named(_, args) if !args.is_empty() => {
            push_new(out, t);
            args.iter().for_each(|e| collect_tuples(e, out));
        }
        _ => {}
    }
}

fn bind_type_params(
    t: &almide_lang::types::Ty,
    b: &std::collections::HashMap<almide_lang::intern::Sym, almide_lang::types::Ty>,
) -> almide_lang::types::Ty {
    use almide_lang::types::Ty;
    match t {
        Ty::Named(n, a) if a.is_empty() && b.contains_key(n) => b[n].clone(),
        Ty::TypeVar(n) if b.contains_key(n) => b[n].clone(),
        _ => t.map_children(&|child| bind_type_params(child, b)),
    }
}

include!("render_native_rec_b.rs");

include!("render_native_rec_checkpoint.rs");

include!("render_native_eq.rs");
include!("render_native_order.rs");

include!("render_native_declared_carriers.rs");
