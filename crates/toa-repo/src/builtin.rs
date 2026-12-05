//! The built-in git: gitoxide, compiled into `toa` (docs/lines/tools.md 9). It reads
//! repositories and fetches objects. It does not commit, and does not compute the tree git would
//! store for a working directory (the second computation of sealing, 7.1 step 3.4): those answer
//! what the user's own git does, and need it.
//!
//! What it adds to gitoxide, so that it answers as the system git does:
//! - **The check of what is received** (7.3 step 4), equal to git's `fetch.fsckObjects`
//!   ([`toa_core::fsck`]). Objects are received into a quarantine directory inside the git
//!   directory, checked there, and moved into the repository only when every one passes.
//! - **The user's network settings:** `http.proxy`, `http.sslCAInfo` and `http.sslVerify` of the
//!   git configuration are read and given to the HTTP client, which gitoxide's `reqwest` back end
//!   does not do by itself.
//! - **Repositories it cannot read completely** (refs in the `reftable` format, partial clones)
//!   are refused with [`GitError::NeedsGit`], never taken for "not found".

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gix::bstr::ByteSlice;
use gix::ObjectId;
use toa_core::fsck;

use crate::git::{is_hex_id, safe_arg, Git, GitError, ListEntry, Result};

/// The built-in git.
pub struct BuiltinGit {
    /// Timeout of calls that use the network.
    pub network_timeout: Duration,
    /// The schemes fetching may use, `:` between them: `https:ssh` (7.3). Tests of local fetching
    /// widen it; the tool never does.
    pub allow_protocol: String,
    /// Read only each repository's own configuration, not the user's or the system's (tests).
    pub isolated: bool,
}

impl Default for BuiltinGit {
    fn default() -> Self {
        Self::new()
    }
}

/// An error with its causes, as one line.
fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        let t = c.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        cur = c.source();
    }
    out
}

fn failed(what: &str, e: impl std::fmt::Display) -> GitError {
    GitError::Failed { command: format!("{what} (built-in git)"), code: None, stderr: e.to_string() }
}

fn oid(s: &str) -> Result<ObjectId> {
    if !is_hex_id(s) {
        return Err(GitError::BadArgument(format!("{s:?} is not an object id")));
    }
    ObjectId::from_hex(s.as_bytes()).map_err(|e| GitError::BadArgument(e.to_string()))
}

/// The settings of a git configuration file that matter here, read without gitoxide: whether
/// refs are kept as `reftable`, and whether the repository is a partial clone.
fn unreadable_kind(git_dir: &Path) -> Option<&'static str> {
    if git_dir.join("reftable").is_dir() {
        return Some("its refs are kept in the reftable format");
    }
    let mut dirs = vec![git_dir.to_path_buf()];
    if let Ok(common) = std::fs::read_to_string(git_dir.join("commondir")) {
        let c = PathBuf::from(common.trim());
        dirs.push(if c.is_absolute() { c } else { git_dir.join(c) });
    }
    for d in dirs {
        if d.join("reftable").is_dir() {
            return Some("its refs are kept in the reftable format");
        }
        let Ok(text) = std::fs::read_to_string(d.join("config")) else { continue };
        let mut section = String::new();
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                section = l
                    .trim_matches(|c| c == '[' || c == ']')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                continue;
            }
            let Some((k, v)) = l.split_once('=') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().trim_matches('"').to_ascii_lowercase());
            match (section.as_str(), k.as_str()) {
                ("extensions", "refstorage") if v == "reftable" => {
                    return Some("its refs are kept in the reftable format")
                }
                ("extensions", "partialclone") if !v.is_empty() => return Some("it is a partial clone"),
                ("remote", "promisor") if v == "true" => return Some("it is a partial clone"),
                _ => {}
            }
        }
    }
    None
}

static QUARANTINE: AtomicU64 = AtomicU64::new(0);

impl BuiltinGit {
    pub fn new() -> Self {
        BuiltinGit { network_timeout: Duration::from_secs(300), allow_protocol: "https:ssh".into(), isolated: false }
    }

    fn open_options(&self) -> gix::open::Options {
        if self.isolated {
            gix::open::Options::isolated()
        } else {
            gix::open::Options::default()
        }
    }

    /// The repository that holds `dir`, refused when gitoxide cannot read it completely.
    fn open(&self, dir: &Path) -> Result<gix::Repository> {
        let (path, _) = gix::discover::upwards(dir).map_err(|e| failed("open", e))?;
        let (git_dir, _) = path.into_repository_and_work_tree_directories();
        let git_dir = if git_dir.is_absolute() { git_dir } else { std::path::absolute(&git_dir)? };
        if let Some(why) = unreadable_kind(&git_dir) {
            return Err(GitError::NeedsGit(format!("{}: {why}", git_dir.display())));
        }
        let isolated = self.isolated;
        gix::ThreadSafeRepository::discover_opts(dir, Default::default(), move |o, _| {
            if isolated {
                gix::open::Options::isolated()
            } else {
                o
            }
        })
        .map(|r| r.to_thread_local())
        .map_err(|e| failed("open", e))
    }

    fn raw(&self, repo: &gix::Repository, id: ObjectId) -> Result<Option<(gix::object::Kind, Vec<u8>)>> {
        match repo.try_find_object(id) {
            Ok(Some(o)) => Ok(Some((o.kind, o.data.clone()))),
            Ok(None) => Ok(None),
            Err(e) => Err(failed("read", e)),
        }
    }

    fn commit(&self, repo: &gix::Repository, id: ObjectId) -> Result<Option<fsck::Commit>> {
        match self.raw(repo, id)? {
            Some((gix::object::Kind::Commit, data)) => fsck::check_commit(&data, 2 * id.as_slice().len())
                .map(Some)
                .map_err(|p| GitError::Unreadable(format!("commit {id}: {}", p.join("; ")))),
            _ => Ok(None),
        }
    }

    /// An object peeled through tags to one of `kind`.
    fn peel(&self, repo: &gix::Repository, mut id: ObjectId, kind: gix::object::Kind) -> Result<Option<ObjectId>> {
        for _ in 0..16 {
            match self.raw(repo, id)? {
                Some((k, _)) if k == kind => return Ok(Some(id)),
                Some((gix::object::Kind::Tag, data)) => {
                    let Ok((target, _)) = fsck::check_tag(&data, 2 * id.as_slice().len()) else { return Ok(None) };
                    id = oid(&target)?;
                }
                Some((gix::object::Kind::Commit, data)) if kind == gix::object::Kind::Tree => {
                    let Ok(c) = fsck::check_commit(&data, 2 * id.as_slice().len()) else { return Ok(None) };
                    id = oid(&c.tree)?;
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// A ref by its full name, followed through symbolic refs, unpeeled.
    fn reference(&self, repo: &gix::Repository, name: &str) -> Result<Option<ObjectId>> {
        match repo.try_find_reference(name) {
            Ok(Some(mut r)) => Ok(r.follow_to_object().ok().map(|i| i.detach())),
            Ok(None) => Ok(None),
            Err(_) => Ok(None),
        }
    }

    /// A revision as `git rev-parse` reads the forms `toa` uses: an object id, `HEAD`, a ref by
    /// its full or short name, followed by `~N`, `^`, `^N` and `^{commit}`.
    fn revision(&self, repo: &gix::Repository, rev: &str) -> Result<Option<ObjectId>> {
        let base_end = rev.find(['~', '^']).unwrap_or(rev.len());
        let (base, mut ops) = (&rev[..base_end], &rev[base_end..]);
        let mut id = if is_hex_id(base) {
            let i = oid(base)?;
            if repo.has_object(i) {
                i
            } else {
                return Ok(None);
            }
        } else {
            let mut found = None;
            let candidates = if base == "HEAD" {
                vec!["HEAD".to_string()]
            } else {
                vec![
                    base.to_string(),
                    format!("refs/{base}"),
                    format!("refs/tags/{base}"),
                    format!("refs/heads/{base}"),
                    format!("refs/remotes/{base}"),
                    format!("refs/remotes/{base}/HEAD"),
                ]
            };
            for c in candidates {
                if c != "HEAD" && !c.starts_with("refs/") {
                    continue;
                }
                if let Some(i) = self.reference(repo, &c)? {
                    found = Some(i);
                    break;
                }
            }
            match found {
                Some(i) => i,
                None => return Ok(None),
            }
        };
        while !ops.is_empty() {
            if let Some(rest) = ops.strip_prefix("^{commit}") {
                let Some(c) = self.peel(repo, id, gix::object::Kind::Commit)? else { return Ok(None) };
                id = c;
                ops = rest;
                continue;
            }
            let op = ops.as_bytes()[0];
            let digits = ops[1..].bytes().take_while(u8::is_ascii_digit).count();
            let n: usize =
                if digits == 0 { 1 } else { ops[1..=digits].parse().map_err(|_| GitError::BadArgument(rev.into()))? };
            ops = &ops[1 + digits..];
            let Some(c) = self.peel(repo, id, gix::object::Kind::Commit)? else { return Ok(None) };
            id = c;
            if op == b'~' {
                for _ in 0..n {
                    let Some(c) = self.commit(repo, id)? else { return Ok(None) };
                    let Some(p) = c.parents.first() else { return Ok(None) };
                    id = oid(p)?;
                }
            } else if n > 0 {
                let Some(c) = self.commit(repo, id)? else { return Ok(None) };
                let Some(p) = c.parents.get(n - 1) else { return Ok(None) };
                id = oid(p)?;
            }
        }
        Ok(Some(id))
    }

    fn tree_entries(&self, repo: &gix::Repository, id: ObjectId) -> Result<Vec<(u32, Vec<u8>, ObjectId)>> {
        let Some((gix::object::Kind::Tree, data)) = self.raw(repo, id)? else {
            return Err(failed("ls-tree", format!("not a tree: {id}")));
        };
        let len = id.as_slice().len();
        let entries = fsck::parse_tree(&data, len).ok_or_else(|| failed("ls-tree", format!("corrupt tree {id}")))?;
        let mut out = Vec::new();
        for e in entries {
            if e.name.is_empty() {
                return Err(failed("ls-tree", format!("empty filename in tree entry of {id}")));
            }
            out.push((e.canonical_mode(), e.name.to_vec(), ObjectId::from_bytes_or_panic(e.id)));
        }
        Ok(out)
    }

    /// The listing of a tree, as `ls-tree -r -t` gives it (depth first, in the order of the
    /// trees), without recursion: a tree of any depth from a repository not trusted cannot run the
    /// stack out (chapter 11).
    fn walk(
        &self,
        repo: &gix::Repository,
        tree: ObjectId,
        prefix: &[u8],
        max: usize,
        out: &mut Vec<ListEntry>,
    ) -> Result<()> {
        type Level = (Vec<(u32, Vec<u8>, ObjectId)>, usize, Vec<u8>);
        let mut stack: Vec<Level> = vec![(self.tree_entries(repo, tree)?, 0, prefix.to_vec())];
        while let Some(top) = stack.last_mut() {
            if top.1 >= top.0.len() {
                stack.pop();
                continue;
            }
            let (mode, name, id) = top.0[top.1].clone();
            top.1 += 1;
            if out.len() >= max {
                return Err(GitError::TooLarge(format!("the listing has more than {max} entries")));
            }
            let mut path = top.2.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(&name);
            let kind = match mode {
                0o040000 => "tree",
                0o160000 => "commit",
                _ => "blob",
            };
            let size = if kind == "blob" {
                let h = repo.try_find_header(id).map_err(|e| failed("ls-tree", e))?;
                Some(h.ok_or_else(|| failed("ls-tree", format!("could not get object info about {id}")))?.size())
            } else {
                None
            };
            let (p, utf8) = match std::str::from_utf8(&path) {
                Ok(s) => (s.to_string(), true),
                Err(_) => (String::from_utf8_lossy(&path).into_owned(), false),
            };
            out.push(ListEntry {
                mode: format!("{mode:06o}"),
                kind: kind.into(),
                id: id.to_string(),
                size,
                path: p,
                utf8,
            });
            if kind == "tree" {
                let entries = self.tree_entries(repo, id)?;
                stack.push((entries, 0, path));
            }
        }
        Ok(())
    }

    fn scheme_allowed(&self, address: &str) -> bool {
        let scheme = match address.split_once("://") {
            Some((s, _)) => s.to_ascii_lowercase(),
            None if address.contains(':') && !Path::new(address).is_absolute() => "ssh".into(),
            None => "file".into(),
        };
        self.allow_protocol.split(':').any(|a| a == scheme)
    }
}

/// A setting of the user's that the HTTP client could not take.
#[derive(Debug)]
struct Setting(String);

impl std::fmt::Display for Setting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Setting {}

/// The user's git settings for HTTP, read from their configuration (9.4: gitoxide's `reqwest`
/// back end does not read them itself).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpSettings {
    /// `http.proxy`: `Some("")` turns proxies off.
    pub proxy: Option<String>,
    /// `http.sslCAInfo`: the only certificates trusted, as with git built on OpenSSL.
    pub ca_info: Option<PathBuf>,
    /// `http.sslVerify`.
    pub verify: bool,
}

impl HttpSettings {
    pub fn read(repo: &gix::Repository) -> Self {
        let c = repo.config_snapshot();
        HttpSettings {
            proxy: c.string("http.proxy").map(|s| s.to_str_lossy().into_owned()),
            ca_info: c.string("http.sslCAInfo").map(|s| PathBuf::from(s.to_str_lossy().into_owned())),
            verify: c.boolean("http.sslVerify").unwrap_or(true),
        }
    }

    /// The options of gitoxide's HTTP transport: no redirects (7.3), and the client configured
    /// with these settings.
    fn transport_options(&self, deadline: Instant) -> gix::protocol::transport::client::blocking_io::http::Options {
        use gix::protocol::transport::client::blocking_io::http;
        // the TLS of the client: rustls with ring, set once for the process (another call, or
        // another library, may have set it already, which is as good)
        let _ = rustls::crypto::ring::default_provider().install_default();
        let settings = self.clone();
        let configure =
            move |mut b: reqwest::blocking::ClientBuilder| -> gix::error::Result<reqwest::blocking::ClientBuilder> {
                use gix::error::ErrorExt;
                let err = |m: String| Setting(m).raise();
                match settings.proxy.as_deref() {
                    Some("") => b = b.no_proxy(),
                    Some(p) => b = b.proxy(reqwest::Proxy::all(p).map_err(|e| err(format!("http.proxy {p}: {e}")))?),
                    None => {}
                }
                if let Some(ca) = &settings.ca_info {
                    let pem = std::fs::read(ca).map_err(|e| err(format!("http.sslCAInfo {}: {e}", ca.display())))?;
                    let certs = reqwest::Certificate::from_pem_bundle(&pem)
                        .map_err(|e| err(format!("http.sslCAInfo {}: {e}", ca.display())))?;
                    b = b.tls_certs_only(certs);
                }
                if !settings.verify {
                    b = b.danger_accept_invalid_certs(true);
                }
                Ok(b.timeout(remaining(deadline)?))
            };
        let request = move |r: &mut reqwest::blocking::Request| {
            *r.timeout_mut() = Some(remaining(deadline)?);
            Ok(())
        };
        let backend = http::reqwest::Options {
            configure_client: Some(Box::new(configure)),
            configure_request: Some(Box::new(request)),
        };
        http::Options {
            follow_redirects: http::options::FollowRedirects::None,
            connect_timeout: Some(deadline.saturating_duration_since(Instant::now())),
            backend: Some(Arc::new(std::sync::Mutex::new(backend))),
            ..Default::default()
        }
    }
}

impl Git for BuiltinGit {
    fn toplevel(&self, dir: &Path) -> Result<Option<PathBuf>> {
        let Ok((path, _)) = gix::discover::upwards(dir) else { return Ok(None) };
        let (git_dir, work) = path.into_repository_and_work_tree_directories();
        if let Some(why) = unreadable_kind(&std::path::absolute(&git_dir)?) {
            return Err(GitError::NeedsGit(why.into()));
        }
        Ok(match work {
            Some(w) => Some(std::path::absolute(w)?),
            None => None,
        })
    }

    fn git_dir(&self, dir: &Path) -> Result<PathBuf> {
        let (path, _) = gix::discover::upwards(dir).map_err(|e| failed("rev-parse --absolute-git-dir", e))?;
        let (git_dir, _) = path.into_repository_and_work_tree_directories();
        Ok(std::path::absolute(git_dir)?)
    }

    fn object_format(&self, repo: &Path) -> Result<String> {
        let r = self.open(repo)?;
        Ok(match r.object_hash() {
            gix::hash::Kind::Sha1 => "sha1".into(),
            #[allow(unreachable_patterns)]
            other => other.to_string(),
        })
    }

    fn resolve_commit(&self, repo: &Path, rev: &str) -> Result<Option<String>> {
        let rev = safe_arg(rev)?;
        let r = self.open(repo)?;
        let Some(id) = self.revision(&r, rev)? else { return Ok(None) };
        Ok(self.peel(&r, id, gix::object::Kind::Commit)?.map(|i| i.to_string()))
    }

    fn object_at(&self, repo: &Path, commit: &str, path: &str) -> Result<Option<String>> {
        if !is_hex_id(commit) {
            return Err(GitError::BadArgument(format!("{commit:?} is not a commit id")));
        }
        if path.is_empty() || path.chars().any(char::is_control) {
            return Err(GitError::BadArgument(format!("{path:?}")));
        }
        let r = self.open(repo)?;
        let Some(mut id) = self.peel(&r, oid(commit)?, gix::object::Kind::Tree)? else { return Ok(None) };
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let Ok(entries) = self.tree_entries(&r, id) else { return Ok(None) };
            match entries.into_iter().find(|(_, n, _)| n == part.as_bytes()) {
                Some((_, _, i)) => id = i,
                None => return Ok(None),
            }
        }
        Ok(Some(id.to_string()))
    }

    fn is_ancestor(&self, repo: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
        let (a, d) = (safe_arg(ancestor)?, safe_arg(descendant)?);
        let r = self.open(repo)?;
        let (Some(a), Some(d)) = (self.revision(&r, a)?, self.revision(&r, d)?) else {
            return Err(failed("merge-base --is-ancestor", "not a valid commit name"));
        };
        let (Some(a), Some(d)) =
            (self.peel(&r, a, gix::object::Kind::Commit)?, self.peel(&r, d, gix::object::Kind::Commit)?)
        else {
            return Err(failed("merge-base --is-ancestor", "not a commit"));
        };
        let mut seen = BTreeSet::new();
        let mut todo = vec![d];
        while let Some(c) = todo.pop() {
            if c == a {
                return Ok(true);
            }
            if !seen.insert(c) {
                continue;
            }
            if let Some(commit) = self.commit(&r, c)? {
                for p in commit.parents {
                    todo.push(oid(&p)?);
                }
            }
        }
        Ok(false)
    }

    fn list_tree(&self, repo: &Path, tree_ish: &str, max_entries: usize) -> Result<Vec<ListEntry>> {
        let t = safe_arg(tree_ish)?;
        let r = self.open(repo)?;
        let Some(id) = self.revision(&r, t)? else { return Err(failed("ls-tree", format!("not a tree object: {t}"))) };
        let Some(tree) = self.peel(&r, id, gix::object::Kind::Tree)? else {
            return Err(failed("ls-tree", format!("not a tree object: {t}")));
        };
        let mut out = Vec::new();
        self.walk(&r, tree, b"", max_entries, &mut out)?;
        Ok(out)
    }

    fn object_size(&self, repo: &Path, id: &str) -> Result<Option<u64>> {
        let i = oid(id)?;
        let r = self.open(repo)?;
        Ok(r.try_find_header(i).map_err(|e| failed("cat-file", e))?.map(|h| h.size()))
    }

    fn read_blob(&self, repo: &Path, id: &str, max: u64) -> Result<Vec<u8>> {
        let i = oid(id)?;
        let r = self.open(repo)?;
        let Some(h) = r.try_find_header(i).map_err(|e| failed("cat-file", e))? else {
            return Err(GitError::Failed { command: format!("cat-file {id}"), code: None, stderr: "missing".into() });
        };
        if h.kind() != gix::object::Kind::Blob {
            return Err(GitError::Unreadable(format!("{id} is a {}, not a blob", h.kind())));
        }
        if h.size() > max {
            return Err(GitError::TooLarge(format!("blob {id} has {} bytes, more than {max}", h.size())));
        }
        Ok(self.raw(&r, i)?.map(|(_, d)| d).unwrap_or_default())
    }

    fn tree_of_dir(&self, _root: &Path, _rel: &str) -> Result<crate::git::DirTree> {
        Err(GitError::NeedsGit("the tree the user's git would store for a directory (7.1, step 3.4)".into()))
    }

    fn init_bare(&self, dir: &Path) -> Result<()> {
        gix::init_bare(dir).map(|_| ()).map_err(|e| failed("init --bare", e))
    }

    fn fetch(&self, repo: &Path, address: &str, wants: &[&str], depth: crate::git::Depth) -> Result<()> {
        if address.is_empty() || address.starts_with('-') {
            return Err(GitError::BadArgument(format!("{address:?}")));
        }
        if !self.scheme_allowed(address) {
            return Err(failed("fetch", format!("the protocol of {address} is not allowed ({})", self.allow_protocol)));
        }
        let mut specs = Vec::new();
        let mut branch_refs = Vec::new();
        for w in wants {
            if is_hex_id(w) {
                specs.push(w.to_string());
            } else if let Some((b, dst)) = w.strip_prefix("refs/heads/").and_then(|x| x.split_once(':')) {
                let dst_ok = dst.strip_prefix("refs/toa/").is_some_and(|d| {
                    !d.is_empty() && d.split('/').all(|p| toa_core::tree::component_problem(p, false).is_none())
                });
                if toa_core::source::branch_problem(b).is_some() || !dst_ok {
                    return Err(GitError::BadArgument(format!("{w:?}")));
                }
                specs.push(format!("+refs/heads/{b}:{dst}"));
                branch_refs.push(dst.to_string());
            } else {
                return Err(GitError::BadArgument(format!("{w:?}")));
            }
        }
        let target = self.open(repo)?;
        let git_dir = std::path::absolute(target.git_dir())?;
        let objects = std::path::absolute(target.objects.store_ref().path())?;
        let n = QUARANTINE.fetch_add(1, Ordering::SeqCst);
        let q = git_dir.join(format!("toa-incoming-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&q);
        let result = self.fetch_into(&target, &objects, &q, address, &specs, &branch_refs, wants, depth);
        let _ = std::fs::remove_dir_all(&q);
        result
    }
}

fn remaining(deadline: Instant) -> gix::error::Result<Duration> {
    use gix::error::ErrorExt;
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Setting("network timeout".into()).raise());
    }
    Ok(left)
}

struct SshProcess {
    child: std::process::Child,
    watchdog: crate::git::Watchdog,
}

impl Drop for SshProcess {
    fn drop(&mut self) {
        crate::proc::kill_tree(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

type SshTransport = Box<dyn gix::protocol::transport::client::blocking_io::Transport + Send>;
type SshStderr = std::thread::JoinHandle<Vec<u8>>;

/// Own the SSH process for this fetch, including the optional client capability probe.
/// Gitoxide's ordinary SSH transport owns its child privately and cannot interrupt its handshake.
fn ssh_transport(
    repo: &gix::Repository,
    url: gix::Url,
    version: gix::protocol::transport::Protocol,
    deadline: Instant,
) -> std::result::Result<(SshTransport, SshProcess, SshStderr), String> {
    use gix::protocol::transport::client::{blocking_io::ssh::ProgramKind, git};
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut options = repo.ssh_connect_options().map_err(|e| chain(&e))?;
    if options.command.as_ref().is_none_or(|cmd| cmd.is_empty())
        && !crate::git::ssh_set_by_user()
        && options.kind.is_none_or(|k| k == ProgramKind::Ssh)
    {
        options.command = Some(crate::git::SSH_COMMAND.into());
        options.disallow_shell = false;
        options.kind.get_or_insert(ProgramKind::Ssh);
    }
    let executable = options.ssh_command();
    let mut kind = options.kind.unwrap_or_else(|| ProgramKind::from(executable));
    if options.kind.is_none() && kind == ProgramKind::Simple {
        let host = match url.host_as_argument() {
            gix::url::ArgumentSafety::Usable(host) => host,
            _ => return Err("SSH host is not safe as an argument".into()),
        };
        let mut probe = gix::command::prepare(executable).command_may_be_shell_script().arg("-G").arg(host);
        if options.disallow_shell {
            probe.use_shell = false;
        }
        let mut probe: Command = probe.try_into().map_err(|e: gix::Error| chain(&e))?;
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut probe, 0);
        remaining(deadline).map_err(|e| chain(&e))?;
        if let Ok(child) = probe.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            let left = deadline.saturating_duration_since(Instant::now());
            let (status, _, _, timed_out) = crate::git::wait_with_timeout(child, left).map_err(|e| e.to_string())?;
            if timed_out {
                return Err("SSH client probe timed out".into());
            }
            if status.success() {
                kind = ProgramKind::Ssh;
            }
        }
    }
    let path = gix::url::expand_path::for_shell(url.path.clone());
    if path.trim().first() == Some(&b'-') {
        return Err("SSH repository path could be an option".into());
    }
    let mut prepare = gix::command::prepare(executable).command_may_be_shell_script();
    if options.disallow_shell {
        prepare.use_shell = false;
    }
    match kind {
        ProgramKind::Ssh => {
            if version != gix::protocol::transport::Protocol::V1 {
                prepare = prepare
                    .args(["-o", "SendEnv=GIT_PROTOCOL"])
                    .env("GIT_PROTOCOL", format!("version={}", version as usize));
            }
            if let Some(port) = url.port {
                prepare = prepare.arg(format!("-p{port}"));
            }
        }
        ProgramKind::Plink | ProgramKind::Putty | ProgramKind::TortoisePlink => {
            if kind == ProgramKind::TortoisePlink {
                prepare = prepare.arg("-batch");
            }
            if let Some(port) = url.port {
                prepare = prepare.arg("-P").arg(port.to_string());
            }
        }
        ProgramKind::Simple if url.port.is_some() => return Err("simple SSH client does not support a port".into()),
        ProgramKind::Simple => {}
    }
    use gix::url::ArgumentSafety::{Absent, Dangerous, Usable};
    let host = match (url.user_as_argument(), url.host_as_argument()) {
        (Usable(user), Usable(host) | Dangerous(host)) => format!("{user}@{host}"),
        (Absent, Usable(host)) => host.to_string(),
        _ => return Err("SSH user or host is not safe as an argument".into()),
    };
    let prepare = prepare
        .arg(host)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .arg("git-upload-pack")
        .arg(gix::quote::single(path.as_ref()).to_os_str_lossy().into_owned());
    let mut cmd: Command = prepare.try_into().map_err(|e: gix::Error| chain(&e))?;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    remaining(deadline).map_err(|e| chain(&e))?;
    let child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("SSH: {e}"))?;
    let watchdog = crate::git::Watchdog::start(&child, deadline.saturating_duration_since(Instant::now()));
    let mut scope = SshProcess { child, watchdog };
    let stdout = scope.child.stdout.take().expect("piped");
    let stdin = scope.child.stdin.take().expect("piped");
    let mut stderr = scope.child.stderr.take().expect("piped");
    let stderr = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.by_ref().take(64 * 1024).read_to_end(&mut text);
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        text
    });
    let conn = git::blocking_io::Connection::new(
        stdout,
        stdin,
        version,
        path,
        None::<(&str, _)>,
        git::ConnectMode::Process,
        false,
    );
    Ok((Box::new(conn), scope, stderr))
}

impl BuiltinGit {
    #[allow(clippy::too_many_arguments)]
    fn fetch_into(
        &self,
        target: &gix::Repository,
        objects: &Path,
        q: &Path,
        address: &str,
        specs: &[String],
        branch_refs: &[String],
        wants: &[&str],
        depth: crate::git::Depth,
    ) -> Result<()> {
        let shallow = depth == crate::git::Depth::Latest;
        // 1. receive into the quarantine; it sees the objects the repository has
        gix::init_bare(q).map_err(|e| failed("fetch", e))?;
        std::fs::create_dir_all(q.join("objects/info"))?;
        std::fs::write(
            q.join("objects/info/alternates"),
            format!("{}\n", objects.to_string_lossy().replace('\\', "/")),
        )?;
        // where the history of the repository stops, so that the other side sends what is behind
        // it: the commits it has are not all it has behind them
        let target_shallow = target.git_dir().join("shallow");
        let was_shallow = target_shallow.is_file();
        if was_shallow {
            std::fs::copy(&target_shallow, q.join("shallow"))?;
        }
        let qrepo = gix::open_opts(q, self.open_options()).map_err(|e| failed("fetch", e))?;
        let config = if self.isolated { &qrepo } else { target };
        let settings = HttpSettings::read(config);
        // the address as given: the built-in git rewrites nothing (2.5: only allowed hosts)
        let remote = qrepo
            .remote_at_without_url_rewrite(address)
            .map_err(|e| failed("fetch", e))?
            .with_fetch_tags(gix::remote::fetch::Tags::None)
            .with_refspecs(specs.iter().map(String::as_str), gix::remote::Direction::Fetch)
            .map_err(|e| failed("fetch", e))?;
        let interrupt = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + self.network_timeout;
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let flag = interrupt.clone();
        let timer = std::thread::spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                done_rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                flag.store(true, Ordering::SeqCst);
            }
        });

        let mut helper = None;
        let mut ssh_stderr = None;
        let received = (|| -> std::result::Result<(), String> {
            use gix::remote::Direction::Fetch;
            remaining(deadline).map_err(|e| chain(&e))?;
            let conn = if address.starts_with("ssh://") {
                let (url, version) = remote.sanitized_url_and_version(Fetch).map_err(|e| chain(&e))?;
                let (transport, process, stderr) = ssh_transport(target, url, version, deadline)?;
                helper = Some(process);
                ssh_stderr = Some(stderr);
                remote.to_connection_with_transport(transport)
            } else {
                remote.connect(Fetch).map_err(|e| chain(&e))?
            };
            remaining(deadline).map_err(|e| chain(&e))?;
            let conn = conn.with_credentials(|_| Ok(None));
            let conn = if address.starts_with("http://") || address.starts_with("https://") {
                conn.with_transport_options(Box::new(settings.transport_options(deadline)))
            } else {
                conn
            };
            let mut prepare = conn.prepare_fetch(gix::progress::Discard, Default::default()).map_err(|e| chain(&e))?;
            match depth {
                crate::git::Depth::Latest => {
                    prepare =
                        prepare.with_shallow(gix::remote::fetch::Shallow::DepthAtRemote(1.try_into().expect("one")));
                }
                // the whole history now: only the fallback to the whole library (7.3)
                crate::git::Depth::Whole if was_shallow => {
                    prepare = prepare.with_shallow(gix::remote::fetch::Shallow::undo());
                }
                _ => {}
            }
            prepare.receive(gix::progress::Discard, &interrupt).map(|_| ()).map_err(|e| chain(&e))
        })();
        let _ = done_tx.send(());
        let _ = timer.join();
        let expired = Instant::now() >= deadline
            || interrupt.load(Ordering::SeqCst)
            || helper.as_ref().is_some_and(|p| p.watchdog.fired());
        drop(helper);
        if expired {
            return Err(GitError::TimedOut(format!("fetch {address}")));
        }
        received.map_err(|mut e| {
            if let Some(stderr) = ssh_stderr.filter(|t| t.is_finished()) {
                if let Ok(err) = stderr.join() {
                    let err = String::from_utf8_lossy(&err);
                    if !err.trim().is_empty() {
                        let _ = write!(e, ": {}", err.trim());
                    }
                }
            }
            failed(&format!("fetch {address}"), e)
        })?;

        // 2. the check of what was received (7.3 step 4): everything the wants reach, down to
        // what the repository had already
        let qrepo = gix::open_opts(q, self.open_options()).map_err(|e| failed("fetch", e))?;
        let mut todo: Vec<ObjectId> = Vec::new();
        for w in wants {
            if is_hex_id(w) {
                todo.push(oid(w)?);
            }
        }
        for b in branch_refs {
            match self.reference(&qrepo, b)? {
                Some(i) => todo.push(i),
                None => return Err(failed(&format!("fetch {address}"), format!("{b} was not received"))),
            }
        }
        let len = target.object_hash().len_in_bytes();
        let mut seen = BTreeSet::new();
        let mut problems = Vec::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) || target.has_object(id) {
                continue;
            }
            // a blob is there or not by its header: never inflated into memory to be checked
            // (Gemini R8-32); only trees, commits and tags are read
            match qrepo.try_find_header(id).map_err(|e| failed("fetch", e))? {
                None => {
                    problems.push(format!("missing object {id}"));
                    continue;
                }
                Some(h) if h.kind() == gix::object::Kind::Blob => continue,
                Some(_) => {}
            }
            let Some((kind, data)) = self.raw(&qrepo, id)? else {
                problems.push(format!("missing object {id}"));
                continue;
            };
            match kind {
                gix::object::Kind::Tree => {
                    for p in fsck::check_tree(&data, len) {
                        problems.push(format!("{id}: {p}"));
                    }
                    if let Some(entries) = fsck::parse_tree(&data, len) {
                        for e in entries.iter().filter(|e| !e.is_gitlink()) {
                            todo.push(ObjectId::from_bytes_or_panic(e.id));
                        }
                    }
                }
                gix::object::Kind::Commit => match fsck::check_commit(&data, 2 * len) {
                    Ok(c) => {
                        todo.push(oid(&c.tree)?);
                        if !shallow {
                            for p in c.parents {
                                todo.push(oid(&p)?);
                            }
                        }
                    }
                    Err(ps) => problems.extend(ps.into_iter().map(|p| format!("{id}: {p}"))),
                },
                gix::object::Kind::Tag => match fsck::check_tag(&data, 2 * len) {
                    Ok((o, _)) => todo.push(oid(&o)?),
                    Err(ps) => problems.extend(ps.into_iter().map(|p| format!("{id}: {p}"))),
                },
                gix::object::Kind::Blob => {}
            }
        }
        // every object the quarantine holds, not only those the wants reach: the packs are moved
        // into the repository whole, so none enters it unchecked (7.3 step 4); blobs need no
        // reading, only their kind
        let _ = std::fs::remove_file(q.join("objects/info/alternates"));
        let alone = gix::open_opts(q, self.open_options()).map_err(|e| failed("fetch", e))?;
        for id in alone.objects.iter().map_err(|e| failed("fetch", e))? {
            let id = id.map_err(|e| failed("fetch", e))?;
            if seen.contains(&id) {
                continue;
            }
            let header = alone.find_header(id).map_err(|e| failed("fetch", e))?;
            if header.kind() == gix::object::Kind::Blob {
                continue;
            }
            let Some((kind, data)) = self.raw(&alone, id)? else { continue };
            let found: Vec<String> = match kind {
                gix::object::Kind::Tree => fsck::check_tree(&data, len),
                gix::object::Kind::Commit => fsck::check_commit(&data, 2 * len).err().unwrap_or_default(),
                gix::object::Kind::Tag => fsck::check_tag(&data, 2 * len).err().unwrap_or_default(),
                gix::object::Kind::Blob => Vec::new(),
            };
            problems.extend(found.into_iter().map(|p| format!("{id}: {p}")));
        }
        if !problems.is_empty() {
            problems.truncate(20);
            return Err(GitError::Failed {
                command: format!("fetch {address} (built-in git)"),
                code: None,
                stderr: format!("fatal: the objects received fail the check of 7.3 step 4: {}", problems.join("; ")),
            });
        }

        // 3. into the repository: packs and loose objects, the shallow boundary, the refs
        let qobjects = q.join("objects");
        for entry in std::fs::read_dir(&qobjects)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "info" || !entry.file_type()?.is_dir() {
                continue;
            }
            let dst_dir = objects.join(&name);
            std::fs::create_dir_all(&dst_dir)?;
            let mut files: Vec<_> = std::fs::read_dir(entry.path())?.flatten().collect();
            // a pack before its index, so that no index points to a missing pack
            files.sort_by_key(|f| f.file_name().to_string_lossy().ends_with(".idx"));
            for f in files {
                let dst = dst_dir.join(f.file_name());
                if !dst.exists() {
                    std::fs::rename(f.path(), &dst).or_else(|_| std::fs::copy(f.path(), &dst).map(|_| ()))?;
                }
            }
        }
        // the shallow boundary: the repository is shared by the libraries read, so a commit stays
        // on it while a parent of it is missing, whatever this fetch did with the others' (7.3)
        let file = target.git_dir().join("shallow");
        let mut all: BTreeSet<String> =
            std::fs::read_to_string(&file).unwrap_or_default().lines().map(str::to_string).collect();
        all.extend(std::fs::read_to_string(q.join("shallow")).unwrap_or_default().lines().map(str::to_string));
        all.retain(|l| !l.is_empty());
        if !all.is_empty() {
            let now = gix::open_opts(target.git_dir(), self.open_options()).map_err(|e| failed("fetch", e))?;
            let mut keep = BTreeSet::new();
            for l in all {
                let Ok(id) = oid(&l) else { continue };
                let lacks_a_parent = match self.raw(&now, id)? {
                    Some((gix::object::Kind::Commit, data)) => match fsck::check_commit(&data, 2 * len) {
                        Ok(c) => c.parents.iter().any(|p| oid(p).map_or(true, |p| !now.has_object(p))),
                        Err(_) => true,
                    },
                    _ => true,
                };
                if lacks_a_parent {
                    keep.insert(l);
                }
            }
            if keep.is_empty() {
                let _ = std::fs::remove_file(&file);
            } else {
                let text: String = keep.into_iter().map(|l| l + "\n").collect();
                std::fs::write(&file, text)?;
            }
        }
        for b in branch_refs {
            if let Some(i) = self.reference(&qrepo, b)? {
                let t = gix::open_opts(target.git_dir(), self.open_options()).map_err(|e| failed("fetch", e))?;
                t.reference(b.as_str(), i, gix::refs::transaction::PreviousValue::Any, "toa fetch")
                    .map_err(|e| failed("update-ref", e))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {

    #[cfg(unix)]
    #[test]
    fn the_ssh_probe_and_handshake_share_a_deadline() {
        use super::*;
        use std::process::Command;
        let scratch = crate::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
        let repo = scratch.path().join("fetch");
        let git = BuiltinGit { network_timeout: Duration::from_millis(400), isolated: true, ..BuiltinGit::new() };
        git.init_bare(&repo).unwrap();
        let cfg = repo.join("config");
        let original = std::fs::read_to_string(&cfg).unwrap();
        let mut unrelated = Command::new("sleep").arg("60").spawn().unwrap();
        for variant in ["auto", "ssh"] {
            // With auto, the command hangs during feature detection. With ssh, it hangs during the handshake.
            std::fs::write(
                &cfg,
                format!(
                    "{original}\n[core]\n\tsshCommand = \"sh -c 'sleep 60' helper\"\n[ssh]\n\tvariant = {variant}\n"
                ),
            )
            .unwrap();
            let started = Instant::now();
            let result = git.fetch(
                &repo,
                "ssh://example.invalid/repo",
                &["refs/heads/main:refs/toa/test"],
                crate::git::Depth::Latest,
            );
            let alive = unrelated.try_wait().unwrap().is_none();
            if !matches!(result, Err(GitError::TimedOut(_))) || !alive || started.elapsed() >= Duration::from_secs(5) {
                let _ = unrelated.kill();
                let _ = unrelated.wait();
                panic!("{variant}: {result:?}, unrelated child running: {alive}");
            }
        }
        let _ = unrelated.kill();
        let _ = unrelated.wait();
    }

    use super::*;

    #[test]
    fn repositories_it_cannot_read() {
        let d = std::env::temp_dir().join(format!("toa-builtin-kind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("config"), "[core]\n\tbare = true\n[extensions]\n\trefStorage = reftable\n").unwrap();
        assert!(unreadable_kind(&d).unwrap().contains("reftable"));
        std::fs::write(d.join("config"), "[remote \"origin\"]\n\tpromisor = true\n").unwrap();
        assert!(unreadable_kind(&d).unwrap().contains("partial"));
        std::fs::write(d.join("config"), "[core]\n\tbare = true\n").unwrap();
        assert!(unreadable_kind(&d).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
