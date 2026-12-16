use std::collections::{BTreeMap, BTreeSet, HashSet};

use almide::ir::effect::{Effect, EffectMap, FunctionEffects};

use super::grant_exact::{Elsewhere, Others, Scope};
use super::place_gate::{self, PlaceKind, ScopedUses, WantedPlace};
use crate::project::{FetchedDep, NativeGrant, PackageGrant, PackageOrigin, Places, Project};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunKind {
    Program,
    Module,
    Tests,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Reach {
    pub kinds: BTreeMap<Effect, String>,
    pub natives: BTreeMap<String, String>,
    /// The kv stores named by a string literal (#5182): an entry's own
    /// names, read by the other entries of its package through
    /// `entry-reach`, since a store list is exact for the package, not for
    /// one entry.
    pub stores: BTreeSet<String>,
}

impl Reach {
    fn add(&mut self, fe: &FunctionEffects) {
        for e in &fe.transitive {
            self.kinds.entry(*e).or_insert_with(|| fe.paths.get(e).cloned().unwrap_or_default());
        }
        for (key, path) in fe.native.iter().chain(&fe.reviewed_native) {
            self.natives.entry(key.clone()).or_insert_with(|| path.clone());
        }
        if fe.package.is_empty() {
            return;
        }
        for (e, path) in &fe.closures {
            self.kinds.entry(*e).or_insert_with(|| path.clone());
        }
        for (key, path) in &fe.closure_native {
            self.natives.entry(key.clone()).or_insert_with(|| path.clone());
        }
    }

    fn join(&mut self, other: &Reach) {
        for (e, path) in &other.kinds {
            self.kinds.entry(*e).or_insert_with(|| path.clone());
        }
        for (key, path) in &other.natives {
            self.natives.entry(key.clone()).or_insert_with(|| path.clone());
        }
        self.stores.extend(other.stores.iter().cloned());
    }
}

#[derive(Debug, Default, Clone)]
pub(super) struct Charged {
    pub program: Reach,
    pub tests: Reach,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Dropped {
    pub allow: Vec<String>,
    pub places: Vec<PlaceKind>,
}

impl Dropped {
    pub fn is_empty(&self) -> bool {
        self.allow.is_empty() && self.places.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub allow: Option<Vec<String>>,
    pub native: Vec<String>,
    pub places: Places,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub table: Vec<String>,
    pub allow: Option<Vec<String>>,
    pub native: Option<Vec<String>>,
    pub places: Vec<WantedPlace>,
    pub dropped: Dropped,
    pub held: Held,
}

const YOURS: &str = "    <- the places the program computes are yours to write";

impl Wanted {
    fn changes(&self) -> bool {
        self.allow.is_some() || self.native.is_some() || !self.places.is_empty() || !self.dropped.is_empty()
    }

    fn place(&self, kind: PlaceKind) -> Option<WantedPlace> {
        if self.dropped.places.contains(&kind) {
            return None;
        }
        let held = || kind.list(&self.held.places).map(|items| WantedPlace { kind, items: items.clone(), open: false, everything: Vec::new() });
        self.places.iter().find(|p| p.kind == kind).cloned().or_else(held)
    }

    pub fn lines(&self) -> Vec<String> {
        let list = |key: &str, items: &[String]| format!("{key} = [{}]", items.iter().map(|n| crate::project::toml_quoted(n)).collect::<Vec<_>>().join(", "));
        let yours = |p: &WantedPlace| p.open || !p.everything.is_empty();
        let shown = |p: &WantedPlace| {
            let items: Vec<String> = p.items.iter().cloned().chain(yours(p).then(|| "…".to_string())).collect();
            list(p.kind.key(), &items)
        };
        let mut out = vec![format!("[{}]", crate::project::table_header(&self.table))];
        let allow = self.allow.clone().or_else(|| self.held.allow.clone());
        out.extend(allow.map(|a| list("allow", &a)));
        let native = self.native.clone().unwrap_or_else(|| self.held.native.clone());
        if !native.is_empty() {
            out.push(list("native", &native));
        }
        let places: Vec<WantedPlace> = PlaceKind::ALL.into_iter().filter_map(|kind| self.place(kind)).collect();
        let (fs, others): (Vec<&WantedPlace>, Vec<&WantedPlace>) = places.iter().partition(|p| !p.kind.table().is_empty());
        if !fs.is_empty() {
            let sides = fs.iter().map(|p| shown(p)).collect::<Vec<_>>().join(", ");
            out.push(format!("fs = {{ {sides} }}{}", if fs.iter().any(|p| yours(p)) { YOURS } else { "" }));
        }
        for p in others {
            out.push(format!("{}{}", shown(p), if yours(p) { YOURS } else { "" }));
        }
        out
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Refusal {
    pub title: String,
    pub items: Vec<String>,
    pub wanted: Vec<Wanted>,
}

pub(super) fn charges(map: &EffectMap, kind: RunKind) -> BTreeMap<String, Charged> {
    let mut scopes: Vec<(&String, &FunctionEffects)> = map.functions.iter().chain(map.top_levels.iter()).collect();
    scopes.sort_by_key(|(name, _)| (name.as_str() != "main", name.as_str()));
    let mut out: BTreeMap<String, Charged> = BTreeMap::new();
    for (_, fe) in scopes {
        if fe.library {
            continue;
        }
        let charged = out.entry(fe.package.clone()).or_default();
        match judged_in_tests(fe, kind) {
            Some(false) => charged.program.add(fe),
            Some(true) => charged.tests.add(fe),
            None => {}
        }
    }
    out
}

pub(crate) fn judged_in_tests(fe: &FunctionEffects, kind: RunKind) -> Option<bool> {
    let by_program = match kind {
        RunKind::Program => fe.reached || fe.unentered_reached,
        RunKind::Module => fe.reached,
        RunKind::Tests => false,
    };
    match (by_program, kind) {
        (true, _) => Some(false),
        (false, RunKind::Tests) if fe.reached || fe.test_reached => Some(true),
        (false, _) if fe.test_reached => Some(true),
        _ => None,
    }
}

struct Packages<'a> {
    proj: &'a Project,
    fetched: &'a [FetchedDep],
    root: PackageOrigin,
    root_dir: std::path::PathBuf,
}

impl<'a> Packages<'a> {
    fn new(proj: &'a Project, fetched: &'a [FetchedDep]) -> Self {
        let root = std::fs::canonicalize(&proj.root).unwrap_or_else(|_| proj.root.clone());
        Packages { proj, fetched, root: PackageOrigin::Path(root.clone()), root_dir: root }
    }

    fn dep(&self, key: &str) -> Option<&'a FetchedDep> {
        self.fetched.iter().find(|fd| fd.pkg_id.mod_name() == key)
    }

    fn origin(&self, key: &str) -> Option<PackageOrigin> {
        if key.is_empty() { Some(self.root.clone()) } else { self.dep(key).map(|fd| fd.origin.clone()) }
    }

    fn shown(&self, key: &str) -> String {
        if key.is_empty() { "this package".to_string() } else { self.dep(key).map_or_else(|| format!("`{key}`"), |fd| format!("`{}`", fd.pkg_id.name)) }
    }

    fn entry(&self, key: &str) -> String {
        if key.is_empty() { ".".to_string() } else { self.dep(key).map_or_else(|| key.to_string(), |fd| crate::native_grant::entry_for(self.proj, fd)) }
    }

    fn covered(&self, grants: &[(String, NativeGrant)], key: &str) -> bool {
        self.origin(key).is_some_and(|origin| grants.iter().any(|(_, g)| g.covers(&self.proj.dependencies, &origin)))
    }
}

fn with_added(written: &[String], added: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = written.to_vec();
    for a in added {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

fn is_parent(name: &str) -> bool {
    Effect::from_name(name).is_none() && Effect::granted_by(name).is_some()
}

fn parents_written(table: &str, written: &[String], items: &mut Vec<String>) -> bool {
    let mut any = false;
    for name in written.iter().filter(|n| is_parent(n)) {
        let leaves: Vec<String> = Effect::granted_by(name).unwrap_or_default().iter().map(|e| format!("\"{e}\"")).collect();
        items.push(format!(
            "  `{name}` in [{table}].allow names a group, and a grant names kinds: write the ones reached instead (`{name}` holds {})",
            leaves.join(", ")
        ));
        any = true;
    }
    any
}

fn exact(written: &[String], unused: &[Effect], added: &[Effect]) -> (Vec<String>, Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    let mut dropped = Vec::new();
    for name in written {
        let leaves = Effect::granted_by(name).unwrap_or_default();
        let kept: Vec<String> = if is_parent(name) || leaves.iter().any(|leaf| unused.contains(leaf)) {
            dropped.push(name.clone());
            leaves.iter().filter(|leaf| !unused.contains(leaf)).map(|leaf| leaf.to_string()).collect()
        } else {
            vec![name.clone()]
        };
        out = with_added(&out, kept);
    }
    (with_added(&out, added.iter().map(|e| e.to_string())), dropped)
}

fn program_reaches(c: &BTreeMap<String, Charged>, e: Effect) -> bool {
    c.values().any(|charged| charged.program.kinds.contains_key(&e))
}

fn tests_reach(c: &BTreeMap<String, Charged>, e: Effect) -> bool {
    c.values().any(|charged| charged.tests.kinds.contains_key(&e))
}

fn package_reaches(c: &BTreeMap<String, Charged>, key: &str, e: Effect) -> bool {
    c.get(key).is_some_and(|charged| charged.program.kinds.contains_key(&e) || charged.tests.kinds.contains_key(&e))
}

const EXACTLY: &str = "a grant lists exactly what is reached";

#[derive(Default)]
struct Unused {
    gone: Vec<Effect>,
    to_tests: Vec<Effect>,
}

fn unused_by_the_program(allowed: &HashSet<Effect>, whole: &Charged, others: &mut Others<'_>, items: &mut Vec<String>) -> Unused {
    let mut unused = Unused::default();
    for e in Effect::ALL.into_iter().filter(|e| allowed.contains(e) && !whole.program.kinds.contains_key(e)) {
        if others.any(Scope::Program, |c| program_reaches(c, e)) != Elsewhere::Unreached {
            continue;
        }
        unused.gone.push(e);
        if whole.tests.kinds.contains_key(&e) || others.any(Scope::Tests, |c| tests_reach(c, e)) == Elsewhere::Reached {
            unused.to_tests.push(e);
            items.push(format!("  {e} is in [permissions].allow and only tests reach it: {EXACTLY}, so it moves to [permissions.test].allow"));
        } else {
            items.push(format!("  {e} is in [permissions].allow and nothing the program reaches uses it: {EXACTLY}, so remove it"));
        }
    }
    unused
}

fn unused_by_the_tests(granted: &HashSet<Effect>, allowed: &HashSet<Effect>, whole: &Charged, others: &mut Others<'_>, items: &mut Vec<String>) -> Vec<Effect> {
    let mut gone = Vec::new();
    for e in Effect::ALL.into_iter().filter(|e| granted.contains(e)) {
        if allowed.contains(&e) {
            if others.any(Scope::Program, |c| program_reaches(c, e)) == Elsewhere::Reached {
                gone.push(e);
                items.push(format!("  {e} is in [permissions.test].allow and [permissions].allow holds it for the program: {EXACTLY} past the program's, so remove it"));
            }
        } else if !whole.tests.kinds.contains_key(&e) && others.any(Scope::Tests, |c| tests_reach(c, e)) == Elsewhere::Unreached {
            gone.push(e);
            items.push(format!("  {e} is in [permissions.test].allow and no test reaches it: {EXACTLY}, so remove it"));
        }
    }
    gone
}

fn lists_past_their_kind(table: &str, places: &Places, granted: &[PlaceKind], items: &mut Vec<String>) -> Vec<PlaceKind> {
    let past: Vec<PlaceKind> = PlaceKind::ALL.into_iter().filter(|place| place.list(places).is_some() && !granted.contains(place)).collect();
    for place in &past {
        items.push(format!("  [{table}] `{}` lists places and no kind that has them is granted: a place list goes with its kind, so remove it", place.shown()));
    }
    past
}

fn carried_to_tests(moved: &[Effect], proj: &Project, wanted: &mut Vec<WantedPlace>) {
    for place in moved.iter().filter_map(|e| PlaceKind::of(*e)) {
        let held = place.list(&proj.test_places).is_some() || wanted.iter().any(|w| w.kind == place);
        if let Some(items) = place.list(&proj.places).filter(|_| !held) {
            wanted.push(WantedPlace { kind: place, items: items.clone(), open: false, everything: Vec::new() });
        }
    }
    wanted.sort_by_key(|w| w.kind);
}

fn program_store_list<'a>(proj: &'a Project, kind: RunKind, others: &mut Others<'_>) -> (Option<&'a [String]>, Vec<place_gate::PlaceUse>) {
    let Some(list) = proj.places.kv.as_deref().filter(|_| kind == RunKind::Program) else { return (None, Vec::new()) };
    match others.stores(Scope::Program, "") {
        Some(names) => {
            let named = names.into_iter().map(|name| place_gate::PlaceUse { kind: PlaceKind::Kv, place: Some(name), callee: String::new(), line: None });
            (Some(list), named.collect())
        }
        None => (None, Vec::new()),
    }
}

fn root_refusal(
    proj: &Project,
    pk: &Packages<'_>,
    charged: &BTreeMap<String, Charged>,
    uses: &BTreeMap<String, ScopedUses>,
    kind: RunKind,
    others: &mut Others<'_>,
) -> Result<Option<Refusal>, String> {
    let allow = &proj.permissions;
    let allowed = super::allowed_permissions_or_report(allow)?;
    let test_allow = proj.test_allow.clone().unwrap_or_default();
    let granted_to_tests: HashSet<Effect> = crate::project::allowed_effects(&test_allow).unwrap_or_default();
    let mut allowed_in_tests = allowed.clone();
    allowed_in_tests.extend(granted_to_tests.iter().copied());

    let mut whole = Charged::default();
    for c in charged.get("").into_iter().chain(charged.iter().filter(|(k, _)| !k.is_empty()).map(|(_, c)| c)) {
        whole.program.join(&c.program);
        whole.tests.join(&c.tests);
    }

    let mut items = Vec::new();
    let mut missing: Vec<Effect> = Vec::new();
    for (e, path) in &whole.program.kinds {
        if allowed.contains(e) {
            continue;
        }
        missing.push(*e);
        items.push(format!("  {e} is not in [permissions].allow"));
        push_path(&mut items, path);
        if let Some(note) = super::epoch15_category_note(*e, &allowed) {
            items.push(format!("  note: {note}"));
        }
    }
    let mut missing_in_tests: Vec<Effect> = Vec::new();
    for (e, path) in &whole.tests.kinds {
        if allowed_in_tests.contains(e) || missing.contains(e) {
            continue;
        }
        missing_in_tests.push(*e);
        items.push(format!("  {e} is not in [permissions].allow or [permissions.test].allow (only tests reach it)"));
        push_path(&mut items, path);
        if let Some(note) = super::epoch15_category_note(*e, &allowed_in_tests) {
            items.push(format!("  note: {note}"));
        }
    }
    let mut natives = whole.program.natives.clone();
    for (key, path) in &whole.tests.natives {
        natives.entry(key.clone()).or_insert_with(|| path.clone());
    }
    let mut missing_native: Vec<String> = Vec::new();
    for (key, path) in &natives {
        if pk.origin(key).is_none() || pk.covered(&proj.native_grants, key) {
            continue;
        }
        missing_native.push(pk.entry(key));
        items.push(format!("  the native code of {} is not in [permissions].native", pk.shown(key)));
        push_path(&mut items, path);
    }
    let narrow = !items.is_empty();
    let unused = if kind == RunKind::Program { unused_by_the_program(&allowed, &whole, others, &mut items) } else { Unused::default() };
    let unused_in_tests =
        if kind == RunKind::Tests { unused_by_the_tests(&granted_to_tests, &allowed, &whole, others, &mut items) } else { Vec::new() };
    let (mut program_uses, mut test_uses) = (Vec::new(), Vec::new());
    for (package, scoped) in uses {
        let held_here = |u: &&place_gate::PlaceUse| package.is_empty() || u.kind != place_gate::PlaceKind::Kv;
        program_uses.extend(scoped.program.iter().filter(held_here).cloned());
        test_uses.extend(scoped.tests.iter().filter(held_here).cloned());
    }
    let granted_now: HashSet<Effect> = allowed.iter().chain(&missing).filter(|e| !unused.gone.contains(e)).copied().collect();
    let (program_exact, named_elsewhere) = program_store_list(proj, kind, others);
    let program_bound = place_gate::Bound {
        table: "permissions".to_string(),
        granted: place_gate::kinds_granted(&granted_now),
        places: &proj.places,
        stores: place_gate::Stores { exact: program_exact, also_named: &named_elsewhere },
    };
    let past_program = if kind == RunKind::Program { lists_past_their_kind("permissions", &proj.places, &program_bound.granted, &mut items) } else { Vec::new() };
    let program_places = place_gate::judge(&pk.root_dir, &program_bound, None, &proj.except, &program_uses);
    let added_to_tests: Vec<Effect> =
        missing_in_tests.iter().chain(unused.to_tests.iter().filter(|e| !granted_to_tests.contains(e))).copied().collect();
    let test_only: HashSet<Effect> =
        granted_to_tests.iter().chain(&added_to_tests).filter(|e| !unused_in_tests.contains(e)).copied().collect();
    let test_places_joined = place_gate::joined(&proj.test_places, &proj.places);
    let test_bound = place_gate::Bound {
        table: "permissions.test".to_string(),
        granted: place_gate::kinds_granted(&test_only),
        places: &test_places_joined,
        stores: place_gate::Stores { exact: proj.test_places.kv.as_deref(), also_named: &program_uses },
    };
    let held_by_tests: Vec<PlaceKind> = place_gate::kinds_granted(&test_only.iter().chain(&granted_now).copied().collect());
    let past_tests = if kind == RunKind::Tests { lists_past_their_kind("permissions.test", &proj.test_places, &held_by_tests, &mut items) } else { Vec::new() };
    let mut test_places = place_gate::judge(&pk.root_dir, &test_bound, None, &proj.except, &test_uses);
    carried_to_tests(&unused.to_tests, proj, &mut test_places.wanted);
    let narrow = narrow || !program_places.items.is_empty() || !test_places.items.is_empty();
    items.extend(program_places.items.iter().cloned());
    items.extend(test_places.items.iter().cloned());
    let program_parents = kind == RunKind::Program && parents_written("permissions", allow, &mut items);
    let test_parents = kind == RunKind::Tests && parents_written("permissions.test", &test_allow, &mut items);
    if items.is_empty() {
        return Ok(None);
    }
    let written_native: Vec<String> = proj.native_grants.iter().map(|(entry, _)| entry.clone()).collect();
    let (allow_now, allow_dropped) = exact(allow, &unused.gone, &missing);
    let program = Wanted {
        table: vec!["permissions".to_string()],
        allow: (!missing.is_empty() || !unused.gone.is_empty() || program_parents).then_some(allow_now),
        native: (!missing_native.is_empty()).then(|| with_added(&written_native, missing_native)),
        places: program_places.wanted,
        dropped: Dropped { allow: allow_dropped, places: past_program },
        held: Held { allow: Some(allow.clone()), native: written_native, places: proj.places.clone() },
    };
    let (test_now, test_dropped) = exact(&test_allow, &unused_in_tests, &added_to_tests);
    let tests = Wanted {
        table: vec!["permissions".to_string(), "test".to_string()],
        allow: (!added_to_tests.is_empty() || !unused_in_tests.is_empty() || test_parents).then_some(test_now),
        native: None,
        places: test_places.wanted,
        dropped: Dropped { allow: test_dropped, places: past_tests },
        held: Held { allow: proj.test_allow.clone(), native: Vec::new(), places: proj.test_places.clone() },
    };
    let only_parents = unused.gone.is_empty() && unused_in_tests.is_empty() && (program_parents || test_parents);
    let title = match (narrow, kind) {
        (true, _) => "the program reaches what [permissions] does not allow",
        (false, _) if only_parents => "[permissions] names a group where a grant names kinds",
        (false, RunKind::Tests) => "[permissions.test] allows what no test reaches",
        (false, _) => "[permissions] allows what the program does not reach",
    };
    let wanted = [program, tests].into_iter().filter(Wanted::changes).collect();
    Ok(Some(Refusal { title: title.to_string(), items, wanted }))
}

fn push_path(items: &mut Vec<String>, path: &str) {
    if !path.is_empty() {
        items.push(format!("  path: {path}"));
    }
}

fn grants_of<'a>(proj: &'a Project, fd: &FetchedDep) -> Vec<&'a PackageGrant> {
    proj.package_grants.iter().filter(|g| g.package.covers(&proj.dependencies, &fd.origin)).collect()
}

pub(crate) fn dependency_bounds(proj: &Project) -> Result<BTreeMap<String, (String, Places)>, String> {
    if proj.dependencies.is_empty() {
        return Ok(BTreeMap::new());
    }
    let fetched = crate::project_fetch::fetch_all_deps(proj)?;
    let mut out = BTreeMap::new();
    for fd in &fetched {
        let table = crate::project::table_header(&["permissions".to_string(), "of".to_string(), crate::native_grant::entry_for(proj, fd)]);
        let places = grants_of(proj, fd).iter().fold(Places::default(), |held, g| place_gate::joined(&held, &g.places));
        out.insert(fd.pkg_id.mod_name(), (table, places));
    }
    Ok(out)
}

fn unused_by_the_package(key: &str, name: &str, table: &str, allowed: &HashSet<Effect>, reach: &Reach, others: &mut Others<'_>, items: &mut Vec<String>) -> Vec<Effect> {
    let mut gone = Vec::new();
    for e in Effect::ALL.into_iter().filter(|e| allowed.contains(e) && !reach.kinds.contains_key(e)) {
        if others.any(Scope::Either, |c| package_reaches(c, key, e)) == Elsewhere::Unreached {
            gone.push(e);
            items.push(format!("  {e} is in [{table}].allow and nothing the program or its tests reach in `{name}` uses it: {EXACTLY}, so remove it"));
        }
    }
    gone
}

fn dependency_refusal(
    proj: &Project,
    pk: &Packages<'_>,
    key: &str,
    charged: &Charged,
    uses: Option<&ScopedUses>,
    kind: RunKind,
    others: &mut Others<'_>,
) -> Option<Refusal> {
    let mut reach = charged.program.clone();
    reach.join(&charged.tests);
    let uses = uses.map(ScopedUses::all).unwrap_or_default();
    let granted = pk.dep(key).is_some_and(|fd| !grants_of(proj, fd).is_empty());
    if reach.kinds.is_empty() && reach.natives.keys().all(|k| k == key) && uses.is_empty() && !(granted && kind == RunKind::Program) {
        return None;
    }
    let Some(fd) = pk.dep(key) else {
        return Some(Refusal {
            title: format!("internal error: the program holds a module of package `{key}`, which is none of the resolved dependencies"),
            items: Vec::new(),
            wanted: Vec::new(),
        });
    };
    let grants = grants_of(proj, fd);
    let entry = crate::native_grant::entry_for(proj, fd);
    let path = vec!["permissions".to_string(), "of".to_string(), entry];
    let table = crate::project::table_header(&path);
    let allowed: HashSet<Effect> =
        grants.iter().flat_map(|g| crate::project::allowed_effects(&g.allow).unwrap_or_default()).collect();
    let native: Vec<(String, NativeGrant)> = grants.iter().flat_map(|g| g.native.iter().cloned()).collect();

    let mut items = Vec::new();
    let mut missing: Vec<Effect> = Vec::new();
    for (e, path) in &reach.kinds {
        if allowed.contains(e) {
            continue;
        }
        missing.push(*e);
        items.push(format!("  {e} is not in [{table}].allow"));
        push_path(&mut items, path);
    }
    let mut missing_native: Vec<String> = Vec::new();
    for (other, path) in &reach.natives {
        if other == key || pk.covered(&native, other) {
            continue;
        }
        missing_native.push(pk.entry(other));
        items.push(format!("  the native code of {} is not in [{table}].native", pk.shown(other)));
        push_path(&mut items, path);
    }
    let narrow = !items.is_empty();
    let unused = if kind == RunKind::Program {
        unused_by_the_package(key, &fd.pkg_id.name, &table, &allowed, &reach, others, &mut items)
    } else {
        Vec::new()
    };
    let granted_now: HashSet<Effect> = allowed.iter().chain(&missing).filter(|e| !unused.contains(e)).copied().collect();
    let places = grants.iter().fold(Places::default(), |held, g| place_gate::joined(&held, &g.places));
    let bound = place_gate::Bound {
        table: table.clone(),
        granted: place_gate::kinds_granted(&granted_now),
        places: &places,
        stores: place_gate::Stores { exact: places.kv.as_deref(), also_named: &[] },
    };
    let past = if kind == RunKind::Program { lists_past_their_kind(&table, &places, &bound.granted, &mut items) } else { Vec::new() };
    let verdict = place_gate::judge(&pk.root_dir, &bound, Some(&proj.places), &proj.except, &uses);
    let narrow = narrow || !verdict.items.is_empty();
    items.extend(verdict.items.iter().cloned());
    let written_allow: Vec<String> = grants.iter().flat_map(|g| g.allow.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect();
    let parents = kind == RunKind::Program && parents_written(&table, &written_allow, &mut items);
    if items.is_empty() {
        return None;
    }
    let written_native: Vec<String> = native.iter().map(|(entry, _)| entry.clone()).collect();
    let how = if crate::native_grant::is_direct(proj, fd) { "" } else { " (required by another dependency)" };
    let manifest = proj.root.join("almide.toml");
    let title = if narrow {
        format!("dependency `{}`{how} reaches what {} does not grant it", fd.pkg_id.name, manifest.display())
    } else {
        format!("{} grants dependency `{}`{how} what it does not reach", manifest.display(), fd.pkg_id.name)
    };
    let (allow_now, allow_dropped) = exact(&written_allow, &unused, &missing);
    let wanted = Wanted {
        table: path,
        allow: (!missing.is_empty() || !unused.is_empty() || parents).then_some(allow_now),
        native: (!missing_native.is_empty()).then(|| with_added(&written_native, missing_native)),
        places: verdict.wanted,
        dropped: Dropped { allow: allow_dropped, places: past },
        held: Held { allow: (!grants.is_empty()).then_some(written_allow), native: written_native, places: places.clone() },
    };
    Some(Refusal { title, items, wanted: vec![wanted] })
}

pub(crate) fn refusals(ir: &almide::ir::IrProgram, map: &EffectMap, proj: &Project, kind: RunKind) -> Result<Vec<Refusal>, String> {
    let charged = charges(map, kind);
    let uses = place_gate::uses(ir, map, kind);
    let granted = kind == RunKind::Program && !proj.package_grants.is_empty();
    let needs_deps = granted || charged.keys().any(|k| !k.is_empty());
    let fetched = if needs_deps { crate::project_fetch::fetch_all_deps(proj)? } else { Vec::new() };
    let pk = Packages::new(proj, &fetched);
    let mut others = Others::of(proj);
    let mut out = Vec::new();
    out.extend(root_refusal(proj, &pk, &charged, &uses, kind, &mut others)?);
    let mut keys: BTreeSet<String> = charged.keys().filter(|k| !k.is_empty()).cloned().collect();
    if granted {
        keys.extend(fetched.iter().filter(|fd| !grants_of(proj, fd).is_empty()).map(|fd| fd.pkg_id.mod_name()));
        out.extend(grants_of_no_package(proj, &fetched));
    }
    let none = Charged::default();
    for key in &keys {
        out.extend(dependency_refusal(proj, &pk, key, charged.get(key).unwrap_or(&none), uses.get(key), kind, &mut others));
    }
    for file in others.unread() {
        super::err(&format!("note: {file} does not compile, so what it reaches is not known and no grant is judged unused on its account"));
    }
    Ok(out)
}

fn grants_of_no_package(proj: &Project, fetched: &[FetchedDep]) -> Vec<Refusal> {
    let names_none = |g: &&PackageGrant| !fetched.iter().any(|fd| g.package.covers(&proj.dependencies, &fd.origin));
    proj.package_grants
        .iter()
        .filter(names_none)
        .map(|g| Refusal {
            title: format!(
                "[{}] names no package of this program: {EXACTLY}, so remove the table",
                crate::project::table_header(&["permissions".to_string(), "of".to_string(), g.entry.clone()])
            ),
            items: Vec::new(),
            wanted: Vec::new(),
        })
        .collect()
}

pub(crate) fn unreached_past_the_grant(map: &EffectMap, proj: &Project, kind: RunKind) -> Vec<String> {
    if kind == RunKind::Tests {
        return Vec::new();
    }
    let allowed = crate::project::allowed_effects(&proj.permissions).unwrap_or_default();
    let mut out: Vec<String> = map
        .functions
        .iter()
        .filter(|(_, fe)| !fe.library && fe.package.is_empty() && judged_in_tests(fe, kind) != Some(false))
        .filter(|(_, fe)| fe.transitive.iter().any(|e| !allowed.contains(e)))
        .map(|(name, _)| name.clone())
        .collect();
    out.sort();
    out
}

pub(crate) fn print(refusals: &[Refusal], manifest: &std::path::Path) {
    print_as(refusals, manifest, "error");
}

pub(crate) fn print_as(refusals: &[Refusal], manifest: &std::path::Path, level: &str) {
    for r in refusals {
        super::err(&format!("{level}: capability violation: {}", r.title));
        for item in &r.items {
            super::err(item);
        }
        if r.wanted.is_empty() {
            continue;
        }
        super::err(&format!("  hint: what {} writes to allow exactly this (`almide grant` writes it):", manifest.display()));
        for w in &r.wanted {
            for line in w.lines() {
                super::err(&format!("    {line}"));
            }
        }
        let unwritable = |p: &WantedPlace| p.items.iter().any(|i| i.chars().any(almide_base::err_text::almide_rt_errtext_is_escaped));
        if r.wanted.iter().any(|w| w.places.iter().any(unwritable)) {
            super::err("  note: almide.toml refuses an entry that holds a control or bidi character: write one that covers it, such as its directory");
        }
    }
}
