/// Project configuration (almide.toml) and dependency management.

use std::path::{Path, PathBuf};

use almide_base::diagnostic::Diagnostic;

/// Package identity for diamond dependency resolution.
/// Two packages with the same (name, major) are considered the same package
/// and will be unified to a single version. Different majors coexist.
#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub struct PkgId {
    pub name: String,
    pub major: u64,
}

impl PkgId {
    pub fn from_version(name: &str, version: &semver::Version) -> Self {
        PkgId {
            name: name.to_string(),
            major: if version.major == 0 { version.minor } else { version.major },
        }
    }

    pub fn from_version_str(name: &str, ver_str: &str) -> Self {
        if let Ok(v) = semver::Version::parse(ver_str) {
            Self::from_version(name, &v)
        } else {
            PkgId { name: name.to_string(), major: 0 }
        }
    }

    /// Module name used in generated Rust code: "json_v2"
    pub fn mod_name(&self) -> String {
        format!("{}_v{}", self.name, self.major)
    }

}

impl std::fmt::Display for PkgId {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} v{}.x", self.name, self.major)
    }
}

/// One `[trust] media` entry: the package's source key, the media types it
/// is granted, and the manifest line the entry is written on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaGrant {
    pub key: String,
    pub media: Vec<String>,
    pub line: usize,
}

/// One `[permissions].native` grant (#4834; owner ruling 2026-11-24): the
/// dependency it covers is named by its typed origin, the way `[trust].media`
/// names one, never by the name a package declares for itself.
///
/// - a bare package name (`"nat"`) covers the ROOT manifest's own dependency
///   entry of that name — the origin that entry names — and nothing else: a
///   transitive dependency is never granted by its name;
/// - a git source written as `[dependencies]` writes one
///   (`"https://github.com/alice/fastmath"`) covers the packages of that
///   repository, compared as typed sources (`GitSource` identity);
/// - a directory (`"../vendor/nat"`, `"/abs/nat"`), anchored to the root,
///   covers the path dependency there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeGrant {
    Direct(String),
    Git(crate::git_source::GitSource),
    Path(PathBuf),
}

impl NativeGrant {
    /// Read one written entry. An entry that starts with `.` or `/` is a
    /// directory; one holding `/`, `:` or `@` is a git source and must read as
    /// one; anything else is a package name.
    pub fn parse(root: &Path, entry: &str) -> Result<NativeGrant, String> {
        if entry.starts_with('.') || entry.starts_with('/') {
            let p = root.join(entry);
            return Ok(NativeGrant::Path(std::fs::canonicalize(&p).unwrap_or(p)));
        }
        if entry.contains(['/', ':', '@']) {
            return crate::git_source::GitSource::parse(entry).map(NativeGrant::Git).map_err(|e| {
                format!("[permissions].native entry \"{entry}\" is neither a package name, a directory (`./…`, `../…`, `/…`) nor a git source: {e}")
            });
        }
        if entry.is_empty() {
            return Err("a [permissions].native entry is empty".to_string());
        }
        Ok(NativeGrant::Direct(entry.to_string()))
    }

    /// Does this grant cover a package of origin `origin`, for a root whose
    /// own dependency entries are `deps`?
    pub fn covers(&self, deps: &[Dependency], origin: &PackageOrigin) -> bool {
        match self {
            NativeGrant::Direct(name) => deps.iter().any(|d| d.name == *name && PackageOrigin::of(d) == *origin),
            NativeGrant::Git(src) => matches!(origin, PackageOrigin::Git { source, .. } if source == src),
            NativeGrant::Path(dir) => *origin == PackageOrigin::Path(dir.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageGrant {
    pub entry: String,
    pub package: NativeGrant,
    pub allow: Vec<String>,
    pub native: Vec<(String, NativeGrant)>,
    pub places: Places,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    pub fs_read: Option<Vec<String>>,
    pub fs_write: Option<Vec<String>>,
    pub net: Option<Vec<String>>,
    pub env: Option<Vec<String>>,
    pub kv: Option<Vec<String>>,
    pub proc: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exceptions {
    pub fs: Vec<String>,
    pub net: Vec<String>,
    pub env: Vec<String>,
}

pub const EVERY_PLACE: &str = "*";

/// The `proc` entry that is this program itself, started as
/// `process.current_exe()!` (#5202); `native` spells the project's own code so.
pub const SELF_COMMAND: &str = ".";

/// Where a package comes from (#4834): the typed git source and the
/// directory in it, or the canonical local directory of a `path`
/// dependency. Two packages with one declared name but different origins
/// are two packages, never one selected over the other.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PackageOrigin {
    Git { source: crate::git_source::GitSource, subdir: Option<String> },
    Path(PathBuf),
}

impl PackageOrigin {
    /// The origin a dependency entry names.
    pub fn of(dep: &Dependency) -> PackageOrigin {
        match (&dep.path, &dep.git) {
            (Some(p), _) => PackageOrigin::Path(std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p))),
            (None, Some(g)) => PackageOrigin::Git { source: g.clone(), subdir: dep.subdir.clone() },
            (None, None) => PackageOrigin::Path(PathBuf::new()),
        }
    }
}

impl std::fmt::Display for PackageOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackageOrigin::Git { source, subdir: None } => write!(f, "{source}"),
            PackageOrigin::Git { source, subdir: Some(s) } => write!(f, "{source} subdir {s}"),
            PackageOrigin::Path(p) => write!(f, "path {}", p.display()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FetchedDep {
    pub pkg_id: PkgId,
    /// Where the selected package comes from (#4834).
    pub origin: PackageOrigin,
    /// The chain of dependency names from the root that first required it,
    /// for the refusal two origins of one name get.
    pub required_by: String,
    /// The git source it was fetched from; `None` for a path dependency.
    /// Read by the media grant, which names a package by its source
    /// (ADR-0032 Q17).
    pub source: Option<crate::git_source::GitSource>,
    /// The requested version this entry currently holds — MVS keeps the
    /// maximum requested version per `PkgId` (#1458).
    pub version: String,
    pub source_dir: PathBuf,
    /// The checkout itself (the directory holding its `almide.toml` and
    /// `native/`). `source_dir` is its `src/` when it has one. The native
    /// build reads this package's `native/` from HERE, so the Rust modules
    /// and the `.almd` sources come from one checkout (#3094).
    pub package_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// Minimum compiler version required (Cargo `rust-version` style).
    /// `None` = no check (backward compatible).
    pub almide_min: Option<String>,
    pub repository: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Dependency {
    pub name: String,
    /// The git source, read once (ADR-0035 D1); `None` for a `path`
    /// dependency.
    pub git: Option<crate::git_source::GitSource>,
    /// The `tag` / `branch`, read as ref names (#4838): never a path.
    pub tag: Option<crate::git_source::GitRef>,
    pub branch: Option<crate::git_source::GitRef>,
    pub version: Option<String>,
    pub path: Option<String>,
    /// `subdir = "…"` (#3381): the package directory inside the git
    /// repository, relative to its root, normalized (`/`-separated, no `.`
    /// or `..` components, no trailing `/`). `None` = the repository root
    /// is the package. Only a git dependency has one.
    pub subdir: Option<String>,
    /// Where the manifest declares this dependency (`path:line`), for the
    /// errors only the fetch can find (a missing `subdir`, a package name
    /// that is not this key). `None` when it was not read from a manifest.
    pub declared_at: Option<String>,
}

impl Dependency {
    /// `<declared_at>: ` — the prefix a fetch-time error about this
    /// dependency starts with, or nothing when it has no manifest line.
    pub fn location_prefix(&self) -> String {
        self.declared_at.as_deref().map(|at| format!("{at}: ")).unwrap_or_default()
    }
}

impl Project {
    pub fn fs_scope(&self, tests: bool) -> Option<Vec<String>> {
        if !tests || (self.test_places.fs_read.is_none() && self.test_places.fs_write.is_none()) {
            return self.fs_allow.clone();
        }
        fs_scope_entries(&self.root, &self.test_places.joined(&self.places), &self.except.fs)
    }
}

impl Places {
    pub fn joined(&self, other: &Places) -> Places {
        let join = |x: &Option<Vec<String>>, y: &Option<Vec<String>>| match (x, y) {
            (None, None) => None,
            (x, y) => {
                let mut out: Vec<String> = Vec::new();
                for item in x.iter().flatten().chain(y.iter().flatten()) {
                    if !out.contains(item) {
                        out.push(item.clone());
                    }
                }
                Some(out)
            }
        };
        Places {
            fs_read: join(&self.fs_read, &other.fs_read),
            fs_write: join(&self.fs_write, &other.fs_write),
            net: join(&self.net, &other.net),
            env: join(&self.env, &other.env),
            kv: join(&self.kv, &other.kv),
            proc: join(&self.proc, &other.proc),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Project {
    pub package: Package,
    pub dependencies: Vec<Dependency>,
    /// `[permissions] allow = [...]`: the effect capabilities this package
    /// may use (Security Layer 2), e.g. `["IO", "Net"]`. Each name is an
    /// `Effect` category (`allowed_effects`); any other name is refused
    /// (#3247). A manifest that writes no `allow` key grants nothing, as one
    /// that writes `allow = []` does (#4101, ADR-0041 D12): every capability
    /// use is refused until its kind is listed.
    pub permissions: Vec<String>,
    /// `[permissions] proc = [...]` (#2589, ADR-0025): the commands the
    /// subprocess family may start. `None` (no key) = any command.
    pub proc_allow: Option<Vec<String>>,
    /// `[permissions] fs = [...]` (#4022): the directories the program may
    /// touch, anchored to [`Project::root`] when relative. `None` (no key) =
    /// every path, as before; `[]` = none.
    pub fs_allow: Option<Vec<String>>,
    /// `[permissions] native = [...]` (#4093): the dependency packages whose
    /// native code (`native/`, `[native-deps]`, `@extern(rust|c)` fns) the
    /// build may compile. A dependency that brings native code and is not
    /// named here is refused; the root package's own native code needs no
    /// grant. Each entry names a dependency by its origin ([`NativeGrant`]).
    /// See `crate::native_grant`.
    pub native_grants: Vec<(String, NativeGrant)>,
    pub permissions_written: bool,
    pub package_grants: Vec<PackageGrant>,
    pub test_allow: Option<Vec<String>>,
    pub test_places: Places,
    pub places: Places,
    pub except: Exceptions,
    /// `[trust] owners = [...]` (#4093): the `host/owner`s this project
    /// fetches git dependencies from beyond `github.com/almide`, which is
    /// trusted by default. Only the root manifest's list is read. See
    /// `crate::trust`.
    pub trust_owners: Vec<String>,
    /// `[trust] media = { "owner/repo" = ["image/svg+xml"] }` (ADR-0032 D7):
    /// the dependencies this project lets own a script-capable media type,
    /// keyed by source. Only the root manifest's table is read. See
    /// `crate::media_grant`.
    pub media_grants: Vec<MediaGrant>,
    /// Native Rust crate dependencies added to generated Cargo.toml.
    /// e.g., [("wasmtime", "42.0.0")]
    pub native_deps: Vec<NativeDep>,
    /// `[build] allocator = "mimalloc"` (#5130): the allocator a musl binary
    /// of this package is built with. `None` (no key) = the target's own.
    /// Only the building package's manifest decides it.
    pub allocator: Option<Allocator>,
    /// Directory containing this project's almide.toml. almide.lock lives here,
    /// never in the invoking process's cwd.
    pub root: PathBuf,
}

#[derive(Debug, Clone)]
pub struct NativeDep {
    pub name: String,
    pub spec: String,
    /// The platform key of `[target.<key>.native-deps]` (#3350) — a
    /// `cfg(...)` expression or a target triple, as written and validated —
    /// or `None` for `[native-deps]`, which every target gets.
    pub target: Option<String>,
}

/// The allocators `[build] allocator` can name (#5130).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allocator {
    Mimalloc,
}

/// `almide.toml` as the `toml` crate reads it (#3253). The manifest used to
/// be read one line at a time, so any value spread over several lines was
/// lost: `allow = [` with its names on the lines below read as `allow = []`,
/// which means "every capability". Each array spelling TOML has (multi-line,
/// a trailing comma, comments between items) and a multi-line inline table
/// now read as TOML says.
///
/// Two views of one parse: `values` for what the keys hold, `spans` (the
/// crate's spanned document) for what a `toml::Table` drops — the line an
/// `allow` name is written on, and the order the dependency tables write
/// their entries in (a TOML table has no order of its own).
struct Manifest<'i> {
    values: toml::Table,
    spans: toml::de::DeTable<'i>,
}

type SpannedValue<'i> = toml::Spanned<toml::de::DeValue<'i>>;

/// The 1-based line holding byte `offset` of `content`.
fn line_of(content: &str, offset: usize) -> usize {
    content.as_bytes()[..offset.min(content.len())].iter().filter(|&&b| b == b'\n').count() + 1
}

/// The byte offset each line of `content` starts at, so N lookups cost one
/// scan plus N binary searches. `line_of` per warning rescanned the file from
/// its start, and a manifest of N unknown tables took O(N²) (#4194).
struct LineStarts(Vec<usize>);

impl LineStarts {
    fn new(content: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(content.bytes().enumerate().filter(|&(_, b)| b == b'\n').map(|(i, _)| i + 1));
        LineStarts(starts)
    }

    /// Equal to [`line_of`] at every offset.
    fn line(&self, offset: usize) -> usize {
        self.0.partition_point(|&start| start <= offset)
    }
}

/// The most bytes read from `almide.toml` or `almide.lock` (#4194): 1 MiB.
/// A real manifest is a few hundred bytes to a few KB, and a lock line is
/// about 200 bytes, so 1 MiB holds a lock of several thousand dependencies —
/// far past any real project — while a file linked to `/dev/zero` or a
/// generated multi-gigabyte one stops here instead of exhausting memory.
/// The default of the `manifest_bytes` compile-cost budget (ADR-0030), which
/// is what [`read_project_file_bytes`] reads; `--budget manifest_bytes=N`
/// moves it, nothing in a project does.
pub const PROJECT_FILE_MAX_BYTES: u64 = 1 << 20;

fn project_file_max_bytes() -> u64 {
    almide_base::budget::limit(almide_base::budget::BudgetId::ManifestBytes)
}

/// The bytes of `almide.toml` / `almide.lock` at `path`, refused unless it is
/// a regular file (a symlink to one is followed) of at most
/// [`PROJECT_FILE_MAX_BYTES`]. A repository can commit either as a symlink to
/// `/dev/zero`, a FIFO or a device; reading one unbounded took the machine's
/// memory (#4194). The length is checked before reading and the read itself
/// is bounded, so a file that grows in between is refused as well.
pub fn read_project_file_bytes(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let failed = |e: std::io::Error| format!("Failed to read {}: {}", path.display(), e);
    let max = project_file_max_bytes();
    let too_big = || {
        format!(
            "{} is larger than {} bytes, which no manifest or lock file is\n  hint: replace it with the real file",
            path.display(),
            max
        )
    };
    let meta = std::fs::metadata(path).map_err(failed)?;
    if !meta.is_file() {
        return Err(format!(
            "{} is not a regular file — it is read only when it is one (a symlink to a regular file is followed)\n  hint: replace it with the real file",
            path.display()
        ));
    }
    if meta.len() > max {
        return Err(too_big());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path).map_err(failed)?.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(failed)?;
    almide_base::budget::observe(almide_base::budget::BudgetId::ManifestBytes, bytes.len() as u64);
    if bytes.len() as u64 > max {
        return Err(too_big());
    }
    Ok(bytes)
}

/// [`read_project_file_bytes`] as UTF-8 text.
pub fn read_project_file(path: &Path) -> Result<String, String> {
    String::from_utf8(read_project_file_bytes(path)?)
        .map_err(|e| format!("Failed to read {}: stream did not contain valid UTF-8 ({e})", path.display()))
}

/// Manifest text as it may be printed: every control and bidi character
/// escaped (the one escaper for printed user data, `almide_base::err_text`). A key or value
/// from a cloned repository is never written to a terminal raw (#4126).
fn shown(s: &str) -> String {
    almide_base::err_text::almide_rt_errtext_escape(s)
}

/// [`shown`] line by line: for a multi-line message (a TOML error quoting
/// its source line) whose own line breaks are layout.
fn shown_lines(s: &str) -> String {
    s.split('\n').map(shown).collect::<Vec<_>>().join("\n")
}

/// Refuse a manifest whose keys, or whose strings that name a package or a
/// dependency, hold a control or bidi character (#4126): every one of them is
/// printed by some command (`Built …`, `Fetching … from …`), and none can be
/// written meaningfully with one. Other string values (a `description`)
/// may hold a newline or a tab. Every other such character is refused.
fn refuse_control_text(path: &Path, content: &str, table: &toml::de::DeTable<'_>, trail: &[&str]) -> Result<(), String> {
    let bad = |s: &str, strict: bool| {
        s.chars().any(|c| almide_base::err_text::almide_rt_errtext_is_escaped(c) && (strict || !matches!(c, '\n' | '\t' | '\r')))
    };
    for (key, value) in table {
        let k: &str = key.get_ref().as_ref();
        let refuse = |at: usize, what: &str| {
            Err(located(
                path,
                content,
                at,
                &format!("{what} `{}` holds a control or bidi character\n  hint: delete it; almide.toml prints these strings", shown(k)),
            ))
        };
        if bad(k, true) {
            return refuse(key.span().start, "key");
        }
        let mut here: Vec<&str> = trail.to_vec();
        here.push(k);
        let strict = here.first() == Some(&"dependencies")
            || (here.first() == Some(&"package") && matches!(k, "name" | "version" | "almide"));
        match value.get_ref() {
            toml::de::DeValue::String(v) if bad(v, strict) => return refuse(value.span().start, "the value of"),
            toml::de::DeValue::Table(t) => refuse_control_text(path, content, t, &here)?,
            toml::de::DeValue::Array(items) => {
                for item in items {
                    match item.get_ref() {
                        toml::de::DeValue::String(v) if bad(v, strict) => return refuse(item.span().start, "an entry of"),
                        toml::de::DeValue::Table(t) => refuse_control_text(path, content, t, &here)?,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// `path:line: message`, the line found from a byte offset.
fn located(path: &Path, content: &str, offset: usize, message: &str) -> String {
    format!("{}:{}: {message}", path.display(), line_of(content, offset))
}

/// Parse `content` as the manifest, or say where it is not TOML.
fn read_manifest<'i>(path: &Path, content: &'i str) -> Result<Manifest<'i>, String> {
    let not_toml = |e: toml::de::Error| {
        let message = format!(
            "{}\n  hint: almide.toml is read as TOML — fix this line; every command reads the manifest",
            shown(e.message().trim())
        );
        match e.span() {
            Some(s) => located(path, content, s.start, &message),
            None => format!("{}: {message}", path.display()),
        }
    };
    let values: toml::Table = toml::from_str(content).map_err(not_toml)?;
    let spans = toml::de::DeTable::parse(content).map_err(not_toml)?.into_inner();
    refuse_control_text(path, content, &spans, &[])?;
    Ok(Manifest { values, spans })
}

/// The spanned value under `key` in a spanned table.
fn spanned_entry<'a, 'i>(table: &'a toml::de::DeTable<'i>, key: &str) -> Option<&'a SpannedValue<'i>> {
    table.iter().find(|(k, _)| k.get_ref().as_ref() == key).map(|(_, v)| v)
}

/// A string value as written; any other value as its TOML text (an inline
/// table stays a table, so a `[native-deps]` spec reaches Cargo.toml intact).
fn value_text(v: &toml::Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

impl Manifest<'_> {
    /// `[table]`'s entries in the order the file writes them.
    fn entries_in_file_order(&self, table: &str) -> Vec<(String, toml::Value)> {
        debug_assert!(TOP_LEVEL_KEYS.contains(&table), "[{table}] is read but not in TOP_LEVEL_KEYS");
        let Some(values) = self.values.get(table).and_then(toml::Value::as_table) else { return Vec::new() };
        let mut keys: Vec<(usize, String)> = spanned_entry(&self.spans, table)
            .and_then(|t| t.get_ref().as_table())
            .map(|t| t.iter().map(|(k, _)| (k.span().start, k.get_ref().to_string())).collect())
            .unwrap_or_default();
        keys.sort();
        keys.into_iter().filter_map(|(_, k)| values.get(&k).map(|v| (k, v.clone()))).collect()
    }

    /// Every `[target.<key>.native-deps]` entry (#3350), tables in file order
    /// and entries in file order within each. A `<key>` Cargo would refuse,
    /// a `[target.<key>]` table holding anything but `native-deps`, or a
    /// `native-deps` that is not a table is refused on the line that writes it.
    fn target_native_deps(&self, path: &Path, content: &str) -> Result<Vec<NativeDep>, String> {
        let Some(target) = spanned_entry(&self.spans, "target") else { return Ok(Vec::new()) };
        let Some(platforms) = target.get_ref().as_table() else {
            return Err(located(path, content, target.span().start, "[target] must be a table of `[target.'cfg(...)'.native-deps]` tables"));
        };
        let mut keyed: Vec<_> = platforms.iter().collect();
        keyed.sort_by_key(|(k, _)| k.span().start);
        let mut out = Vec::new();
        for (key, platform) in keyed {
            let key_text = key.get_ref().to_string();
            let at = key.span().start;
            crate::cargo_cfg::validate_target_key(&key_text).map_err(|e| {
                located(path, content, at, &format!(
                    "invalid platform `{key_text}` in [target.'{key_text}'.native-deps]: {e}\n  \
                     hint: write `cfg(...)` as Cargo does, e.g. [target.'cfg(target_os = \"android\")'.native-deps], or a target triple"
                ))
            })?;
            let Some(tables) = platform.get_ref().as_table() else {
                return Err(located(path, content, at, &format!("[target.'{key_text}'] must be a table holding `native-deps`")));
            };
            if let Some((sub, _)) = tables.iter().find(|(k, _)| !TARGET_PLATFORM_KEYS.contains(&k.get_ref().as_ref())) {
                return Err(located(path, content, sub.span().start, &format!(
                    "unknown table `{}` in [target.'{key_text}'] — only `native-deps` can be target-specific\n  \
                     hint: write [target.'{key_text}'.native-deps]",
                    sub.get_ref()
                )));
            }
            let Some(deps) = spanned_entry(tables, "native-deps") else { continue };
            let Some(deps) = deps.get_ref().as_table() else {
                return Err(located(path, content, deps.span().start, &format!("[target.'{key_text}'.native-deps] must be a table")));
            };
            let values = self.values.get("target").and_then(|t| t.get(&key_text)).and_then(|t| t.get("native-deps"));
            let mut entries: Vec<_> = deps.iter().map(|(k, _)| (k.span().start, k.get_ref().to_string())).collect();
            entries.sort();
            out.extend(entries.into_iter().filter_map(|(_, name)| {
                let spec = values.and_then(|v| v.get(&name)).map(value_text)?;
                Some(NativeDep { name, spec, target: Some(key_text.clone()) })
            }));
        }
        Ok(out)
    }

    /// `[dependencies]` in file order, each validated (a `subdir` is refused
    /// on its line — #3381).
    fn dependencies(&self, path: &Path, content: &str) -> Result<Vec<Dependency>, String> {
        let spans = spanned_entry(&self.spans, "dependencies").and_then(|t| t.get_ref().as_table());
        // One index and one line table for the whole section: a lookup per
        // entry was O(N) each, so N dependencies cost O(N²) (#4194).
        let by_name: std::collections::HashMap<&str, &SpannedValue<'_>> =
            spans.map(|t| t.iter().map(|(k, v)| (k.get_ref().as_ref(), v)).collect()).unwrap_or_default();
        let lines = LineStarts::new(content);
        let mut out = Vec::new();
        for (name, value) in self.entries_in_file_order("dependencies") {
            let entry = by_name.get(name.as_str()).copied();
            if let Some(dep) = dependency_from(name, &value, entry, path, content, &lines)? {
                out.push(dep);
            }
        }
        Ok(out)
    }

    /// `[package].<key>` as text. `key` must be one of [`PACKAGE_KEYS`] — the
    /// list the unknown-key warning judges against (#3382).
    fn package_field(&self, key: &str) -> Option<String> {
        debug_assert!(PACKAGE_KEYS.contains(&key), "[package].{key} is read but not in PACKAGE_KEYS");
        self.values.get("package").and_then(|p| p.get(key)).map(value_text)
    }

    /// `[permissions].<key>` as strings, each with the byte offset it is
    /// written at; `None` when the key is absent. Anything but an array of
    /// strings is refused on its line, never read as an empty list.
    fn permission_list(&self, path: &Path, content: &str, key: &str) -> Result<Option<Vec<(String, usize)>>, String> {
        debug_assert!(PERMISSION_KEYS.contains(&key), "[permissions].{key} is read but not in PERMISSION_KEYS");
        self.string_list(path, content, "permissions", key)
    }

    /// `[trust].owners` (#4093), each entry checked to be `host/owner` on
    /// its line.
    fn trust_owners(&self, path: &Path, content: &str) -> Result<Vec<String>, String> {
        let owners = self.string_list(path, content, "trust", "owners")?.unwrap_or_default();
        owners
            .into_iter()
            .map(|(o, at)| crate::trust::validate_owner_entry(&o).map(|()| o).map_err(|e| located(path, content, at, &e)))
            .collect()
    }

    /// `[trust].media` (ADR-0032 D7): a table from a package source to the
    /// media types it is granted. Anything else is refused on its line.
    fn media_grants(&self, path: &Path, content: &str) -> Result<Vec<MediaGrant>, String> {
        let Some(trust) = spanned_entry(&self.spans, "trust") else { return Ok(Vec::new()) };
        let Some(trust) = trust.get_ref().as_table() else { return Ok(Vec::new()) };
        let Some(media) = spanned_entry(trust, "media") else { return Ok(Vec::new()) };
        let shape = "[trust].media must be a table from a package source to its media types, like `media = { \"github.com/almide/svg\" = [\"image/svg+xml\"] }`";
        let table = media.get_ref().as_table().ok_or_else(|| located(path, content, media.span().start, shape))?;
        table
            .iter()
            .map(|(k, v)| {
                let at = v.span().start;
                let items = v.get_ref().as_array().ok_or_else(|| located(path, content, at, shape))?;
                let media = items
                    .iter()
                    .map(|i| i.get_ref().as_str().map(str::to_ascii_lowercase).ok_or_else(|| located(path, content, i.span().start, shape)))
                    .collect::<Result<Vec<_>, _>>()?;
                let key = crate::media_grant::manifest_grant_key(k.get_ref().as_ref());
                crate::media_grant::check_grant_key(&key).map_err(|e| located(path, content, k.span().start, &e))?;
                Ok(MediaGrant { key, media, line: line_of(content, at) })
            })
            .collect()
    }

    /// `[build].allocator` (#5130). Any value but the one allocator there is
    /// to name is refused on its line, with what leaving the key out does.
    fn allocator(&self, path: &Path, content: &str) -> Result<Option<Allocator>, String> {
        let Some(build) = spanned_entry(&self.spans, "build") else { return Ok(None) };
        let Some(table) = build.get_ref().as_table() else {
            return Err(located(path, content, build.span().start, "[build] must be a table"));
        };
        let Some(value) = spanned_entry(table, "allocator") else { return Ok(None) };
        if value.get_ref().as_str() == Some("mimalloc") {
            return Ok(Some(Allocator::Mimalloc));
        }
        let written = self.values.get("build").and_then(|b| b.get("allocator")).map(value_text).unwrap_or_default();
        Err(located(path, content, value.span().start, &format!(
            "[build].allocator cannot be `{}` — the allocator it can name is \"mimalloc\"\n  \
             hint: write `allocator = \"mimalloc\"`, or delete the key to keep the target's own allocator",
            shown(&written)
        )))
    }

    /// `[<table>].<key>` as an array of strings, as in [`Self::permission_list`].
    fn string_list(&self, path: &Path, content: &str, table_name: &str, key: &str) -> Result<Option<Vec<(String, usize)>>, String> {
        let Some(perm) = spanned_entry(&self.spans, table_name) else { return Ok(None) };
        let Some(table) = perm.get_ref().as_table() else {
            return Err(located(path, content, perm.span().start, &format!("[{table_name}] must be a table")));
        };
        let Some(list) = spanned_entry(table, key) else { return Ok(None) };
        let not_a_list = || {
            located(path, content, list.span().start, &format!("[{table_name}].{key} must be an array of strings, like `{key} = [\"…\"]`"))
        };
        let items = list.get_ref().as_array().ok_or_else(not_a_list)?;
        items
            .into_iter()
            .map(|v| v.get_ref().as_str().map(|s| (s.to_string(), v.span().start)).ok_or_else(not_a_list))
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }
}

/// One `[dependencies]` entry: a table naming `git` or `path`. Any other
/// shape is not a dependency this reader knows, as before. `entry` is the
/// entry's spanned value, for the line of a `subdir` that is refused.
fn dependency_from(
    name: String,
    value: &toml::Value,
    entry: Option<&SpannedValue<'_>>,
    path: &Path,
    content: &str,
    lines: &LineStarts,
) -> Result<Option<Dependency>, String> {
    let Some(table) = value.as_table() else { return Ok(None) };
    let field = |k: &str| {
        debug_assert!(DEPENDENCY_KEYS.contains(&k), "dependency key `{k}` is read but not in DEPENDENCY_KEYS");
        table.get(k).map(value_text)
    };
    let git_text = field("git").unwrap_or_default();
    let dep_path = field("path");
    if git_text.is_empty() && dep_path.is_none() {
        return Ok(None);
    }
    // The byte offset of `key` in this entry (its value), else of the entry.
    let offset_of = |key: &str| -> usize {
        let Some(entry) = entry else { return 0 };
        entry
            .get_ref()
            .as_table()
            .and_then(|t| spanned_entry(t, key))
            .map_or(entry.span().start, |v| v.span().start)
    };
    let declared_at = Some(format!("{}:{}", path.display(), lines.line(offset_of("git"))));
    // ADR-0035 D1: the source is read here, once; everything after uses the
    // typed value. A refused form is an error on its manifest line.
    let git = match git_text.is_empty() {
        true => None,
        false => Some(crate::git_source::GitSource::parse(&git_text).map_err(|e| {
            located(path, content, offset_of("git"), &format!("dependency `{name}`: {e}"))
        })?),
    };
    let subdir = match table.get("subdir") {
        None => None,
        Some(raw) => {
            let refuse = |msg: String| located(path, content, offset_of("subdir"), &msg);
            let Some(raw) = raw.as_str() else {
                return Err(refuse(format!(
                    "`subdir` of dependency `{name}` must be a string, like `subdir = \"{name}\"`"
                )));
            };
            if let Some(p) = &dep_path {
                return Err(refuse(format!(
                    "`subdir` applies to git dependencies only — dependency `{name}` is a `path` \
                     dependency, and `path` already names the package directory\n  \
                     hint: write `path = \"{}/{}\"` and delete `subdir`",
                    p.trim_end_matches('/'),
                    raw.trim_matches('/'),
                )));
            }
            Some(normalize_subdir(raw).map_err(|why| {
                refuse(format!("invalid `subdir = \"{raw}\"` in dependency `{name}`: {why}"))
            })?)
        }
    };
    // #4838: a `tag` / `branch` is a ref name, refused on its own line
    // otherwise (an absolute or `..` value was joined into the cache path).
    let git_ref = |key: &str| -> Result<Option<crate::git_source::GitRef>, String> {
        match field(key) {
            None => Ok(None),
            Some(text) => crate::git_source::GitRef::parse(&text).map(Some).map_err(|why| {
                located(
                    path,
                    content,
                    offset_of(key),
                    &format!("dependency `{name}`: `{key} = \"{}\"` is not a ref name: {why}\n  hint: a {key} is a name like `v1.2.0` or `feat/x`", text.escape_debug()),
                )
            }),
        }
    };
    let (tag, branch) = (git_ref("tag")?, git_ref("branch")?);
    Ok(Some(Dependency {
        name,
        git,
        tag,
        branch,
        version: field("version"),
        path: dep_path,
        subdir,
        declared_at,
    }))
}

/// A `subdir` as written → its normalized spelling, or why it cannot name a
/// directory inside the repository (#3381). The rule is lexical, so it is
/// decided before anything is fetched: a relative path of `/`-separated
/// names. `.` components and repeated or trailing `/` are dropped; `..` is
/// refused outright (even `a/../b`, which stays inside — one spelling per
/// directory keeps the lock and the cache key canonical), as are an absolute
/// path, a `\` separator and a path that names the root itself. The fetch
/// additionally refuses a subdir that resolves outside the clone through a
/// symlink.
pub fn normalize_subdir(raw: &str) -> Result<String, String> {
    let hint_rel = "  hint: write the package directory relative to the repository root, like `subdir = \"pkgs/ceangal\"`";
    if raw.trim().is_empty() {
        return Err("it is empty\n  hint: name the package directory, or delete `subdir` when the repository root is the package".to_string());
    }
    if raw.contains('\\') {
        return Err(format!("`\\` is not a separator here — `subdir` uses `/` on every platform\n  hint: write `{}`", raw.replace('\\', "/")));
    }
    let has_drive = raw.len() >= 2 && raw.as_bytes()[1] == b':' && raw.as_bytes()[0].is_ascii_alphabetic();
    if raw.starts_with('/') || has_drive {
        return Err(format!("it is an absolute path; `subdir` is relative to the repository root\n{hint_rel}"));
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Err(format!("`..` is not allowed — `subdir` names a directory inside the repository\n{hint_rel}"));
            }
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err("it names the repository root\n  hint: delete `subdir` — a dependency without one uses the repository root".to_string());
    }
    Ok(parts.join("/"))
}

/// Validate that a package name is a valid Almide identifier (no hyphens).
/// Like Go, the package name IS the import name — no implicit conversion.
/// Extracted verbatim.
/// A plain name: ASCII letters, digits and `_`, not starting with a digit.
/// A package name is an import name, and `build`, `compile` and `install`
/// also use it as a FILE name — so a name with a separator, `..`, a leading
/// `.` or an absolute path would write outside the project (#4183, #4193).
pub fn check_plain_name(name: &str) -> Result<(), String> {
    let first_ok = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if first_ok && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Ok(())
    } else {
        Err(format!("`{}` is not a plain name (letters, digits and `_`, not starting with a digit)", name.escape_debug()))
    }
}

fn validate_package_name(name: &str) -> Result<(), String> {
    if name.contains('-') {
        return Err(format!(
            "package name '{}' contains hyphens — use underscores instead\n  \
             hint: rename to '{}' in [package] name. The package name is the import name.",
            name,
            name.replace('-', "_"),
        ));
    }
    // The name is an import name and, for build / compile / install, a file
    // name: one grammar for every route that reads the manifest, so a name
    // `check` accepts is a name `build` accepts. A manifest without a name
    // declares none.
    if name.is_empty() {
        return Ok(());
    }
    check_plain_name(name).map_err(|e| {
        format!("package name {e}\n  hint: the package name is the import name; rename it in [package] name")
    })
}

/// The project root is the directory containing `almide.toml` — `.` when
/// that directory is empty (a bare relative filename). Extracted verbatim.
fn project_root_from_toml_path(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// A `[permissions] fs` root as an absolute path (#4022): a relative one is
/// the project's own directory, anchored to the manifest like a relative
/// dependency path, so the scope does not move with the working directory
/// the program is started from. Canonical when it exists.
fn anchor_fs_root(root: &Path, dir: &str) -> String {
    let joined = if Path::new(dir).is_absolute() { PathBuf::from(dir) } else { root.join(dir) };
    let abs = if joined.is_absolute() {
        joined
    } else {
        std::env::current_dir().map(|c| c.join(&joined)).unwrap_or(joined)
    };
    std::fs::canonicalize(&abs).unwrap_or(abs).to_string_lossy().into_owned()
}

/// A relative `path` dependency is relative to the directory of the
/// `almide.toml` that declares it (the Cargo rule), never to the process
/// working directory. Anchoring it here, where the manifest's own directory is
/// in hand, means every consumer of `Dependency::path` (the fetch walk, native
/// dep injection, `dep-path`) sees one resolved spelling. A dependency's own
/// relative path dependency used to be looked up from wherever `almide` was
/// started, so `b = { path = "../deps/b" }` whose manifest said
/// `d = { path = "../d" }` looked for `d` beside the app (#2844). A manifest
/// in the working directory (root `.`) keeps its paths as written.
fn anchor_relative_dep_paths(deps: Vec<Dependency>, root: &Path) -> Vec<Dependency> {
    if root == Path::new(".") {
        return deps;
    }
    deps.into_iter()
        .map(|mut dep| {
            if let Some(p) = dep.path.as_deref()
                && Path::new(p).is_relative()
            {
                // Canonical when it exists, so two dependencies naming the
                // same directory by different relative spellings (a diamond:
                // `deps/b/../d`, `deps/c/../d`) visit it once.
                let joined = root.join(p);
                let anchored = std::fs::canonicalize(&joined).unwrap_or(joined);
                dep.path = Some(anchored.to_string_lossy().into_owned());
            }
            dep
        })
        .collect()
}

/// The bare or quoted key a `key = value` line assigns, or `None` for any
/// other line (blank, comment, header, or the continuation of a multi-line
/// value). Only keys spelled the way TOML spells a key are answered, so a
/// continuation line like `"a=b",` inside a multi-line array is not mistaken
/// for an assignment.
fn assigned_key(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
        return None;
    }
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    let bare = |k: &str| {
        !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    if bare(key) {
        return Some(key);
    }
    let quoted = key
        .strip_prefix('"')
        .and_then(|k| k.strip_suffix('"'))
        .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))?;
    (!quoted.contains(['"', '\''])).then_some(quoted)
}

/// A key (or a table header) written twice where TOML allows it once.
struct DuplicateKey {
    /// The table the key is in: `dependencies`, `package`, … or `""` for the
    /// top level (the lock file's shape). For a repeated header, the table
    /// itself.
    table: String,
    /// The key, or `None` when the table header itself is repeated.
    key: Option<String>,
    first_line: usize,
    second_line: usize,
}

/// The first key assigned twice in one table of `content`, or the first
/// table header written twice (#2583). TOML forbids both, and the `toml`
/// crate refuses them too (the manifest reader is that crate since #3253),
/// but only as a bare "duplicate key"; this names both lines and the fix.
/// The line-based reader before it accepted the second line and kept BOTH
/// dependencies, which the lock writer then recorded twice. `tables` limits
/// the scan to the tables a reader actually reads (`None` = every table).
fn find_duplicate_key(content: &str, tables: Option<&[&str]>) -> Option<DuplicateKey> {
    use std::collections::HashMap;
    let mut section = String::new();
    let mut headers: HashMap<String, usize> = HashMap::new();
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    for (idx, raw) in content.lines().enumerate() {
        let lineno = idx + 1;
        let line = raw.trim();
        if line.starts_with('[') && !line.starts_with("[[") && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            let read = tables.is_none_or(|t| t.contains(&section.as_str()));
            if read {
                if let Some(&first_line) = headers.get(&section) {
                    return Some(DuplicateKey {
                        table: section,
                        key: None,
                        first_line,
                        second_line: lineno,
                    });
                }
                headers.insert(section.clone(), lineno);
            }
            continue;
        }
        if tables.is_some_and(|t| !t.contains(&section.as_str())) {
            continue;
        }
        let Some(key) = assigned_key(line) else { continue };
        let slot = (section.clone(), key.to_string());
        if let Some(&first_line) = seen.get(&slot) {
            return Some(DuplicateKey {
                table: section,
                key: Some(key.to_string()),
                first_line,
                second_line: lineno,
            });
        }
        seen.insert(slot, lineno);
    }
    None
}

/// The tables `parse_toml` reads — a duplicate in any of them is refused.
const MANIFEST_TABLES: &[&str] = &["package", "dependencies", "permissions", "native-deps", "trust", "build"];

/// Refuse an `almide.toml` that writes a key twice in a table the manifest
/// reader reads, naming both lines and the fix (#2583).
pub fn check_manifest_duplicates(path: &Path, content: &str) -> Result<(), String> {
    let Some(dup) = find_duplicate_key(content, Some(MANIFEST_TABLES)) else {
        return Ok(());
    };
    let at = format!("{}:{}", path.display(), dup.second_line);
    Err(match dup.key {
        Some(key) => {
            let what = if dup.table == "dependencies" {
                format!("dependency `{}` is declared twice in [dependencies]", shown(&key))
            } else {
                format!("key `{}` is declared twice in [{}]", shown(&key), shown(&dup.table))
            };
            format!(
                "{at}: {what} (first at line {first})\n  \
                 hint: keep one of lines {first} and {second} and delete the other — \
                 TOML allows a key only once per table",
                first = dup.first_line,
                second = dup.second_line,
            )
        }
        None => format!(
            "{at}: table [{table}] is declared twice (first at line {first})\n  \
             hint: move the entries under line {second} into the [{table}] table at line {first} \
             and delete the second header — TOML allows a table only once",
            table = dup.table,
            first = dup.first_line,
            second = dup.second_line,
        ),
    })
}

/// The refusal for a capability name the vocabulary does not have, shared by
/// `[permissions].allow` and `--profile critical --allow` so the two read
/// alike (#3247). `site` names where it was written; `grantable` is that
/// site's vocabulary. A case-only miss (`io`) is suggested before an edit-
/// distance one, since the distance is case-blind and scores it 0.
pub fn unknown_capability_message(name: &str, site: &str, grantable: &[&str]) -> String {
    let near = grantable
        .iter()
        .find(|g| g.eq_ignore_ascii_case(name))
        .map(|g| g.to_string())
        .or_else(|| almide_base::diagnostic::suggest(name, grantable.iter().copied()));
    let hint = match near {
        Some(n) => format!("did you mean `{n}`?"),
        None => "write one of the capabilities above, or delete this name".to_string(),
    };
    format!(
        "unknown capability `{}` in {site} — grantable capabilities are {}\n  hint: {hint}",
        shown(name),
        grantable.join(", ")
    )
}

/// `[permissions].allow` names → the effect categories they grant. The ONE
/// matcher every enforcement path uses (`almide check`, `check --effects`,
/// `build` / `run`), so the vocabulary is `Effect::ALL` and cannot drift
/// between copies again. An unknown name is an error, never dropped (#3247).
///
/// A name is an ADR-0026 D2 leaf (`FS.read`, `Proc`) or one of the four
/// parents (`FS`, `Net`, `IO`, `Env`), which grants its leaves (#4155).
pub fn allowed_effects(allow: &[String]) -> Result<std::collections::HashSet<almide_ir::effect::Effect>, String> {
    use almide_ir::effect::Effect;
    let mut out = std::collections::HashSet::new();
    for name in allow {
        let leaves = Effect::granted_by(name).ok_or_else(|| {
            unknown_capability_message(name, "[permissions].allow", &Effect::grantable_names())
        })?;
        out.extend(leaves);
    }
    Ok(out)
}

/// The ONE manifest lookup (#4829, #4830, #4835, #4846): the `almide.toml`
/// that governs `entry`, a source file or a directory of them. It is the
/// nearest one in the entry's own directory (the directory itself for a
/// directory) or above it, and nothing else: never the working directory and
/// never a temp directory's parents. Every route reads its project here: the
/// up-front manifest gate and version pin, the dependency and grant gates,
/// the compile driver, the native build's `CrateInputs` backstop, `verify`,
/// both test lanes and the editor server. A file the compiler writes itself
/// is looked up in [`register_generated_entry`]'s table instead, never by its
/// location.
pub fn manifest_for_entry(entry: &str) -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(entry);
    let canon = path.canonicalize().ok();
    if let Some(c) = &canon {
        if let Some(gov) = generated_entries().lock().unwrap_or_else(|p| p.into_inner()).get(c) {
            return gov.clone();
        }
    }
    let start = match &canon {
        Some(c) if c.is_dir() => Some(c.clone()),
        Some(c) => c.parent().map(std::path::Path::to_path_buf),
        // An entry that does not exist yet: its directory decides.
        None => path
            .parent()
            .map(|p| if p.as_os_str().is_empty() { std::path::Path::new(".") } else { p })
            .and_then(|d| d.canonicalize().ok()),
    };
    let mut dir = start;
    while let Some(d) = dir {
        let candidate = d.join("almide.toml");
        // Whatever stands there governs — a link to a device, a dangling
        // link, a directory — and the reader refuses what is not a regular
        // file; skipping it would build under the manifest above, or none.
        if std::fs::symlink_metadata(&candidate).is_ok() {
            return Some(candidate);
        }
        dir = d.parent().map(std::path::Path::to_path_buf);
    }
    None
}

/// `files` split by the manifest that governs each ([`manifest_for_entry`]),
/// in first-seen order: a run that compiles several files as one program
/// takes one project, so files of different projects are different runs.
pub fn group_by_manifest(files: &[String]) -> Vec<(Option<PathBuf>, Vec<String>)> {
    let mut groups: Vec<(Option<PathBuf>, Vec<String>)> = Vec::new();
    for f in files {
        let m = manifest_for_entry(f);
        match groups.iter_mut().find(|(k, _)| *k == m) {
            Some((_, members)) => members.push(f.clone()),
            None => groups.push((m, vec![f.clone()])),
        }
    }
    groups
}

fn generated_entries() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, Option<PathBuf>>> {
    static TABLE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Option<PathBuf>>>> =
        std::sync::OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// Declare `entry`, a file the compiler wrote itself (`almide deps`'s import
/// list, `almide compile <stdlib module>`'s staged source), as governed by
/// `manifest` — the project the command is about, or `None` for no project.
/// Its location (a temp directory, whose parents anyone may write to) then
/// decides nothing (#4835).
pub fn register_generated_entry(entry: &Path, manifest: Option<PathBuf>) -> Result<(), String> {
    let canon = entry.canonicalize().map_err(|e| format!("cannot resolve {}: {e}", entry.display()))?;
    generated_entries().lock().unwrap_or_else(|p| p.into_inner()).insert(canon, manifest);
    Ok(())
}

/// The project [`manifest_for_entry`] names, parsed; `None` only when there
/// is no manifest. A manifest that exists but does not parse governs the
/// command all the same (#4829: read as "no manifest", its `[permissions]`
/// were dropped), so the command is refused with its error.
pub fn permissions_project_for(entry: &str) -> Option<Project> {
    manifest_for_entry(entry).map(|p| governing_manifest(&p))
}

/// `path`, an `almide.toml` that exists and governs the command, read by the
/// one reader every route uses: the gate's checks (`check_manifest`) and
/// `parse_toml`; any error ends the command (#4829).
///
/// Every caller compiles or checks under the project, so its `almide =
/// "X.Y.Z"` minimum holds here too (#4846): the pin is read off the same
/// manifest on every route, not off `./almide.toml` alone.
pub fn governing_manifest(path: &Path) -> Project {
    let proj = read_governing_manifest(path).unwrap_or_else(|e| {
        crate::err(&format!("error: {}", naming(path, e)));
        std::process::exit(1)
    });
    if let Err(e) = check_compiler_version(&proj) {
        crate::err(&format!("error: {e}"));
        std::process::exit(1)
    }
    proj
}

/// [`governing_manifest`]'s reader, for a caller that must not exit (the
/// editor server reports the error as a diagnostic instead).
pub fn read_governing_manifest(path: &Path) -> Result<Project, String> {
    read_project_file(path).and_then(|content| check_manifest(path, &content)).and_then(|()| parse_toml(path))
}

/// Refuse an `almide.toml` before any command runs (#2583, #3247, #3253): a
/// key written twice, text that is not TOML, or a `[permissions].allow` name
/// that is not an effect category — each on the line that writes it. The
/// names come from the same parse `parse_toml` enforces, so a name on any
/// line of a multi-line array is judged like one on a single line.
pub fn check_manifest(path: &Path, content: &str) -> Result<(), String> {
    check_manifest_duplicates(path, content)?;
    let manifest = read_manifest(path, content)?;
    refuse_unknown_keys(path, content, &manifest)?;
    manifest.permission_list(path, content, "proc")?;
    manifest.trust_owners(path, content)?;
    manifest.target_native_deps(path, content)?;
    manifest.dependencies(path, content)?;
    for (name, at) in manifest.permission_list(path, content, "allow")?.unwrap_or_default() {
        allowed_effects(std::slice::from_ref(&name)).map_err(|e| located(path, content, at, &e))?;
    }
    // #4829: everything `parse_toml` refuses is refused here too, so the gate
    // and the readers cannot accept different manifests. The error names the
    // manifest, which the command may not have read from the cwd.
    parse_toml(path).map(|_| ()).map_err(|e| naming(path, e))
}

/// `e`, prefixed with `path` unless it already names it.
fn naming(path: &Path, e: String) -> String {
    let shown = path.display().to_string();
    if e.contains(&shown) { e } else { format!("{shown}: {e}") }
}

// ── Unknown keys (#3382, refused since dialect epoch 17) ──────────────
//
// Each list below is the set of keys its table's reader reads, and
// [`MANIFEST_SCHEMA`] binds each list to its section: the one place the
// unknown-key refusal takes its vocabulary from. The readers `debug_assert!`
// that every key they read is listed, and `tests/manifest_unknown_key_test.rs`
// asserts the other direction: each listed key changes what `parse_toml`
// returns, so a listed key the reader stopped reading (or a new reader key
// nobody listed) fails a test instead of drifting.

/// The top-level tables `parse_toml` reads.
pub const TOP_LEVEL_KEYS: &[&str] = &["package", "dependencies", "native-deps", "permissions", "target", "trust", "build"];
/// The keys `[package]` has.
pub const PACKAGE_KEYS: &[&str] = &["name", "version", "almide", "repository"];
/// `[package]` keys that describe the package and that no reader reads, so
/// they are accepted and change nothing: `edition` is what `almide init` writes, and the
/// others are the metadata manifests in use already carry (`description` is
/// in most of them). A key here must change nothing — the test asserts it —
/// so a reader that starts reading one moves it to [`PACKAGE_KEYS`].
pub const PACKAGE_METADATA_KEYS: &[&str] = &["description", "edition", "license"];
/// The keys one `[dependencies]` entry has.
pub const DEPENDENCY_KEYS: &[&str] = &["git", "tag", "branch", "version", "path", "subdir"];
/// The keys `[permissions]` has.
pub const PERMISSION_KEYS: &[&str] = &["allow", "proc", "fs", "native", "of", "test", "net", "env", "kv", "except"];
pub const PACKAGE_GRANT_KEYS: &[&str] = &["allow", "native", "fs", "net", "env", "kv", "proc"];
pub const TEST_GRANT_KEYS: &[&str] = &["allow", "fs", "net", "env", "kv", "proc"];
pub const FS_PLACE_KEYS: &[&str] = &["read", "write"];
pub const EXCEPT_KEYS: &[&str] = &["fs", "net", "env"];
/// The keys `[trust]` has (#4093).
pub const TRUST_KEYS: &[&str] = &["owners", "media"];
/// The keys `[build]` has (#5130).
pub const BUILD_KEYS: &[&str] = &["allocator"];
/// The tables a `[target.<platform>]` table may hold.
pub const TARGET_PLATFORM_KEYS: &[&str] = &["native-deps"];

/// Where a section of `almide.toml` sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionAt {
    /// The file's top level, whose keys are its tables.
    Root,
    /// A top-level table, `[name]`.
    Table(&'static str),
    /// Each `[dependencies]` entry written as a table (inline, dotted keys or
    /// `[dependencies.<name>]`).
    DependencyEntry,
    /// Each `[target.<platform>]` table.
    TargetPlatform,
    PackageGrant,
    TestGrant,
    FsPlaces,
    Except,
}

/// One section of the manifest and the keys it declares.
#[derive(Debug)]
pub struct Section {
    pub at: SectionAt,
    /// The keys a reader reads.
    pub keys: &'static [&'static str],
    /// Keys the section declares that no reader reads (they change nothing).
    pub inert: &'static [&'static str],
}

/// The manifest schema: every section `almide.toml` may write and the keys it
/// declares. A key outside its section's declaration is refused on every
/// command that reads the manifest (#3382 made it a warning; dialect epoch 17
/// makes it an error), with the declared keys and the one a single edit away.
/// `[native-deps]` (keys are crate names) and `[trust].media` (keys are
/// package sources) are maps, so they declare no key list and are not here.
pub const MANIFEST_SCHEMA: &[Section] = &[
    Section { at: SectionAt::Root, keys: TOP_LEVEL_KEYS, inert: &[] },
    Section { at: SectionAt::Table("package"), keys: PACKAGE_KEYS, inert: PACKAGE_METADATA_KEYS },
    Section { at: SectionAt::Table("permissions"), keys: PERMISSION_KEYS, inert: &[] },
    Section { at: SectionAt::Table("trust"), keys: TRUST_KEYS, inert: &[] },
    Section { at: SectionAt::Table("build"), keys: BUILD_KEYS, inert: &[] },
    Section { at: SectionAt::DependencyEntry, keys: DEPENDENCY_KEYS, inert: &[] },
    Section { at: SectionAt::TargetPlatform, keys: TARGET_PLATFORM_KEYS, inert: &[] },
    Section { at: SectionAt::PackageGrant, keys: PACKAGE_GRANT_KEYS, inert: &[] },
    Section { at: SectionAt::TestGrant, keys: TEST_GRANT_KEYS, inert: &[] },
    Section { at: SectionAt::FsPlaces, keys: FS_PLACE_KEYS, inert: &[] },
    Section { at: SectionAt::Except, keys: EXCEPT_KEYS, inert: &[] },
];

/// `a` and `b` differ by at most one insertion, deletion, substitution or
/// swap of two adjacent characters (Damerau-Levenshtein ≤ 1) — `brnach` is
/// one swap from `branch`, which plain Levenshtein counts as two.
fn within_one_edit(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a == b {
        return true;
    }
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[prefix..], &b[prefix..]);
    match (ra.len(), rb.len()) {
        (n, m) if n == m => ra[1..] == rb[1..] || (n >= 2 && ra[0] == rb[1] && ra[1] == rb[0] && ra[2..] == rb[2..]),
        (n, m) if n == m + 1 => ra[1..] == *rb,
        (n, m) if n + 1 == m => *ra == rb[1..],
        _ => false,
    }
}

/// A warning located at byte `offset` of the manifest.
fn manifest_warning(path: &Path, lines: &LineStarts, offset: usize, message: String, hint: String) -> Diagnostic {
    let mut d = Diagnostic::warning(message, hint, String::new());
    d.file = Some(path.display().to_string());
    d.line = Some(lines.line(offset));
    d
}

/// The tables under the top-level table `name` of `spans`, each with the name
/// `site` gives it, in file order; entries that are not tables are skipped.
fn entry_tables<'a, 'i>(spans: &'a toml::de::DeTable<'i>, name: &str, site: fn(&str) -> String) -> Vec<(String, &'a toml::de::DeTable<'i>)> {
    let Some(t) = spanned_entry(spans, name).and_then(|t| t.get_ref().as_table()) else { return Vec::new() };
    let mut keyed: Vec<_> = t.iter().filter_map(|(k, v)| v.get_ref().as_table().map(|v| (k, v))).collect();
    keyed.sort_by_key(|(k, _)| k.span().start);
    keyed.into_iter().map(|(k, v)| (site(&shown(k.get_ref().as_ref())), v)).collect()
}

/// Each table of `spans` that `at` names, with the name a reader calls it by,
/// in file order.
fn section_tables<'a, 'i>(spans: &'a toml::de::DeTable<'i>, at: SectionAt) -> Vec<(String, &'a toml::de::DeTable<'i>)> {
    match at {
        SectionAt::Root => vec![("almide.toml".to_string(), spans)],
        SectionAt::Table(name) => spanned_entry(spans, name)
            .and_then(|t| t.get_ref().as_table())
            .map(|t| vec![(format!("[{name}]"), t)])
            .unwrap_or_default(),
        SectionAt::DependencyEntry => entry_tables(spans, "dependencies", |n| format!("dependency `{n}`")),
        SectionAt::TargetPlatform => entry_tables(spans, "target", |n| format!("[target.'{n}']")),
        SectionAt::PackageGrant => permissions_table(spans)
            .map(|p| entry_tables(p, "of", |n| format!("[permissions.of.{n}]")))
            .unwrap_or_default(),
        SectionAt::TestGrant => permissions_table(spans)
            .and_then(|p| spanned_entry(p, "test"))
            .and_then(|t| t.get_ref().as_table())
            .map(|t| vec![("[permissions.test]".to_string(), t)])
            .unwrap_or_default(),
        SectionAt::FsPlaces => {
            let Some(perm) = permissions_table(spans) else { return Vec::new() };
            let fs_of = |site: String, table: &'a toml::de::DeTable<'i>| {
                spanned_entry(table, "fs").and_then(|v| v.get_ref().as_table()).map(|t| (format!("{site}.fs"), t))
            };
            let mut out: Vec<_> = fs_of("[permissions]".to_string(), perm).into_iter().collect();
            if let Some(test) = spanned_entry(perm, "test").and_then(|t| t.get_ref().as_table()) {
                out.extend(fs_of("[permissions.test]".to_string(), test));
            }
            out.extend(entry_tables(perm, "of", |n| format!("[permissions.of.{n}]")).into_iter().filter_map(|(site, t)| fs_of(site, t)));
            out
        }
        SectionAt::Except => permissions_table(spans)
            .and_then(|p| spanned_entry(p, "except"))
            .and_then(|t| t.get_ref().as_table())
            .map(|t| vec![("[permissions.except]".to_string(), t)])
            .unwrap_or_default(),
    }
}

const FS_EVERY_ROOT: &str = "/";

pub const FS_SCOPE_READ: &str = "r\u{1f}";
pub const FS_SCOPE_WRITE: &str = "w\u{1f}";
pub const FS_SCOPE_EXCEPT: &str = "x\u{1f}";

fn fs_scope_entries(root: &Path, places: &Places, except: &[String]) -> Option<Vec<String>> {
    if places.fs_read.is_none() && places.fs_write.is_none() {
        return None;
    }
    let side = |list: &Option<Vec<String>>| -> Vec<String> {
        let list = list.as_deref().unwrap_or_default();
        if list.iter().any(|p| p == EVERY_PLACE) {
            return vec![FS_EVERY_ROOT.to_string()];
        }
        let mut out: Vec<String> = Vec::new();
        for dir in list {
            let at = anchor_fs_root(root, dir);
            if !out.contains(&at) {
                out.push(at);
            }
        }
        out
    };
    let (read, write) = (side(&places.fs_read), side(&places.fs_write));
    let every = |side: &[String]| side.iter().any(|p| p == FS_EVERY_ROOT);
    if every(&read) && every(&write) && except.is_empty() {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for dir in &read {
        out.push(if write.contains(dir) { dir.clone() } else { format!("{FS_SCOPE_READ}{dir}") });
    }
    for dir in write.iter().filter(|dir| !read.contains(dir)) {
        out.push(format!("{FS_SCOPE_WRITE}{dir}"));
    }
    for entry in except {
        out.push(format!("{FS_SCOPE_EXCEPT}{}", anchor_fs_entry(root, entry)));
    }
    Some(out)
}

pub fn fs_written(entry: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for part in entry.split('/') {
        match part {
            "" | "." => {}
            ".." if names.last().is_some_and(|last| *last != "..") => {
                names.pop();
            }
            ".." if entry.starts_with('/') => {}
            other => names.push(other),
        }
    }
    match (entry.starts_with('/'), names.is_empty()) {
        (true, _) => format!("/{}", names.join("/")),
        (false, true) => ".".to_string(),
        (false, false) => names.join("/"),
    }
}

pub fn fs_places(root: &Path, dir: &str) -> Vec<String> {
    let joined = if Path::new(dir).is_absolute() { PathBuf::from(dir) } else { root.join(dir) };
    let written = fs_written(&joined.to_string_lossy());
    let resolved = anchor_fs_root(root, dir);
    if resolved == written { vec![written] } else { vec![written, resolved] }
}

fn anchor_fs_entry(root: &Path, entry: &str) -> String {
    let joined = if Path::new(entry).is_absolute() { PathBuf::from(entry) } else { root.join(entry) };
    let abs = if joined.is_absolute() { joined } else { std::env::current_dir().map(|c| c.join(&joined)).unwrap_or(joined) };
    let mut folded = PathBuf::new();
    for part in abs.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                folded.pop();
            }
            other => folded.push(other.as_os_str()),
        }
    }
    let named = match (folded.parent(), folded.file_name()) {
        (Some(parent), Some(name)) => std::fs::canonicalize(parent).map(|p| p.join(name)).unwrap_or(folded.clone()),
        _ => folded.clone(),
    };
    named.to_string_lossy().into_owned()
}

fn place_list(path: &Path, content: &str, table: &toml::de::DeTable<'_>, site: &str, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(items) = strings_at(path, content, table, site, key)? else { return Ok(None) };
    if items.len() > 1
        && let Some((_, at)) = items.iter().find(|(item, _)| item == EVERY_PLACE)
    {
        return Err(located(path, content, *at, &format!("{site}.{key} lists `\"*\"` beside other places: every place is written as the only entry, `{key} = [\"*\"]`")));
    }
    Ok(Some(items.into_iter().map(|(item, _)| item).collect()))
}

fn places_of(path: &Path, content: &str, table: &toml::de::DeTable<'_>, site: &str) -> Result<Places, String> {
    let list = |key: &str| place_list(path, content, table, site, key);
    let (fs_read, fs_write) = match spanned_entry(table, "fs").and_then(|v| v.get_ref().as_table()) {
        Some(fs) => {
            let fs_site = format!("{site}.fs");
            if let Some((other, _)) = fs.iter().find(|(k, _)| !FS_PLACE_KEYS.contains(&k.get_ref().as_ref())) {
                let shape = format!("{site}.fs must be an array of strings, like `fs = [\"…\"]`, or `fs = {{ read = [\"…\"], write = [\"…\"] }}`");
                return Err(located(path, content, other.span().start, &shape));
            }
            (place_list(path, content, fs, &fs_site, "read")?, place_list(path, content, fs, &fs_site, "write")?)
        }
        None => {
            let both = list("fs")?;
            (both.clone(), both)
        }
    };
    if site.starts_with("[permissions.of.")
        && let Some((_, at)) = strings_at(path, content, table, site, "proc")?.unwrap_or_default().iter().find(|(item, _)| item == SELF_COMMAND)
    {
        return Err(located(path, content, *at, &format!("{site}.proc lists `\".\"`: `\".\"` is the program itself, which only the program's own [permissions] proc may name")));
    }
    Ok(Places { fs_read, fs_write, net: list("net")?, env: list("env")?, kv: list("kv")?, proc: list("proc")? })
}

fn exceptions(path: &Path, content: &str, spans: &toml::de::DeTable<'_>) -> Result<Exceptions, String> {
    let Some(perm) = permissions_table(spans) else { return Ok(Exceptions::default()) };
    let Some(except) = spanned_entry(perm, "except") else { return Ok(Exceptions::default()) };
    let site = "[permissions.except]";
    let table = except.get_ref().as_table().ok_or_else(|| located(path, content, except.span().start, "[permissions.except] must be a table"))?;
    let list = |key: &str| -> Result<Vec<String>, String> {
        let items = strings_at(path, content, table, site, key)?.unwrap_or_default();
        if let Some((_, at)) = items.iter().find(|(item, _)| item == EVERY_PLACE) {
            return Err(located(path, content, *at, &format!("{site}.{key} cannot except every place: remove the kind from `allow` instead")));
        }
        Ok(items.into_iter().map(|(item, _)| item).collect())
    };
    Ok(Exceptions { fs: list("fs")?, net: list("net")?, env: list("env")? })
}

fn permissions_table<'a, 'i>(spans: &'a toml::de::DeTable<'i>) -> Option<&'a toml::de::DeTable<'i>> {
    spanned_entry(spans, "permissions").and_then(|t| t.get_ref().as_table())
}

fn strings_at<'i>(path: &Path, content: &str, table: &toml::de::DeTable<'i>, site: &str, key: &str) -> Result<Option<Vec<(String, usize)>>, String> {
    let Some(list) = spanned_entry(table, key) else { return Ok(None) };
    let not_a_list = || located(path, content, list.span().start, &format!("{site}.{key} must be an array of strings, like `{key} = [\"…\"]`"));
    let items = list.get_ref().as_array().ok_or_else(not_a_list)?;
    items
        .into_iter()
        .map(|v| v.get_ref().as_str().map(|s| (s.to_string(), v.span().start)).ok_or_else(not_a_list))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn effect_names(path: &Path, content: &str, names: Vec<(String, usize)>) -> Result<Vec<String>, String> {
    names
        .into_iter()
        .map(|(name, at)| allowed_effects(std::slice::from_ref(&name)).map(|_| name).map_err(|e| located(path, content, at, &e)))
        .collect()
}

fn native_entries(path: &Path, content: &str, root: &Path, entries: Vec<(String, usize)>) -> Result<Vec<(String, NativeGrant)>, String> {
    entries
        .into_iter()
        .map(|(entry, at)| NativeGrant::parse(root, &entry).map(|g| (entry, g)).map_err(|e| located(path, content, at, &e)))
        .collect()
}

fn package_grants(path: &Path, content: &str, root: &Path, spans: &toml::de::DeTable<'_>) -> Result<Vec<PackageGrant>, String> {
    let Some(perm) = permissions_table(spans) else { return Ok(Vec::new()) };
    let Some(of) = spanned_entry(perm, "of") else { return Ok(Vec::new()) };
    let shape = "[permissions.of] holds one table for each package, like `[permissions.of.fetcher]`";
    let table = of.get_ref().as_table().ok_or_else(|| located(path, content, of.span().start, shape))?;
    let mut keyed: Vec<_> = table.iter().collect();
    keyed.sort_by_key(|(k, _)| k.span().start);
    let mut out = Vec::new();
    for (k, v) in keyed {
        let entry = k.get_ref().to_string();
        let at = k.span().start;
        let site = format!("[permissions.of.{}]", shown(&entry));
        let grant = v.get_ref().as_table().ok_or_else(|| located(path, content, at, shape))?;
        let package = NativeGrant::parse(root, &entry)
            .map_err(|e| located(path, content, at, &e.replace("[permissions].native entry", "[permissions.of] package")))?;
        let allow = effect_names(path, content, strings_at(path, content, grant, &site, "allow")?.unwrap_or_default())?;
        let native = native_entries(path, content, root, strings_at(path, content, grant, &site, "native")?.unwrap_or_default())?;
        let places = places_of(path, content, grant, &site)?;
        out.push(PackageGrant { entry, package, allow, native, places, line: line_of(content, at) });
    }
    Ok(out)
}

fn test_allow(path: &Path, content: &str, spans: &toml::de::DeTable<'_>) -> Result<Option<Vec<String>>, String> {
    let Some(perm) = permissions_table(spans) else { return Ok(None) };
    let Some(test) = spanned_entry(perm, "test") else { return Ok(None) };
    let table = test.get_ref().as_table().ok_or_else(|| located(path, content, test.span().start, "[permissions.test] must be a table"))?;
    let names = strings_at(path, content, table, "[permissions.test]", "allow")?.unwrap_or_default();
    effect_names(path, content, names).map(Some)
}

/// Refuse every key `almide.toml` writes outside its section's declaration in
/// [`MANIFEST_SCHEMA`] (#3382, #4851; an error since dialect epoch 17): a
/// misspelled key or table used to be dropped with a warning, so `brnach`
/// built from the default ref and `[permission]` left every capability
/// granted. Each unknown key is named on its line, in file order, with the
/// keys its section declares and the one a single edit away.
fn refuse_unknown_keys(path: &Path, content: &str, manifest: &Manifest<'_>) -> Result<(), String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    // One scan for every refusal's line (#4194: a rescan per key is O(N²)).
    let lines = LineStarts::new(content);
    for section in MANIFEST_SCHEMA {
        let what = if section.at == SectionAt::Root { "table" } else { "key" };
        let declared: Vec<&str> = section.keys.iter().chain(section.inert).copied().collect();
        let list = declared.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ");
        for (site, table) in section_tables(&manifest.spans, section.at) {
            for (k, _) in table.iter() {
                let key = k.get_ref().as_ref();
                if declared.contains(&key) {
                    continue;
                }
                let near = declared.iter().find(|d| within_one_edit(&key.to_ascii_lowercase(), d));
                let hint = match near {
                    Some(d) => format!("did you mean `{d}`? The {what}s {site} declares are {list}"),
                    None => format!("delete it, or write one of the {what}s {site} declares: {list}"),
                };
                let message = format!("unknown {what} `{}` in {site} is refused — almide.toml accepts only the {what}s its sections declare\n  hint: {hint}", shown(key));
                let at = k.span().start;
                found.push((at, format!("{}:{}: {message}", path.display(), lines.line(at))));
            }
        }
    }
    found.sort();
    if found.is_empty() {
        return Ok(());
    }
    Err(found.into_iter().map(|(_, m)| m).collect::<Vec<_>>().join("\nerror: "))
}

/// The warnings for `[dependencies]` entries that declare nothing (#3382): an
/// entry that is not a table, or one that names neither `git` nor `path`. An
/// unknown key is not a warning — [`check_manifest`] refuses it. An
/// unreadable manifest has no warnings — its error comes from
/// [`check_manifest`]. A warning never fails a command.
pub fn manifest_warnings(path: &Path, content: &str) -> Vec<Diagnostic> {
    let Ok(manifest) = read_manifest(path, content) else { return Vec::new() };
    let lines = LineStarts::new(content);
    let lines = &lines;
    let mut out = Vec::new();
    let Some(deps) = spanned_entry(&manifest.spans, "dependencies").and_then(|t| t.get_ref().as_table()) else { return out };
    let mut entries: Vec<_> = deps.iter().collect();
    entries.sort_by_key(|(k, _)| k.span().start);
    for (name, entry) in entries {
        let name = shown(name.get_ref().as_ref());
        let ignored = |why: &str| {
            manifest_warning(
                path,
                lines,
                entry.span().start,
                format!("dependency `{name}` is ignored — {why}"),
                format!(
                    "write `{name} = {{ git = \"https://…\", tag = \"v0.1.0\" }}` or `{name} = {{ path = \"../{name}\" }}`, or delete the entry"
                ),
            )
        };
        let Some(t) = entry.get_ref().as_table() else {
            out.push(ignored("an entry is a table naming `git` or `path`"));
            continue;
        };
        if spanned_entry(t, "git").is_none() && spanned_entry(t, "path").is_none() {
            out.push(ignored("it names neither `git` nor `path`"));
        }
    }
    out
}

/// `[package].name` of the manifest at `path`, read as TOML and not otherwise
/// validated; `None` when there is no readable manifest or no name.
pub fn manifest_package_name(path: &Path) -> Option<String> {
    let content = read_project_file(path).ok()?;
    read_manifest(path, &content).ok()?.package_field("name").filter(|n| !n.is_empty())
}

pub fn parse_toml(path: &Path) -> Result<Project, String> {
    let content = read_project_file(path)?;
    check_manifest_duplicates(path, &content)?;
    let manifest = read_manifest(path, &content)?;

    let name = manifest.package_field("name").unwrap_or_default();
    validate_package_name(&name)?;
    let package = Package {
        name,
        version: manifest.package_field("version").unwrap_or_else(|| "0.1.0".to_string()),
        almide_min: manifest.package_field("almide"),
        repository: manifest.package_field("repository"),
    };
    let names = |key: &str| -> Result<Option<Vec<String>>, String> {
        Ok(manifest.permission_list(path, &content, key)?.map(|l| l.into_iter().map(|(n, _)| n).collect()))
    };
    let permissions = names("allow")?.unwrap_or_default();
    let proc_allow = names("proc")?;
    let trust_owners = manifest.trust_owners(path, &content)?;
    let media_grants = manifest.media_grants(path, &content)?;

    let root = project_root_from_toml_path(path);
    let native_grants = manifest
        .permission_list(path, &content, "native")?
        .unwrap_or_default()
        .into_iter()
        .map(|(entry, at)| NativeGrant::parse(&root, &entry).map(|g| (entry, g)).map_err(|e| located(path, &content, at, &e)))
        .collect::<Result<Vec<_>, String>>()?;
    // Relative roots are the project's own directories: anchored to the
    // manifest, as relative dependency paths are.
    let places = match permissions_table(&manifest.spans) {
        Some(perm) => places_of(path, &content, perm, "[permissions]")?,
        None => Places::default(),
    };
    let except = exceptions(path, &content, &manifest.spans)?;
    let test_places = match permissions_table(&manifest.spans).and_then(|p| spanned_entry(p, "test")).and_then(|t| t.get_ref().as_table()) {
        Some(test) => places_of(path, &content, test, "[permissions.test]")?,
        None => Places::default(),
    };
    let fs_allow = fs_scope_entries(&root, &places, &except.fs);
    let package_grants = package_grants(path, &content, &root, &manifest.spans)?;
    let test_allow = test_allow(path, &content, &manifest.spans)?;
    let deps = manifest.dependencies(path, &content)?;
    let mut native_deps: Vec<NativeDep> = manifest
        .entries_in_file_order("native-deps")
        .into_iter()
        .map(|(name, value)| NativeDep { name, spec: value_text(&value), target: None })
        .collect();
    native_deps.extend(manifest.target_native_deps(path, &content)?);
    Ok(Project {
        package,
        dependencies: anchor_relative_dep_paths(deps, &root),
        permissions,
        permissions_written: permissions_table(&manifest.spans).is_some(),
        proc_allow,
        fs_allow,
        native_grants,
        package_grants,
        test_allow,
        test_places,
        places,
        except,
        trust_owners,
        media_grants,
        native_deps,
        allocator: manifest.allocator(path, &content)?,
        root,
    })
}

/// Verify the installed compiler satisfies the package's minimum version.
/// Returns `Err` with a human-readable message when the pin is violated.
/// `ALMIDE_SKIP_VERSION_CHECK=1` bypasses the check.
pub fn check_compiler_version(project: &Project) -> Result<(), String> {
    let skip = almide_base::env::flag("ALMIDE_SKIP_VERSION_CHECK");
    check_compiler_version_with(project, skip)
}

/// Env-free core of [`check_compiler_version`]: the `ALMIDE_SKIP_VERSION_CHECK`
/// bypass arrives as the `skip` parameter so tests never touch process env.
/// (Process env is process-GLOBAL: parallel `cargo test` threads racing on
/// `set_var`/`remove_var` made any env-reading sibling test flaky — the
/// recurring `check_rejects_malformed_pin` CI failure.)
pub fn check_compiler_version_with(project: &Project, skip: bool) -> Result<(), String> {
    let Some(required) = project.package.almide_min.as_deref() else { return Ok(()); };
    if skip { return Ok(()); }
    // The field is a MINIMUM; `almide = ">=0.60"` spells the same thing and
    // is accepted as it (#4172). Any other operator stays an invalid pin.
    let required = required.trim().strip_prefix(">=").map(str::trim).unwrap_or(required.trim());
    let installed = env!("CARGO_PKG_VERSION");
    let req = semver::VersionReq::parse(&format!(">={}", required))
        .map_err(|e| format!(
            "invalid `almide` version pin '{}' in almide.toml [package]: {}",
            required, e
        ))?;
    let have = semver::Version::parse(installed)
        .map_err(|e| format!("internal: installed version '{}' unparseable: {}", installed, e))?;
    if req.matches(&have) { return Ok(()); }
    Err(format!(
        "package '{}' requires almide >= {}\n  installed version: {}\n  run 'almide upgrade' to update, \
         or set ALMIDE_SKIP_VERSION_CHECK=1 to bypass (a release build honours it only with \
         `--allow-switch ALMIDE_SKIP_VERSION_CHECK`)",
        project.package.name, required, installed
    ))
}

/// Cache directory for dependencies
pub fn cache_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".almide").join("cache")
}

/// A locked dependency entry for almide.lock. Every field is typed on read
/// (ADR-0035 D4): `git` through the manifest's own source grammar, `commit`
/// as 40 or 64 lowercase hex, `sum` as an `h1:` tree hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedDep {
    pub name: String,
    pub git: crate::git_source::GitSource,
    pub ref_name: String,
    pub commit: crate::git_source::CommitId,
    /// The tree hash of the package content (`None` only in a lock written
    /// before ADR-0035: read old, write new; `--locked` refuses it).
    pub sum: Option<crate::package_tree::TreeSum>,
    /// The package directory inside the repository (#3381), as the
    /// manifest's normalized `subdir`; `None` = the repository root. Several
    /// entries may share one `(git, commit)` — one clone, distinct packages.
    pub subdir: Option<String>,
    pub unchecked: bool,
    pub repo: Option<u64>,
}

/// Parse almide.lock. The write format below is valid TOML (one inline table
/// per dependency), so the reader is the `toml` crate rather than a hand-rolled
/// line splitter: a ref containing `,` `}` or `"` round-trips instead of being
/// mangled, and a corrupted entry is an ERROR naming the dependency instead of
/// a line that silently vanishes from the lock set and gets re-resolved from
/// the network (#1465). The one-entry-per-line shape — the property that keeps
/// lock merges conflict-friendly — is untouched; only the reader changed.
pub fn parse_lock_file(path: &Path) -> Result<Vec<LockedDep>, String> {
    read_lock_file(path, false)
}

/// The command that writes the sum of each lock entry written before tree
/// sums (#5102 refuses such an entry on every other command).
pub const ADD_LOCK_SUMS: &str = "almide update --sums";

/// [`parse_lock_file`] for `almide update --sums` only: an entry with no
/// `sum` is read (with `sum: None`) instead of refused, so that its pinned
/// commit can be fetched and its sum written. Every other check is the same.
pub fn parse_lock_file_for_sums(path: &Path) -> Result<Vec<LockedDep>, String> {
    read_lock_file(path, true)
}

fn read_lock_file(path: &Path, sumless_ok: bool) -> Result<Vec<LockedDep>, String> {
    let content = read_project_file(path)?;
    // A lock written by a compiler that accepted a duplicated dependency in
    // almide.toml holds the same entry twice (#2583). The `toml` crate refuses
    // that as a bare "duplicate key"; say which lines and what to do instead.
    if let Some(dup) = find_duplicate_key(&content, None) {
        let what = match &dup.key {
            Some(key) => format!("lock entry `{}` appears twice", shown(key)),
            None => format!("table [{}] appears twice", shown(&dup.table)),
        };
        return Err(format!(
            "{}:{}: {what} (first at line {first}) — almide.lock is generated, and an older \
             compiler wrote this from a dependency declared twice in almide.toml\n  \
             hint: make sure almide.toml declares the dependency once, then delete one of lines \
             {first} and {second} of {lock} (keep the one whose `git` matches almide.toml), or delete \
             {lock} and the next `almide check` / `almide run` rewrites it",
            path.display(),
            dup.second_line,
            first = dup.first_line,
            second = dup.second_line,
            lock = path.display(),
        ));
    }
    // Every string of the lock is printed by some command (`Fetching …
    // (locked: <commit>)`), so a control or bidi character is refused (#4126).
    if let Ok(spans) = toml::de::DeTable::parse(&content) {
        refuse_control_text(path, &content, spans.get_ref(), &["dependencies"])?;
    }
    let table: toml::Table = content
        .parse()
        .map_err(|e: toml::de::Error| format!("{} is not valid TOML: {}", path.display(), shown_lines(&e.to_string())))?;
    let mut locked = Vec::new();
    for (name, val) in table {
        let entry = val.as_table().ok_or_else(|| {
            format!("{}: lock entry '{}' is not a table", path.display(), name)
        })?;
        let required = |key: &str| -> Result<String, String> {
            entry.get(key).and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| {
                format!(
                    "{}: lock entry '{}' is missing string field '{}'",
                    path.display(),
                    name,
                    key
                )
            })
        };
        let regenerate = "hint: almide.lock is generated; delete the entry and the next `almide check` rewrites it";
        let git = crate::git_source::GitSource::parse(&required("git")?)
            .map_err(|e| format!("{}: lock entry '{}': {e}\n  {regenerate}", path.display(), name))?;
        // #4812: the commit is typed — 40 or 64 lowercase hex — so it can
        // never be a path or an option.
        let commit = crate::git_source::CommitId::parse(&required("commit")?).map_err(|e| {
            format!("{}: lock entry '{}' has a `commit` that is not a hex commit hash: {e}\n  {regenerate}", path.display(), name)
        })?;
        let sum = match entry.get("sum") {
            None if sumless_ok => None,
            None => {
                return Err(format!(
                    "{}: lock entry '{}' has no `sum`: a lock written before tree sums pins a commit only, and an entry that does not pin the content is not read\n  \
                     hint: run `{ADD_LOCK_SUMS}`: it fetches the commit each entry pins and writes its sum, which you review and commit",
                    path.display(),
                    name,
                ));
            }
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| "not a string".to_string())
                    .and_then(crate::package_tree::TreeSum::parse)
                    .map_err(|e| format!("{}: lock entry '{}' has a `sum` that is not a tree sum: {e}\n  {regenerate}", path.display(), name))?,
            ),
        };
        let ref_name =
            entry.get("ref").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let subdir = entry
            .get("subdir")
            .map(|v| {
                v.as_str().map(str::to_string).ok_or_else(|| {
                    format!("{}: lock entry '{}' has a `subdir` that is not a string", path.display(), name)
                })
            })
            .transpose()?;
        let unchecked = match entry.get("unchecked") {
            None => false,
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("{}: lock entry '{}' has an `unchecked` that is not true or false\n  {regenerate}", path.display(), name))?,
        };
        let repo = match entry.get("repo") {
            None => None,
            Some(v) => Some(
                v.as_integer()
                    .and_then(|n| u64::try_from(n).ok())
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{}: lock entry '{}' has a `repo` that is not a repository number\n  {regenerate}", path.display(), name))?,
            ),
        };
        locked.push(LockedDep { name, git, ref_name, commit, sum, subdir, unchecked, repo });
    }
    Ok(locked)
}

/// One TOML-escaped quoted string, so a `"` or `\` in a ref/url survives the
/// round trip — the writer half of #1465.
fn toml_quoted(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// Write almide.lock
pub fn write_lock_file(path: &Path, locked: &[LockedDep]) -> Result<(), String> {
    let mut content = String::from("# almide.lock — auto-generated, do not edit\n\n");
    // One entry per name, whatever the caller hands in: a name written twice
    // makes the lock unreadable to every later run (#2583). The first entry
    // wins — the manifest's own first declaration.
    let mut written = std::collections::HashSet::new();
    for dep in locked.iter().filter(|d| written.insert(d.name.as_str())) {
        // `subdir` only when there is one, so a lock without subdir
        // dependencies stays byte-identical to what earlier compilers wrote.
        let subdir = dep.subdir.as_deref().map(|s| format!(", subdir = {}", toml_quoted(s))).unwrap_or_default();
        let sum = dep.sum.map(|s| format!(", sum = {}", toml_quoted(&s.to_string()))).unwrap_or_default();
        let bare = !dep.name.is_empty() && dep.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        content.push_str(&format!(
            "{} = {{ git = {}, ref = {}, commit = {}{}{}{}{} }}\n",
            if bare { dep.name.clone() } else { toml_quoted(&dep.name) },
            toml_quoted(&dep.git.to_string()),
            toml_quoted(&dep.ref_name),
            toml_quoted(dep.commit.as_str()),
            sum,
            subdir,
            if dep.unchecked { ", unchecked = true" } else { "" },
            dep.repo.map(|n| format!(", repo = {n}")).unwrap_or_default()
        ));
    }
    replace_lock_file(path, &content)
}

/// Put `content` at `path` so that no reader ever sees a partial lock (#4472).
/// Every dependency resolution writes the lock, and `almide test` resolves on
/// every parallel test thread: an in-place `fs::write` (truncate, then write)
/// let a concurrent reader see an empty file — an empty TOML table, i.e. no
/// lock — and resolve a locked git dependency at its branch head. So:
/// - identical content is not rewritten (the common case: nothing changed);
/// - a read-only lock stays as it is, as it did under `fs::write`;
/// - otherwise the bytes go to a sibling temp file renamed over the lock, so a
///   reader sees the old lock or the new one, never a torn one.
fn replace_lock_file(path: &Path, content: &str) -> Result<(), String> {
    use std::io::Write;
    let fail = |e: std::io::Error| format!("Failed to write {}: {}", path.display(), e);
    if let Ok(meta) = std::fs::metadata(path) {
        if std::fs::read_to_string(path).is_ok_and(|old| old == content) {
            return Ok(());
        }
        if meta.permissions().readonly() {
            return Err(fail(std::io::Error::from(std::io::ErrorKind::PermissionDenied)));
        }
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let tmp = dir.join(format!(".almide.lock.tmp-{}-{}", std::process::id(), seq));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(e)
    })
}

/// Add `owner` (`host/owner`) to `[trust] owners` in the manifest at `path`
/// (#4093), keeping every other byte: into the existing array, under an
/// existing `[trust]` header, or as a new `[trust]` table at the end. `Ok(false)`
/// when the owner is already listed. The result is re-read before it is kept,
/// so a manifest this cannot edit cleanly is left untouched with an error.
pub fn add_trust_owner(path: &Path, owner: &str) -> Result<bool, String> {
    crate::trust::validate_owner_entry(owner)?;
    let content = read_project_file(path)?;
    let current = parse_toml(path)?;
    if current.trust_owners.iter().any(|o| o.eq_ignore_ascii_case(owner)) {
        return Ok(false);
    }
    let quoted = format!("\"{owner}\"");
    let by_hand = || format!("{}: cannot add {quoted} to [trust] owners automatically\n  hint: add it by hand: [trust] owners = [{quoted}]", path.display());
    let manifest = read_manifest(path, &content)?;
    let edited = match spanned_entry(&manifest.spans, "trust") {
        None => {
            let sep = if content.ends_with('\n') || content.is_empty() { "" } else { "\n" };
            format!("{content}{sep}\n[trust]\nowners = [{quoted}]\n")
        }
        Some(table) => {
            let table = table.get_ref().as_table().ok_or_else(by_hand)?;
            match spanned_entry(table, "owners") {
                Some(list) => {
                    let span = list.span();
                    let text = &content[span.start..span.end];
                    let close = span.start + text.rfind(']').ok_or_else(by_hand)?;
                    let empty = list.get_ref().as_array().is_some_and(|a| a.is_empty());
                    let before = content[span.start + 1..close].trim_end();
                    let insert = if empty || before.ends_with(',') { quoted.clone() } else { format!(", {quoted}") };
                    format!("{}{}{}", &content[..close], insert, &content[close..])
                }
                None => {
                    let mut offset = 0;
                    let mut at = None;
                    for line in content.split_inclusive('\n') {
                        offset += line.len();
                        if line.trim() == "[trust]" {
                            at = Some(offset);
                            break;
                        }
                    }
                    let at = at.ok_or_else(by_hand)?;
                    let nl = if content[..at].ends_with('\n') { "" } else { "\n" };
                    format!("{}{nl}owners = [{quoted}]\n{}", &content[..at], &content[at..])
                }
            }
        }
    };
    std::fs::write(path, &edited).map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    match parse_toml(path) {
        Ok(p) if p.trust_owners.iter().any(|o| o.eq_ignore_ascii_case(owner)) => Ok(true),
        _ => {
            let _ = std::fs::write(path, &content);
            Err(by_hand())
        }
    }
}

pub fn table_key(segment: &str) -> String {
    let bare = !segment.is_empty() && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if bare { segment.to_string() } else { toml_quoted(segment) }
}

pub fn table_header(table: &[String]) -> String {
    table.iter().map(|s| table_key(s)).collect::<Vec<_>>().join(".")
}

fn header_segments(line: &str) -> Option<Vec<String>> {
    let inner = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    if inner.starts_with('[') {
        return None;
    }
    let probe = format!("{inner} = 0\n");
    let table: toml::Table = probe.parse().ok()?;
    let mut out = Vec::new();
    let mut at = &toml::Value::Table(table);
    while let Some(t) = at.as_table() {
        let (k, v) = t.iter().next()?;
        out.push(k.clone());
        at = v;
    }
    Some(out)
}

fn list_text(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|i| toml_quoted(i)).collect::<Vec<_>>().join(", "))
}

fn table_at<'a, 'i>(spans: &'a toml::de::DeTable<'i>, table: &[String]) -> Option<&'a toml::de::DeTable<'i>> {
    table.iter().try_fold(spans, |t, segment| spanned_entry(t, segment)?.get_ref().as_table())
}

fn section_end(content: &str, table: &[String]) -> Option<usize> {
    let mut offset = 0;
    for text in content.split_inclusive('\n') {
        offset += text.len();
        if header_segments(text).is_some_and(|s| s == table) {
            for following in content[offset..].split_inclusive('\n') {
                let trimmed = following.trim();
                if trimmed.is_empty() || trimmed.starts_with('[') {
                    break;
                }
                offset += following.len();
            }
            return Some(offset);
        }
    }
    None
}

fn with_key_added(content: &str, spans: &toml::de::DeTable<'_>, table: &[String], entry: &str) -> Option<String> {
    if let Some(offset) = section_end(content, table) {
        let nl = if content[..offset].ends_with('\n') { "" } else { "\n" };
        return Some(format!("{}{nl}{entry}\n{}", &content[..offset], &content[offset..]));
    }
    if table_at(spans, table).is_some() {
        let (last, parents) = table.split_last()?;
        let span = spanned_entry(table_at(spans, parents)?, last)?.span();
        let text = &content[span.start..span.end];
        if !text.starts_with('{') {
            return None;
        }
        let close = span.start + text.rfind('}')?;
        let before = content[span.start + 1..close].trim_end();
        let insert = if before.is_empty() || before.ends_with(',') { format!(" {entry} ") } else { format!(", {entry} ") };
        let keep = span.start + 1 + before.len();
        return Some(format!("{}{}{}", &content[..keep], insert, &content[close..]));
    }
    let sep = if content.ends_with('\n') || content.is_empty() { "" } else { "\n" };
    Some(format!("{content}{sep}\n[{}]\n{entry}\n", table_header(table)))
}

fn with_leaf_added(content: &str, spans: &toml::de::DeTable<'_>, table: &[String], leaf: &str, items: &[String]) -> Option<(String, Vec<String>)> {
    let Some(list) = table_at(spans, table).and_then(|t| spanned_entry(t, leaf)) else {
        let entry = format!("{leaf} = {}", list_text(items));
        return with_key_added(content, spans, table, &entry).map(|edited| (edited, items.to_vec()));
    };
    let have: Vec<String> = list.get_ref().as_array()?.into_iter().filter_map(|v| v.get_ref().as_str().map(str::to_string)).collect();
    let missing: Vec<String> = items.iter().filter(|i| !have.contains(i)).cloned().collect();
    if missing.is_empty() {
        return Some((content.to_string(), missing));
    }
    let span = list.span();
    let text = &content[span.start..span.end];
    let close = span.start + text.rfind(']')?;
    let before = content[span.start + 1..close].trim_end();
    let added = missing.iter().map(|i| toml_quoted(i)).collect::<Vec<_>>().join(", ");
    let insert = if have.is_empty() || before.ends_with(',') { added } else { format!(", {added}") };
    Some((format!("{}{}{}", &content[..close], insert, &content[close..]), missing))
}

fn with_list_added(content: &str, spans: &toml::de::DeTable<'_>, table: &[String], key: &[&str], items: &[String]) -> Option<(String, Vec<String>)> {
    match key {
        [leaf] => with_leaf_added(content, spans, table, leaf, items),
        [inner, leaf] => match table_at(spans, table).and_then(|t| spanned_entry(t, inner)) {
            Some(held) if held.get_ref().as_table().is_some() => {
                let nested: Vec<String> = table.iter().cloned().chain([inner.to_string()]).collect();
                with_leaf_added(content, spans, &nested, leaf, items)
            }
            Some(_) => None,
            None => with_key_added(content, spans, table, &list_entry(key, items)).map(|edited| (edited, items.to_vec())),
        },
        _ => None,
    }
}

fn list_entry(key: &[&str], items: &[String]) -> String {
    match key {
        [inner, leaf] => format!("{inner} = {{ {leaf} = {} }}", list_text(items)),
        _ => format!("{} = {}", key.join("."), list_text(items)),
    }
}

pub fn add_to_manifest_list(path: &Path, table: &[String], key: &[&str], items: &[String]) -> Result<Option<Vec<String>>, String> {
    let content = read_project_file(path)?;
    let by_hand = || {
        format!(
            "{}: cannot write this automatically\n  hint: write it by hand:\n    [{}]\n    {}",
            path.display(),
            table_header(table),
            list_entry(key, items)
        )
    };
    let manifest = read_manifest(path, &content)?;
    let (edited, added) = with_list_added(&content, &manifest.spans, table, key, items).ok_or_else(by_hand)?;
    if edited == content {
        return Ok(None);
    }
    std::fs::write(path, &edited).map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    let settled = read_manifest(path, &edited).ok().and_then(|m| with_list_added(&edited, &m.spans, table, key, items)).is_some_and(|(again, _)| again == edited);
    if settled && check_manifest(path, &edited).is_ok() {
        return Ok(Some(added));
    }
    let _ = std::fs::write(path, &content);
    Err(by_hand())
}

fn value_slot<'a>(values: &'a mut toml::Table, path: &[&str]) -> Option<&'a mut toml::Table> {
    path.iter().try_fold(values, |at, segment| at.get_mut(*segment)?.as_table_mut())
}

fn entry_at<'a, 'i>(spans: &'a toml::de::DeTable<'i>, path: &[&str]) -> Option<(std::ops::Range<usize>, &'a SpannedValue<'i>)> {
    let (leaf, parents) = path.split_last()?;
    let table = parents.iter().try_fold(spans, |t, segment| spanned_entry(t, segment)?.get_ref().as_table())?;
    table.iter().find(|(k, _)| k.get_ref().as_ref() == *leaf).map(|(k, v)| (k.span(), v))
}

fn without_entry(content: &str, spans: &toml::de::DeTable<'_>, path: &[&str]) -> Option<String> {
    let (key, value) = entry_at(spans, path)?;
    let (start, end) = (key.start, value.span().end);
    let line_start = content[..start].rfind('\n').map_or(0, |at| at + 1);
    let line_end = content[end..].find('\n').map_or(content.len(), |at| end + at + 1);
    let tail = content[end..line_end].trim();
    if content[line_start..start].trim().is_empty() && (tail.is_empty() || tail.starts_with('#')) {
        return Some(format!("{}{}", &content[..line_start], &content[line_end..]));
    }
    let after = &content[end..];
    let before = content[..start].trim_end();
    if let Some(rest) = after.trim_start().strip_prefix(',') {
        let resumed = content.len() - rest.trim_start_matches(' ').len();
        return Some(format!("{}{}", &content[..start], &content[resumed..]));
    }
    if before.ends_with(',') {
        return Some(format!("{}{}", &content[..before.len() - 1], after));
    }
    let (_, parents) = path.split_last()?;
    if before.ends_with('{') && after.trim_start().starts_with('}') && !parents.is_empty() {
        return without_entry(content, spans, parents);
    }
    None
}

fn settled(path: &Path, edited: &str, expected: &toml::Table, by_hand: impl Fn() -> String) -> Result<(), String> {
    let read = read_manifest(path, edited).map_err(|_| by_hand())?;
    if read.values != *expected || check_manifest(path, edited).is_err() {
        return Err(by_hand());
    }
    std::fs::write(path, edited).map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

pub fn drop_from_manifest_list(path: &Path, table: &[String], key: &[&str], items: &[String]) -> Result<Vec<String>, String> {
    let content = read_project_file(path)?;
    let by_hand = || {
        format!(
            "{}: cannot write this automatically\n  hint: remove it by hand from [{}] {}: {}",
            path.display(),
            table_header(table),
            key.join("."),
            list_text(items)
        )
    };
    let manifest = read_manifest(path, &content)?;
    let whole: Vec<&str> = table.iter().map(String::as_str).chain(key.iter().copied()).collect();
    let Some((_, list)) = entry_at(&manifest.spans, &whole) else { return Ok(Vec::new()) };
    let have: Vec<String> = list.get_ref().as_array().ok_or_else(by_hand)?.into_iter().filter_map(|v| v.get_ref().as_str().map(str::to_string)).collect();
    let removed: Vec<String> = have.iter().filter(|h| items.contains(h)).cloned().collect();
    if removed.is_empty() {
        return Ok(removed);
    }
    let kept: Vec<String> = have.iter().filter(|h| !items.contains(h)).cloned().collect();
    let span = list.span();
    let edited = format!("{}{}{}", &content[..span.start], list_text(&kept), &content[span.end..]);
    let mut expected = manifest.values.clone();
    let (leaf, parents) = whole.split_last().ok_or_else(by_hand)?;
    let slot = value_slot(&mut expected, parents).ok_or_else(by_hand)?;
    slot.insert(leaf.to_string(), toml::Value::Array(kept.into_iter().map(toml::Value::String).collect()));
    settled(path, &edited, &expected, by_hand)?;
    Ok(removed)
}

pub fn drop_manifest_key(path: &Path, table: &[String], key: &[&str]) -> Result<bool, String> {
    let content = read_project_file(path)?;
    let by_hand = || format!("{}: cannot write this automatically\n  hint: remove `{}` from [{}] by hand", path.display(), key.join("."), table_header(table));
    let manifest = read_manifest(path, &content)?;
    let whole: Vec<&str> = table.iter().map(String::as_str).chain(key.iter().copied()).collect();
    if entry_at(&manifest.spans, &whole).is_none() {
        return Ok(false);
    }
    let edited = without_entry(&content, &manifest.spans, &whole).ok_or_else(by_hand)?;
    let mut expected = manifest.values.clone();
    for depth in (table.len() + 1..=whole.len()).rev() {
        let (leaf, parents) = whole[..depth].split_last().ok_or_else(by_hand)?;
        let slot = value_slot(&mut expected, parents).ok_or_else(by_hand)?;
        let emptied = depth == whole.len() || slot.get(*leaf).and_then(toml::Value::as_table).is_some_and(toml::Table::is_empty);
        if !emptied {
            break;
        }
        slot.remove(*leaf);
    }
    settled(path, &edited, &expected, by_hand)?;
    Ok(true)
}
