//! The dependency fetch (ADR-0035 D2): an in-process git client.
//!
//! Three operations, each taking a typed [`GitSource`]:
//! - [`list_refs`]: the remote's branches and tags (git's `ls-refs`);
//! - [`fetch_commit`]: one commit, shallow, read into a [`PackageTree`]. The
//!   pack's objects are re-hashed ([`pack::read`]), so the tree is bound to
//!   the commit id, and the tree is built from git's own entry modes
//!   ([`objects::tree_of_commit`]), so a link or a submodule is refused
//!   before anything is written;
//! - [`history_contains`]: whether a commit is in a branch's own history,
//!   read from the branch head's re-hashed commits. A host that shares one
//!   object store between a repository and its forks serves a fork's commit
//!   under the repository's URL, so being served is not being in it.
//!
//! An https source is fetched over [`http`] in this process. An ssh source
//! starts exactly one program, through [`ssh::launch`]. Nothing else on the
//! fetch path starts a process (`tests/fetch_spawn_gate_test.rs`).
//!
//! The wire protocol is git's protocol v2, with a v0 fallback for a server
//! that does not speak v2.

#[cfg(any(unix, windows))]
pub mod http;
/// The library built for wasm32 (the playground) has no socket and no TLS
/// stack: rustls' `getrandom` does not build for wasm32-unknown-unknown, so
/// the https half is native only and every request here fails as unreachable.
#[cfg(not(any(unix, windows)))]
pub mod http {
    use crate::git_source::GitSource;

    pub const MAX_BODY: usize = 2 * crate::package_tree::MAX_PACKAGE_BYTES as usize;

    #[derive(Debug)]
    pub enum HttpError {
        NotFound(String),
        Failed(String),
    }

    impl HttpError {
        pub fn text(&self) -> &str {
            match self {
                HttpError::NotFound(s) | HttpError::Failed(s) => s,
            }
        }
    }

    pub fn request(src: &GitSource, _dot_git: bool, _suffix: &str, _body: Option<(&str, &[u8])>, _protocol_v2: bool) -> Result<Vec<u8>, HttpError> {
        Err(HttpError::Failed(format!("{}: no https fetch on this target", src.host.as_str())))
    }

    pub fn page_redirect(src: &GitSource) -> Result<Option<String>, HttpError> {
        Err(HttpError::Failed(format!("{}: no https fetch on this target", src.host.as_str())))
    }

    pub struct ApiAnswer {
        pub status: u16,
        pub location: Option<String>,
        pub body: Vec<u8>,
    }

    pub fn api_get(host: &str, _path: &str, _bearer: Option<&str>) -> Result<ApiAnswer, HttpError> {
        Err(HttpError::Failed(format!("{host}: no https fetch on this target")))
    }
}
pub mod objects;
pub mod pack;
pub mod pktline;
mod ssh;

use std::io::{Read, Write};

use crate::git_source::{CommitId, GitSource, Transport};
use crate::package_tree::{PackageFormatError, PackageTree};
use pack::ObjectFormat;
use pktline::{Pkt, PktReader};

/// Why a fetch failed.
#[derive(Debug)]
pub enum FetchError {
    /// The remote says the repository (or the commit) is not there.
    NotFound(String),
    /// The remote could not be reached or failed.
    Unreachable(String),
    /// The remote answered, but what it sent does not hold together.
    Remote(String),
    /// The content is not a valid package (D3).
    Format(PackageFormatError),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::NotFound(s) | FetchError::Unreachable(s) | FetchError::Remote(s) => f.write_str(s),
            FetchError::Format(e) => write!(f, "{e}"),
        }
    }
}

fn remote(s: impl Into<String>) -> FetchError {
    FetchError::Remote(s.into())
}

/// One ref the remote has.
#[derive(Debug, Clone)]
pub struct RemoteRef {
    /// The full name, `refs/heads/main`, `refs/tags/v1.0.0`, `HEAD`.
    pub name: String,
    /// The commit it names (a tag peeled to its commit), lowercase hex.
    pub commit: String,
}

/// What [`list_refs`] found.
#[derive(Debug, Clone, Default)]
pub struct Refs {
    pub refs: Vec<RemoteRef>,
}

impl Refs {
    fn find(&self, full: &str) -> Option<&str> {
        self.refs.iter().find(|r| r.name == full).map(|r| r.commit.as_str())
    }

    /// The commit of tag `name`, else of branch `name` (what `git clone
    /// --branch` accepts).
    pub fn tag_or_branch(&self, name: &str) -> Option<&str> {
        self.find(&format!("refs/tags/{name}")).or_else(|| self.find(&format!("refs/heads/{name}")))
    }

    /// The commit of branch `name`, else of tag `name`.
    pub fn branch_or_tag(&self, name: &str) -> Option<&str> {
        self.find(&format!("refs/heads/{name}")).or_else(|| self.find(&format!("refs/tags/{name}")))
    }

    /// The commit of the default branch.
    pub fn head(&self) -> Option<&str> {
        self.find("HEAD")
    }

    pub fn heads(&self) -> Vec<String> {
        self.refs.iter().filter_map(|r| r.name.strip_prefix("refs/heads/")).map(str::to_string).collect()
    }

    pub fn tags(&self) -> Vec<String> {
        self.refs.iter().filter_map(|r| r.name.strip_prefix("refs/tags/")).map(str::to_string).collect()
    }
}

/// An open conversation with one repository.
struct Session<'a> {
    src: &'a GitSource,
    dot_git: bool,
    ssh: Option<SshPipe>,
    v2: bool,
    caps: Vec<String>,
    format: ObjectFormat,
    /// v0: the refs the advertisement listed, `(name, oid)`, `^{}` lines
    /// included.
    v0_refs: Vec<(String, String)>,
}

struct SshPipe {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: std::process::ChildStdout,
}

impl Drop for SshPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn from_http(e: http::HttpError) -> FetchError {
    match e {
        http::HttpError::NotFound(s) => FetchError::NotFound(s),
        http::HttpError::Failed(s) => FetchError::Unreachable(s),
    }
}

const MOVES_SILENTLY: &str = "github.com";

fn refuse_moved(src: &GitSource) -> Result<(), FetchError> {
    if src.transport != Transport::Https || src.host.as_str() != MOVES_SILENTLY || src.port.is_some() {
        return Ok(());
    }
    static CONFIRMED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let key = src.https_url(false);
    if CONFIRMED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&key) {
        return Ok(());
    }
    let here = format!("https://{MOVES_SILENTLY}{}", src.remote_path(false)).to_ascii_lowercase();
    match http::page_redirect(src) {
        Ok(Some(to)) if to.trim_end_matches('/').to_ascii_lowercase() != here && to.trim_end_matches('/').to_ascii_lowercase() != src.remote_path(false).to_ascii_lowercase() => {
            Err(FetchError::NotFound(format!(
                "{src} has moved: {MOVES_SILENTLY} sends its page to `{to}`, and answers git requests for the old URL with that repository\n  \
                 note: trust is decided on the owner the URL in almide.toml names, and that is not the owner who serves this content\n  \
                 hint: write the new URL in almide.toml; if its owner is not github.com/almide, grant it in [trust] owners"
            )))
        }
        Ok(_) => {
            CONFIRMED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(key);
            Ok(())
        }
        Err(e) => Err(FetchError::Unreachable(format!("{src}: could not confirm which repository {MOVES_SILENTLY} serves under this URL: {}", e.text()))),
    }
}

const GITHUB_API: &str = "api.github.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubRepository {
    Here { id: u64 },
    Moved { to: String },
    Missing,
}

fn github_token() -> Option<String> {
    std::env::var("GITHUB_TOKEN").ok().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
}

type ApiRepository = (u16, Option<String>, Option<(u64, String)>);

fn api_repository(path: &str) -> Result<ApiRepository, FetchError> {
    let token = github_token();
    let answer = http::api_get(GITHUB_API, path, token.as_deref()).map_err(|e| FetchError::Unreachable(e.text().to_string()))?;
    if answer.status != 200 {
        return Ok((answer.status, answer.location, None));
    }
    let json: serde_json::Value = serde_json::from_slice(&answer.body)
        .map_err(|e| FetchError::Unreachable(format!("https://{GITHUB_API}{path}: the answer is not JSON: {e}")))?;
    let id = json.get("id").and_then(serde_json::Value::as_u64);
    let full_name = json.get("full_name").and_then(serde_json::Value::as_str).map(|s| pktline::shown(s.as_bytes()));
    match (id, full_name) {
        (Some(id), Some(name)) => Ok((200, None, Some((id, name)))),
        _ => Err(FetchError::Unreachable(format!("https://{GITHUB_API}{path}: the answer names no repository id"))),
    }
}

pub fn github_repository(src: &GitSource) -> Result<Option<GithubRepository>, FetchError> {
    if src.transport != Transport::Https || src.host.as_str() != MOVES_SILENTLY || src.port.is_some() {
        return Ok(None);
    }
    static ASKED: std::sync::Mutex<Vec<(String, GithubRepository)>> = std::sync::Mutex::new(Vec::new());
    let key = src.https_url(false).to_ascii_lowercase();
    if let Some((_, known)) = ASKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key) {
        return Ok(Some(known.clone()));
    }
    let path = format!("/repos{}", src.remote_path(false));
    let rate_hint = "hint: GitHub allows 60 unauthenticated API requests an hour from one address; set GITHUB_TOKEN to ask with your own allowance, or try again later";
    let answer = match api_repository(&path)? {
        (200, _, Some((id, name))) if format!("/{name}").eq_ignore_ascii_case(&src.remote_path(false)) => GithubRepository::Here { id },
        (200, _, Some((_, name))) => GithubRepository::Moved { to: format!("https://{MOVES_SILENTLY}/{name}") },
        (301 | 302 | 307 | 308, Some(location), _) => {
            let to = location
                .strip_prefix(&format!("https://{GITHUB_API}"))
                .filter(|p| p.starts_with("/repositories/") && p[14..].bytes().all(|b| b.is_ascii_digit()))
                .map(|p| match api_repository(p) {
                    Ok((200, _, Some((_, name)))) => format!("https://{MOVES_SILENTLY}/{name}"),
                    _ => location.clone(),
                })
                .unwrap_or(location);
            GithubRepository::Moved { to }
        }
        (404 | 410, _, _) => GithubRepository::Missing,
        (status @ (401 | 403 | 429), _, _) => {
            return Err(FetchError::Unreachable(format!(
                "could not confirm which repository answers at {src}: https://{GITHUB_API}{path} answered {status} (a rate limit, or a refused token)\n  {rate_hint}"
            )))
        }
        (status, _, _) => {
            return Err(FetchError::Unreachable(format!("could not confirm which repository answers at {src}: https://{GITHUB_API}{path} answered {status}")))
        }
    };
    ASKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((key, answer.clone()));
    Ok(Some(answer))
}

fn hex_ok(s: &str, format: ObjectFormat) -> bool {
    s.len() == 2 * format.len() && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl<'a> Session<'a> {
    fn open(src: &'a GitSource) -> Result<Session<'a>, FetchError> {
        refuse_moved(src)?;
        // The spelling as written first; without a written `.git`, the
        // `.git` spelling when the plain one is not found.
        let spellings: &[bool] = if src.dot_git { &[true] } else { &[false, true] };
        let mut last = None;
        for &dot_git in spellings {
            match Session::open_as(src, dot_git) {
                Ok(s) => return Ok(s),
                Err(FetchError::NotFound(e)) => last = Some(FetchError::NotFound(e)),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| FetchError::NotFound(format!("{src}: not found"))))
    }

    fn open_as(src: &'a GitSource, dot_git: bool) -> Result<Session<'a>, FetchError> {
        let mut s = Session { src, dot_git, ssh: None, v2: false, caps: Vec::new(), format: ObjectFormat::Sha1, v0_refs: Vec::new() };
        let lines = match src.transport {
            Transport::Https => {
                let body = http::request(src, dot_git, "/info/refs?service=git-upload-pack", None, true).map_err(from_http)?;
                let mut r = PktReader::new(&body[..]);
                let mut first = r.lines_to_flush().map_err(remote)?;
                // A smart server starts with `# service=…` and a flush.
                if first.first().is_some_and(|l| l.starts_with(b"# service=")) {
                    first = r.lines_to_flush().map_err(remote)?;
                }
                first
            }
            Transport::Ssh => {
                let mut child = ssh::launch(src, dot_git).map_err(|e| FetchError::Unreachable(format!("cannot start ssh for {src}: {e}")))?;
                let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
                    return Err(FetchError::Unreachable("ssh started without pipes".to_string()));
                };
                let mut pipe = SshPipe { child, stdin, stdout };
                let lines = PktReader::new(&mut pipe.stdout).lines_to_flush();
                let lines = match lines {
                    Ok(l) => l,
                    Err(_) => {
                        let status = pipe.child.wait().ok();
                        return Err(FetchError::NotFound(format!(
                            "{src}: ssh ended without a git answer{}",
                            status.and_then(|s| s.code()).map(|c| format!(" (exit {c})")).unwrap_or_default()
                        )));
                    }
                };
                s.ssh = Some(pipe);
                lines
            }
        };
        if lines.first().is_some_and(|l| l == b"version 2") {
            s.v2 = true;
            s.caps = lines[1..].iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
        } else {
            for (i, l) in lines.iter().enumerate() {
                let (main, caps) = match l.iter().position(|b| *b == 0) {
                    Some(z) => (&l[..z], Some(&l[z + 1..])),
                    None => (&l[..], None),
                };
                if i == 0 {
                    if let Some(c) = caps {
                        s.caps = String::from_utf8_lossy(c).split(' ').map(str::to_string).collect();
                    }
                }
                let text = String::from_utf8_lossy(main);
                if let Some((oid, name)) = text.split_once(' ') {
                    s.v0_refs.push((name.to_string(), oid.to_string()));
                }
            }
        }
        s.format = match s.caps.iter().find_map(|c| c.strip_prefix("object-format=")) {
            None | Some("sha1") => ObjectFormat::Sha1,
            Some("sha256") => ObjectFormat::Sha256,
            Some(other) => return Err(remote(format!("{src}: unknown object format `{}`", pktline::shown(other.as_bytes())))),
        };
        Ok(s)
    }

    fn cap(&self, name: &str) -> Option<&str> {
        self.caps.iter().find_map(|c| if c == name { Some("") } else { c.strip_prefix(name).and_then(|r| r.strip_prefix('=')) })
    }

    /// Send one request and return the response stream.
    fn call(&mut self, req: &[u8]) -> Result<Box<dyn Read + '_>, FetchError> {
        match &mut self.ssh {
            Some(pipe) => {
                pipe.stdin.write_all(req).and_then(|_| pipe.stdin.flush()).map_err(|e| FetchError::Unreachable(format!("{}: {e}", self.src)))?;
                Ok(Box::new(&mut pipe.stdout))
            }
            None => {
                let body = http::request(self.src, self.dot_git, "/git-upload-pack", Some(("application/x-git-upload-pack-request", req)), self.v2)
                    .map_err(from_http)?;
                Ok(Box::new(std::io::Cursor::new(body)))
            }
        }
    }

    fn v2_command(&self, cmd: &str) -> Vec<u8> {
        let mut req = Vec::new();
        pktline::line(&mut req, &format!("command={cmd}\n"));
        pktline::line(&mut req, &format!("agent=almide/{}\n", env!("CARGO_PKG_VERSION")));
        if self.format != ObjectFormat::Sha1 {
            pktline::line(&mut req, &format!("object-format={}\n", self.format.name()));
        }
        pktline::delim(&mut req);
        req
    }

    fn refs(&mut self) -> Result<Refs, FetchError> {
        let mut raw: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
        if self.v2 {
            let mut req = self.v2_command("ls-refs");
            for l in ["peel\n", "symrefs\n", "ref-prefix HEAD\n", "ref-prefix refs/heads/\n", "ref-prefix refs/tags/\n"] {
                pktline::line(&mut req, l);
            }
            pktline::flush(&mut req);
            let src = self.src.to_string();
            let mut r = PktReader::new(self.call(&req)?);
            for l in r.lines_to_flush().map_err(remote)? {
                let text = String::from_utf8_lossy(&l).into_owned();
                if let Some(msg) = text.strip_prefix("ERR ") {
                    return Err(remote(format!("{src}: {}", pktline::shown(msg.as_bytes()))));
                }
                let mut parts = text.split(' ');
                let (Some(oid), Some(name)) = (parts.next(), parts.next()) else { continue };
                let mut peeled = None;
                let mut symref = None;
                for p in parts {
                    if let Some(x) = p.strip_prefix("peeled:") {
                        peeled = Some(x.to_string());
                    } else if let Some(x) = p.strip_prefix("symref-target:") {
                        symref = Some(x.to_string());
                    }
                }
                raw.push((name.to_string(), oid.to_string(), peeled, symref));
            }
        } else {
            for (name, oid) in &self.v0_refs {
                if let Some(base) = name.strip_suffix("^{}") {
                    if let Some(entry) = raw.iter_mut().find(|e| e.0 == base) {
                        entry.2 = Some(oid.clone());
                    }
                } else {
                    raw.push((name.clone(), oid.clone(), None, None));
                }
            }
        }
        let mut refs = Refs::default();
        for (name, oid, peeled, _) in raw {
            let commit = peeled.unwrap_or(oid);
            // A ref is listed only when its name prints as written and its
            // id is a hash of this repository's format.
            let printable = name.chars().all(|c| !c.is_control() && !c.is_whitespace() && !crate::git_source::is_bidi_control(c));
            let wanted = name == "HEAD" || name.starts_with("refs/heads/") || name.starts_with("refs/tags/");
            if printable && wanted && hex_ok(&commit, self.format) {
                refs.refs.push(RemoteRef { name, commit });
            }
        }
        Ok(refs)
    }

    fn fetch(&mut self, commit: &CommitId) -> Result<PackageTree, FetchError> {
        if commit.as_str().len() != 2 * self.format.len() {
            return Err(remote(format!("{}: commit {commit} is not a {} id, the repository's object format", self.src, self.format.name())));
        }
        let src = self.src.to_string();
        let mut req;
        if self.v2 {
            req = self.v2_command("fetch");
            let shallow = self.cap("fetch").is_some_and(|f| f.split(' ').any(|x| x == "shallow"));
            pktline::line(&mut req, "ofs-delta\n");
            pktline::line(&mut req, "no-progress\n");
            if shallow {
                pktline::line(&mut req, "deepen 1\n");
            }
            pktline::line(&mut req, &format!("want {commit}\n"));
            pktline::line(&mut req, "done\n");
            pktline::flush(&mut req);
        } else {
            let band = if self.cap("side-band-64k").is_some() {
                "side-band-64k"
            } else if self.cap("side-band").is_some() {
                "side-band"
            } else {
                return Err(remote(format!("{src}: the server does not offer side-band")));
            };
            let shallow = self.cap("shallow").is_some();
            let mut caps = format!("{band} ofs-delta no-progress agent=almide/{}", env!("CARGO_PKG_VERSION"));
            if shallow {
                caps.push_str(" shallow");
            }
            if self.format != ObjectFormat::Sha1 {
                caps.push_str(&format!(" object-format={}", self.format.name()));
            }
            req = Vec::new();
            pktline::line(&mut req, &format!("want {commit} {caps}\n"));
            if shallow {
                pktline::line(&mut req, "deepen 1\n");
            }
            pktline::flush(&mut req);
            pktline::line(&mut req, "done\n");
        }
        let objs = self.read_pack(&req, commit)?;
        objects::tree_of_commit(&objs, commit.as_str()).map_err(|e| match e {
            objects::TreeError::Remote(s) => remote(format!("{src}: {s}")),
            objects::TreeError::Format(f) => FetchError::Format(f),
        })
    }

    fn history_contains(&mut self, head: &CommitId, commit: &CommitId) -> Result<bool, FetchError> {
        let filters = self.v2 && self.cap("fetch").is_some_and(|f| f.split(' ').any(|x| x == "filter"));
        if !filters || head.as_str().len() != 2 * self.format.len() {
            return Err(remote(format!("{}: the server does not send a history without its files", self.src)));
        }
        let mut req = self.v2_command("fetch");
        for l in ["ofs-delta\n", "no-progress\n", "filter tree:0\n"] {
            pktline::line(&mut req, l);
        }
        pktline::line(&mut req, &format!("want {head}\n"));
        pktline::line(&mut req, "done\n");
        pktline::flush(&mut req);
        let objs = self.read_pack(&req, head)?;
        Ok(objects::reaches(&objs, head.as_str(), commit.as_str()))
    }

    fn read_pack(&mut self, req: &[u8], commit: &CommitId) -> Result<pack::Objects, FetchError> {
        let src = self.src.to_string();
        let v2 = self.v2;
        let format = self.format;
        let mut r = PktReader::new(self.call(req)?);
        let err_line = |d: &[u8]| d.strip_prefix(b"ERR ").map(|m| FetchError::NotFound(format!("{src}: the remote refused commit {commit}: {}", pktline::shown(m))));
        // Up to the pack: v2 sections before `packfile`, or v0 shallow
        // lines and the NAK.
        loop {
            match r.expect().map_err(remote)? {
                Pkt::Data(d) => {
                    if let Some(e) = err_line(&d) {
                        return Err(e);
                    }
                    let line = d.strip_suffix(b"\n").unwrap_or(&d);
                    if v2 && line == b"packfile" {
                        break;
                    }
                    if !v2 && (line == b"NAK" || line.starts_with(b"ACK ")) {
                        break;
                    }
                }
                Pkt::Flush | Pkt::Delim => {}
                Pkt::ResponseEnd => return Err(remote(format!("{src}: the response ended before the pack"))),
            }
        }
        let mut pack_bytes = Vec::new();
        loop {
            match r.next().map_err(remote)? {
                None | Some(Pkt::Flush) | Some(Pkt::ResponseEnd) => break,
                Some(Pkt::Delim) => return Err(remote(format!("{src}: a delimiter inside the pack"))),
                Some(Pkt::Data(d)) => match d.split_first() {
                    Some((1, data)) => {
                        pack_bytes.extend_from_slice(data);
                        if pack_bytes.len() > http::MAX_BODY {
                            return Err(remote(format!("{src}: a pack over {} bytes", http::MAX_BODY)));
                        }
                    }
                    Some((2, _)) => {}
                    Some((3, msg)) => return Err(remote(format!("{src}: the remote failed: {}", pktline::shown(msg)))),
                    _ => return Err(remote(format!("{src}: a malformed side-band packet"))),
                },
            }
        }
        pack::read(&pack_bytes, format).map_err(|e| remote(format!("{src}: {e}")))
    }
}

pub fn history_contains(src: &GitSource, head: &CommitId, commit: &CommitId) -> Result<bool, FetchError> {
    Session::open(src)?.history_contains(head, commit)
}

/// The branches and tags of `src` (and its default branch as `HEAD`).
pub fn list_refs(src: &GitSource) -> Result<Refs, FetchError> {
    Session::open(src)?.refs()
}

/// The package tree of `commit` in `src`, every object re-hashed, the tree
/// checked against the package format (D3).
pub fn fetch_commit(src: &GitSource, commit: &CommitId) -> Result<PackageTree, FetchError> {
    Session::open(src)?.fetch(commit)
}
