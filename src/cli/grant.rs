use std::collections::BTreeMap;
use std::path::PathBuf;

use super::grant_gate::Wanted;
use crate::err;

fn entries(files: &[String]) -> Vec<String> {
    if !files.is_empty() {
        return files.to_vec();
    }
    let mut out: Vec<String> = ["src/main.almd", "src/mod.almd"].iter().filter(|f| std::path::Path::new(f).is_file()).map(|f| f.to_string()).collect();
    for file in super::commands::discover_test_files("") {
        let file = file.strip_prefix("./").unwrap_or(&file).to_string();
        if !out.contains(&file) {
            out.push(file);
        }
    }
    out
}

fn merge(into: &mut Vec<Wanted>, wanted: Wanted) {
    let Some(held) = into.iter_mut().find(|w| w.table == wanted.table) else {
        into.push(wanted);
        return;
    };
    let join = |held: &mut Option<Vec<String>>, more: Option<Vec<String>>| {
        let Some(more) = more else { return };
        let list = held.get_or_insert_with(Vec::new);
        for item in more {
            if !list.contains(&item) {
                list.push(item);
            }
        }
    };
    join(&mut held.allow, wanted.allow);
    join(&mut held.native, wanted.native);
    for (kind, items) in wanted.places {
        match held.places.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, list)) => {
                for item in items {
                    if !list.contains(&item) {
                        list.push(item);
                    }
                }
            }
            None => held.places.push((kind, items)),
        }
    }
}

pub fn cmd_grant(files: &[String], dry_run: bool) {
    let entries = entries(files);
    if entries.is_empty() {
        err("error: no entry to judge\n  hint: name the file, as in `almide grant src/main.almd`");
        std::process::exit(1);
    }
    let mut by_manifest: BTreeMap<PathBuf, Vec<Wanted>> = BTreeMap::new();
    let mut unwritable = 0;
    for file in &entries {
        let Some(proj) = crate::project::permissions_project_for(file) else {
            err(&format!("error: {file}: no almide.toml governs this file, so there is nowhere to write a grant"));
            std::process::exit(1);
        };
        let ir = super::check::whole_program_ir_or_exit(file);
        let refused = super::permission_refusals(&ir, &proj, super::run_kind_of_entry(file)).unwrap_or_else(|e| {
            err(&e);
            std::process::exit(1);
        });
        let manifest = proj.root.join("almide.toml");
        for refusal in refused {
            if refusal.wanted.is_empty() {
                err(&format!("error: {file}: {}", refusal.title));
                unwritable += 1;
            }
            for wanted in refusal.wanted {
                merge(by_manifest.entry(manifest.clone()).or_default(), wanted);
            }
        }
    }
    if by_manifest.is_empty() && unwritable == 0 {
        err(&format!("Nothing to grant: {} entr{} judged, every package is within its grant", entries.len(), if entries.len() == 1 { "y" } else { "ies" }));
        return;
    }
    let mut failed = unwritable > 0;
    let mut left_to_a_person = false;
    for (manifest, wanted) in &by_manifest {
        for w in wanted {
            let header = crate::project::table_header(&w.table);
            for (key, items) in [("allow", &w.allow), ("native", &w.native)] {
                let Some(items) = items else { continue };
                if dry_run {
                    err(&format!("{}: would write [{header}] {key} = {items:?}", manifest.display()));
                    continue;
                }
                match crate::project::add_to_manifest_list(manifest, &w.table, key, items) {
                    Ok(added) if added.is_empty() => {}
                    Ok(added) => err(&format!("{}: [{header}] {key} gained {added:?}", manifest.display())),
                    Err(e) => {
                        err(&format!("error: {e}"));
                        failed = true;
                    }
                }
            }
            for (kind, items) in &w.places {
                if items.is_empty() {
                    err(&format!(
                        "{}: [{header}] {} is yours to write: the program computes these places when it runs (every place is `{}`)",
                        manifest.display(),
                        kind.shown(),
                        kind.line(&[crate::project::EVERY_PLACE.to_string()])
                    ));
                    left_to_a_person = true;
                    continue;
                }
                if dry_run {
                    err(&format!("{}: would write [{header}] {}", manifest.display(), kind.line(items)));
                    continue;
                }
                let table: Vec<String> = w.table.iter().cloned().chain(kind.table().iter().map(|s| s.to_string())).collect();
                match crate::project::add_to_manifest_list(manifest, &table, kind.key(), items) {
                    Ok(added) if added.is_empty() => {}
                    Ok(added) => err(&format!("{}: [{header}] {} gained {added:?}", manifest.display(), kind.shown())),
                    Err(e) => {
                        err(&format!("error: {e}"));
                        failed = true;
                    }
                }
            }
        }
    }
    if !dry_run && !failed {
        err("Review the change to almide.toml before you keep it: each line is something a package may now do");
    }
    if failed || left_to_a_person {
        std::process::exit(1);
    }
}
