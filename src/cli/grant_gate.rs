use std::collections::{BTreeMap, BTreeSet, HashSet};

use almide::ir::effect::{Effect, EffectMap, FunctionEffects};

use super::place_gate::{self, ScopedUses, WantedPlace};
use crate::project::{FetchedDep, NativeGrant, PackageGrant, PackageOrigin, Places, Project};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunKind {
    Program,
    Module,
    Tests,
}

#[derive(Debug, Default, Clone)]
struct Reach {
    kinds: BTreeMap<Effect, String>,
    natives: BTreeMap<String, String>,
}

impl Reach {
    fn add(&mut self, fe: &FunctionEffects) {
        for e in &fe.transitive {
            self.kinds.entry(*e).or_insert_with(|| fe.paths.get(e).cloned().unwrap_or_default());
        }
        for (key, path) in &fe.native {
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
    }
}

#[derive(Debug, Default, Clone)]
struct Charged {
    program: Reach,
    tests: Reach,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub table: Vec<String>,
    pub allow: Option<Vec<String>>,
    pub native: Option<Vec<String>>,
    pub places: Vec<WantedPlace>,
}

const YOURS: &str = "    <- the places the program computes are yours to write";

impl Wanted {
    pub fn lines(&self) -> Vec<String> {
        let list = |key: &str, items: &[String]| format!("{key} = [{}]", items.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", "));
        let shown = |p: &WantedPlace| {
            let items: Vec<String> = p.items.iter().cloned().chain(p.open.then(|| "…".to_string())).collect();
            list(p.kind.key(), &items)
        };
        let mut out = vec![format!("[{}]", crate::project::table_header(&self.table))];
        out.extend(self.allow.as_ref().map(|a| list("allow", a)));
        out.extend(self.native.as_ref().map(|n| list("native", n)));
        let (fs, others): (Vec<&WantedPlace>, Vec<&WantedPlace>) = self.places.iter().partition(|p| !p.kind.table().is_empty());
        if !fs.is_empty() {
            let sides = fs.iter().map(|p| shown(p)).collect::<Vec<_>>().join(", ");
            out.push(format!("fs = {{ {sides} }}{}", if fs.iter().any(|p| p.open) { YOURS } else { "" }));
        }
        for p in others {
            out.push(format!("{}{}", shown(p), if p.open { YOURS } else { "" }));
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

fn charges(map: &EffectMap, kind: RunKind) -> BTreeMap<String, Charged> {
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

fn root_refusal(
    proj: &Project,
    pk: &Packages<'_>,
    charged: &BTreeMap<String, Charged>,
    uses: &BTreeMap<String, ScopedUses>,
    kind: RunKind,
) -> Result<Option<Refusal>, String> {
    let Some(allow) = &proj.permissions else { return Ok(None) };
    let allowed = super::allowed_permissions_or_report(allow)?;
    let test_allow = proj.test_allow.clone().unwrap_or_default();
    let mut allowed_in_tests = allowed.clone();
    allowed_in_tests.extend(crate::project::allowed_effects(&test_allow).unwrap_or_default());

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
    let (mut program_uses, mut test_uses) = (Vec::new(), Vec::new());
    for (package, scoped) in uses {
        let held_here = |u: &&place_gate::PlaceUse| package.is_empty() || u.kind != place_gate::PlaceKind::Kv;
        program_uses.extend(scoped.program.iter().filter(held_here).cloned());
        test_uses.extend(scoped.tests.iter().filter(held_here).cloned());
    }
    let mut granted_now = allowed.clone();
    granted_now.extend(missing.iter().copied());
    let program_bound = place_gate::Bound {
        table: "permissions".to_string(),
        granted: place_gate::kinds_granted(&granted_now),
        places: &proj.places,
        commands: false,
        stores: place_gate::Stores { exact: proj.places.kv.as_deref().filter(|_| kind != RunKind::Tests), also_named: &[] },
    };
    let program_places = place_gate::judge(&pk.root_dir, &program_bound, None, &proj.except, &program_uses);
    let test_only: std::collections::HashSet<Effect> =
        crate::project::allowed_effects(&test_allow).unwrap_or_default().into_iter().chain(missing_in_tests.iter().copied()).collect();
    let test_places_joined = place_gate::joined(&proj.test_places, &proj.places);
    let test_bound = place_gate::Bound {
        table: "permissions.test".to_string(),
        granted: place_gate::kinds_granted(&test_only),
        places: &test_places_joined,
        commands: false,
        stores: place_gate::Stores { exact: proj.test_places.kv.as_deref(), also_named: &program_uses },
    };
    let test_places = place_gate::judge(&pk.root_dir, &test_bound, None, &proj.except, &test_uses);
    items.extend(program_places.items.iter().cloned());
    items.extend(test_places.items.iter().cloned());
    if items.is_empty() {
        return Ok(None);
    }
    let written_native: Vec<String> = proj.native_grants.iter().map(|(entry, _)| entry.clone()).collect();
    let mut wanted = Vec::new();
    if !missing.is_empty() || !missing_native.is_empty() || !program_places.wanted.is_empty() {
        wanted.push(Wanted {
            table: vec!["permissions".to_string()],
            allow: (!missing.is_empty()).then(|| with_added(allow, missing.iter().map(|e| e.to_string()))),
            native: (!missing_native.is_empty()).then(|| with_added(&written_native, missing_native)),
            places: program_places.wanted,
        });
    }
    if !missing_in_tests.is_empty() || !test_places.wanted.is_empty() {
        wanted.push(Wanted {
            table: vec!["permissions".to_string(), "test".to_string()],
            allow: (!missing_in_tests.is_empty()).then(|| with_added(&test_allow, missing_in_tests.iter().map(|e| e.to_string()))),
            native: None,
            places: test_places.wanted,
        });
    }
    Ok(Some(Refusal { title: "the program reaches what [permissions] does not allow".to_string(), items, wanted }))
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

fn dependency_refusal(proj: &Project, pk: &Packages<'_>, key: &str, charged: &Charged, uses: Option<&ScopedUses>) -> Option<Refusal> {
    let mut reach = charged.program.clone();
    reach.join(&charged.tests);
    let uses = uses.map(ScopedUses::all).unwrap_or_default();
    if reach.kinds.is_empty() && reach.natives.keys().all(|k| k == key) && uses.is_empty() {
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
    let mut granted_now = allowed.clone();
    granted_now.extend(missing.iter().copied());
    let places = grants.iter().fold(Places::default(), |held, g| place_gate::joined(&held, &g.places));
    let bound = place_gate::Bound {
        table: table.clone(),
        granted: place_gate::kinds_granted(&granted_now),
        places: &places,
        commands: true,
        stores: place_gate::Stores { exact: places.kv.as_deref(), also_named: &[] },
    };
    let program = proj.permissions.as_ref().map(|_| &proj.places);
    let verdict = place_gate::judge(&pk.root_dir, &bound, program, &proj.except, &uses);
    items.extend(verdict.items.iter().cloned());
    if items.is_empty() {
        return None;
    }
    let written_allow: Vec<String> = grants.iter().flat_map(|g| g.allow.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect();
    let written_native: Vec<String> = native.iter().map(|(entry, _)| entry.clone()).collect();
    let how = if crate::native_grant::is_direct(proj, fd) { "" } else { " (required by another dependency)" };
    Some(Refusal {
        title: format!(
            "dependency `{}`{how} reaches what {} does not grant it",
            fd.pkg_id.name,
            proj.root.join("almide.toml").display()
        ),
        items,
        wanted: vec![Wanted {
            table: path,
            allow: (!missing.is_empty()).then(|| with_added(&written_allow, missing.iter().map(|e| e.to_string()))),
            native: (!missing_native.is_empty()).then(|| with_added(&written_native, missing_native)),
            places: verdict.wanted,
        }],
    })
}

pub(crate) fn refusals(ir: &almide::ir::IrProgram, map: &EffectMap, proj: &Project, kind: RunKind) -> Result<Vec<Refusal>, String> {
    let charged = charges(map, kind);
    let uses = place_gate::uses(ir, map, kind);
    let needs_deps = charged.keys().any(|k| !k.is_empty());
    let fetched = if needs_deps { crate::project_fetch::fetch_all_deps(proj)? } else { Vec::new() };
    let pk = Packages::new(proj, &fetched);
    let mut out = Vec::new();
    out.extend(root_refusal(proj, &pk, &charged, &uses, kind)?);
    for (key, c) in charged.iter().filter(|(k, _)| !k.is_empty()) {
        out.extend(dependency_refusal(proj, &pk, key, c, uses.get(key)));
    }
    Ok(out)
}

pub(crate) fn unreached_past_the_grant(map: &EffectMap, proj: &Project, kind: RunKind) -> Vec<String> {
    let Some(allow) = proj.permissions.as_ref().filter(|_| kind != RunKind::Tests) else { return Vec::new() };
    let allowed = crate::project::allowed_effects(allow).unwrap_or_default();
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
    for r in refusals {
        super::err(&format!("error: capability violation: {}", r.title));
        for item in &r.items {
            super::err(item);
        }
        if r.wanted.is_empty() {
            continue;
        }
        super::err(&format!("  hint: the lines that allow exactly this, in {} (`almide grant` writes them):", manifest.display()));
        for w in &r.wanted {
            for line in w.lines() {
                super::err(&format!("    {line}"));
            }
        }
    }
}
