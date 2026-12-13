use std::path::Path;

use crate::git_source::GitSource;
use crate::project::{Dependency, LockedDep, parse_lock_file_for_sums};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FetchKey {
    git: GitSource,
    ref_name: String,
    subdir: Option<String>,
}

impl FetchKey {
    pub(crate) fn of_request(dep: &Dependency) -> Option<FetchKey> {
        let git = dep.git.clone()?;
        let ref_name = dep.tag.as_deref().or(dep.branch.as_deref()).unwrap_or("main").to_string();
        Some(FetchKey { git, ref_name, subdir: dep.subdir.clone() })
    }

    pub(crate) fn of_entry(entry: &LockedDep) -> FetchKey {
        FetchKey { git: entry.git.clone(), ref_name: entry.ref_name.clone(), subdir: entry.subdir.clone() }
    }

    fn names(&self, entry: &LockedDep) -> bool {
        entry.git == self.git && entry.ref_name == self.ref_name && entry.subdir == self.subdir
    }
}

struct Publisher {
    name: String,
    entries: Vec<LockedDep>,
}

impl Publisher {
    fn record_of(&self, key: &FetchKey) -> Option<&LockedDep> {
        self.entries.iter().find(|e| e.sum.is_some() && key.names(e))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequiredBy {
    Root,
    Package(usize),
}

#[derive(Default)]
pub(crate) struct PublishedLocks {
    publishers: Vec<Publisher>,
    requests: Vec<(FetchKey, RequiredBy)>,
}

impl PublishedLocks {
    pub(crate) fn request(&mut self, dep: &Dependency, by: RequiredBy) {
        if let Some(key) = FetchKey::of_request(dep) {
            self.requests.push((key, by));
        }
    }

    pub(crate) fn read(&mut self, name: &str, package_dir: &Path, chain: &[String]) -> Result<RequiredBy, String> {
        let lock = package_dir.join("almide.lock");
        let entries = match lock.exists() {
            false => Vec::new(),
            true => parse_lock_file_for_sums(&lock).map_err(|e| {
                format!(
                    "error: the almide.lock dependency `{name}` publishes does not read (required through {}):\n  {e}\n  \
                     note: what `{name}` requires is checked against that file, so a damaged one is not taken for a missing one\n  \
                     hint: the fault is in `{name}`, not in this project: use a version of it whose almide.lock reads",
                    chain.join(" → ")
                )
            })?,
        };
        self.publishers.push(Publisher { name: name.to_string(), entries });
        Ok(RequiredBy::Package(self.publishers.len() - 1))
    }

    pub(crate) fn publisher_name(&self, by: RequiredBy) -> Option<&str> {
        match by {
            RequiredBy::Root => None,
            RequiredBy::Package(i) => self.publishers.get(i).map(|p| p.name.as_str()),
        }
    }

    pub(crate) fn record(&self, dep: &Dependency, by: RequiredBy) -> Option<LockedDep> {
        let RequiredBy::Package(i) = by else { return None };
        let key = FetchKey::of_request(dep)?;
        self.publishers.get(i)?.record_of(&key).cloned()
    }

    fn requirers<'s>(&'s self, key: &'s FetchKey) -> impl Iterator<Item = RequiredBy> + 's {
        self.requests.iter().filter(move |(k, _)| k == key).map(|(_, by)| *by)
    }

    fn publishers_requiring<'s>(&'s self, key: &'s FetchKey) -> impl Iterator<Item = &'s Publisher> + 's {
        self.requirers(key).filter_map(|by| match by {
            RequiredBy::Root => None,
            RequiredBy::Package(i) => self.publishers.get(i),
        })
    }

    /// Whether the published commit of a branch may not be its start: the
    /// packages that require the branch publish different ones, or one of them
    /// publishes none, or the root requires it too. A record speaks for the
    /// package that wrote it, so it never takes another requirer, who asked for
    /// the branch, back to an older commit of it.
    pub(crate) fn disagrees_on_branch(&self, key: &FetchKey) -> bool {
        let recorded: Vec<Option<&str>> = self.publishers_requiring(key).map(|p| p.record_of(key).map(|e| e.commit.as_str())).collect();
        let Some(first) = recorded.iter().flatten().next() else { return false };
        recorded.iter().any(|c| c.as_ref() != Some(first)) || self.requirers(key).any(|by| by == RequiredBy::Root)
    }

    pub(crate) fn unrecorded_by(&self, used: &LockedDep) -> Vec<String> {
        let key = FetchKey::of_entry(used);
        if self.requirers(&key).any(|by| by == RequiredBy::Root) || self.publishers_requiring(&key).any(|p| p.record_of(&key).is_some_and(|e| e.sum == used.sum)) {
            return Vec::new();
        }
        let mut names: Vec<String> = self.publishers_requiring(&key).map(|p| p.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    pub(crate) fn recorded_repository(&self, git: &GitSource) -> Option<(u64, String)> {
        self.publishers.iter().find_map(|p| p.entries.iter().find(|e| e.git == *git).and_then(|e| e.repo).map(|n| (n, format!("the almide.lock `{}` publishes", p.name))))
    }

    pub(crate) fn refuse_two_contents(&self, used: &LockedDep, pinned_by_root: bool) -> Result<(), String> {
        refuse_other_than_the_ledger(used, pinned_by_root)?;
        let key = FetchKey::of_entry(used);
        let published = || self.publishers.iter().filter_map(|p| p.record_of(&key).map(|e| (p.name.as_str(), e)));
        let Some((other_name, other)) = published().find(|(_, e)| e.sum != used.sum) else { return Ok(()) };
        let sum = |e: &LockedDep| e.sum.map(|s| s.to_string()).unwrap_or_default();
        let mut sides: Vec<String> = published().filter(|(_, e)| e.sum == used.sum).map(|(name, _)| format!("the almide.lock `{name}` publishes")).collect();
        sides.push(match pinned_by_root {
            true => "this project's almide.lock".to_string(),
            false => format!("what {} serves now", used.git),
        });
        sides.dedup();
        Err(format!(
            "error: dependency `{}` has two contents under one tag: {} {}\n  \
             {}: {}\n  \
             {}: the almide.lock `{other_name}` publishes\n  \
             note: a tag names one content, so it was replaced after one of them was recorded; almide does not choose between them\n  \
             hint: find out which one its author meant, then use versions of the packages above that agree",
            used.name,
            used.git,
            used.ref_name,
            sum(used),
            sides.join(", "),
            sum(other),
        ))
    }
}

fn refuse_other_than_the_ledger(used: &LockedDep, pinned_by_root: bool) -> Result<(), String> {
    let Some(want) = crate::ledger::record(&used.git, &used.ref_name, used.subdir.as_deref()) else { return Ok(()) };
    if used.sum == Some(want) {
        return Ok(());
    }
    let got = used.sum.map(|s| s.to_string()).unwrap_or_default();
    let side = match pinned_by_root {
        true => "this project's almide.lock".to_string(),
        false => format!("what {} serves now", used.git),
    };
    Err(format!(
        "error: dependency `{}` is not the content {} records: {} {}\n  \
         {got}: {side}\n  \
         {want}: {}\n  \
         note: a tag names one content, and this one was recorded when almide was released; almide does not take the other one\n  \
         hint: if the author replaced the tag on purpose, depend on a new tag of the package, which is outside the ledger until the next almide release",
        used.name,
        crate::ledger::named(),
        used.git,
        used.ref_name,
        crate::ledger::named(),
    ))
}
