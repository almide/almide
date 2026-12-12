use crate::git_source::{GitRef, GitSource};
use crate::package_tree::TreeSum;

const LEDGER: &str = include_str!("almide_ledger.txt");

pub const LEDGER_OWNER: &str = "https://github.com/almide";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerRow {
    pub git: GitSource,
    pub tag: GitRef,
    pub sum: TreeSum,
}

pub fn parse(text: &str) -> Result<Vec<LedgerRow>, String> {
    let mut rows: Vec<LedgerRow> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |why: String| format!("ledger line {}: {why}", i + 1);
        let fields: Vec<&str> = line.split(' ').collect();
        let [repo, tag, sum] = fields[..] else {
            return Err(at(format!("{} fields, not `<repository> <tag> <tree hash>`", fields.len())));
        };
        if repo.contains('/') {
            return Err(at("the repository holds a `/`".to_string()));
        }
        let git = GitSource::parse(&format!("{LEDGER_OWNER}/{repo}")).map_err(|e| at(format!("the repository: {e}")))?;
        let tag = GitRef::parse(tag).map_err(|e| at(format!("the tag: {e}")))?;
        let sum = TreeSum::parse(sum).map_err(|e| at(format!("the tree hash: {e}")))?;
        if rows.iter().any(|r| r.git == git && r.tag == tag) {
            return Err(at(format!("{repo} {} appears twice", tag.as_str())));
        }
        rows.push(LedgerRow { git, tag, sum });
    }
    Ok(rows)
}

pub fn bundled() -> &'static [LedgerRow] {
    static ROWS: std::sync::OnceLock<Vec<LedgerRow>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| parse(LEDGER).unwrap_or_else(|e| panic!("src/almide_ledger.txt: {e}")))
}

pub fn record(git: &GitSource, tag: &str, subdir: Option<&str>) -> Option<TreeSum> {
    if subdir.is_some() {
        return None;
    }
    bundled().iter().find(|r| &r.git == git && r.tag.as_str() == tag).map(|r| r.sum)
}

pub fn named() -> String {
    format!("the ledger bundled with almide {}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_ledger_reads_and_every_row_is_an_almide_repository() {
        let rows = bundled();
        assert!(!rows.is_empty());
        for r in rows {
            assert_eq!(r.git.owner().to_string(), "github.com/almide", "{r:?}");
        }
    }

    #[test]
    fn a_line_that_does_not_read_is_refused_naming_it() {
        let sum = "h1:tBEq/SgPPobc4H+bdeB1tLq0KcI5FikjcsspaPXzsMs=";
        assert_eq!(parse(&format!("# c\n\nsha1 v0.2.1 {sum}\n")).unwrap().len(), 1);
        for bad in [
            "sha1 v0.2.1".to_string(),
            format!("sha1  v0.2.1 {sum}"),
            format!("sha1 v0.2.1 {sum} x"),
            format!("a/b v0.2.1 {sum}"),
            format!("sha1 ../x {sum}"),
            format!("sha1 -x {sum}"),
            "sha1 v0.2.1 h1:short".to_string(),
            format!("sha1 v0.2.1 {sum}\nsha1 v0.2.1 {sum}"),
            format!(".. v0.2.1 {sum}"),
        ] {
            let e = parse(&bad).expect_err(&bad);
            assert!(e.starts_with("ledger line "), "{e}");
        }
    }

    #[test]
    fn a_subdirectory_package_is_never_a_ledger_row() {
        let r = &bundled()[0];
        assert_eq!(record(&r.git, r.tag.as_str(), None), Some(r.sum));
        assert_eq!(record(&r.git, r.tag.as_str(), Some("sub")), None);
        assert_eq!(record(&r.git, "no-such-tag", None), None);
    }
}
