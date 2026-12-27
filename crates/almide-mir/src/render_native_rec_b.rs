type DeclCases = Vec<(u32, Vec<almide_lang::types::Ty>)>;

type Decls = std::collections::BTreeMap<String, (bool, DeclCases)>;

type FieldKind = Option<Result<NTy, String>>;

struct Derive<'a> {
    layouts: &'a crate::lower::RecordLayouts,
    variants: &'a crate::lower::VariantLayouts,
    decls: Decls,
    record_labels: std::collections::BTreeMap<String, (bool, Vec<String>)>,
    anons: std::collections::BTreeSet<String>,
    lists: std::collections::BTreeSet<String>,
    options: std::collections::BTreeSet<String>,
    results: std::collections::BTreeSet<String>,
    maps: std::collections::BTreeSet<String>,
    sets: std::collections::BTreeSet<String>,
    closures: std::collections::BTreeMap<String, almide_lang::types::Ty>,
    runtime_types: std::collections::BTreeMap<String, crate::native_runtime_types::RuntimeType>,
    order_names: std::collections::BTreeSet<String>,
    uses_bytes: bool,
    uses_matrix: bool,
    uses_value: bool,
}

pub(crate) fn derive_records(
    layouts: &crate::lower::RecordLayouts,
    variants: &crate::lower::VariantLayouts,
    tuples: &[almide_lang::types::Ty],
) -> Vec<RecDecl> {
    use almide_lang::types::Ty;
    use std::collections::BTreeSet;
    let mut d = Derive {
        layouts,
        variants,
        decls: Decls::new(),
        record_labels: Default::default(),
        anons: BTreeSet::new(),
        lists: BTreeSet::new(),
        options: BTreeSet::new(),
        results: BTreeSet::new(),
        maps: BTreeSet::new(),
        sets: BTreeSet::new(),
        closures: Default::default(),
        runtime_types: Default::default(),
        order_names: ORDER_NAMES.with(|n| n.borrow().clone()),
        uses_bytes: false,
        uses_matrix: false,
        uses_value: false,
    };
    d.seed_declared();
    d.uses_bytes = tuples.iter().any(|t| matches!(t, Ty::Bytes));
    d.uses_matrix = tuples.iter().any(is_matrix_ty);
    d.uses_value = tuples.iter().any(crate::lower::is_value_ty);
    let mut work: Vec<Ty> = tuples.to_vec();
    let mut seen_inst: BTreeSet<String> = BTreeSet::new();
    while let Some(t) = work.pop() {
        let t = &t;
        if !seen_inst.insert(tuple_key(t)) {
            continue;
        }
        d.note_structural(t);
        if let Ty::Named(n, args) = t {
            d.note_generic(t, n, args, &mut work);
        }
    }
    let mut set: BTreeSet<String> = d.decls.keys().filter(|n| !d.scalar(n)).cloned().collect();
    SCALAR_INSTANCES.with(|si| {
        *si.borrow_mut() = d.decls.keys().filter(|n| n.starts_with("Named(") && d.scalar(n)).cloned().collect();
    });
    set = d.prune(set);
    let rank = d.finite_ranks(&set);
    set.retain(|n| rank.contains_key(n));
    set = d.prune(set);
    let mut names: Vec<String> = set.iter().cloned().collect();
    if d.uses_bytes {
        names.push(BYTES_KEY.to_string());
    }
    if d.uses_value {
        names.push(VALUE_KEY.to_string());
    }
    if d.uses_matrix {
        names.push(MATRIX_KEY.to_string());
    }
    for n in &set {
        if d.sets.contains(n) {
            if let Some(k) = float_container_key(&d.decls[n].1[0].1[0]) {
                if !names.contains(&k) {
                    names.push(k);
                }
            }
        }
    }
    let mut decls: Vec<RecDecl> = names.iter().map(|n| d.decl_of(n, &names, &set, &rank)).collect();
    d.source_equalities(&mut decls, &names);
    decls
}

impl Derive<'_> {
    fn seed_declared(&mut self) {
        let (layouts, variants) = (self.layouts, self.variants);
        for (n, (gs, fs)) in layouts {
            if gs.is_empty() {
                self.record_labels.insert(n.clone(), (false, fs.iter().map(|(n, _)| n.to_string()).collect()));
                self.decls.insert(n.clone(), (false, vec![(0, fs.iter().map(|(_, t)| t.clone()).collect())]));
                if !fs.is_empty() && fs.iter().all(|(_, t)| is_lane_scalar(t)) {
                    self.anons.insert(n.clone());
                }
            }
        }
        for (n, l) in &variants.by_type {
            if l.generics.is_empty() && !self.decls.contains_key(n) {
                let cases = l.cases.iter().map(|c| (c.tag, c.fields.iter().map(|(_, t)| t.clone()).collect())).collect();
                self.decls.insert(n.clone(), (true, cases));
                if !l.cases.is_empty() && l.cases.iter().all(|c| c.fields.iter().all(|(_, t)| is_lane_scalar(t))) {
                    self.anons.insert(n.clone());
                }
            }
        }
    }

    fn note_structural(&mut self, t: &almide_lang::types::Ty) {
        use almide_lang::types::constructor::TypeConstructorId;
        use almide_lang::types::Ty;
        if let Ty::Named(n, args) = t {
            if args.is_empty() && !self.layouts.contains_key(n.as_str()) && !self.variants.by_type.contains_key(n.as_str()) {
                if let Some(rt) = crate::native_runtime_types::RuntimeType::of(n.as_str()) {
                    self.decls.entry(n.to_string()).or_insert((false, vec![(0, vec![])]));
                    self.runtime_types.insert(n.to_string(), rt);
                }
            }
        }
        if let Ty::Fn { params, ret, .. } = t {
            let fields = params.iter().chain([ret.as_ref()])
                .filter(|t| !matches!(t, Ty::Unit)).cloned().collect();
            self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, fields)]));
            self.closures.insert(tuple_key(t), t.clone());
        }
        if let Ty::Tuple(es) = t {
            self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, es.iter().cloned().collect())]));
            if !es.is_empty() && es.iter().all(|e| is_lane_scalar(e) || matches!(e, Ty::Unit)) {
                self.anons.insert(tuple_key(t));
            }
        }
        if let Ty::Record { fields } = t {
            self.record_labels.insert(tuple_key(t), (true, fields.iter().map(|(n, _)| n.to_string()).collect()));
            self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, fields.iter().map(|(_, f)| f.clone()).collect())]));
            self.anons.insert(tuple_key(t));
        }
        if let Ty::Applied(TypeConstructorId::List, a) = t {
            self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, a.iter().cloned().collect())]));
            self.lists.insert(tuple_key(t));
        }
        if let Ty::Applied(TypeConstructorId::Set, a) = t {
            if a.len() == 1 {
                self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, a.iter().cloned().collect())]));
                self.sets.insert(tuple_key(t));
            }
        }
        if let Ty::Applied(TypeConstructorId::Map, a) = t {
            if a.len() == 2 && !matches!(a[0], Ty::Float) {
                self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, a.iter().cloned().collect())]));
                self.maps.insert(tuple_key(t));
            }
        }
        if let Ty::Applied(c, a) = t {
            if is_heap_carrier(t) {
                self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, a.iter().cloned().collect())]));
                if matches!(c, TypeConstructorId::Option) { self.options.insert(tuple_key(t)) } else { self.results.insert(tuple_key(t)) };
            }
        }
    }

    fn note_generic(
        &mut self,
        t: &almide_lang::types::Ty,
        n: &almide_lang::intern::Sym,
        args: &[almide_lang::types::Ty],
        work: &mut Vec<almide_lang::types::Ty>,
    ) {
        use almide_lang::types::Ty;
        let bind = |gs: &[almide_lang::intern::Sym]| -> Option<std::collections::HashMap<almide_lang::intern::Sym, Ty>> {
            (gs.len() == args.len()).then(|| gs.iter().cloned().zip(args.iter().cloned()).collect())
        };
        let sub = |b: &std::collections::HashMap<almide_lang::intern::Sym, Ty>, t: &Ty| bind_type_params(t, b);
        if args.is_empty() {
            return;
        }
        if self.order_names.contains(n.as_str()) { self.order_names.insert(tuple_key(t)); }
        let (layouts, variants) = (self.layouts, self.variants);
        if let Some((gs, fs)) = layouts.get(n.as_str()) {
            if let Some(b) = bind(gs) {
                self.record_labels.insert(tuple_key(t), (false, fs.iter().map(|(n, _)| n.to_string()).collect()));
                let bound: Vec<Ty> = fs.iter().map(|(_, ft)| sub(&b, ft)).collect();
                bound.iter().for_each(|ft| collect_tuples(ft, work));
                self.decls.entry(tuple_key(t)).or_insert((false, vec![(0, bound)]));
            }
        } else if let Some(l) = crate::lower::generic_variant_instantiation_name(n.as_str(), &args.iter().cloned().collect::<Vec<Ty>>())
            .and_then(|inst| variants.by_type.get(&inst))
            .filter(|l| l.generics.is_empty())
        {
            let cases: Vec<(u32, Vec<Ty>)> =
                l.cases.iter().map(|c| (c.tag, c.fields.iter().map(|(_, ft)| ft.clone()).collect())).collect();
            cases.iter().flat_map(|(_, fs)| fs.iter()).for_each(|ft| collect_tuples(ft, work));
            self.decls.entry(tuple_key(t)).or_insert((true, cases));
        } else if let Some(l) = variants.by_type.get(n.as_str()) {
            if let Some(b) = bind(&l.generics) {
                let cases: Vec<(u32, Vec<Ty>)> =
                    l.cases.iter().map(|c| (c.tag, c.fields.iter().map(|(_, ft)| sub(&b, ft)).collect())).collect();
                cases.iter().flat_map(|(_, fs)| fs.iter()).for_each(|ft| collect_tuples(ft, work));
                self.decls.entry(tuple_key(t)).or_insert((true, cases));
            }
        }
    }

    fn scalar(&self, n: &str) -> bool {
        !self.runtime_types.contains_key(n)
            && !self.closures.contains_key(n)
            && !self.anons.contains(n)
            && !self.options.contains(n)
            && !self.results.contains(n)
            && !self.maps.contains(n)
            && !self.sets.contains(n)
            && self.decls.get(n).is_some_and(|(_, cs)| cs.iter().all(|(_, fs)| fs.iter().all(|t| !crate::lower::is_heap_ty(t))))
    }

    fn kind(&self, t: &almide_lang::types::Ty, set: &std::collections::BTreeSet<String>) -> FieldKind {
        if let Some(k) = scalar_carrier_kind(t) {
            return Some(Ok(k));
        }
        if let Some(k) = self.kind_head(t, set) {
            return k;
        }
        self.kind_tail(t, set)
    }

    fn kind_head(&self, t: &almide_lang::types::Ty, set: &std::collections::BTreeSet<String>) -> Option<FieldKind> {
        use almide_lang::types::constructor::TypeConstructorId;
        use almide_lang::types::Ty;
        Some(match t {
            Ty::Never => Some(Ok(NTy::Never)),
            Ty::Unit => Some(Ok(NTy::I64)),
            t if is_lane_scalar(t) => Some(Ok(NTy::I64)),
            Ty::String => Some(Ok(NTy::Str)),
            Ty::Fn { .. } if set.contains(&tuple_key(t)) => Some(Err(tuple_key(t))),
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && (is_lane_scalar(&a[0]) || a[0] == Ty::Unit) => Some(Ok(NTy::Vec)),
            Ty::Tuple(es) if es.iter().all(is_lane_scalar) && !set.contains(&tuple_key(t)) => Some(Ok(NTy::Vec)),
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(a[0], Ty::String) => Some(Ok(NTy::VecStr)),
            Ty::Named(n, args) if args.is_empty() && self.scalar(n.as_str()) => Some(Ok(NTy::Vec)),
            Ty::Named(n, args) if args.is_empty() && set.contains(n.as_str()) => Some(Err(n.as_str().to_string())),
            _ => return None,
        })
    }

    fn kind_tail(&self, t: &almide_lang::types::Ty, set: &std::collections::BTreeSet<String>) -> FieldKind {
        use almide_lang::types::constructor::TypeConstructorId;
        use almide_lang::types::Ty;
        match t {
            Ty::Tuple(_) | Ty::Record { .. } | Ty::Applied(TypeConstructorId::List, _) if set.contains(&tuple_key(t)) => {
                Some(Err(tuple_key(t)))
            }
            Ty::Bytes if self.uses_bytes => Some(Err(BYTES_KEY.to_string())),
            t if self.uses_matrix && is_matrix_ty(t) => Some(Err(MATRIX_KEY.to_string())),
            t if self.uses_value && crate::lower::is_value_ty(t) => Some(Err(VALUE_KEY.to_string())),
            Ty::Named(_, args) if !args.is_empty() && set.contains(&tuple_key(t)) => Some(Err(tuple_key(t))),
            Ty::Named(_, args) if !args.is_empty() && self.scalar(&tuple_key(t)) => Some(Ok(NTy::Vec)),
            Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result | TypeConstructorId::Map | TypeConstructorId::Set, _) if set.contains(&tuple_key(t)) => {
                Some(Err(tuple_key(t)))
            }
            _ => None,
        }
    }

    fn fields_of(&self, n: &str) -> Vec<almide_lang::types::Ty> {
        self.decls[n].1.iter().flat_map(|(_, fs)| fs.iter()).cloned().collect()
    }

    fn res_free(&self, n: &str, set: &std::collections::BTreeSet<String>) -> bool {
        !self.decls[n].0
            || self.closures.contains_key(n)
            || self.lists.contains(n)
            || self.sets.contains(n)
            || self.options.contains(n)
            || self.results.contains(n)
            || self.maps.contains(n)
            || self.fields_of(n).iter().all(|t| !matches!(self.kind(t, set), Some(Ok(NTy::Res | NTy::ResStr))))
    }

    fn prune(&self, mut set: std::collections::BTreeSet<String>) -> std::collections::BTreeSet<String> {
        loop {
            let before = set.len();
            set = set.iter().filter(|n| self.fields_of(n).iter().all(|t| self.kind(t, &set).is_some()) && self.res_free(n, &set)
                && (!self.maps.contains(*n) || matches!(self.decls[*n].1[0].1[0], almide_lang::types::Ty::Float32) || self.exact_eq_type(&self.decls[*n].1[0].1[0], &mut Default::default())
                    || self.float_key_type(&self.decls[*n].1[0].1[0], &mut Default::default()))
                && (!self.sets.contains(*n) || set_element_kind(&self.decls[*n].1[0].1[0]).is_some() || float_container_key(&self.decls[*n].1[0].1[0]).is_some() || self.set_element_type(&self.decls[*n].1[0].1[0]).is_ok())).cloned().collect();
            if set.len() == before {
                break;
            }
        }
        set
    }

    fn case_ok(
        &self,
        fs: &[almide_lang::types::Ty],
        below: usize,
        rank: &std::collections::BTreeMap<String, usize>,
        set: &std::collections::BTreeSet<String>,
    ) -> bool {
        fs.iter().all(|t| match self.kind(t, set) {
            Some(Err(m)) => {
                self.lists.contains(&m)
                    || self.options.contains(&m)
                    || self.maps.contains(&m)
                    || self.sets.contains(&m)
                    || m == BYTES_KEY
                    || m == VALUE_KEY
                    || m == MATRIX_KEY
                    || rank.get(&m).is_some_and(|r| *r < below)
            }
            _ => true,
        })
    }

    fn finite_ranks(&self, set: &std::collections::BTreeSet<String>) -> std::collections::BTreeMap<String, usize> {
        let mut rank: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for round in 0.. {
            let snapshot = rank.clone();
            for n in set {
                if snapshot.contains_key(n) {
                    continue;
                }
                if self.finite(n, round, &snapshot, set) {
                    rank.insert(n.clone(), round);
                }
            }
            if rank.len() == snapshot.len() {
                break;
            }
        }
        rank
    }

    fn finite(
        &self,
        n: &str,
        round: usize,
        snapshot: &std::collections::BTreeMap<String, usize>,
        set: &std::collections::BTreeSet<String>,
    ) -> bool {
        self.closures.contains_key(n)
            || self.lists.contains(n)
            || self.maps.contains(n)
            || self.sets.contains(n)
            || self.options.contains(n)
            || self.results.contains(n)
            || if self.decls[n].0 {
                self.decls[n].1.iter().any(|(_, fs)| self.case_ok(fs, round, snapshot, set))
            } else {
                self.case_ok(&self.decls[n].1[0].1, round, snapshot, set)
            }
    }

    fn spell(&self, t: &almide_lang::types::Ty, set: &std::collections::BTreeSet<String>, names: &[String]) -> NTy {
        match self.kind(t, set) {
            Some(Ok(k)) => k,
            Some(Err(m)) => NTy::Rec(names.iter().position(|x| *x == m).expect("kept") as u16),
            None => unreachable!("pruned above"),
        }
    }

    fn decl_of(
        &self,
        n: &str,
        names: &[String],
        set: &std::collections::BTreeSet<String>,
        rank: &std::collections::BTreeMap<String, usize>,
    ) -> RecDecl {
        let spell = |t: &almide_lang::types::Ty| self.spell(t, set, names);
        if let Some(t) = self.runtime_types.get(n) {
            return RecDecl { name: n.to_string(), alias: Some(t.rust()), ..RecDecl::default() };
        }
        if let Some(almide_lang::types::Ty::Fn { params, ret, .. }) = self.closures.get(n) {
            let scalar_or_heap = |t: &almide_lang::types::Ty| {
                if is_f64_scalar(t) { NTy::F64 } else if matches!(t, almide_lang::types::Ty::Unit) { NTy::I64 } else { spell(t) }
            };
            let result = (!matches!(ret.as_ref(), almide_lang::types::Ty::Unit)).then(|| scalar_or_heap(ret));
            return RecDecl { name: n.to_string(), alias: Some("__AlmdClosure"),
                closure_of: Some((params.iter().map(scalar_or_heap).collect(), result)), ..RecDecl::default() };
        }
        if n == VALUE_KEY {
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: None, alias: Some("AlmideValue"), default_tag: None, option_of: None, result_of: None, map_of: None, eq_safe: true, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        if n == MATRIX_KEY {
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: None, alias: Some("AlmideMatrix"), default_tag: None, option_of: None, result_of: None, map_of: None, eq_safe: false, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        if let Some(decl) = float_container_decl(n) {
            return decl;
        }
        if n == BYTES_KEY {
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: None, alias: Some("AlmideList<u8>"), default_tag: None, option_of: None, result_of: None, map_of: None, eq_safe: false, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        let (is_enum, cases) = &self.decls[n];
        let eq_safe = self.exact_eq_decl(n, &mut Default::default());
        if self.maps.contains(n) {
            let scalar = |t: &almide_lang::types::Ty| if *t == almide_lang::types::Ty::Float32 { NTy::F32 } else { spell(t) };
            let (k, v) = (scalar(&cases[0].1[0]), scalar(&cases[0].1[1]));
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: None, alias: None, default_tag: None, option_of: None, result_of: None, map_of: Some((k, v)), eq_safe: false, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        if self.sets.contains(n) {
            let e = &cases[0].1[0];
            let kind = match float_container_key(e) {
                Some(k) => NTy::Rec(names.iter().position(|x| *x == k).expect("float container named") as u16),
                None => set_element_kind(e).unwrap_or_else(|| spell(e)),
            };
            return RecDecl { name: n.to_string(), set_of: Some(kind), ..RecDecl::default() };
        }
        if self.options.contains(n) {
            let p = spell(&cases[0].1[0]);
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: None, alias: None, default_tag: None, option_of: Some(p), result_of: None, map_of: None, eq_safe: false, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        if self.results.contains(n) {
            let (o, e) = (spell(&cases[0].1[0]), spell(&cases[0].1[1]));
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: None, alias: None, default_tag: None, option_of: None, result_of: Some((o, e)), map_of: None, eq_safe: false, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        if self.lists.contains(n) {
            return RecDecl { name: n.to_string(), fields: Vec::new(), cases: None, list_of: Some(spell(&cases[0].1[0])), alias: None, default_tag: None, option_of: None, result_of: None, map_of: None, eq_safe: false, ord_safe: false, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None };
        }
        let ord_safe = self.exact_order_decl(n, &mut Default::default());
        if *is_enum {
            let r = rank[n];
            let default_tag = cases.iter().find(|(_, fs)| self.case_ok(fs, r, rank, set)).map(|c| c.0);
            RecDecl {
                default_tag,
                name: n.to_string(),
                fields: Vec::new(),
                cases: Some(cases.iter().map(|(t, fs)| (*t, fs.iter().map(spell).collect())).collect()),
                list_of: None,
                alias: None,
                option_of: None,
                result_of: None,
                map_of: None,
                eq_safe, ord_safe, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: None,
            }
        } else {
            RecDecl { name: n.to_string(), fields: cases[0].1.iter().map(spell).collect(), cases: None, list_of: None, alias: None, default_tag: None, option_of: None, result_of: None, map_of: None, eq_safe, ord_safe, set_of: None, closure_of: None, cell_of: None, eq_fields: None, record_labels: self.record_labels.get(n).cloned() }
        }
    }
}

thread_local! {
    static REGION_NAMES: RefCell<std::collections::BTreeSet<String>> = const { RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn is_region(i: u16) -> bool {
    RECS.with(|r| {
        r.borrow().get(i as usize).is_some_and(|d| d.cases.is_some() && REGION_NAMES.with(|n| n.borrow().contains(&d.name)))
    })
}

pub(crate) fn box_new(i: u16) -> &'static str {
    if is_region(i) { "almide_rgn_alloc" } else { "Box::new" }
}

pub(crate) fn snapshot() -> Vec<RecDecl> {
    RECS.with(|r| r.borrow().clone())
}
pub(crate) fn restore(recs: Vec<RecDecl>) {
    RECS.with(|r| *r.borrow_mut() = recs);
}

fn alias_target(d: &RecDecl) -> Option<String> {
    if let Some(t) = d.cell_of { return Some(format!("std::rc::Rc<std::cell::RefCell<Option<{}>>>", owned_ty(t))); }
    if let Some(a) = d.alias {
        return Some(a.to_string());
    }
    if let Some((k, v)) = d.map_of {
        return Some(format!("AlmideMap<{}, {}>", owned_ty(k), owned_ty(v)));
    }
    d.set_of.map(|e| format!("AlmideSet<{}>", owned_ty(e)))
}

pub(crate) fn alias_targets() -> String {
    RECS.with(|r| r.borrow().iter().filter_map(alias_target).map(|t| t + ";\n").collect())
}

pub(crate) fn scalar_carrier_kind(t: &almide_lang::types::Ty) -> Option<NTy> {
    use almide_lang::types::{constructor::TypeConstructorId, Ty};
    match t {
        Ty::Applied(TypeConstructorId::Option, a)
            if a.len() == 1 && is_lane_scalar(&a[0]) => Some(NTy::Opt),
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && a[1] == Ty::String => {
            if is_lane_scalar(&a[0]) || a[0] == Ty::Unit { Some(NTy::Res) }
            else if a[0] == Ty::String { Some(NTy::ResStr) }
            else { None }
        }
        _ => None,
    }
}


#[cfg(test)]
#[path = "render_native_carrier_types_test.rs"]
mod carrier_types_test;

pub(crate) fn float_container_key(t: &almide_lang::types::Ty) -> Option<String> {
    use almide_lang::types::{constructor::TypeConstructorId as C, Ty};
    let lane = |t: &Ty| match t {
        Ty::Float | Ty::Float64 => Some(NTy::F64),
        Ty::Float32 => Some(NTy::F32),
        _ => None,
    };
    match t {
        Ty::Applied(C::List, a) if a.len() == 1 => lane(&a[0]).map(|k| format!("List<{k:?}>")),
        Ty::Applied(C::Option, a) if a.len() == 1 => lane(&a[0]).map(|k| format!("Option<{k:?}>")),
        _ => None,
    }
}

fn float_container_decl(n: &str) -> Option<RecDecl> {
    let k = |s: &str| match s {
        "F64>" => Some(NTy::F64),
        "F32>" => Some(NTy::F32),
        _ => None,
    };
    if let Some(e) = n.strip_prefix("List<").and_then(k) {
        return Some(RecDecl { name: n.to_string(), list_of: Some(e), ..RecDecl::default() });
    }
    n.strip_prefix("Option<").and_then(k).map(|p| RecDecl { name: n.to_string(), option_of: Some(p), ..RecDecl::default() })
}

pub(crate) fn set_element_kind(t: &almide_lang::types::Ty) -> Option<NTy> {
    use almide_lang::types::Ty;
    match t {
        Ty::Float32 => Some(NTy::F32),
        Ty::Float => Some(NTy::F64),
        Ty::Bool => Some(NTy::Bool),
        _ => None,
    }
}

fn native_set_element_type(t: &almide_lang::types::Ty) -> Result<(), crate::lower::LowerError> {
    if float_container_key(t).is_some() {
        return Ok(());
    }
    exact_set_component(t)
}

fn exact_set_component(t: &almide_lang::types::Ty) -> Result<(), crate::lower::LowerError> {
    use almide_lang::types::{Ty, constructor::TypeConstructorId};
    match t {
        Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 | Ty::String | Ty::Bytes => Ok(()),
        Ty::Applied(TypeConstructorId::List | TypeConstructorId::Set | TypeConstructorId::Option, a) if a.len() == 1 => exact_set_component(&a[0]),
        Ty::Named(..) | Ty::Tuple(_) | Ty::Record { .. } => if RECS.with(|r| r.borrow().iter().any(|d| d.name == block_key(t) && (d.eq_safe || d.eq_fields.is_some()))) {
            Ok(())
        } else {
            Err(crate::render_native::wall("native: a Set element type with no exact runtime representation"))
        },
        _ => Err(crate::render_native::wall("native: a Set element type with no exact runtime representation")),
    }
}

pub(crate) fn native_set_element_kind(t: NTy) -> bool {
    match t {
        NTy::I64 | NTy::Str | NTy::Vec | NTy::VecStr | NTy::Bool | NTy::F64 | NTy::Opt => true,
        NTy::Rec(i) => is_bytes(t) || RECS.with(|r| r.borrow().get(i as usize).is_some_and(|d| d.eq_safe || d.eq_fields.is_some()))
            || list_elem(i).or_else(|| set_elem(i)).or_else(|| option_payload(i)).is_some_and(native_set_element_kind),
        _ => false,
    }
}

#[cfg(test)]
mod set_element_tests {
    use super::*;
    use almide_lang::types::Ty;

    #[test]
    fn set_elements_preserve_runtime_types_recursively() {
        for e in [Ty::Float32, Ty::Bool, Ty::Float, Ty::Int8, Ty::UInt64, Ty::Int, Ty::String, Ty::Bytes, Ty::list(Ty::Int), Ty::list(Ty::String), Ty::list(Ty::list(Ty::Int)), Ty::set_of(Ty::String)] {
            assert!(is_native_set(&Ty::set_of(e.clone())), "{e:?}");
        }
        assert_eq!(set_element_kind(&Ty::Bool), Some(NTy::Bool));
        assert_eq!(set_element_kind(&Ty::Float), Some(NTy::F64));
        for e in [Ty::set_of(Ty::Float32), Ty::list(Ty::Bool), Ty::set_of(Ty::Bool)] {
            assert!(!is_native_set(&Ty::set_of(e.clone())), "{e:?}");
        }
        for e in [Ty::list(Ty::Float32), Ty::list(Ty::Float)] {
            assert!(is_native_set(&Ty::set_of(e.clone())), "{e:?}");
        }
    }
}

pub(crate) fn tuple_type_of(fields: &[NTy]) -> u16 {
    let existing = RECS.with(|r| r.borrow().iter().position(|d| d.name.starts_with("Tuple(") && d.fields == fields && d.cases.is_none()));
    existing.map(|i| i as u16).unwrap_or_else(|| slots_type_of(fields))
}

pub(crate) fn tuple_fields(i: u16) -> Option<Vec<NTy>> {
    RECS.with(|r| r.borrow().get(i as usize)
        .filter(|d| d.name.starts_with("Tuple(") && d.cases.is_none())
        .map(|d| d.fields.clone()))
}

pub(crate) fn record_fields(i: u16) -> Option<(bool, Vec<(String, NTy)>)> {
    RECS.with(|r| {
        let r = r.borrow(); let d = r.get(i as usize)?;
        let (anonymous, labels) = d.record_labels.as_ref()?;
        (labels.len() == d.fields.len()).then(|| (*anonymous, labels.iter().cloned().zip(d.fields.iter().copied()).collect()))
    })
}
