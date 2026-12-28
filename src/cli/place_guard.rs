use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use almide::intern::{sym, Sym};
use almide::ir::effect::Effect;
use almide::lower::place_guard::{self, CallGuard, LegGuards, MarkGuard, PlaceGuards};

use super::grant_gate::{self, RunKind};
use super::place_gate::{self, PlaceKind};
use super::proc_spawn::{attributed, attributed_all, marked, CommandAt};
use crate::project::{Exceptions, Places, Project, EVERY_PLACE};

const ITEM: &str = "\u{1f}";
const SECTION: &str = "\u{1e}";
const TWIN: &str = "placed_by";
const REFUSAL: &str = "__place_refusal";
const REFUSAL_WITH: &str = "__place_refusal_at";

const CARRY: &str = "__place_with";

const FS_UNJUDGED: &str = "fs: the place could not be judged, so the call is refused";
const FS_READS: &str = "fs_reads";
const PLACE_JUDGE: &str = "place_judge";
const PAIR: &str = "pair";
const FROM_THE_WORKING_DIRECTORY: &str = "cwd";

struct Judged {
    mark: &'static str,
    kind: PlaceKind,
    module: &'static str,
    literal_is_final: bool,
    carried: bool,
}

const JUDGED: &[Judged] = &[
    Judged { mark: "env_name", kind: PlaceKind::Env, module: "env", literal_is_final: true, carried: false },
    Judged { mark: "net_url", kind: PlaceKind::Net, module: "http", literal_is_final: false, carried: true },
    Judged { mark: "net_host", kind: PlaceKind::Net, module: "net", literal_is_final: false, carried: true },
];

type Calls = HashMap<(Sym, Sym), Vec<CallGuard>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Native,
    EmbeddedHost,
    StockModule,
}

fn slot(kind: PlaceKind) -> usize {
    PlaceKind::ALL.iter().position(|k| *k == kind).unwrap_or(0)
}

const DECLARED_FS: [PlaceKind; 2] = [PlaceKind::FsRead, PlaceKind::FsWrite];

fn declared_slot(kind: PlaceKind) -> usize {
    PlaceKind::ALL.len() + DECLARED_FS.iter().position(|k| *k == kind).unwrap_or(0)
}

fn is_fs(kind: PlaceKind) -> bool {
    matches!(kind, PlaceKind::FsRead | PlaceKind::FsWrite)
}

fn listed(list: Option<&Vec<String>>) -> String {
    match list {
        Some(l) if !l.iter().any(|e| e == EVERY_PLACE) => l.join(ITEM),
        _ => EVERY_PLACE.to_string(),
    }
}

fn from_the_working_directory(cwd: &Path, place: &str) -> Option<String> {
    let names = |p: &Path| -> Vec<String> {
        p.components().filter_map(|c| match c { Component::Normal(n) => Some(n.to_string_lossy().into_owned()), _ => None }).collect()
    };
    let (from, to) = (names(cwd), names(Path::new(place)));
    if !cwd.is_absolute() || !Path::new(place).is_absolute() {
        return None;
    }
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_string(); from.len() - shared];
    out.extend(to[shared..].iter().cloned());
    Some(if out.is_empty() { ".".to_string() } else { out.join("/") })
}

struct Held<'a> {
    root: &'a Path,
    cwd: Option<&'a Path>,
    program: &'a Places,
    except: &'a Exceptions,
    route: Route,
}

impl Held<'_> {
    fn fs_entries(&self, dir: &str) -> Vec<String> {
        if self.route == Route::StockModule {
            return vec![crate::project::fs_written(dir)];
        }
        let mut out = crate::project::fs_places(self.root, dir);
        if self.route == Route::EmbeddedHost {
            let seen: Vec<String> = self.cwd.into_iter().flat_map(|cwd| out.iter().filter_map(move |place| from_the_working_directory(cwd, place))).collect();
            for place in seen {
                if !out.contains(&place) {
                    out.push(place);
                }
            }
        }
        out
    }

    fn fs_listed(&self, kind: PlaceKind, places: &Places) -> String {
        let other = if kind == PlaceKind::FsRead { PlaceKind::FsWrite } else { PlaceKind::FsRead };
        match (kind.list(places), other.list(places)) {
            (None, None) => EVERY_PLACE.to_string(),
            (None, Some(_)) => String::new(),
            (Some(l), _) if l.iter().any(|e| e == EVERY_PLACE) => EVERY_PLACE.to_string(),
            (Some(l), _) => l.iter().flat_map(|dir| self.fs_entries(dir)).collect::<Vec<_>>().join(ITEM),
        }
    }

    fn grant(&self, kind: PlaceKind, own: Option<&(String, Places)>, held_by_the_host: bool) -> Option<String> {
        let of = |places: &Places| if is_fs(kind) { self.fs_listed(kind, places) } else { listed(kind.list(places)) };
        let program = if held_by_the_host { EVERY_PLACE.to_string() } else { of(self.program) };
        let (table, package) = match own {
            Some((table, places)) => (table.clone(), of(places)),
            None => ("permissions".to_string(), EVERY_PLACE.to_string()),
        };
        let excepted: Vec<String> = if is_fs(kind) { Vec::new() } else { kind.excepted(self.except).to_vec() };
        let needed = program != EVERY_PLACE || package != EVERY_PLACE || !excepted.is_empty();
        needed.then(|| [program, package, excepted.join(ITEM), table, kind.shown().to_string()].join(SECTION))
    }

    fn grants(&self, own: Option<&(String, Places)>) -> Vec<Option<String>> {
        let held_by_the_host = self.route != Route::StockModule;
        let mut out: Vec<Option<String>> = PlaceKind::ALL
            .iter()
            .map(|kind| (is_fs(*kind) || JUDGED.iter().any(|j| j.kind == *kind)).then(|| self.grant(*kind, own, is_fs(*kind) && held_by_the_host)).flatten())
            .collect();
        out.extend(DECLARED_FS.iter().map(|kind| self.grant(*kind, own, false)));
        out
    }

    fn leg(&self, bounds: &std::collections::BTreeMap<String, (String, Places)>) -> LegGuards {
        LegGuards {
            calls: calls(self.route == Route::Native),
            root: self.grants(None),
            packages: bounds.iter().map(|(key, own)| (sym(key), self.grants(Some(own)))).collect(),
            marks: declared_marks(self.route == Route::Native),
        }
    }
}

fn arg(at: Option<&Option<CommandAt>>) -> Option<usize> {
    match at {
        Some(Some(CommandAt::Arg(i))) => Some(*i),
        _ => None,
    }
}

pub(super) fn fs_kinds(module: &str, func: &str) -> Vec<PlaceKind> {
    let effects = almide::ir::effect::stdlib_call_effect(module, func);
    [PlaceKind::FsRead, PlaceKind::FsWrite].into_iter().filter(|kind| effects.iter().any(|e| PlaceKind::of(*e) == Some(*kind))).collect()
}

struct FileJudge {
    mark: &'static str,
    judge: (Sym, Sym),
    pair: bool,
}

fn held_mark(mark: &str) -> &'static str {
    static MARKS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<&'static str>>> = std::sync::OnceLock::new();
    let mut marks = MARKS.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    match marks.get(mark) {
        Some(held) => held,
        None => {
            let held: &'static str = Box::leak(mark.to_string().into_boxed_str());
            marks.insert(held);
            held
        }
    }
}

fn file_judges(reads_the_working_directory: bool) -> Vec<FileJudge> {
    let mut found: Vec<(&(String, String), &Vec<String>)> = attributed_all(PLACE_JUDGE).iter().collect();
    found.sort();
    found
        .into_iter()
        .filter_map(|((module, func), args)| {
            let (mark, how) = args.split_first()?;
            let from_cwd = how.iter().any(|a| a == FROM_THE_WORKING_DIRECTORY);
            (from_cwd == reads_the_working_directory).then(|| FileJudge { mark: held_mark(mark), judge: (sym(module), sym(func)), pair: how.iter().any(|a| a == PAIR) })
        })
        .collect()
}

fn fs_guard(kind: PlaceKind, at: Option<usize>, also: Option<usize>, judge: (Sym, Sym)) -> CallGuard {
    CallGuard {
        kind: slot(kind),
        shown: kind.shown().to_string(),
        at,
        also,
        twin: None,
        judge,
        carry: None,
        literal_is_final: false,
        unjudged: Some(FS_UNJUDGED.to_string()),
    }
}

fn fs_calls(out: &mut Calls, reads_the_working_directory: bool) {
    let judges = file_judges(reads_the_working_directory);
    let reads = marked(FS_READS, 0);
    let mut untraced: Vec<((String, String), PlaceKind)> = Vec::new();
    for judge in &judges {
        for index in 0..if judge.pair { 1 } else { 2 } {
            let mut traced: Vec<(&(String, String), &Option<CommandAt>)> = marked(judge.mark, index).iter().collect();
            traced.sort_by_key(|(key, _)| *key);
            for (key, at) in traced {
                if almide::ir::effect::stdlib_fn_judges_a_place(&key.0, &key.1) {
                    continue;
                }
                let at = arg(Some(at));
                let also = if judge.pair { arg(marked(judge.mark, 1).get(key)) } else { None };
                let kinds = fs_kinds(&key.0, &key.1);
                let judged: Vec<PlaceKind> = match reads.get(key).map(|read| arg(Some(read))) {
                    _ if judge.pair => kinds,
                    Some(read) if read == at && at.is_some() => vec![PlaceKind::FsRead],
                    Some(_) => kinds.into_iter().filter(|kind| *kind != PlaceKind::FsRead).collect(),
                    None => kinds,
                };
                for kind in judged {
                    match at {
                        Some(_) if !judge.pair || also.is_some() => out.entry((sym(&key.0), sym(&key.1))).or_default().push(fs_guard(kind, at, also, judge.judge)),
                        _ => untraced.push((key.clone(), kind)),
                    }
                }
            }
        }
    }
    for (module, func) in file_reaching_fns() {
        untraced.extend(fs_kinds(&module, &func).into_iter().map(|kind| ((module.clone(), func.clone()), kind)));
    }
    untraced.sort();
    let unbound = judges.first().map_or((sym(""), sym("")), |judge| judge.judge);
    for (key, kind) in untraced {
        let found = out.entry((sym(&key.0), sym(&key.1))).or_default();
        if !found.iter().any(|g| g.kind == slot(kind)) {
            found.push(fs_guard(kind, None, None, unbound));
        }
    }
}

fn file_reaching_fns() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for &module in almide_types::stdlib_info::BUNDLED_MODULES {
        for name in almide_lang::decl_index::fn_names(module).into_iter().flatten() {
            if !almide::ir::effect::stdlib_fn_judges_a_place(module, name) && !fs_kinds(module, name).is_empty() {
                out.push((module.to_string(), name.to_string()));
            }
        }
    }
    out
}

fn calls(reads_the_working_directory: bool) -> Calls {
    let mut out: Calls = HashMap::new();
    for judged in JUDGED {
        let guard = |at: Option<usize>, also: Option<usize>| CallGuard {
            kind: slot(judged.kind),
            shown: judged.kind.shown().to_string(),
            at,
            also,
            twin: None,
            judge: (sym(judged.module), sym(if also.is_some() { REFUSAL_WITH } else { REFUSAL })),
            carry: judged.carried.then(|| (sym(judged.module), sym(CARRY))),
            literal_is_final: judged.literal_is_final,
            unjudged: None,
        };
        for (key, at) in marked(judged.mark, 0) {
            let also = arg(marked(judged.mark, 1).get(key));
            out.entry((sym(&key.0), sym(&key.1))).or_default().push(guard(arg(Some(at)), also));
        }
    }
    fs_calls(&mut out, reads_the_working_directory);
    for ((module, func), twin) in attributed(TWIN) {
        let kinds = almide::ir::effect::stdlib_call_effect(module, func);
        let Some(judged) = JUDGED.iter().find(|j| kinds.iter().any(|e| PlaceKind::of(*e) == Some(j.kind))) else { continue };
        out.insert(
            (sym(module), sym(func)),
            vec![CallGuard {
                kind: slot(judged.kind),
                shown: judged.kind.shown().to_string(),
                at: None,
                also: None,
                twin: Some(sym(twin)),
                judge: (sym(judged.module), sym(REFUSAL)),
                carry: None,
                literal_is_final: judged.literal_is_final,
                unjudged: None,
            }],
        );
    }
    out
}

fn declared_marks(reads_the_working_directory: bool) -> HashMap<Sym, Vec<MarkGuard>> {
    let mut out: HashMap<Sym, Vec<MarkGuard>> = HashMap::new();
    for judge in file_judges(reads_the_working_directory).into_iter().filter(|judge| !judge.pair) {
        for (kind, effect) in [(PlaceKind::FsRead, Effect::FsRead), (PlaceKind::FsWrite, Effect::FsWrite)] {
            let guard = CallGuard { kind: declared_slot(kind), ..fs_guard(kind, None, None, judge.judge) };
            out.entry(sym(judge.mark)).or_default().push(MarkGuard { effect, guard, with_also: None });
        }
    }
    for judged in JUDGED {
        let effect = if judged.kind == PlaceKind::Env { Effect::EnvRead } else { Effect::NetFetch };
        let guard = CallGuard {
            kind: slot(judged.kind),
            shown: judged.kind.shown().to_string(),
            at: None,
            also: None,
            twin: None,
            judge: (sym(judged.module), sym(REFUSAL)),
            carry: None,
            literal_is_final: judged.literal_is_final,
            unjudged: None,
        };
        out.entry(sym(judged.mark)).or_default().push(MarkGuard { effect, guard, with_also: Some((sym(judged.module), sym(REFUSAL_WITH))) });
    }
    out
}

fn stamp(proj: &Project, kind: RunKind) -> String {
    format!("{}\u{1e}{}\u{1e}{}", proj.root.display(), kind == RunKind::Tests, super::stock_artifact())
}

fn guards(proj: &Project, kind: RunKind) -> Result<PlaceGuards, String> {
    let program = if kind == RunKind::Tests { place_gate::joined(&proj.test_places, &proj.places) } else { proj.places.clone() };
    let bounds = if super::permissions_enforced(proj) { grant_gate::dependency_bounds(proj)? } else { Default::default() };
    let root = std::fs::canonicalize(&proj.root).unwrap_or_else(|_| proj.root.clone());
    let cwd: Option<PathBuf> = std::env::current_dir().ok().map(|dir| std::fs::canonicalize(&dir).unwrap_or(dir));
    let held = |route| Held { root: &root, cwd: cwd.as_deref(), program: &program, except: &proj.except, route };
    Ok(PlaceGuards {
        stamp: stamp(proj, kind),
        native: held(Route::Native).leg(&bounds),
        wasm: held(if super::stock_artifact() { Route::StockModule } else { Route::EmbeddedHost }).leg(&bounds),
    })
}

pub(crate) fn install_for(file: &str) {
    let Some(proj) = crate::project::permissions_project_for(file) else {
        place_guard::install(None);
        return;
    };
    match guards(&proj, super::run_kind()) {
        Ok(guards) => place_guard::install(Some(guards)),
        Err(_) => place_guard::install(Some(PlaceGuards::default())),
    }
}

pub(crate) fn wasm_judge_grants() -> Vec<String> {
    let judged_in_the_module = [PlaceKind::FsRead, PlaceKind::FsWrite].iter().any(|kind| place_guard::wasm_leg_holds(slot(*kind)));
    if judged_in_the_module { vec![Effect::FsRead.name().to_string()] } else { Vec::new() }
}

pub(crate) fn held(proj: &Project, kind: RunKind) -> Result<(), String> {
    let errors = place_guard::take_errors();
    for e in &errors {
        super::err(&format!("error: {e}"));
    }
    if !errors.is_empty() {
        return Err(format!("{} place(s) the build cannot bound", errors.len()));
    }
    if place_guard::installed_stamp().as_deref() == Some(stamp(proj, kind).as_str()) {
        return Ok(());
    }
    let message = "internal error: this route lowered the program before the place lists of its manifest were installed, so its calls are not bounded — please report it";
    super::err(&format!("error: {message}"));
    Err(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_mark_is_judged_on_every_route() {
        let marks = |from_cwd: bool| {
            let mut found: Vec<(&'static str, bool)> = file_judges(from_cwd).iter().map(|judge| (judge.mark, judge.pair)).collect();
            found.sort();
            found
        };
        assert!(!marks(false).is_empty(), "the stdlib declares no file place judge");
        assert_eq!(marks(false), marks(true), "a file mark is judged on one route and not on the other");
    }

    #[test]
    fn a_file_call_is_judged_at_its_path_or_cannot_be_called_under_a_list() {
        for from_cwd in [false, true] {
            let calls = calls(from_cwd);
            let of = |module: &str, func: &str| calls.get(&(sym(module), sym(func))).cloned().unwrap_or_default();
            let at = |module: &str, func: &str| -> Vec<(usize, Option<usize>)> {
                let mut found: Vec<_> = of(module, func).iter().map(|g| (g.kind, g.at)).collect();
                found.sort();
                found
            };
            assert_eq!(at("fs", "read_text"), vec![(slot(PlaceKind::FsRead), Some(0))]);
            assert_eq!(at("fs", "copy"), vec![(slot(PlaceKind::FsRead), Some(0)), (slot(PlaceKind::FsWrite), Some(1))]);
            assert_eq!(at("fs", "rename"), vec![(slot(PlaceKind::FsWrite), Some(0)), (slot(PlaceKind::FsWrite), Some(1))]);
            assert_eq!(at("fs", "open_root"), vec![(slot(PlaceKind::FsRead), Some(0))]);
            assert!(of("fs", "root_write_text").iter().all(|g| g.at == Some(0) && g.also == Some(1)) && !of("fs", "root_write_text").is_empty());
            assert!(of("unix", "shm_create").iter().any(|g| g.at.is_none()), "a call whose path no argument carries is not refused");
            for (module, func) in file_reaching_fns() {
                let kinds = fs_kinds(&module, &func);
                let held = of(&module, &func);
                assert!(kinds.iter().all(|kind| held.iter().any(|g| g.kind == slot(*kind))), "{module}.{func} reaches files and no guard holds it");
            }
        }
    }
}
