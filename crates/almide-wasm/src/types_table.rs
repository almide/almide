//! User-type table: records and variants resolved to packed layouts.

use std::cell::RefCell;
use std::collections::HashMap;

use almide_ir::{IrProgram, IrTypeDecl, IrTypeDeclKind, IrVariantKind};
use almide_base::intern::Sym;
use almide_types::types::Ty;

use crate::ty::slice_ty_of;
use crate::{ETy, SliceTy};

// ── user-type table ─────────────────────────────────────────────────────

#[derive(Clone)]
pub(crate) struct FieldInfo {
    pub(crate) name: String,
    pub(crate) ty: SliceTy,
    /// Payload-relative offset (records) — variant case fields already
    /// include the SUM_FIELD shift.
    pub(crate) offset: u32,
    /// The decl's default expression (records only): a literal omitting
    /// the field lowers this instead of refusing.
    pub(crate) default: Option<std::rc::Rc<almide_ir::IrExpr>>,
    /// The field's declared IR type (after generic substitution), kept for
    /// DISPLAY only: a Float32 rides the Float slot, but prints its own
    /// shortest binary32 digits (C-372) — the slot type cannot tell them apart.
    pub(crate) ir: Option<Ty>,
}

#[derive(Clone)]
pub(crate) struct RecordDef {
    pub(crate) fields: Vec<FieldInfo>,
    pub(crate) size: u32,
}

#[derive(Clone)]
pub(crate) struct CaseDef {
    pub(crate) name: String,
    pub(crate) tag: u32,
    pub(crate) fields: Vec<FieldInfo>,
    pub(crate) size: u32,
}

#[derive(Clone)]
pub(crate) struct VariantDef {
    pub(crate) cases: Vec<CaseDef>,
}

#[derive(Clone)]
pub(crate) enum NamedDef {
    Record(RecordDef),
    Variant(VariantDef),
    /// Declared but outside the slice (generic, record-shaped case,
    /// unmappable field): NAME-resolvable so other layouts can hold a
    /// slot for it (every composite field is an i32 address — a slot
    /// never needs the pointee's layout), but every USE refuses.
    Excluded,
}

pub(crate) struct TypeTable {
    pub(crate) by_name: HashMap<String, u32>,
    pub(crate) defs: RefCell<Vec<NamedDef>>,
    /// Generic declarations kept whole for on-demand monomorph
    /// instantiation; instances are indexed by (name, resolved args).
    generic_decls: HashMap<String, IrTypeDecl>,
    instances: RefCell<HashMap<(String, Vec<SliceTy>), u32>>,
    /// Variant constructor name → (type index, case index).
    pub(crate) ctors: HashMap<String, (u32, u32)>,
    /// Element-type arena (interior mutability so every `&TypeTable`
    /// signature stays put): dedup on intern makes handles canonical, so
    /// `ETy` equality IS type equality.
    arena: RefCell<Vec<SliceTy>>,
    interned: RefCell<HashMap<SliceTy, ETy>>,
    /// Tuple SHAPES, interned by element list — `SliceTy::Tuple(i)`
    /// equality is shape equality. Layout from `pack_fields`.
    tuples: RefCell<Vec<TupleDef>>,
    tuple_ids: RefCell<HashMap<Vec<SliceTy>, u32>>,
    /// ANONYMOUS record shapes (`Ty::Record`), interned by their
    /// (name, type) field list into synthetic Named defs — construction,
    /// member access, equality and patterns all reuse the Named machinery.
    anon_ids: RefCell<HashMap<Vec<(String, SliceTy)>, u32>>,
    /// Function-VALUE signatures (`SliceTy::Fn`), interned — handle
    /// equality is carrier-signature equality. `effect` records the
    /// carrier flag: an effect slot's body yields the RAW ok value and
    /// wraps; a pure Result-typed slot's body yields the Result itself.
    fn_sigs: RefCell<Vec<FnSig>>,
    fn_sig_ids: RefCell<HashMap<FnSig, u32>>,
    /// Display name per def index ("" = anonymous record shape).
    names: RefCell<Vec<String>>,
    /// Defs below this index are the CONCRETE declarations (phase 1); the
    /// rest are on-demand generic instances and anonymous shapes.
    concrete_len: usize,
    /// The declared record types by field names and IR types — the rule every
    /// leg reads (#3189); here it picks the GENERIC decl a structural record
    /// instantiates when no concrete one fits.
    shapes: almide_ir::record_shape::RecordShapeIndex,
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) struct FnSig {
    pub(crate) params: Vec<SliceTy>,
    pub(crate) ret: Option<SliceTy>,
    pub(crate) effect: bool,
}

impl TypeTable {
    /// A definition by index (cloned — defs are small).
    pub(crate) fn def(&self, i: u32) -> NamedDef {
        self.defs.borrow()[i as usize].clone()
    }

    /// The display name of a def ("" = anonymous record shape).
    pub(crate) fn name_of(&self, i: u32) -> String {
        self.names.borrow()[i as usize].clone()
    }

    /// Intern a function-value signature.
    pub(crate) fn fn_sig(&self, sig: FnSig) -> u32 {
        if let Some(&i) = self.fn_sig_ids.borrow().get(&sig) {
            return i;
        }
        let mut sigs = self.fn_sigs.borrow_mut();
        let i = sigs.len() as u32;
        sigs.push(sig.clone());
        self.fn_sig_ids.borrow_mut().insert(sig, i);
        i
    }

    pub(crate) fn fn_sig_def(&self, i: u32) -> FnSig {
        self.fn_sigs.borrow()[i as usize].clone()
    }

    /// An anonymous record shape as a synthetic Named def, built on
    /// demand and interned by shape (same shape = same index).
    pub(crate) fn anon_record(&self, fields: &[(Sym, Ty)]) -> Option<u32> {
        let mut infos = Vec::new();
        for (n, t) in fields {
            infos.push((n.as_str().to_string(), slice_ty_of(t, self)?));
        }
        if let Some(&i) = self.anon_ids.borrow().get(&infos) {
            return Some(i);
        }
        // An INFERRED structural record that matches a DECLARED record
        // type (same field names+types, any order) IS that type — the
        // oracle unifies them (r5_wasm_inferred_record_repr: declared
        // name and declared field order in the repr). A concrete decl first,
        // in declaration order; then a generic one, instantiated at the
        // field types (#3189) — whether or not the program spells that
        // instance anywhere else, as native and the interp read it.
        if let Some(i) = self.concrete_record_for(&infos) {
            return Some(i);
        }
        if let Some(i) = self.generic_record_for(fields) {
            return Some(i);
        }
        let widths: Vec<u32> = infos.iter().map(|(_, t)| t.slot_size()).collect();
        let (offsets, size) = almide_layout::pack_fields(&widths);
        let def_fields = infos
            .iter()
            .cloned()
            .zip(offsets)
            .map(|((name, ty), offset)| FieldInfo { name, ty, offset, default: None, ir: None })
            .collect();
        let i = {
            let mut defs = self.defs.borrow_mut();
            let i = defs.len() as u32;
            defs.push(NamedDef::Record(RecordDef { fields: def_fields, size }));
            self.names.borrow_mut().push(String::new());
            i
        };
        self.anon_ids.borrow_mut().insert(infos, i);
        Some(i)
    }

    /// The concrete declared record with exactly these (name, slice type)
    /// fields, in any order; structural twins share an index.
    fn concrete_record_for(&self, infos: &[(String, SliceTy)]) -> Option<u32> {
        let mut want: Vec<(String, SliceTy)> = infos.to_vec();
        want.sort_by(|a, b| a.0.cmp(&b.0));
        let defs = self.defs.borrow();
        let names = self.names.borrow();
        defs.iter().take(self.concrete_len).enumerate().find_map(|(i, d)| {
            let NamedDef::Record(r) = d else { return None };
            if names[i].is_empty() || r.fields.len() != want.len() {
                return None;
            }
            let mut have: Vec<(String, SliceTy)> =
                r.fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
            have.sort_by(|a, b| a.0.cmp(&b.0));
            (have == want).then_some(i as u32)
        })
    }

    /// The instance of the first generic declared record these fields fit,
    /// when every parameter is pinned and the instance has a layout.
    fn generic_record_for(&self, fields: &[(Sym, Ty)]) -> Option<u32> {
        let (shape, bound) = self.shapes.lookup_generic(fields)?;
        let args: Vec<Ty> = bound.into_iter().collect::<Option<_>>()?;
        let i = self.instance(shape.name.as_str(), &args)?;
        matches!(self.def(i), NamedDef::Record(_)).then_some(i)
    }

    /// Monomorph instance of a generic declaration, built on demand.
    /// The index is RESERVED before fields build, so mutually recursive
    /// generic types (Tree[A] / Forest[A]) resolve like concrete ones.
    pub(crate) fn instance(&self, name: &str, args: &[Ty]) -> Option<u32> {
        let mut resolved = Vec::new();
        for a in args {
            resolved.push(slice_ty_of(a, self)?);
        }
        let key = (name.to_string(), resolved);
        if let Some(&i) = self.instances.borrow().get(&key) {
            return Some(i);
        }
        let decl = self.generic_decls.get(name)?.clone();
        let params = decl.generics.as_ref()?;
        if params.len() != args.len() {
            return None;
        }
        let env: HashMap<Sym, &Ty> =
            params.iter().map(|p| p.name).zip(args.iter()).collect();
        let i = {
            let mut defs = self.defs.borrow_mut();
            let i = defs.len() as u32;
            defs.push(NamedDef::Excluded);
            self.names.borrow_mut().push(name.to_string());
            i
        };
        self.instances.borrow_mut().insert(key, i);
        let built = match &decl.kind {
            IrTypeDeclKind::Record { fields } => build_record_def(self, fields, &env),
            IrTypeDeclKind::Variant { cases, .. } => build_variant_def(self, cases, &env),
            IrTypeDeclKind::Alias { .. } => None,
        };
        if let Some(def) = built {
            self.defs.borrow_mut()[i as usize] = def;
        }
        Some(i)
    }
}

impl TypeTable {
    /// The IR type of field `field` of case `case` (0 for a record; tuple
    /// fields are `"0"`, `"1"`, …) in the GENERIC instance `ir` names. The
    /// instance layout is keyed by slot types, so it is shared by every
    /// argument with the same slot and its own field types are those of
    /// whichever instance came first; a display needs the digits of THIS
    /// one (`Box[UInt64]` reads unsigned, `Box[Float32]` prints binary32,
    /// #3187). `None` when `ir` is not a generic instance.
    pub(crate) fn instance_field_ir(&self, ir: Option<&Ty>, case: usize, field: &str) -> Option<Ty> {
        let Some(Ty::Named(n, args)) = ir else { return None };
        let decl = self.generic_decls.get(n.as_str())?;
        let params = decl.generics.as_ref()?;
        if params.len() != args.len() {
            return None;
        }
        let env: HashMap<Sym, &Ty> = params.iter().map(|p| p.name).zip(args.iter()).collect();
        let declared = match &decl.kind {
            IrTypeDeclKind::Record { fields } => fields.iter().find(|f| f.name.as_str() == field)?.ty.clone(),
            IrTypeDeclKind::Variant { cases, .. } => match &cases.get(case)?.kind {
                IrVariantKind::Unit => return None,
                IrVariantKind::Tuple { fields } => fields.get(field.parse::<usize>().ok()?)?.clone(),
                IrVariantKind::Record { fields } => fields.iter().find(|f| f.name.as_str() == field)?.ty.clone(),
            },
            IrTypeDeclKind::Alias { .. } => return None,
        };
        Some(subst(&declared, &env))
    }
}

/// Substitute type variables per the instantiation environment.
fn subst(ty: &Ty, env: &HashMap<Sym, &Ty>) -> Ty {
    match ty {
        Ty::TypeVar(s) => env.get(s).map(|t| (*t).clone()).unwrap_or_else(|| ty.clone()),
        // Generic params arrive from the decl lowerer as bare Named
        // references (`Named("T", [])`), not TypeVar — the param SHADOWS
        // any like-named type inside its declaration's scope.
        Ty::Named(n, args) if args.is_empty() && env.contains_key(n) => {
            (*env[n]).clone()
        }
        Ty::Applied(c, args) => Ty::Applied(c.clone(), args.iter().map(|a| subst(a, env)).collect()),
        Ty::Named(n, args) => Ty::Named(*n, args.iter().map(|a| subst(a, env)).collect()),
        Ty::Tuple(args) => Ty::Tuple(args.iter().map(|a| subst(a, env)).collect()),
        // A function-typed field carries the parameter through its
        // signature (`run: (Value) -> P[T]`, #1676): without this arm the
        // instance builder saw a bare `T`, resolved nothing, and left the
        // reserved index `Excluded` — the record literal then walled as
        // `record-of-variant-ty` on the default leg while the monomorphic
        // spelling lowered.
        Ty::Fn { params, ret, is_effect } => Ty::Fn {
            params: params.iter().map(|p| subst(p, env)).collect(),
            ret: Box::new(subst(ret, env)),
            is_effect: *is_effect,
        },
        // Anonymous record fields carry the parameter the same way.
        Ty::Record { fields } => Ty::Record {
            fields: fields.iter().map(|(n, t)| (*n, subst(t, env))).collect(),
        },
        Ty::OpenRecord { fields } => Ty::OpenRecord {
            fields: fields.iter().map(|(n, t)| (*n, subst(t, env))).collect(),
        },
        other => other.clone(),
    }
}

/// One variant case → CaseDef. Tuple cases get positional names
/// ("0", "1"); RECORD-shaped cases keep their declared field names —
/// one CaseDef shape serves construction and patterns for both.
fn build_case(
    table: &TypeTable,
    c: &almide_ir::IrVariantDecl,
    tag: u32,
    env: Option<&HashMap<Sym, &Ty>>,
) -> Option<CaseDef> {
    let named: Vec<(String, Ty, Option<std::rc::Rc<almide_ir::IrExpr>>)> = match &c.kind {
        IrVariantKind::Unit => Vec::new(),
        IrVariantKind::Tuple { fields } => fields
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("{i}"), t.clone(), None))
            .collect(),
        IrVariantKind::Record { fields } => fields
            .iter()
            .map(|f| {
                (
                    f.name.as_str().to_string(),
                    f.ty.clone(),
                    f.default.clone().map(std::rc::Rc::new),
                )
            })
            .collect(),
    };
    let mut tys: Vec<(String, SliceTy, Option<std::rc::Rc<almide_ir::IrExpr>>, Ty)> = Vec::new();
    for (fname, t, d) in &named {
        let ir = match env {
            Some(env) => subst(t, env),
            None => t.clone(),
        };
        let resolved = slice_ty_of(&ir, table)?;
        tys.push((fname.clone(), resolved, d.clone(), ir));
    }
    let widths: Vec<u32> = tys.iter().map(|(_, t, _, _)| t.slot_size()).collect();
    let (offsets, fsize) = almide_layout::pack_fields(&widths);
    let fields = tys
        .into_iter()
        .zip(offsets)
        .map(|((name, ty, default, ir), off)| FieldInfo {
            name,
            ty,
            offset: almide_layout::SUM_FIELD + off,
            default,
            ir: Some(ir),
        })
        .collect();
    Some(CaseDef {
        name: c.name.as_str().to_string(),
        tag,
        fields,
        size: almide_layout::SUM_FIELD + fsize,
    })
}

fn build_record_def(
    table: &TypeTable,
    fields: &[almide_ir::IrFieldDecl],
    env: &HashMap<Sym, &Ty>,
) -> Option<NamedDef> {
    let mut infos = Vec::new();
    for f in fields {
        let ir = subst(&f.ty, env);
        let t = slice_ty_of(&ir, table)?;
        infos.push((f.name.as_str().to_string(), t, f.default.clone().map(std::rc::Rc::new), ir));
    }
    let widths: Vec<u32> = infos.iter().map(|(_, t, _, _)| t.slot_size()).collect();
    let (offsets, size) = almide_layout::pack_fields(&widths);
    let fields = infos
        .into_iter()
        .zip(offsets)
        .map(|((name, ty, default, ir), offset)| FieldInfo { name, ty, offset, default, ir: Some(ir) })
        .collect();
    Some(NamedDef::Record(RecordDef { fields, size }))
}

fn build_variant_def(
    table: &TypeTable,
    cases: &[almide_ir::IrVariantDecl],
    env: &HashMap<Sym, &Ty>,
) -> Option<NamedDef> {
    let mut defs = Vec::new();
    for (tag, c) in cases.iter().enumerate() {
        defs.push(build_case(table, c, tag as u32, Some(env))?);
    }
    Some(NamedDef::Variant(VariantDef { cases: defs }))
}

#[derive(Clone)]
pub(crate) struct TupleDef {
    /// (element type, payload-relative offset) per position.
    pub(crate) fields: Vec<(SliceTy, u32)>,
    pub(crate) size: u32,
}

impl TypeTable {
    pub(crate) fn intern(&self, t: SliceTy) -> ETy {
        if let Some(&h) = self.interned.borrow().get(&t) {
            return h;
        }
        let mut arena = self.arena.borrow_mut();
        let h = ETy::from_index(arena.len());
        arena.push(t);
        self.interned.borrow_mut().insert(t, h);
        h
    }

    /// Resolve an element handle back to its type.
    pub(crate) fn el(&self, h: ETy) -> SliceTy {
        self.arena.borrow()[h.index()]
    }

    /// Intern a tuple shape; layout comes from `pack_fields`.
    pub(crate) fn tuple(&self, elems: Vec<SliceTy>) -> u32 {
        if let Some(&i) = self.tuple_ids.borrow().get(&elems) {
            return i;
        }
        let widths: Vec<u32> = elems.iter().map(|t| t.slot_size()).collect();
        let (offs, size) = almide_layout::pack_fields(&widths);
        let def = TupleDef { fields: elems.iter().copied().zip(offs).collect(), size };
        let mut ts = self.tuples.borrow_mut();
        let i = ts.len() as u32;
        ts.push(def);
        self.tuple_ids.borrow_mut().insert(elems, i);
        i
    }

    /// A tuple shape by id (cloned — defs are tiny).
    /// Has a value of type `t` room for a closure, at any depth (#5309)? A
    /// type this table excludes counts as having it.
    pub(crate) fn holds_closure(&self, t: SliceTy) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            match t {
                SliceTy::Fn(_) => return true,
                SliceTy::Option(h) | SliceTy::List(h) | SliceTy::Set(h) => todo.push(self.el(h)),
                SliceTy::Result(a, b) | SliceTy::Map(a, b) => todo.extend([self.el(a), self.el(b)]),
                SliceTy::Tuple(i) => todo.extend(self.tuple_def(i).fields.iter().map(|&(f, _)| f)),
                SliceTy::Named(i) if seen.insert(i) => match self.def(i) {
                    NamedDef::Record(def) => todo.extend(def.fields.iter().map(|f| f.ty)),
                    NamedDef::Variant(def) => todo.extend(def.cases.iter().flat_map(|c| c.fields.iter().map(|f| f.ty))),
                    NamedDef::Excluded => return true,
                },
                SliceTy::Named(_) | SliceTy::Scalar(_) | SliceTy::Unit | SliceTy::Value | SliceTy::Matrix => {}
            }
        }
        false
    }

    pub(crate) fn tuple_def(&self, i: u32) -> TupleDef {
        self.tuples.borrow()[i as usize].clone()
    }
}

impl TypeTable {
    /// Build the table from the program's declarations — TWO PHASES so
    /// forward references and (mutually) recursive types resolve: every
    /// name is REGISTERED first (a slot for a composite field is an i32
    /// address, never the pointee's layout), then definitions are built;
    /// a declaration outside the slice becomes `Excluded` (uses refuse,
    /// but other layouts holding slots of it stay valid — constructing a
    /// value of an excluded type is impossible, so those slots are
    /// unreachable).
    pub(crate) fn build(ir: &IrProgram) -> TypeTable {
        let mut table = TypeTable {
            by_name: HashMap::new(),
            defs: RefCell::new(Vec::new()),
            generic_decls: HashMap::new(),
            instances: RefCell::new(HashMap::new()),
            ctors: HashMap::new(),
            arena: RefCell::new(Vec::new()),
            interned: RefCell::new(HashMap::new()),
            tuples: RefCell::new(Vec::new()),
            tuple_ids: RefCell::new(HashMap::new()),
            anon_ids: RefCell::new(HashMap::new()),
            fn_sigs: RefCell::new(Vec::new()),
            fn_sig_ids: RefCell::new(HashMap::new()),
            names: RefCell::new(Vec::new()),
            concrete_len: 0,
            shapes: almide_ir::record_shape::RecordShapeIndex::build(ir, |td| td.name.to_string()),
        };
        // Phase 1: every CONCRETE declaration gets an index (Excluded
        // placeholder); generic declarations are kept whole for on-demand
        // instantiation. Module-owned declarations join the same table.
        let all_decls: Vec<&IrTypeDecl> = ir
            .type_decls
            .iter()
            .chain(ir.modules.iter().flat_map(|m| m.type_decls.iter()))
            .collect();
        // STRUCTURAL TWINS (#2888): two concrete decls with the same declared
        // name and the same shape are ONE type to the checker — a `recpkg.Msg`
        // flows into a `List[wire.Msg]` parameter and `check` accepts. The
        // criterion is the IR's own (`IrTypeDecl::structural_fingerprint`),
        // the one the native flatten pass merges twins by, so every twin
        // shares ONE table index: the index is the type's identity here, and
        // a second index for the same type was a `ty-mismatch` wall on a
        // program both native and the checker accept. Genuinely distinct
        // same-name types (different shapes) keep their own index.
        let mut twin_of: HashMap<(String, String), u32> = HashMap::new();
        for decl in &all_decls {
            if matches!(decl.kind, IrTypeDeclKind::Alias { .. }) {
                continue;
            }
            if decl.generics.is_some() {
                table.generic_decls.insert(decl.name.as_str().to_string(), (*decl).clone());
                continue;
            }
            let twin_key = (decl.declared_name().to_string(), decl.structural_fingerprint());
            if let Some(&idx) = twin_of.get(&twin_key) {
                table.by_name.insert(decl.name.as_str().to_string(), idx);
                continue;
            }
            let idx = table.defs.borrow().len() as u32;
            twin_of.insert(twin_key, idx);
            table.defs.borrow_mut().push(NamedDef::Excluded);
            table.names.borrow_mut().push(decl.name.as_str().to_string());
            table.by_name.insert(decl.name.as_str().to_string(), idx);
        }
        table.concrete_len = table.defs.borrow().len();
        // Phase 2: build definitions in place.
        for decl in &all_decls {
            if decl.generics.is_some() {
                continue;
            }
            match &decl.kind {
                IrTypeDeclKind::Record { fields } => {
                    add_record(&mut table, decl.name.as_str(), fields);
                }
                IrTypeDeclKind::Variant { cases, boxed_args, boxed_record_fields, .. } => {
                    add_variant(&mut table, decl.name.as_str(), cases, boxed_args, boxed_record_fields);
                }
                IrTypeDeclKind::Alias { .. } => {}
            }
        }
        table
    }
}

/// One record declaration → packed field layout (or silently excluded
/// when a field is outside the slice).
fn add_record(table: &mut TypeTable, name: &str, fields: &[almide_ir::IrFieldDecl]) {

    let mut infos = Vec::new();
    let mut ok = true;
    for f in fields {
        match slice_ty_of(&f.ty, table) {
            Some(t) => infos.push((
                f.name.as_str().to_string(),
                t,
                f.default.clone().map(std::rc::Rc::new),
                f.ty.clone(),
            )),
            None => {
                ok = false;
                break;
            }
        }
    }
    if !ok {
        return;
    }
    let widths: Vec<u32> = infos.iter().map(|(_, t, _, _)| t.slot_size()).collect();
    let (offsets, size) = almide_layout::pack_fields(&widths);
    let fields = infos
        .into_iter()
        .zip(offsets)
        .map(|((name, ty, default, ir), offset)| FieldInfo { name, ty, offset, default, ir: Some(ir) })
        .collect();
    let idx = table.by_name[name];
    table.defs.borrow_mut()[idx as usize] = NamedDef::Record(RecordDef { fields, size });
                }

/// One variant declaration → tagged-case layouts (excluded when generic,
/// recursive/boxed, record-shaped, or any field is outside the slice).
fn add_variant(
    table: &mut TypeTable,
    name: &str,
    cases: &[almide_ir::IrVariantDecl],
    boxed_args: &std::collections::HashSet<(String, usize)>,
    boxed_record_fields: &std::collections::HashSet<(String, String)>,
) {

    // Recursive variants are fine here: every case field is a SLOT
    // (composites are i32 addresses), so "boxing" is a Rust-target
    // concern the wasm layout never sees.
    let _ = (boxed_args, boxed_record_fields);
    let mut defs = Vec::new();
    for (tag, c) in cases.iter().enumerate() {
        match build_case(table, c, tag as u32, None) {
            Some(d) => defs.push(d),
            None => return, // stays Excluded — honest refusal at uses
        }
    }
    let idx = table.by_name[name];
    for (ci, c) in defs.iter().enumerate() {
        table.ctors.insert(c.name.clone(), (idx, ci as u32));
    }
    table.defs.borrow_mut()[idx as usize] = NamedDef::Variant(VariantDef { cases: defs });
                }

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// Anon-record field offsets FOLLOW pack_fields' order — the direct
    /// referee for the layout-reversal mutant class (015). The original
    /// kill came from reversed offsets corrupting the NEXT bump block;
    /// class-rounded allocation (RC-3) padded that corruption into
    /// silence, so the invariant is pinned where it lives instead of
    /// observed through heap adjacency.
    #[test]
    fn anon_record_offsets_follow_pack_order() {
        let src = "fn main() -> Unit = {\n  let r = { a: 1, b: true, c: 1.5 }\n  println(\"${r.a}\")\n}\n";
        let ir = almide_spine::s5::lower_to_ir("layout_referee.almd", src).expect("front");
        let tt = TypeTable::build(&ir);
        let fields: Vec<(almide_base::intern::Sym, Ty)> = vec![
            (almide_base::intern::sym("a"), Ty::Int),
            (almide_base::intern::sym("b"), Ty::Bool),
            (almide_base::intern::sym("c"), Ty::Float),
        ];
        let ti = tt.anon_record(&fields).expect("anon record interns");
        let NamedDef::Record(r) = tt.def(ti) else { panic!("record def") };
        let widths: Vec<u32> = r.fields.iter().map(|f| f.ty.slot_size()).collect();
        let (want_offsets, want_size) = almide_layout::pack_fields(&widths);
        let got: Vec<u32> = r.fields.iter().map(|f| f.offset).collect();
        assert_eq!(got, want_offsets, "field offsets must be pack_fields' output, in order");
        assert_eq!(r.size, want_size);
    }
}
