use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use almide::ir::effect::{Effect, EffectMap};
use almide::ir::visit::IrVisitor;
use almide::ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, VarId, VarTable};

use super::grant_gate::RunKind;
use super::proc_spawn::{marked, CommandAt};
use crate::project::{Exceptions, Places, EVERY_PLACE, SELF_COMMAND};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PlaceKind {
    FsRead,
    FsWrite,
    Net,
    Env,
    Proc,
    Kv,
}

impl PlaceKind {
    pub const ALL: [PlaceKind; 6] = [PlaceKind::FsRead, PlaceKind::FsWrite, PlaceKind::Net, PlaceKind::Env, PlaceKind::Proc, PlaceKind::Kv];

    pub fn of(effect: Effect) -> Option<PlaceKind> {
        match effect {
            Effect::FsRead => Some(PlaceKind::FsRead),
            Effect::FsWrite => Some(PlaceKind::FsWrite),
            Effect::NetFetch => Some(PlaceKind::Net),
            Effect::EnvRead | Effect::EnvWrite => Some(PlaceKind::Env),
            Effect::Proc => Some(PlaceKind::Proc),
            Effect::Kv => Some(PlaceKind::Kv),
            _ => None,
        }
    }

    pub fn table(self) -> &'static [&'static str] {
        match self {
            PlaceKind::FsRead | PlaceKind::FsWrite => &["fs"],
            _ => &[],
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            PlaceKind::FsRead => "read",
            PlaceKind::FsWrite => "write",
            PlaceKind::Net => "net",
            PlaceKind::Env => "env",
            PlaceKind::Proc => "proc",
            PlaceKind::Kv => "kv",
        }
    }

    pub fn shown(self) -> &'static str {
        match self {
            PlaceKind::FsRead => "fs.read",
            PlaceKind::FsWrite => "fs.write",
            PlaceKind::Net => "net",
            PlaceKind::Env => "env",
            PlaceKind::Proc => "proc",
            PlaceKind::Kv => "kv",
        }
    }

    pub fn line(self, items: &[String]) -> String {
        let list = items.iter().map(|i| crate::project::toml_quoted(i)).collect::<Vec<_>>().join(", ");
        match self {
            PlaceKind::FsRead | PlaceKind::FsWrite => format!("fs = {{ {} = [{list}] }}", self.key()),
            _ => format!("{} = [{list}]", self.key()),
        }
    }

    pub fn list(self, places: &Places) -> Option<&Vec<String>> {
        match self {
            PlaceKind::FsRead => places.fs_read.as_ref(),
            PlaceKind::FsWrite => places.fs_write.as_ref(),
            PlaceKind::Net => places.net.as_ref(),
            PlaceKind::Env => places.env.as_ref(),
            PlaceKind::Proc => places.proc.as_ref(),
            PlaceKind::Kv => places.kv.as_ref(),
        }
    }

    pub fn excepted(self, except: &Exceptions) -> &[String] {
        match self {
            PlaceKind::FsRead | PlaceKind::FsWrite => &except.fs,
            PlaceKind::Net => &except.net,
            PlaceKind::Env => &except.env,
            PlaceKind::Proc | PlaceKind::Kv => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaceUse {
    pub kind: PlaceKind,
    pub place: Option<String>,
    pub callee: String,
    pub line: Option<usize>,
}

const MARKS: &[(&str, usize)] = &[("fs_path", 0), ("fs_path", 1), ("env_name", 0), ("net_host", 0), ("net_url", 0), ("spawns_process", 0)];

const SIGNAL_COMMAND: &str = "kill";

fn kinds_of(mark: &str, module: &str, func: &str) -> Vec<PlaceKind> {
    match mark {
        "env_name" => vec![PlaceKind::Env],
        "net_host" | "net_url" => vec![PlaceKind::Net],
        "spawns_process" => vec![PlaceKind::Proc],
        _ => {
            let effects = almide::ir::effect::stdlib_call_effect(module, func);
            let mut kinds: Vec<PlaceKind> = Vec::new();
            for kind in [PlaceKind::FsRead, PlaceKind::FsWrite] {
                if effects.iter().any(|e| PlaceKind::of(*e) == Some(kind)) {
                    kinds.push(kind);
                }
            }
            kinds
        }
    }
}

fn declared_kinds(mark: &str, effects: &[Effect]) -> Vec<PlaceKind> {
    match mark {
        "env_name" => vec![PlaceKind::Env],
        "net_host" | "net_url" => vec![PlaceKind::Net],
        "spawns_process" => vec![PlaceKind::Proc],
        _ => {
            let kinds: Vec<PlaceKind> =
                [PlaceKind::FsRead, PlaceKind::FsWrite].into_iter().filter(|kind| effects.iter().any(|e| PlaceKind::of(*e) == Some(*kind))).collect();
            if kinds.is_empty() { vec![PlaceKind::FsRead, PlaceKind::FsWrite] } else { kinds }
        }
    }
}

type DeclaredMarks = std::collections::HashMap<(String, String), Vec<(&'static str, Option<CommandAt>, Vec<PlaceKind>)>>;

fn declared_marks(ir: &IrProgram) -> DeclaredMarks {
    let mut out = DeclaredMarks::new();
    let mut add = |module: &str, package: &str, f: &IrFunction| {
        if !almide::ir::native_review::covers(package, f) {
            return;
        }
        let effects = almide::ir::native_review::declared_effects(&f.attrs);
        for (mark, index) in MARKS {
            let Some(attr) = f.attrs.iter().find(|a| a.name.as_str() == *mark) else { continue };
            let Some(arg) = attr.args.get(*index) else { continue };
            let at = match &arg.value {
                almide::ast::AttrValue::Ident { name } => f.params.iter().position(|p| p.name == *name).map(CommandAt::Arg),
                _ => None,
            };
            out.entry((module.to_string(), f.name.to_string())).or_default().push((*mark, at, declared_kinds(mark, &effects)));
        }
    };
    for f in &ir.functions {
        add("", "", f);
    }
    for m in &ir.modules {
        let package = m.package.map(|p| p.to_string()).unwrap_or_default();
        for f in &m.functions {
            add(m.name.as_str(), &package, f);
        }
    }
    out
}

type Hoisted = std::collections::HashMap<VarId, IrExpr>;

const HOISTED: &str = "__place_arg_";

fn value_at<'a>(at: &CommandAt, args: &'a [IrExpr], hoisted: &'a Hoisted) -> Option<&'a IrExprKind> {
    let written = |i: usize| {
        let arg = args.get(i)?;
        match &arg.kind {
            IrExprKind::Var { id } => Some(&hoisted.get(id).unwrap_or(arg).kind),
            kind => Some(kind),
        }
    };
    match at {
        CommandAt::Arg(i) => written(*i),
        CommandAt::Field(i, f) => match written(*i)? {
            IrExprKind::Record { fields, .. } => Some(&fields.iter().find(|(n, _)| n.as_str() == f)?.1.kind),
            _ => None,
        },
    }
}

fn literal_at<'a>(at: &CommandAt, args: &'a [IrExpr], hoisted: &'a Hoisted) -> Option<&'a str> {
    match value_at(at, args, hoisted)? {
        IrExprKind::LitStr { value } => Some(value.as_str()),
        _ => None,
    }
}

fn is_this_program(at: &CommandAt, args: &[IrExpr], hoisted: &Hoisted) -> bool {
    let Some(IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }) = value_at(at, args, hoisted) else { return false };
    matches!(&expr.kind, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        if module.as_str() == "process" && func.as_str() == "current_exe")
}

const STORE_NAME: &str = "store_name";
const CALLER_PACKAGE: &str = "caller_package";

type StoreNames = std::collections::HashMap<(String, String), (usize, String)>;

fn store_names() -> &'static StoreNames {
    static NAMES: std::sync::OnceLock<StoreNames> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let mut out = StoreNames::new();
        for (key, at) in marked(STORE_NAME, 0) {
            let Some(CommandAt::Arg(i)) = at else { continue };
            let shown = format!("{}.{}", key.0, key.1);
            out.insert(key.clone(), (*i, shown.clone()));
            if let Some(sibling) = super::proc_spawn::attributed(CALLER_PACKAGE).get(key) {
                out.insert((key.0.clone(), sibling.clone()), (i + 1, shown));
            }
        }
        out
    })
}

struct Uses<'a> {
    found: Vec<PlaceUse>,
    vars: &'a VarTable,
    hoisted: Hoisted,
    declared: &'a DeclaredMarks,
    module: &'a str,
}

impl Uses<'_> {
    fn record_declared(&mut self, module: &str, func: &str, args: Option<&[IrExpr]>, line: Option<usize>) {
        let Some(found) = self.declared.get(&(module.to_string(), func.to_string())) else { return };
        let callee = if module.is_empty() { func.to_string() } else { format!("{module}.{func}") };
        for (_, at, kinds) in found {
            let place = args.zip(at.as_ref()).and_then(|(args, at)| literal_at(at, args, &self.hoisted)).map(str::to_string);
            for kind in kinds {
                self.found.push(PlaceUse { kind: *kind, place: place.clone(), callee: callee.clone(), line });
            }
        }
    }

    fn record(&mut self, module: &str, func: &str, args: Option<&[IrExpr]>, line: Option<usize>) {
        self.record_declared(module, func, args, line);
        if almide_types::stdlib_info::is_signals_process_stdlib_fn(module, func) {
            self.found.push(PlaceUse { kind: PlaceKind::Proc, place: Some(SIGNAL_COMMAND.to_string()), callee: format!("{module}.{func}"), line });
        }
        if let Some((at, shown)) = store_names().get(&(module.to_string(), func.to_string())) {
            let place = args.and_then(|args| literal_at(&CommandAt::Arg(*at), args, &self.hoisted)).map(str::to_string);
            self.found.push(PlaceUse { kind: PlaceKind::Kv, place, callee: shown.clone(), line });
        }
        let answered = self.declared.contains_key(&(module.to_string(), func.to_string()));
        for (mark, index) in MARKS.iter().filter(|_| !answered) {
            let Some(at) = marked(mark, *index).get(&(module.to_string(), func.to_string())) else { continue };
            let place = args.zip(at.as_ref()).and_then(|(args, at)| {
                if *mark == "spawns_process" && is_this_program(at, args, &self.hoisted) { Some(SELF_COMMAND) } else { literal_at(at, args, &self.hoisted) }
            });
            let place = place.map(str::to_string);
            for kind in kinds_of(mark, module, func) {
                self.found.push(PlaceUse { kind, place: place.clone(), callee: format!("{module}.{func}"), line });
            }
        }
    }
}

impl IrVisitor for Uses<'_> {
    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, value, .. } = &s.kind
            && let held = self.vars.get(*var)
            && held.synthetic
            && held.name.as_str().starts_with(HOISTED)
        {
            self.hoisted.insert(*var, value.clone());
        }
        almide::ir::visit::walk_stmt(self, s);
    }

    fn visit_expr(&mut self, e: &IrExpr) {
        let line = e.span.map(|s| s.line);
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                self.record(module.as_str(), func.as_str(), Some(args), line);
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let own = self.module;
                self.record_declared(own, name.as_str(), Some(args), line);
            }
            IrExprKind::FnRef { name } => match name.as_str().split_once('.') {
                Some((module, func)) => self.record(module, func, None, line),
                None => {
                    let own = self.module;
                    self.record_declared(own, name.as_str(), None, line);
                }
            },
            _ => {}
        }
        almide::ir::visit::walk_expr(self, e);
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct ScopedUses {
    pub program: Vec<PlaceUse>,
    pub tests: Vec<PlaceUse>,
}

impl ScopedUses {
    pub fn all(&self) -> Vec<PlaceUse> {
        self.program.iter().chain(&self.tests).cloned().collect()
    }
}

pub(crate) fn joined(a: &Places, b: &Places) -> Places {
    a.joined(b)
}

pub(crate) fn kinds_granted(allowed: &std::collections::HashSet<Effect>) -> Vec<PlaceKind> {
    PlaceKind::ALL.into_iter().filter(|kind| allowed.iter().any(|e| PlaceKind::of(*e) == Some(*kind))).collect()
}

pub(crate) fn uses(ir: &IrProgram, map: &EffectMap, kind: RunKind) -> BTreeMap<String, ScopedUses> {
    let mut out: BTreeMap<String, ScopedUses> = BTreeMap::new();
    let declared = declared_marks(ir);
    let mut scan = |fe: Option<&almide::ir::effect::FunctionEffects>, module: &str, vars: &VarTable, bodies: &mut dyn Iterator<Item = &IrExpr>| {
        let Some(fe) = fe else { return };
        if fe.library {
            return;
        }
        let Some(in_tests) = super::grant_gate::judged_in_tests(fe, kind) else { return };
        let mut uses = Uses { found: Vec::new(), vars, hoisted: Hoisted::new(), declared: &declared, module };
        bodies.for_each(|body| uses.visit_expr(body));
        let scoped = out.entry(fe.package.clone()).or_default();
        if in_tests { scoped.tests.extend(uses.found) } else { scoped.program.extend(uses.found) }
    };
    for f in &ir.functions {
        scan(map.functions.get(f.name.as_str()), "", &ir.var_table, &mut std::iter::once(&f.body));
    }
    scan(map.top_levels.get("<top-level>"), "", &ir.var_table, &mut ir.top_lets.iter().map(|l| &l.value));
    for m in &ir.modules {
        for f in &m.functions {
            scan(map.functions.get(&format!("{}.{}", m.name, f.name)), m.name.as_str(), &m.var_table, &mut std::iter::once(&f.body));
        }
        scan(map.top_levels.get(&format!("{}.<top-level>", m.name)), m.name.as_str(), &m.var_table, &mut m.top_lets.iter().map(|l| &l.value));
    }
    out
}

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn anchored(root: &Path, place: &str) -> PathBuf {
    let p = Path::new(place);
    lexical(&if p.is_absolute() { p.to_path_buf() } else { root.join(p) })
}

fn host_port(place: &str) -> (String, Option<String>) {
    let (scheme, rest) = match place.split_once("://") {
        Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
        None => (None, place),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((host, after)) => (host.to_string(), after.strip_prefix(':').map(str::to_string)),
            None => (v6.to_string(), None),
        },
        None => match authority.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => (host.to_string(), Some(port.to_string())),
            _ => (authority.to_string(), None),
        },
    };
    let default = match scheme.as_deref() {
        Some("https") | Some("wss") => Some("443".to_string()),
        Some("http") | Some("ws") => Some("80".to_string()),
        _ => None,
    };
    (host.to_ascii_lowercase(), port.or(default))
}

pub(crate) fn covers(kind: PlaceKind, root: &Path, entry: &str, place: &str) -> bool {
    if entry == EVERY_PLACE && kind != PlaceKind::Kv {
        return true;
    }
    match kind {
        PlaceKind::FsRead | PlaceKind::FsWrite => anchored(root, place).starts_with(anchored(root, entry)),
        PlaceKind::Net => {
            let ((host, port), (entry_host, entry_port)) = (host_port(place), host_port(entry));
            host == entry_host && (entry_port.is_none() || port.is_none() || port == entry_port)
        }
        PlaceKind::Env | PlaceKind::Proc | PlaceKind::Kv => entry == place,
    }
}

pub(crate) fn net_place_written(place: &str) -> String {
    if place == EVERY_PLACE { place.to_string() } else { written(PlaceKind::Net, place) }
}

pub(crate) fn shown_text(s: &str) -> String {
    almide_base::err_text::almide_rt_errtext_escape(s)
}

fn written(kind: PlaceKind, place: &str) -> String {
    match kind {
        PlaceKind::Net => {
            let (host, port) = host_port(place);
            port.map_or(host.clone(), |p| format!("{host}:{p}"))
        }
        _ => place.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WantedPlace {
    pub kind: PlaceKind,
    pub items: Vec<String>,
    pub open: bool,
    pub everything: Vec<String>,
}

pub(crate) fn covers_everything(kind: PlaceKind, root: &Path, entry: &str) -> bool {
    let probes: &[&str] = match kind {
        PlaceKind::FsRead | PlaceKind::FsWrite => &["/almide-every-place-probe-a/x", "/almide-every-place-probe-b/y"],
        _ => return entry == EVERY_PLACE,
    };
    probes.iter().all(|p| covers(kind, root, entry, p))
}

#[derive(Debug, Default, Clone)]
pub(crate) struct PlaceVerdict {
    pub items: Vec<String>,
    pub wanted: Vec<WantedPlace>,
}

pub(crate) struct Bound<'a> {
    pub table: String,
    pub granted: Vec<PlaceKind>,
    pub places: &'a Places,
    pub stores: Stores<'a>,
}

#[derive(Default)]
pub(crate) struct Stores<'a> {
    pub exact: Option<&'a [String]>,
    pub also_named: &'a [PlaceUse],
}

fn judge_stores(bound: &Bound<'_>, mine: &[&PlaceUse], verdict: &mut PlaceVerdict) {
    let list = bound.places.kv.as_deref();
    let listed = |name: &str| list.is_some_and(|l| l.iter().any(|e| e == name));
    let named: std::collections::BTreeSet<&str> = mine.iter().filter_map(|u| u.place.as_deref()).collect();
    let before = verdict.items.len();
    if list.is_some_and(|l| l.iter().any(|e| e == EVERY_PLACE)) {
        verdict.items.push(format!(
            "  [{}] kv holds `{EVERY_PLACE}`: a store list names each store the package names in its source, so `{EVERY_PLACE}` is not read",
            bound.table
        ));
    }
    if bound.granted.contains(&PlaceKind::Kv) && list.is_none() {
        verdict.items.push(format!(
            "  [{}] grants KV and writes no `kv`: the list names the stores this package names in its source, and is `kv = []` for one that only uses a store it is handed",
            bound.table
        ));
    }
    let mut judged: Vec<&str> = Vec::new();
    for u in mine {
        let at = u.line.map_or(String::new(), |l| format!(" (line {l})"));
        match u.place.as_deref() {
            None => verdict.items.push(format!("  {}{at}: the store's name is not a string literal, so [{}] kv cannot hold it", u.callee, bound.table)),
            Some(name) if !listed(name) && !judged.contains(&name) => {
                judged.push(name);
                verdict.items.push(format!("  {2}(\"{0}\"){at}: `{0}` is not in [{1}] kv", shown_text(name), bound.table, u.callee));
            }
            Some(_) => {}
        }
    }
    let exact = bound.stores.exact.unwrap_or_default();
    let known = |name: &str| named.contains(name) || bound.stores.also_named.iter().any(|u| u.kind == PlaceKind::Kv && u.place.as_deref() == Some(name));
    for entry in exact.iter().filter(|e| e.as_str() != EVERY_PLACE && !known(e.as_str())) {
        verdict.items.push(format!("  [{}] kv lists `{}`, which this package does not name: a store list is exact, so remove it", bound.table, shown_text(entry)));
    }
    if verdict.items.len() > before {
        let held_elsewhere = |name: &str| listed(name) && !exact.iter().any(|e| e == name);
        let mut items: Vec<String> = named.iter().filter(|name| !held_elsewhere(name)).map(|name| name.to_string()).collect();
        for entry in exact.iter().filter(|e| !named.contains(e.as_str()) && known(e.as_str())) {
            items.push(entry.clone());
        }
        items.sort();
        items.dedup();
        verdict.wanted.push(WantedPlace { kind: PlaceKind::Kv, items, open: false, everything: Vec::new() });
    }
}

fn with_fs_sides(mut wanted: Vec<WantedPlace>, places: &Places) -> Vec<WantedPlace> {
    for (kind, other) in [(PlaceKind::FsRead, PlaceKind::FsWrite), (PlaceKind::FsWrite, PlaceKind::FsRead)] {
        let has = |k: PlaceKind| wanted.iter().any(|w| w.kind == k);
        if has(kind)
            && !has(other)
            && let Some(held) = other.list(places)
        {
            wanted.push(WantedPlace { kind: other, items: held.clone(), open: false, everything: Vec::new() });
        }
    }
    wanted.sort_by_key(|w| w.kind);
    wanted
}

pub(crate) fn judge(root: &Path, bound: &Bound<'_>, program: Option<&Places>, except: &Exceptions, uses: &[PlaceUse]) -> PlaceVerdict {
    let mut verdict = PlaceVerdict::default();
    for kind in PlaceKind::ALL {
        let anothers_program = |place: &str| kind == PlaceKind::Proc && program.is_some() && place == SELF_COMMAND;
        let mine: Vec<&PlaceUse> = uses.iter().filter(|u| u.kind == kind).collect();
        if kind == PlaceKind::Kv {
            judge_stores(bound, &mine, &mut verdict);
            continue;
        }
        let list = kind.list(bound.places);
        let open = mine.iter().any(|u| u.place.is_none());
        let wanted = || {
            let mut items: Vec<String> = list.cloned().unwrap_or_default();
            let mut everything = Vec::new();
            for place in mine.iter().filter_map(|u| u.place.as_deref()).filter(|p| !anothers_program(p)).map(|p| written(kind, p)) {
                if items.iter().any(|e| covers(kind, root, e, &place)) {
                    continue;
                }
                if covers_everything(kind, root, &place) {
                    if !everything.contains(&place) {
                        everything.push(place);
                    }
                } else {
                    items.push(place);
                }
            }
            WantedPlace { kind, items, open, everything }
        };
        if bound.granted.contains(&kind) && list.is_none() {
            verdict.items.push(format!(
                "  [{}] grants a kind that has a place and writes no `{}`: every place is `{}`, never what silence means",
                bound.table,
                kind.shown(),
                kind.line(&[EVERY_PLACE.to_string()])
            ));
            if open {
                verdict.items.push(format!("  note: a {} place of this package is computed when it runs, so the list is yours to write", kind.shown()));
            }
            verdict.wanted.push(wanted());
        }
        let every = list.is_some_and(|l| l.iter().any(|e| e == EVERY_PLACE));
        for u in &mine {
            let at = u.line.map_or(String::new(), |l| format!(" (line {l})"));
            let Some(place) = u.place.as_deref() else {
                if kind == PlaceKind::Proc && list.is_some() && !every {
                    verdict.items.push(format!("  {}{at}: the command is not a string literal, so [{}] proc cannot check it", u.callee, bound.table));
                    if !verdict.wanted.iter().any(|w| w.kind == kind) {
                        verdict.wanted.push(wanted());
                    }
                }
                continue;
            };
            if anothers_program(place) && list.is_some() && !every {
                verdict.items.push(format!("  {}{at}: starts the program again, which [{}] proc cannot allow: only the program's own code may, under [permissions] proc = [\"{SELF_COMMAND}\"]", u.callee, bound.table));
                continue;
            }
            if let Some(excepted) = kind.excepted(except).iter().find(|e| covers(kind, root, e, place)) {
                verdict.items.push(format!("  {}(\"{}\"){at}: `{}` is excepted by [permissions.except]", u.callee, shown_text(place), shown_text(excepted)));
                continue;
            }
            let outside = |places: &Places| kind.list(places).is_some_and(|l| !l.iter().any(|e| covers(kind, root, e, place)));
            if outside(bound.places) {
                verdict.items.push(format!("  {}(\"{}\"){at}: `{}` is not in [{}] {}", u.callee, shown_text(place), shown_text(&written(kind, place)), bound.table, kind.shown()));
                if !verdict.wanted.iter().any(|w| w.kind == kind) {
                    verdict.wanted.push(wanted());
                }
            } else if kind != PlaceKind::Proc && program.is_some_and(outside) {
                verdict.items.push(format!("  {}(\"{}\"){at}: `{}` is not in [permissions] {}", u.callee, shown_text(place), shown_text(&written(kind, place)), kind.shown()));
            }
        }
    }
    verdict.wanted = with_fs_sides(verdict.wanted, bound.places);
    verdict
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_read_from_a_url_with_its_default_port() {
        assert_eq!(host_port("https://API.example.com/v1?x=1"), ("api.example.com".to_string(), Some("443".to_string())));
        assert_eq!(host_port("http://user:pw@example.com:8080/a"), ("example.com".to_string(), Some("8080".to_string())));
        assert_eq!(host_port("[::1]:9000"), ("::1".to_string(), Some("9000".to_string())));
        assert_eq!(host_port("example.com"), ("example.com".to_string(), None));
    }

    #[test]
    fn a_place_is_covered_by_its_list_and_by_nothing_near_it() {
        let root = Path::new("/proj");
        assert!(covers(PlaceKind::FsRead, root, "./data", "data/a.txt"));
        assert!(covers(PlaceKind::FsRead, root, "./data", "/proj/data"));
        assert!(!covers(PlaceKind::FsRead, root, "./data", "data/../secret.txt"));
        assert!(!covers(PlaceKind::FsRead, root, "./data", "database/a.txt"));
        assert!(!covers(PlaceKind::FsRead, root, "./data", "../data/a.txt"));
        assert!(covers(PlaceKind::Net, root, "api.example.com:443", "https://api.example.com/v1"));
        assert!(!covers(PlaceKind::Net, root, "api.example.com:443", "http://api.example.com/v1"));
        assert!(!covers(PlaceKind::Net, root, "example.com", "https://api.example.com"));
        assert!(!covers(PlaceKind::Net, root, "example.com", "https://example.com.evil.test"));
        assert!(!covers(PlaceKind::Net, root, "example.com", "https://example.com@evil.test"));
        assert!(covers(PlaceKind::Env, root, "HOME", "HOME"));
        assert!(!covers(PlaceKind::Env, root, "HOME", "HOME2"));
        assert!(covers(PlaceKind::Env, root, "*", "ANYTHING"));
    }
}
