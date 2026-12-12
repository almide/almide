use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::grant_gate::Wanted;
use super::place_gate::PlaceKind;
use crate::err;

const ROUNDS: usize = 4;
const TEST_TABLE: [&str; 2] = ["permissions", "test"];

fn entries(files: &[String]) -> Vec<String> {
    if !files.is_empty() {
        return files.to_vec();
    }
    let library = Some("src/mod.almd".to_string()).filter(|f| Path::new(f).is_file());
    let mut out: Vec<String> = Vec::new();
    for file in library.into_iter().chain(super::collect_entry_files(Path::new("."))).chain(super::commands::test_files_of_the_project()) {
        let file = file.strip_prefix("./").unwrap_or(&file).to_string();
        if !out.contains(&file) {
            out.push(file);
        }
    }
    out.sort();
    super::grant_exact::ask_all(&out);
    out.retain(|file| {
        let compiles = super::grant_exact::compiles(file);
        if !compiles {
            err(&format!("note: {file} does not compile, so no line is written or removed on its account (`almide check {file}` shows why)"));
        }
        compiles
    });
    out
}

fn joined<T: PartialEq>(held: &mut Vec<T>, more: Vec<T>) {
    for item in more {
        if !held.contains(&item) {
            held.push(item);
        }
    }
}

fn merge(into: &mut Vec<Wanted>, wanted: Wanted) {
    let Some(held) = into.iter_mut().find(|w| w.table == wanted.table) else {
        into.push(wanted);
        return;
    };
    if let Some(more) = wanted.allow {
        joined(held.allow.get_or_insert_with(Vec::new), more);
    }
    if let Some(more) = wanted.native {
        joined(held.native.get_or_insert_with(Vec::new), more);
    }
    for place in wanted.places {
        match held.places.iter_mut().find(|p| p.kind == place.kind) {
            Some(p) => {
                p.open |= place.open;
                joined(&mut p.items, place.items);
            }
            None => held.places.push(place),
        }
    }
    joined(&mut held.dropped.allow, wanted.dropped.allow);
    joined(&mut held.dropped.places, wanted.dropped.places);
}

struct Stated {
    package: String,
    items: Vec<String>,
}

fn stated_by_the_dependency(proj: &crate::project::Project, table: &[String], kind: PlaceKind) -> Option<Stated> {
    let [_, of, entry] = table else { return None };
    if of != "of" {
        return None;
    }
    let fetched = crate::project_fetch::fetch_all_deps(proj).ok()?;
    let fd = fetched.iter().find(|fd| crate::native_grant::entry_for(proj, fd) == *entry)?;
    let own = crate::project::parse_toml(&fd.package_dir.join("almide.toml")).ok()?;
    // Neither is handed on: every place, and the dependency started as a
    // program of its own (`.`), which would be this program here.
    let of_its_own = |place: &str| place == crate::project::EVERY_PLACE || (kind == PlaceKind::Proc && place == crate::project::SELF_COMMAND);
    let items: Vec<String> = kind.list(&own.places)?.iter().filter(|place| !of_its_own(place)).cloned().collect();
    (!items.is_empty()).then(|| Stated { package: fd.pkg_id.name.clone(), items })
}

#[derive(Default)]
struct Judged {
    by_manifest: BTreeMap<PathBuf, Vec<Wanted>>,
    asked_by_tests: BTreeMap<PathBuf, Vec<Wanted>>,
    projects: BTreeMap<PathBuf, crate::project::Project>,
    unwritable: Vec<String>,
}

struct Asked {
    file: String,
    proj: crate::project::Project,
    kind: super::RunKind,
    refused: Vec<super::grant_gate::Refusal>,
}

fn asked(file: String) -> Result<Asked, String> {
    let Some(proj) = crate::project::permissions_project_for(&file) else {
        return Err(format!("error: {file}: no almide.toml governs this file, so there is nowhere to write a grant"));
    };
    let ir = super::check::whole_program_ir_or_exit(&file);
    let kind = super::run_kind_of_entry(&file);
    let refused = super::permission_refusals(&ir, &proj, kind)?;
    Ok(Asked { file, proj, kind, refused })
}

fn judge(entries: &[String]) -> Judged {
    let numbered: Vec<(usize, String)> = entries.iter().cloned().enumerate().collect();
    let mut answers = super::worker_pool::bounded_parallel(numbered, super::worker_pool::cpu_slots(), |(at, file)| {
        let named = file.clone();
        (at, super::worker_pool::guard_worker_panic(|| asked(file), |panic| Err(format!("error: {named}: {panic}"))))
    });
    answers.sort_by_key(|(at, _)| *at);
    if answers.len() != entries.len() {
        err("error: an entry was not judged, so nothing is written");
        std::process::exit(1);
    }
    let mut judged = Judged::default();
    for (_, answer) in answers {
        let Asked { file, proj, kind, refused } = answer.unwrap_or_else(|e| {
            err(&e);
            std::process::exit(1);
        });
        let manifest = proj.root.join("almide.toml");
        judged.projects.entry(manifest.clone()).or_insert(proj);
        for refusal in refused {
            if refusal.wanted.is_empty() {
                judged.unwritable.push(format!("error: {file}: {}", refusal.title));
            }
            for wanted in refusal.wanted {
                let asked_by_a_test = kind == super::RunKind::Tests && wanted.table == TEST_TABLE;
                let into = if asked_by_a_test { &mut judged.asked_by_tests } else { &mut judged.by_manifest };
                merge(into.entry(manifest.clone()).or_default(), wanted);
            }
        }
    }
    judged
}

#[derive(Default)]
struct Written {
    said: BTreeSet<String>,
    changed: bool,
    failed: bool,
    left_to_a_person: bool,
    pending: bool,
}

impl Written {
    fn table(&mut self, manifest: &Path, proj: Option<&crate::project::Project>, w: &Wanted, dry_run: bool) {
        self.lists(manifest, w, dry_run);
        self.dropped_places(manifest, w, dry_run);
        self.places(manifest, proj, w, dry_run);
    }

    fn would(&mut self, line: String) {
        self.pending = true;
        self.say(line);
    }

    fn say(&mut self, line: String) {
        if self.said.insert(line.clone()) {
            err(&line);
        }
    }

    fn fail(&mut self, error: String) {
        self.failed = true;
        self.say(format!("error: {error}"));
    }

    fn added(&mut self, manifest: &Path, header: &str, shown: &str, outcome: Result<Option<Vec<String>>, String>) {
        match outcome {
            Ok(None) => {}
            Ok(Some(added)) => {
                self.changed = true;
                let what = if added.is_empty() { format!("{shown} = [] written: no place") } else { format!("{shown} gained {added:?}") };
                self.say(format!("{}: [{header}] {what}", manifest.display()));
            }
            Err(e) => self.fail(e),
        }
    }

    fn lists(&mut self, manifest: &Path, w: &Wanted, dry_run: bool) {
        let header = crate::project::table_header(&w.table);
        if !w.dropped.allow.is_empty() {
            if dry_run {
                self.would(format!("{}: would remove {:?} from [{header}] allow", manifest.display(), w.dropped.allow));
            } else {
                match crate::project::drop_from_manifest_list(manifest, &w.table, &["allow"], &w.dropped.allow) {
                    Ok(removed) if removed.is_empty() => {}
                    Ok(removed) => {
                        self.changed = true;
                        self.say(format!("{}: [{header}] allow lost {removed:?}", manifest.display()));
                    }
                    Err(e) => self.fail(e),
                }
            }
        }
        for (key, items) in [("allow", &w.allow), ("native", &w.native)] {
            let Some(items) = items else { continue };
            let items: Vec<String> = items.iter().filter(|name| key != "allow" || !w.dropped.allow.contains(name)).cloned().collect();
            if dry_run {
                self.would(format!("{}: would write [{header}] {key} = {items:?}", manifest.display()));
                continue;
            }
            self.added(manifest, &header, key, crate::project::add_to_manifest_list(manifest, &w.table, &[key], &items));
        }
    }

    fn dropped_places(&mut self, manifest: &Path, w: &Wanted, dry_run: bool) {
        let header = crate::project::table_header(&w.table);
        for kind in &w.dropped.places {
            if dry_run {
                self.would(format!("{}: would remove [{header}] {}", manifest.display(), kind.shown()));
                continue;
            }
            let key: Vec<&str> = kind.table().iter().copied().chain([kind.key()]).collect();
            match crate::project::drop_manifest_key(manifest, &w.table, &key) {
                Ok(false) => {}
                Ok(true) => {
                    self.changed = true;
                    self.say(format!("{}: [{header}] {} removed: no kind that has such a place is granted", manifest.display(), kind.shown()));
                }
                Err(e) => self.fail(e),
            }
        }
    }

    fn places(&mut self, manifest: &Path, proj: Option<&crate::project::Project>, w: &Wanted, dry_run: bool) {
        let header = crate::project::table_header(&w.table);
        for place in w.places.iter().filter(|place| !w.dropped.places.contains(&place.kind)) {
            let kind = place.kind;
            let mut items = place.items.clone();
            if place.open {
                match proj.and_then(|proj| stated_by_the_dependency(proj, &w.table, kind)) {
                    Some(stated) => {
                        self.say(format!(
                            "{}: [{header}] {} takes {:?} as stated by `{}` in its own almide.toml: the build read none of them from its source",
                            manifest.display(),
                            kind.shown(),
                            stated.items,
                            stated.package
                        ));
                        joined(&mut items, stated.items);
                    }
                    None => {
                        self.say(format!(
                            "{}: [{header}] {} is yours to finish: the program computes a place of this kind when it runs (every place is `{}`)",
                            manifest.display(),
                            kind.shown(),
                            kind.line(&[crate::project::EVERY_PLACE.to_string()])
                        ));
                        self.left_to_a_person = true;
                        if items.is_empty() {
                            continue;
                        }
                    }
                }
            }
            if !place.everything.is_empty() {
                self.say(format!(
                    "{}: [{header}] {} is yours to finish: the program names {}, which covers every place of this kind, and a line that covers everything is written by a person, as `{}` is",
                    manifest.display(),
                    kind.shown(),
                    place.everything.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", "),
                    crate::project::EVERY_PLACE
                ));
                self.left_to_a_person = true;
                if items.is_empty() {
                    continue;
                }
            }
            if dry_run {
                self.would(format!("{}: would write [{header}] {}", manifest.display(), kind.line(&items)));
                continue;
            }
            let key: Vec<&str> = kind.table().iter().copied().chain([kind.key()]).collect();
            self.added(manifest, &header, kind.shown(), crate::project::add_to_manifest_list(manifest, &w.table, &key, &items));
        }
    }
}

pub fn cmd_grant(files: &[String], dry_run: bool) {
    super::grant_exact::remember_for_this_command();
    let entries = entries(files);
    if entries.is_empty() {
        err("error: no entry to judge\n  hint: name the file, as in `almide grant src/main.almd`");
        std::process::exit(1);
    }
    let mut written = Written::default();
    let mut wrote = false;
    for _ in 0..ROUNDS {
        let judged = judge(&entries);
        written.changed = false;
        written.left_to_a_person = false;
        written.failed = !judged.unwritable.is_empty();
        for line in &judged.unwritable {
            written.say(line.clone());
        }
        let manifests: BTreeSet<&PathBuf> = judged.by_manifest.keys().chain(judged.asked_by_tests.keys()).collect();
        for manifest in manifests {
            let changed_before = std::mem::replace(&mut written.changed, false);
            written.pending = false;
            for w in judged.by_manifest.get(manifest).into_iter().flatten() {
                written.table(manifest, judged.projects.get(manifest), w, dry_run);
            }
            let changes_first = written.changed || written.pending;
            written.changed |= changed_before;
            let asked_by_tests = judged.asked_by_tests.get(manifest).map(Vec::as_slice).unwrap_or_default();
            if changes_first && !asked_by_tests.is_empty() {
                if dry_run {
                    written.say(format!("{}: [permissions.test] is judged again once the lines above are written", manifest.display()));
                }
                continue;
            }
            for w in asked_by_tests {
                written.table(manifest, judged.projects.get(manifest), w, dry_run);
            }
        }
        wrote |= written.changed;
        if dry_run || written.failed || !written.changed {
            break;
        }
    }
    if !wrote && !written.failed && !written.left_to_a_person && written.said.is_empty() {
        err(&format!("Nothing to grant: {} entr{} judged, every grant is exactly what is reached", entries.len(), if entries.len() == 1 { "y" } else { "ies" }));
        return;
    }
    if wrote && !written.failed {
        err("Review the change to almide.toml before you keep it: each line is something a package may or may no longer do");
    }
    if written.failed || written.left_to_a_person {
        std::process::exit(1);
    }
}
