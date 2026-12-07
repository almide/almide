use std::collections::HashMap;

use almide::intern::sym;
use almide::lower::place_guard::{self, CallGuard, PlaceGuards};

use super::grant_gate::{self, RunKind};
use super::place_gate::{self, PlaceKind};
use super::proc_spawn::{attributed, marked, CommandAt};
use crate::project::{Exceptions, Places, Project, EVERY_PLACE};

const ITEM: &str = "\u{1f}";
const SECTION: &str = "\u{1e}";
const TWIN: &str = "placed_by";
const REFUSAL: &str = "__place_refusal";

struct Judged {
    mark: &'static str,
    kind: PlaceKind,
    module: &'static str,
    literal_is_final: bool,
}

const JUDGED: &[Judged] = &[Judged { mark: "env_name", kind: PlaceKind::Env, module: "env", literal_is_final: true }];

fn slot(kind: PlaceKind) -> usize {
    PlaceKind::ALL.iter().position(|k| *k == kind).unwrap_or(0)
}

fn listed(list: Option<&Vec<String>>) -> String {
    match list {
        Some(l) if !l.iter().any(|e| e == EVERY_PLACE) => l.join(ITEM),
        _ => EVERY_PLACE.to_string(),
    }
}

fn grant(kind: PlaceKind, program: &Places, own: Option<&(String, Places)>, except: &Exceptions) -> Option<String> {
    let program = listed(kind.list(program));
    let (table, package) = match own {
        Some((table, places)) => (table.clone(), listed(kind.list(places))),
        None => ("permissions".to_string(), EVERY_PLACE.to_string()),
    };
    let excepted = kind.excepted(except);
    let needed = program != EVERY_PLACE || package != EVERY_PLACE || !excepted.is_empty();
    needed.then(|| [program, package, excepted.join(ITEM), table].join(SECTION))
}

fn grants(program: &Places, own: Option<&(String, Places)>, except: &Exceptions) -> Vec<Option<String>> {
    PlaceKind::ALL.iter().map(|kind| JUDGED.iter().any(|j| j.kind == *kind).then(|| grant(*kind, program, own, except)).flatten()).collect()
}

fn calls() -> HashMap<(almide::intern::Sym, almide::intern::Sym), Vec<CallGuard>> {
    let mut out: HashMap<_, Vec<CallGuard>> = HashMap::new();
    for judged in JUDGED {
        let guard = |at: Option<usize>, twin: Option<&String>| CallGuard {
            kind: slot(judged.kind),
            shown: judged.kind.shown().to_string(),
            at,
            twin: twin.map(|t| sym(t)),
            judge: (sym(judged.module), sym(REFUSAL)),
            literal_is_final: judged.literal_is_final,
        };
        for ((module, func), at) in marked(judged.mark, 0) {
            let at = match at {
                Some(CommandAt::Arg(i)) => Some(*i),
                _ => None,
            };
            out.entry((sym(module), sym(func))).or_default().push(guard(at, None));
        }
        for ((module, func), twin) in attributed(TWIN) {
            let kinds = almide::ir::effect::stdlib_call_effect(module, func);
            if kinds.iter().any(|e| PlaceKind::of(*e) == Some(judged.kind)) {
                out.insert((sym(module), sym(func)), vec![guard(None, Some(twin))]);
            }
        }
    }
    out
}

fn stamp(proj: &Project, kind: RunKind) -> String {
    format!("{}\u{1e}{}", proj.root.display(), kind == RunKind::Tests)
}

fn guards(proj: &Project, kind: RunKind) -> Result<PlaceGuards, String> {
    let program = if kind == RunKind::Tests { place_gate::joined(&proj.test_places, &proj.places) } else { proj.places.clone() };
    let bounds = grant_gate::dependency_bounds(proj)?;
    Ok(PlaceGuards {
        stamp: stamp(proj, kind),
        calls: calls(),
        root: grants(&program, None, &proj.except),
        packages: bounds.iter().map(|(key, own)| (sym(key), grants(&program, Some(own), &proj.except))).collect(),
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
