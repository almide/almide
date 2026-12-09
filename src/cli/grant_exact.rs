use std::collections::BTreeMap;
use std::path::Path;

use almide::ir::effect::Effect;

use super::grant_gate::{Charged, Reach};
use crate::project::Project;

const COMPLETE: &str = "entry-reach: complete";
const ROOT: &str = ".";

fn lines_of(scope: &str, package: &str, reach: &Reach) -> Vec<String> {
    let written = |key: &str| if key.is_empty() { ROOT.to_string() } else { key.to_string() };
    let package = written(package);
    let kinds = reach.kinds.keys().map(|kind| format!("{scope} kind {package} {kind}"));
    let natives = reach.natives.keys().map(|native| format!("{scope} native {package} {}", written(native)));
    let stores = reach.stores.iter().map(|store| format!("{scope} store {package} {store}"));
    kinds.chain(natives).chain(stores).collect()
}

pub fn cmd_entry_reach(file: &str) {
    let ir = super::check::whole_program_ir_or_exit(file);
    let map = super::effect_map_of(&ir);
    let mut lines = Vec::new();
    let kind = super::run_kind_of_entry(file);
    let mut charged = super::grant_gate::charges(&map, kind);
    for (package, scoped) in super::place_gate::uses(&ir, &map, kind) {
        let named = |uses: &[super::place_gate::PlaceUse]| -> Vec<String> {
            uses.iter().filter(|u| u.kind == super::place_gate::PlaceKind::Kv).filter_map(|u| u.place.clone()).filter(|n| !n.contains(char::is_whitespace)).collect()
        };
        let entry = charged.entry(package).or_default();
        entry.program.stores.extend(named(&scoped.program));
        entry.tests.stores.extend(named(&scoped.tests));
    }
    for (package, charged) in charged {
        lines.extend(lines_of("program", &package, &charged.program));
        lines.extend(lines_of("tests", &package, &charged.tests));
    }
    lines.push(COMPLETE.to_string());
    crate::out(&lines.join("\n"));
}

fn read(text: &str) -> Option<BTreeMap<String, Charged>> {
    let key = |written: &str| if written == ROOT { String::new() } else { written.to_string() };
    let mut out: BTreeMap<String, Charged> = BTreeMap::new();
    let mut complete = false;
    for line in text.lines() {
        if line == COMPLETE {
            complete = true;
            continue;
        }
        let fields: Vec<&str> = line.split(' ').collect();
        let [scope, what, package, name] = fields.as_slice() else { return None };
        let charged = out.entry(key(package)).or_default();
        let reach = match *scope {
            "program" => &mut charged.program,
            "tests" => &mut charged.tests,
            _ => return None,
        };
        match *what {
            "kind" => {
                reach.kinds.entry(Effect::from_name(name)?).or_default();
            }
            "native" => {
                reach.natives.entry(key(name)).or_default();
            }
            "store" => {
                reach.stores.insert(name.to_string());
            }
            _ => return None,
        }
    }
    complete.then_some(out)
}

type Asked = BTreeMap<String, Option<BTreeMap<String, Charged>>>;

static REMEMBERED: std::sync::Mutex<Option<Asked>> = std::sync::Mutex::new(None);

pub(super) fn remember_for_this_command() {
    if let Ok(mut held) = REMEMBERED.lock() {
        held.get_or_insert_with(BTreeMap::new);
    }
}

fn reach_of(file: &str) -> Option<BTreeMap<String, Charged>> {
    let key = std::fs::canonicalize(file).map_or_else(|_| file.to_string(), |path| path.to_string_lossy().to_string());
    let known = REMEMBERED.lock().ok().and_then(|held| held.as_ref().and_then(|held| held.get(&key).cloned()));
    if let Some(known) = known {
        return known;
    }
    let reach = asked_of_a_child(file);
    if let Ok(mut held) = REMEMBERED.lock()
        && let Some(held) = held.as_mut()
    {
        held.insert(key, reach.clone());
    }
    reach
}

fn asked_of_a_child(file: &str) -> Option<BTreeMap<String, Charged>> {
    let exe = std::env::current_exe().ok()?;
    let output = std::process::Command::new(exe).arg("entry-reach").arg(file).stdin(std::process::Stdio::null()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    read(&String::from_utf8(output.stdout).ok()?)
}

pub(super) fn compiles(file: &str) -> bool {
    reach_of(file).is_some()
}

pub(super) fn ask_all(files: &[String]) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(files.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    reach_of(file);
                }
            });
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Program,
    Tests,
    Either,
}

struct Entry {
    file: String,
    program: bool,
    tests: bool,
    reach: Option<Option<BTreeMap<String, Charged>>>,
}

impl Entry {
    fn of(file: String) -> Entry {
        let text = almide::source_overlay::read_to_string(Path::new(&file)).unwrap_or_default();
        let program = super::run_kind_of_entry(&file) != super::RunKind::Tests;
        Entry { tests: super::has_test_block(&text), program, file, reach: None }
    }

    fn holds(&self, scope: Scope) -> bool {
        match scope {
            Scope::Program => self.program,
            Scope::Tests => self.tests,
            Scope::Either => true,
        }
    }
}

fn entries(root: &Path) -> Vec<Entry> {
    let mut files = super::collect_entry_files(root);
    let src = root.join("src");
    let library = src.join("mod.almd");
    if !src.join("main.almd").is_file() && library.is_file() {
        let library = library.to_string_lossy().to_string();
        if !files.contains(&library) {
            files.push(library);
        }
    }
    files.sort();
    files.into_iter().map(Entry::of).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Elsewhere {
    Reached,
    Unreached,
    Unknown,
}

pub(super) struct Others<'a> {
    proj: &'a Project,
    entries: Option<Vec<Entry>>,
}

impl<'a> Others<'a> {
    pub fn of(proj: &'a Project) -> Self {
        Others { proj, entries: None }
    }

    pub fn any(&mut self, scope: Scope, reached: impl Fn(&BTreeMap<String, Charged>) -> bool) -> Elsewhere {
        let root = std::fs::canonicalize(&self.proj.root).unwrap_or_else(|_| self.proj.root.clone());
        let entries = self.entries.get_or_insert_with(|| entries(&root));
        let mut unknown = false;
        for entry in entries.iter_mut().filter(|entry| entry.holds(scope)) {
            match entry.reach.get_or_insert_with(|| reach_of(&entry.file)) {
                Some(reach) if reached(reach) => return Elsewhere::Reached,
                Some(_) => {}
                None => unknown = true,
            }
        }
        if unknown { Elsewhere::Unknown } else { Elsewhere::Unreached }
    }

    /// The kv stores `package` names in `scope` across the entries, or None
    /// when an entry does not compile and what it names is not known.
    pub fn stores(&mut self, scope: Scope, package: &str) -> Option<std::collections::BTreeSet<String>> {
        let root = std::fs::canonicalize(&self.proj.root).unwrap_or_else(|_| self.proj.root.clone());
        let entries = self.entries.get_or_insert_with(|| entries(&root));
        let mut out = std::collections::BTreeSet::new();
        for entry in entries.iter_mut().filter(|entry| entry.holds(scope)) {
            let reach = entry.reach.get_or_insert_with(|| reach_of(&entry.file)).as_ref()?;
            if let Some(charged) = reach.get(package) {
                let held = if scope == Scope::Tests { &charged.tests } else { &charged.program };
                out.extend(held.stores.iter().cloned());
            }
        }
        Some(out)
    }

    pub fn unread(&self) -> Vec<String> {
        let unread = |entry: &&Entry| matches!(entry.reach, Some(None));
        self.entries.iter().flatten().filter(unread).map(|entry| entry.file.clone()).collect()
    }
}
