use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use almide::intern::{sym, Sym};
use almide::ir::effect::Effect;
use almide::lower::place_guard::{self, CallGuard, LegGuards, PlaceGuards};

use super::grant_gate::{self, RunKind};
use super::place_gate::{self, PlaceKind};
use super::proc_spawn::{attributed, marked, CommandAt};
use crate::project::{Exceptions, Places, Project, EVERY_PLACE};

const ITEM: &str = "\u{1f}";
const SECTION: &str = "\u{1e}";
const TWIN: &str = "placed_by";
const REFUSAL: &str = "__place_refusal";
const REFUSAL_WITH: &str = "__place_refusal_at";

const CARRY: &str = "__place_with";

const FS: &str = "fs";
const FS_UNJUDGED: &str = "fs: the place could not be judged, so the call is refused";
const FS_READS: &str = "fs_reads";
const FS_ROOTED: (&str, &str) = ("fs_rooted", "__place_refusal_rooted");
const FS_UNTRACED: &str = "fs_shm_dir";
const FS_MARKS: &[(&str, &str)] =
    &[("fs_path", "__place_refusal"), ("fs_glob", "__place_refusal_glob"), ("fs_temp", "__place_refusal_temp"), ("fs_root", "__place_refusal_root_at")];
const FS_FROM_THE_WORKING_DIRECTORY: &str = "_cwd";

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
    fn fs_entries(&self, dir: &String) -> Vec<String> {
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

    fn grant(&self, kind: PlaceKind, own: Option<&(String, Places)>) -> Option<String> {
        let of = |places: &Places| if is_fs(kind) { self.fs_listed(kind, places) } else { listed(kind.list(places)) };
        let held_by_the_host = is_fs(kind) && self.route != Route::StockModule;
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
        PlaceKind::ALL.iter().map(|kind| (is_fs(*kind) || JUDGED.iter().any(|j| j.kind == *kind)).then(|| self.grant(*kind, own)).flatten()).collect()
    }

    fn leg(&self, bounds: &std::collections::BTreeMap<String, (String, Places)>, judged_by_the_build: bool) -> LegGuards {
        LegGuards {
            calls: calls(judged_by_the_build, self.route == Route::Native),
            root: self.grants(None),
            packages: bounds.iter().map(|(key, own)| (sym(key), self.grants(Some(own)))).collect(),
        }
    }
}

fn arg(at: Option<&Option<CommandAt>>) -> Option<usize> {
    match at {
        Some(Some(CommandAt::Arg(i))) => Some(*i),
        _ => None,
    }
}

fn fs_kinds(module: &str, func: &str) -> Vec<PlaceKind> {
    let effects = almide::ir::effect::stdlib_call_effect(module, func);
    [PlaceKind::FsRead, PlaceKind::FsWrite].into_iter().filter(|kind| effects.iter().any(|e| PlaceKind::of(*e) == Some(*kind))).collect()
}

fn fs_guard(kind: PlaceKind, at: Option<usize>, also: Option<usize>, judge: &str, reads_the_working_directory: bool) -> CallGuard {
    let judge = if reads_the_working_directory { format!("{judge}{FS_FROM_THE_WORKING_DIRECTORY}") } else { judge.to_string() };
    CallGuard {
        kind: slot(kind),
        shown: kind.shown().to_string(),
        at,
        also,
        twin: None,
        judge: (sym(FS), sym(&judge)),
        carry: None,
        literal_is_final: false,
        unjudged: Some(FS_UNJUDGED.to_string()),
    }
}

fn fs_calls(out: &mut Calls, reads_the_working_directory: bool) {
    let guard = |kind, at, also, judge: &str| fs_guard(kind, at, also, judge, reads_the_working_directory);
    let reads = marked(FS_READS, 0);
    for (key, at) in marked(FS_ROOTED.0, 0) {
        let also = arg(marked(FS_ROOTED.0, 1).get(key));
        for kind in fs_kinds(&key.0, &key.1) {
            out.entry((sym(&key.0), sym(&key.1))).or_default().push(guard(kind, arg(Some(at)), also, FS_ROOTED.1));
        }
    }
    let mut untraced: Vec<((String, String), PlaceKind)> = Vec::new();
    for (mark, judge) in FS_MARKS {
        for index in 0..2 {
            for (key, at) in marked(mark, index) {
                if almide::ir::effect::stdlib_fn_judges_a_place(&key.0, &key.1) {
                    continue;
                }
                let at = arg(Some(at));
                let kinds = fs_kinds(&key.0, &key.1);
                let judged: Vec<PlaceKind> = match reads.get(key).map(|read| arg(Some(read))) {
                    Some(read) if read == at && at.is_some() => vec![PlaceKind::FsRead],
                    Some(_) => kinds.into_iter().filter(|kind| *kind != PlaceKind::FsRead).collect(),
                    None => kinds,
                };
                for kind in judged {
                    match at {
                        Some(_) => out.entry((sym(&key.0), sym(&key.1))).or_default().push(guard(kind, at, None, judge)),
                        None => untraced.push((key.clone(), kind)),
                    }
                }
            }
        }
    }
    for (key, _) in marked(FS_UNTRACED, 0) {
        untraced.extend(fs_kinds(&key.0, &key.1).into_iter().map(|kind| (key.clone(), kind)));
    }
    for (key, kind) in untraced {
        let found = out.entry((sym(&key.0), sym(&key.1))).or_default();
        if !found.iter().any(|g| g.kind == slot(kind)) {
            found.push(guard(kind, None, None, REFUSAL));
        }
    }
}

fn calls(judged_by_the_build: bool, reads_the_working_directory: bool) -> Calls {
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
            literal_is_final: judged.literal_is_final && judged_by_the_build,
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
                literal_is_final: judged.literal_is_final && judged_by_the_build,
                unjudged: None,
            }],
        );
    }
    out
}

fn stamp(proj: &Project, kind: RunKind) -> String {
    format!("{}\u{1e}{}\u{1e}{}", proj.root.display(), kind == RunKind::Tests, super::stock_artifact())
}

fn guards(proj: &Project, kind: RunKind) -> Result<PlaceGuards, String> {
    let program = if kind == RunKind::Tests { place_gate::joined(&proj.test_places, &proj.places) } else { proj.places.clone() };
    let bounds = grant_gate::dependency_bounds(proj)?;
    let root = std::fs::canonicalize(&proj.root).unwrap_or_else(|_| proj.root.clone());
    let cwd: Option<PathBuf> = std::env::current_dir().ok().map(|dir| std::fs::canonicalize(&dir).unwrap_or(dir));
    let held = |route| Held { root: &root, cwd: cwd.as_deref(), program: &program, except: &proj.except, route };
    let judged_by_the_build = proj.permissions.is_some();
    Ok(PlaceGuards {
        stamp: stamp(proj, kind),
        native: held(Route::Native).leg(&bounds, judged_by_the_build),
        wasm: held(if super::stock_artifact() { Route::StockModule } else { Route::EmbeddedHost }).leg(&bounds, judged_by_the_build),
    })
}

pub(crate) fn install_for(file: &str) {
    let Some(proj) = crate::project::permissions_project_for(file).filter(Project::is_judged) else {
        place_guard::install(None);
        return;
    };
    match guards(&proj, super::run_kind()) {
        Ok(guards) => place_guard::install(Some(guards)),
        Err(_) => place_guard::install(Some(PlaceGuards::default())),
    }
}

pub(crate) fn wasm_judging_refusal(allow: Option<&[String]>) -> Option<String> {
    let allow = allow?;
    if ![PlaceKind::FsRead, PlaceKind::FsWrite].iter().any(|kind| place_guard::wasm_leg_holds(slot(*kind))) {
        return None;
    }
    let granted = crate::project::allowed_effects(allow).unwrap_or_default();
    if granted.contains(&Effect::FsRead) {
        return None;
    }
    let whose = if super::stock_artifact() { "this module" } else { "a dependency" };
    Some(format!(
        "[permissions] fs: the file places of {whose} are judged in the program, where each call runs, and judging asks whether a name on the path is a link: [permissions].allow must hold \"{}\"",
        Effect::FsRead
    ))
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
