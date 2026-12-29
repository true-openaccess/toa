//! Every call of git, behind one interface.
//!
//! [`Git`] is what the rest of the tool needs from git: refs, listings, blobs, the tree hash git
//! computes from a working directory, and fetching. [`SystemGit`] implements it by running the
//! system's `git` (approach A of `docs/lines/tools.md` 9.1); a compiled-in implementation can
//! stand behind the same interface later.
//!
//! The rules of the standard for calling git (7.3, chapter 11) are kept here, once:
//! - every argument is checked first, and placed after `--` or `--end-of-options`, or confirmed
//!   not to start with a hyphen;
//! - git never prompts (`GIT_TERMINAL_PROMPT=0`), and the variables that would point git at
//!   another repository are removed;
//! - every call has a timeout, and when it runs out git and the processes it started are ended;
//! - fetching allows only `https` and `ssh`, has git check what it receives, does not follow
//!   redirects and leaves no remote behind;
//! - listings are counted while they are read, and reading stops at the limit.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The oldest git this tool calls for anything: what the second computation of a hash at
/// sealing needs (7.1 step 3.4), by the newest option it uses, `--end-of-options` of git 2.24
/// (`ls-tree`); the rest of it (`add --all`, `write-tree --prefix`, `hash-object --path`,
/// `update-index --cacheinfo mode,id,path`, `check-ignore --no-index`) is older. Not a number of
/// its own: the commands give it (review 8, summary 3 item 7).
pub const MIN_VERSION: (u32, u32) = (2, 24);

/// The oldest git that downloads as this tool asks: `init --object-format` and
/// `fetch --no-write-fetch-head` came with git 2.29. An older one only seals and freezes; with
/// `--git=auto` the built-in git downloads then.
pub(crate) const MIN_DOWNLOAD: (u32, u32) = (2, 29);

/// The oldest git that says the object format of a repository (`rev-parse
/// --show-object-format`, git 2.25), which the part of the library check on commits reads.
pub(crate) const MIN_OBJECT_FORMAT: (u32, u32) = (2, 25);

/// Why a call of git did not give a result.
#[derive(Debug)]
pub enum GitError {
    /// No `git` could be started.
    Missing(String),
    /// The installed git is older than what this use of it needs.
    TooOld {
        version: String,
        need: (u32, u32),
        what: &'static str,
    },
    /// An argument was rejected before git was called (chapter 11).
    BadArgument(String),
    /// Git ran and failed.
    Failed {
        command: String,
        code: Option<i32>,
        stderr: String,
    },
    /// The timeout ran out; git and its processes were ended.
    TimedOut(String),
    /// A listing or a blob passed the limit; reading stopped.
    TooLarge(String),
    /// Git printed something this tool cannot read.
    Unreadable(String),
    /// The built-in git cannot do this, or cannot read this repository completely: the system
    /// git is needed (docs/lines/tools.md 9.4).
    NeedsGit(String),
    Io(std::io::Error),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::Missing(m) => write!(f, "git is not installed or cannot be started: {m}"),
            GitError::TooOld { version, need, what } => {
                write!(f, "git {version} is too old: {what} needs git {}.{} or later", need.0, need.1)
            }
            GitError::BadArgument(m) => write!(f, "not handed to git: {m}"),
            GitError::Failed { command, code: None, stderr } if command.ends_with("(built-in git)") => {
                let first = stderr.trim().lines().last().unwrap_or("");
                write!(f, "'git {command}' failed: {first}")
            }
            GitError::Failed { command, code, stderr } => {
                let code = code.map_or_else(|| "a signal".to_string(), |c| c.to_string());
                let first = stderr.trim().lines().last().unwrap_or("");
                write!(f, "'git {command}' failed ({code}): {first}")
            }
            GitError::TimedOut(c) => write!(f, "'git {c}' took too long and was ended"),
            GitError::TooLarge(m) => write!(f, "too large: {m}"),
            GitError::Unreadable(m) => write!(f, "cannot read git's output: {m}"),
            GitError::NeedsGit(m) => write!(
                f,
                "this needs git installed ({}.{} or later); the built-in git cannot do it: {m}",
                MIN_VERSION.0, MIN_VERSION.1
            ),
            GitError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for GitError {}

impl From<std::io::Error> for GitError {
    fn from(e: std::io::Error) -> Self {
        GitError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, GitError>;

/// One entry of a recursive listing (`git ls-tree -r -t -l`).
pub use toa_core::library::Listed as ListEntry;

/// What the tool needs from git. Paths of repositories are directories inside them (a working
/// directory, or a bare repository).
/// The tree git gives a directory of a working directory (7.1, step 3.4): its id, and its files
/// as git took them (path, mode, blob id), to say why it differs from the files.
#[derive(Debug, Clone, Default)]
pub struct DirTree {
    pub id: String,
    pub files: Vec<(String, String, String)>,
}

/// A file that would be in a directory: its path there, its bytes, whether it is executable;
/// borrowed from the caller, never copied for git (codex-r6).
pub type FileAt<'a> = (&'a str, &'a [u8], bool);

/// A directory of a working directory, by its path from the root, and the files that would be in
/// it ([`Git::trees_of_files`]).
pub type FilesAt<'a> = (String, Vec<FileAt<'a>>);

pub trait Git {
    /// The root of the working directory that holds `dir`, or `None` outside a repository.
    fn toplevel(&self, dir: &Path) -> Result<Option<PathBuf>>;
    /// The git directory of the repository that holds `dir`.
    fn git_dir(&self, dir: &Path) -> Result<PathBuf>;
    /// `sha1` or `sha256` (6.1).
    fn object_format(&self, repo: &Path) -> Result<String>;
    /// The commit a revision names, or `None` when there is none.
    fn resolve_commit(&self, repo: &Path, rev: &str) -> Result<Option<String>>;
    /// The object at `path` in `commit` (`git rev-parse commit:path`), or `None`.
    fn object_at(&self, repo: &Path, commit: &str, path: &str) -> Result<Option<String>>;
    /// Whether `ancestor` is an ancestor of (or the same as) `descendant`.
    fn is_ancestor(&self, repo: &Path, ancestor: &str, descendant: &str) -> Result<bool>;
    /// The recursive listing of a tree or commit, trees included, with blob sizes. Reading stops
    /// with [`GitError::TooLarge`] beyond `max_entries`.
    fn list_tree(&self, repo: &Path, tree_ish: &str, max_entries: usize) -> Result<Vec<ListEntry>>;
    /// The size of an object, or `None` when the repository does not have it.
    fn object_size(&self, repo: &Path, id: &str) -> Result<Option<u64>>;
    /// The content of a blob. Git's header gives the size before the content is read; a blob
    /// larger than `max` is skipped with [`GitError::TooLarge`].
    fn read_blob(&self, repo: &Path, id: &str, max: u64) -> Result<Vec<u8>>;
    /// Release readers for a repository the caller is about to remove.
    fn close_repository(&self, _repo: &Path) {}
    /// The tree hash git gives a directory of a working directory with the actual settings of
    /// that repository: ignore rules, attributes and file modes (7.1, step 3.4). `rel` is the
    /// path from the root of the working directory, `/` between levels.
    fn tree_of_dir(&self, root: &Path, rel: &str) -> Result<DirTree>;
    /// The tree hash git would give the directory `rel` of a working directory if `files` (path,
    /// bytes, executable) were written there, with the actual settings of that repository, as
    /// [`Git::tree_of_dir`]; nothing is written into the working directory or the repository
    /// (`seal -n`, 7.1 step 3.4).
    fn tree_of_files(&self, _root: &Path, _rel: &str, _files: &[FileAt<'_>]) -> Result<DirTree> {
        Err(GitError::NeedsGit("the tree the user's git would store for a directory (7.1, step 3.4)".into()))
    }
    /// [`Git::tree_of_dir`] of several directories of one working directory, in the order given:
    /// what each would give alone.
    fn trees_of_dirs(&self, root: &Path, rels: &[String]) -> Vec<Result<DirTree>> {
        rels.iter().map(|r| self.tree_of_dir(root, r)).collect()
    }
    /// [`Git::tree_of_files`] of several directories of one working directory, in the order given:
    /// what each would give alone.
    fn trees_of_files(&self, root: &Path, dirs: &[FilesAt]) -> Vec<Result<DirTree>> {
        dirs.iter().map(|(r, f)| self.tree_of_files(root, r, f)).collect()
    }
    /// Create a bare repository with the SHA-1 object format (6.1).
    fn init_bare(&self, dir: &Path) -> Result<()>;
    /// Fetch objects from an address into a repository by the fixed steps of 7.3: `wants` are
    /// object ids, or `refs/heads/<branch>:refs/toa/<name>` to fetch the latest commit of a branch
    /// into a ref of the tool's own. Nothing else is written; no remote is left behind.
    /// `depth` says how much history: the commits named only, what comes as it comes, or the
    /// whole history (only the fallback to the whole library asks for it, 7.3).
    fn fetch(&self, repo: &Path, address: &str, wants: &[&str], depth: Depth) -> Result<()>;
    /// The address git connects to for `address`, once the user's settings have rewritten it
    /// (`url.<base>.insteadOf`): the host of this one needs the permission too (2.5). The
    /// built-in git rewrites nothing.
    fn effective_address(&self, address: &str) -> Result<String> {
        Ok(address.to_string())
    }
}

/// A bare scratch repository with its Git readers closed before its directory is removed.
pub(crate) struct TemporaryRepo<'a> {
    dir: crate::tmp::TempDir,
    git: &'a dyn Git,
}

impl<'a> TemporaryRepo<'a> {
    pub(crate) fn new_in(git: &'a dyn Git, dir: &Path) -> Result<Self> {
        let repo = Self { dir: crate::tmp::TempDir::new_in(dir)?, git };
        git.init_bare(repo.path())?;
        Ok(repo)
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for TemporaryRepo<'_> {
    fn drop(&mut self) {
        self.git.close_repository(self.path());
    }
}

/// The ssh command for fetching when the user has set none of their own: it never asks (7.3,
/// docs/toa-commands.md 2.5); the timeout of every call of git ends it when it cannot connect.
pub(crate) const SSH_COMMAND: &str = "ssh -o BatchMode=yes";

/// Whether the user set an ssh command of their own in the environment; their git settings
/// (`core.sshCommand`) are asked of each git.
pub(crate) fn ssh_set_by_user() -> bool {
    ["GIT_SSH_COMMAND", "GIT_SSH"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

/// Checks an argument for git that is not placed after `--`: not empty, not starting with a
/// hyphen, no whitespace or control characters (chapter 11).
pub(crate) fn safe_arg(s: &str) -> Result<&str> {
    if s.is_empty() || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(GitError::BadArgument(format!("{s:?}")));
    }
    Ok(s)
}

pub(crate) fn is_hex_id(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Which git `toa` uses (docs/lines/tools.md 9.1, approach B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Choice {
    /// The system git when it is installed and new enough, else the built-in one.
    #[default]
    Auto,
    System,
    Builtin,
}

impl std::str::FromStr for Choice {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "auto" => Ok(Choice::Auto),
            "system" => Ok(Choice::System),
            "builtin" => Ok(Choice::Builtin),
            _ => Err(format!("--git takes auto, system or builtin, not {s:?}")),
        }
    }
}

/// The git to use, and a line for the user when the built-in one stands in for a missing one.
pub fn choose(choice: Choice) -> std::result::Result<(Box<dyn Git>, Option<String>), String> {
    let system = SystemGit::new();
    match choice {
        Choice::System => Ok((Box::new(system), None)),
        #[cfg(feature = "builtin-git")]
        Choice::Builtin => Ok((Box::new(crate::builtin::BuiltinGit::new()), None)),
        #[cfg(not(feature = "builtin-git"))]
        Choice::Builtin => Err("this toa was built without the built-in git".into()),
        Choice::Auto => match system.need(MIN_DOWNLOAD, "downloading") {
            Ok(_) => Ok((Box::new(system), None)),
            #[cfg(feature = "builtin-git")]
            Err(e) => Ok((Box::new(crate::builtin::BuiltinGit::new()), Some(format!("using the built-in git: {e}")))),
            #[cfg(not(feature = "builtin-git"))]
            Err(_) => Ok((Box::new(system), None)),
        },
    }
}

/// The system's `git`.
pub struct SystemGit {
    exe: OsString,
    /// Timeout of local calls.
    pub timeout: Duration,
    /// Timeout of calls that use the network.
    pub network_timeout: Duration,
    /// The value of `GIT_ALLOW_PROTOCOL` when fetching: `https:ssh` (7.3). Tests of local
    /// fetching widen it; the tool never does.
    pub allow_protocol: String,
    /// Extra environment for every call, after the tool's own (tests use it to keep the
    /// user's settings out).
    pub env: Vec<(OsString, OsString)>,
    /// The version installed, as numbers and as git writes it; or why there is none.
    version: OnceLock<std::result::Result<Installed, String>>,
    cat: Mutex<Option<CatFile>>,
}

/// A version of git installed: its numbers, major and minor, and as git writes it.
type Installed = ((u32, u32), String);

/// The variables that would make git work on another repository than the one named.
const CLEARED_ENV: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
    "GIT_LITERAL_PATHSPECS",
];

impl Default for SystemGit {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemGit {
    pub fn new() -> Self {
        // the git on PATH; no variable of the tool's own chooses another (docs/toa-commands.md 9)
        let exe: std::ffi::OsString = "git".into();
        SystemGit {
            exe,
            timeout: Duration::from_secs(600),
            network_timeout: Duration::from_secs(300),
            allow_protocol: "https:ssh".into(),
            env: Vec::new(),
            version: OnceLock::new(),
            cat: Mutex::new(None),
        }
    }

    /// The version of git, asked once (`git --version`): at least [`MIN_VERSION`], the least
    /// any use of it needs.
    pub fn version(&self) -> Result<(u32, u32)> {
        self.need(MIN_VERSION, "toa")
    }

    /// The version of git, when it is at least `min`, which `what` needs.
    pub fn need(&self, min: (u32, u32), what: &'static str) -> Result<(u32, u32)> {
        let v = self.version.get_or_init(|| {
            let out = self.command(None).arg("--version").output().map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let v = text.trim().strip_prefix("git version ").unwrap_or("").to_string();
            let mut parts = v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
            let major = parts.next().and_then(|s| s.parse().ok());
            let minor = parts.next().and_then(|s| s.parse().ok());
            match (major, minor) {
                (Some(a), Some(b)) => Ok(((a, b), v)),
                _ => Err(format!("unexpected output {:?}", text.trim())),
            }
        });
        match v {
            Ok((v, _)) if *v >= min => Ok(*v),
            Ok((_, text)) => Err(GitError::TooOld { version: text.clone(), need: min, what }),
            Err(m) => Err(GitError::Missing(m.clone())),
        }
    }

    fn command(&self, repo: Option<&Path>) -> Command {
        self.command_in(repo, false)
    }

    /// With `foreground`, git stays in the tool's process group and, when the tool runs in a
    /// terminal, reads from it: a signing program may ask for a passphrase there.
    fn command_in(&self, repo: Option<&Path>, foreground: bool) -> Command {
        let mut c = Command::new(&self.exe);
        if let Some(r) = repo {
            c.arg("-C").arg(r);
        }
        for k in CLEARED_ENV {
            c.env_remove(k);
        }
        c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C");
        for (k, v) in &self.env {
            c.env(k, v);
        }
        use std::io::IsTerminal;
        if foreground && std::io::stdin().is_terminal() {
            c.stdin(Stdio::inherit());
            return c;
        }
        c.stdin(Stdio::null());
        #[cfg(unix)]
        if !foreground {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        c
    }

    /// Run git to the end with a timeout; the output, or the failure.
    fn run(&self, repo: Option<&Path>, args: &[&OsStr], env: &[(&str, &OsStr)], timeout: Duration) -> Result<Vec<u8>> {
        self.run_in(repo, args, env, timeout, false)
    }

    fn run_in(
        &self,
        repo: Option<&Path>,
        args: &[&OsStr],
        env: &[(&str, &OsStr)],
        timeout: Duration,
        foreground: bool,
    ) -> Result<Vec<u8>> {
        self.version()?;
        let mut c = self.command_in(repo, foreground);
        c.args(args);
        for (k, v) in env {
            c.env(k, v);
        }
        let shown = shown(args);
        let child =
            c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| GitError::Missing(e.to_string()))?;
        let (status, out, err, timed_out) = wait_with_timeout(child, timeout)?;
        if timed_out {
            return Err(GitError::TimedOut(shown));
        }
        if !status.success() {
            return Err(GitError::Failed {
                command: shown,
                code: status.code(),
                stderr: String::from_utf8_lossy(&err).into_owned(),
            });
        }
        Ok(out)
    }

    /// Return ignored untracked files relative to this directory, without refreshing the index.
    pub(crate) fn ignored_files(&self, dir: &Path) -> Result<Vec<String>> {
        if self.toplevel(dir)?.is_none() {
            return Ok(Vec::new());
        }
        let args = ["ls-files", "--others", "--ignored", "--exclude-standard", "-z", "--", "."].map(OsStr::new);
        let bytes = self.run(Some(dir), &args, &[], self.timeout)?;
        Ok(bytes
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .filter_map(|s| std::str::from_utf8(s).ok().map(str::to_owned))
            .collect())
    }

    fn run_text(&self, repo: Option<&Path>, args: &[&str]) -> Result<String> {
        let a: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let out = self.run(repo, &a, &[], self.timeout)?;
        String::from_utf8(out).map_err(|_| GitError::Unreadable(shown(&a))).map(|s| s.trim_end().to_string())
    }

    /// The tree `write-tree` makes of `rel` from the temporary index of `env`, and its files.
    fn written_tree(&self, root: &Path, rel: &str, env: &[(&str, &OsStr)]) -> Result<DirTree> {
        let prefix = format!("--prefix={rel}/");
        let wt: [&OsStr; 2] = ["write-tree".as_ref(), prefix.as_ref()];
        let out = self.run(Some(root), &wt, env, self.timeout)?;
        let id = String::from_utf8_lossy(&out).trim().to_string();
        if !is_hex_id(&id) {
            return Err(GitError::Unreadable(format!("write-tree printed {id:?}")));
        }
        let ls: [&OsStr; 5] =
            ["ls-tree".as_ref(), "-r".as_ref(), "-z".as_ref(), "--end-of-options".as_ref(), id.as_ref()];
        let listing = self.run(Some(root), &ls, env, self.timeout).unwrap_or_default();
        let mut files = Vec::new();
        for rec in listing.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let r = String::from_utf8_lossy(rec);
            let Some((head, path)) = r.split_once('\t') else { continue };
            let parts: Vec<&str> = head.split(' ').collect();
            if parts.len() == 3 {
                files.push((path.to_string(), parts[0].to_string(), parts[2].to_string()));
            }
        }
        Ok(DirTree { id, files })
    }

    /// Like `run_text`, but a failure with exit code 1 (git's "no") gives `None`.
    fn run_maybe(&self, repo: Option<&Path>, args: &[&str]) -> Result<Option<String>> {
        match self.run_text(repo, args) {
            Ok(s) => Ok(Some(s)),
            Err(GitError::Failed { code: Some(1 | 128), .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// [`Git::trees_of_dirs`] with one temporary index: `None` for a directory to be done alone
    /// (a path not handed to git, or no tree of it in the index); an error when any step fails,
    /// and then all are done alone.
    fn batch_trees_of_dirs(&self, root: &Path, rels: &[String]) -> Result<Vec<Option<DirTree>>> {
        let ok: Vec<String> = rels.iter().filter(|r| plain_rel(r)).cloned().collect();
        if ok.is_empty() {
            return Ok(vec![None; rels.len()]);
        }
        let tmp = crate::tmp::TempDir::new_in(&std::env::temp_dir())?;
        let index = tmp.path().join("index");
        let objects = tmp.path().join("objects");
        std::fs::create_dir(&objects)?;
        let env: [(&str, &OsStr); 3] = [
            ("GIT_INDEX_FILE", index.as_os_str()),
            ("GIT_OBJECT_DIRECTORY", objects.as_os_str()),
            ("GIT_LITERAL_PATHSPECS", OsStr::new("1")),
        ];
        for chunk in by_length(&ok) {
            let mut add: Vec<&OsStr> = vec!["add".as_ref(), "--all".as_ref(), "--".as_ref()];
            add.extend(chunk.iter().map(OsStr::new));
            self.run(Some(root), &add, &env, self.timeout)?;
        }
        let trees = self.trees_in_index(root, &env, &ok)?;
        drop(tmp);
        Ok(rels.iter().map(|r| trees.get(r.as_str()).cloned()).collect())
    }

    /// [`Git::trees_of_files`] with one temporary index: as [`SystemGit::batch_trees_of_dirs`].
    /// The files of one set of attributes are hashed by one `hash-object`, at the path of the
    /// first of them: git chooses its built-in conversions by the attributes of the path only,
    /// and the temporary index is empty while they are hashed, as it is for one directory alone.
    /// A file with a filter driver is hashed at its own path: the driver is given the path
    /// (`%f`) and may change the bytes by it (codex-r1, gemini-r1).
    fn batch_trees_of_files(&self, root: &Path, dirs: &[FilesAt]) -> Result<Vec<Option<Result<DirTree>>>> {
        let tmp = crate::tmp::TempDir::new_in(&std::env::temp_dir())?;
        let index = tmp.path().join("index");
        let objects = tmp.path().join("objects");
        std::fs::create_dir(&objects)?;
        let env: [(&str, &OsStr); 3] = [
            ("GIT_INDEX_FILE", index.as_os_str()),
            ("GIT_OBJECT_DIRECTORY", objects.as_os_str()),
            ("GIT_LITERAL_PATHSPECS", OsStr::new("1")),
        ];
        let usable: Vec<bool> = dirs.iter().map(|(r, f)| plain_rel(r) && !f.is_empty()).collect();
        let paths: Vec<Vec<String>> = dirs
            .iter()
            .zip(&usable)
            .map(
                |((rel, files), u)| {
                    if *u {
                        files.iter().map(|(f, _, _)| format!("{rel}/{f}")).collect()
                    } else {
                        Vec::new()
                    }
                },
            )
            .collect();
        let all: Vec<String> = paths.iter().flatten().cloned().collect();
        if all.is_empty() {
            return Ok(dirs.iter().map(|_| None).collect());
        }
        let mut ignored: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for chunk in by_length(&all) {
            let mut a: Vec<&OsStr> =
                vec!["-c".as_ref(), "core.quotePath=false".as_ref(), "check-ignore".as_ref(), "--no-index".as_ref()];
            a.push("--".as_ref());
            a.extend(chunk.iter().map(OsStr::new));
            match self.run(Some(root), &a, &env[..2], self.timeout) {
                Ok(out) => ignored.extend(String::from_utf8_lossy(&out).lines().map(str::to_string)),
                Err(GitError::Failed { code: Some(1), .. }) => {}
                Err(e) => return Err(e),
            }
        }
        let modes = self.run_maybe(Some(root), &["config", "--bool", "core.fileMode"])?.as_deref() != Some("false");
        // whether a file with no `text` attribute is converted: then `-text` and `text=unset`,
        // which `check-attr` writes alike, are hashed apart (codex-s3). Read as git reads it: a
        // key without `=` is true, an empty value false (codex-t3). `input`, which converts too,
        // is no boolean, and `--bool` refuses it: a value there that is not one is taken as
        // converting, which only has more files hashed one by one
        let autocrlf = match self.run_maybe(Some(root), &["config", "--bool", "core.autocrlf"])? {
            Some(v) => v.trim() != "false",
            None => self.run_maybe(Some(root), &["config", "core.autocrlf"])?.is_some(),
        };
        // the files to hash, by the attributes of their paths
        let kept: Vec<String> = all.iter().filter(|p| !ignored.contains(*p)).cloned().collect();
        let mut attrs: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
        for chunk in by_length(&kept) {
            let mut a: Vec<&OsStr> = vec!["check-attr".as_ref(), "-a".as_ref(), "-z".as_ref(), "--".as_ref()];
            a.extend(chunk.iter().map(OsStr::new));
            let out = self.run(Some(root), &a, &env, self.timeout)?;
            let mut f = out.split(|b| *b == 0);
            while let Some(path) = f.next() {
                if path.is_empty() {
                    break;
                }
                let (Some(name), Some(value)) = (f.next(), f.next()) else {
                    return Err(GitError::Unreadable("check-attr".into()));
                };
                let e = attrs.entry(String::from_utf8_lossy(path).into_owned()).or_default();
                e.extend_from_slice(name);
                e.push(0);
                e.extend_from_slice(value);
                e.push(0);
            }
        }
        // (dir, file) of each kept file, by the attributes of its path
        let mut groups: std::collections::BTreeMap<Vec<u8>, Vec<(usize, usize)>> = std::collections::BTreeMap::new();
        for (i, ps) in paths.iter().enumerate() {
            for (j, p) in ps.iter().enumerate() {
                if !ignored.contains(p) {
                    let mut key = attrs.get(p).cloned().unwrap_or_default();
                    if by_path(&key, autocrlf) {
                        key.extend_from_slice(p.as_bytes());
                        key.push(0);
                    }
                    groups.entry(key).or_default().push((i, j));
                }
            }
        }
        let mut ids: std::collections::HashMap<(usize, usize), String> = std::collections::HashMap::new();
        let mut n = 0usize;
        for members in groups.values() {
            let at = format!("--path={}", paths[members[0].0][members[0].1]);
            let mut srcs = Vec::new();
            for &(i, j) in members {
                let src = tmp.path().join(format!("f{n}"));
                n += 1;
                std::fs::write(&src, dirs[i].1[j].1)?;
                srcs.push(
                    src.into_os_string().into_string().map_err(|_| GitError::BadArgument("a temporary path".into()))?,
                );
            }
            let mut k = 0;
            for chunk in by_length(&srcs) {
                let mut a: Vec<&OsStr> = vec!["hash-object".as_ref(), "-w".as_ref(), at.as_ref(), "--".as_ref()];
                a.extend(chunk.iter().map(OsStr::new));
                let out = self.run(Some(root), &a, &env, self.timeout)?;
                let lines: Vec<String> = String::from_utf8_lossy(&out).lines().map(|l| l.trim().to_string()).collect();
                if lines.len() != chunk.len() || !lines.iter().all(|l| is_hex_id(l)) {
                    return Err(GitError::Unreadable("hash-object".into()));
                }
                for id in lines {
                    ids.insert(members[k], id);
                    k += 1;
                }
            }
        }
        let mut entries = Vec::new();
        let mut result: Vec<Option<Result<DirTree>>> = dirs.iter().map(|_| None).collect();
        let mut in_index = Vec::new();
        for (i, ((rel, files), u)) in dirs.iter().zip(&usable).enumerate() {
            if !u {
                continue;
            }
            let before = entries.len();
            for (j, (_, _, exe)) in files.iter().enumerate() {
                let Some(id) = ids.get(&(i, j)) else { continue };
                let mode = if *exe && modes { "100755" } else { "100644" };
                entries.push(format!("{mode},{id},{}", paths[i][j]));
            }
            if entries.len() == before {
                result[i] = Some(Err(GitError::Unreadable(
                    "every file of it is ignored by the settings of the repository".into(),
                )));
            } else {
                in_index.push(rel.clone());
            }
        }
        for chunk in by_length(&entries) {
            let mut a: Vec<&OsStr> = vec!["update-index".as_ref(), "--add".as_ref()];
            for e in chunk {
                a.push("--cacheinfo".as_ref());
                a.push(e.as_ref());
            }
            self.run(Some(root), &a, &env, self.timeout)?;
        }
        if !in_index.is_empty() {
            let trees = self.trees_in_index(root, &env, &in_index)?;
            for (i, (rel, _)) in dirs.iter().enumerate() {
                if result[i].is_none() && usable[i] {
                    result[i] = trees.get(rel.as_str()).cloned().map(Ok);
                }
            }
        }
        drop(tmp);
        Ok(result)
    }

    /// The trees of the directories `rels` in the temporary index of `env`, as
    /// [`SystemGit::written_tree`] gives each: by one `write-tree` and one `ls-tree`. A directory
    /// with no tree in the index is left out.
    fn trees_in_index(
        &self,
        root: &Path,
        env: &[(&str, &OsStr)],
        rels: &[String],
    ) -> Result<std::collections::HashMap<String, DirTree>> {
        let wt: [&OsStr; 1] = ["write-tree".as_ref()];
        let out = self.run(Some(root), &wt, env, self.timeout)?;
        let id = String::from_utf8_lossy(&out).trim().to_string();
        if !is_hex_id(&id) {
            return Err(GitError::Unreadable(format!("write-tree printed {id:?}")));
        }
        let ls: [&OsStr; 6] =
            ["ls-tree".as_ref(), "-r".as_ref(), "-t".as_ref(), "-z".as_ref(), "--end-of-options".as_ref(), id.as_ref()];
        let listing = self.run(Some(root), &ls, env, self.timeout)?;
        let wanted: std::collections::HashSet<&str> = rels.iter().map(String::as_str).collect();
        let mut trees: std::collections::HashMap<String, DirTree> = std::collections::HashMap::new();
        for rec in listing.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let r = String::from_utf8_lossy(rec);
            let Some((head, path)) = r.split_once('\t') else { continue };
            let parts: Vec<&str> = head.split(' ').collect();
            if parts.len() != 3 {
                continue;
            }
            if parts[1] == "tree" {
                if wanted.contains(path) {
                    trees.insert(path.to_string(), DirTree { id: parts[2].to_string(), files: Vec::new() });
                }
                continue;
            }
            // the file belongs to each wanted directory above it, by its path from there
            let mut at = 0;
            while let Some(k) = path[at..].find('/') {
                let dir = &path[..at + k];
                if let Some(t) = trees.get_mut(dir) {
                    t.files.push((path[at + k + 1..].to_string(), parts[0].to_string(), parts[2].to_string()));
                }
                at += k + 1;
            }
        }
        Ok(trees)
    }
}

/// How much history a fetch brings (7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// The commits named only (`--depth=1`).
    Latest,
    /// What comes, as the repository has it: an object by its id.
    AsIs,
    /// The whole history, a shallow repository made whole: the fallback to the whole library.
    Whole,
}

/// Whether a file with the attributes of a path, as `check-attr -a -z` gives them (name and
/// value, each ended by NUL), is hashed at its own path, never with another file of the same
/// attributes (codex-r1, codex-s3):
/// - a filter driver: git hands it the path (`%f`), so its bytes may depend on it. `unset` and
///   `unspecified` may be the name of a driver: the output writes them as the states;
/// - an attribute whose state and a string value are written alike, where git applies the two
///   apart: `ident`, `text` or `crlf` set and the string `set`; `text` or `crlf` unset and the
///   string `unset`, where a file with neither is converted (`core.autocrlf`, or an `eol` of
///   `lf` or `crlf`); `text` unset where `crlf` is given too, which git reads for a `text` it
///   does not know (codex-t2); `working-tree-encoding` set or unset and an encoding of that
///   name.
fn by_path(attrs: &[u8], autocrlf: bool) -> bool {
    let pairs: Vec<(&[u8], &[u8])> = {
        let mut f = attrs.split(|b| *b == 0);
        let mut v = Vec::new();
        while let (Some(name), Some(value)) = (f.next(), f.next()) {
            v.push((name, value));
        }
        v
    };
    let eol = pairs.iter().any(|(n, v)| *n == b"eol" && matches!(*v, b"lf" | b"crlf"));
    let crlf = pairs.iter().any(|(n, _)| *n == b"crlf");
    pairs.iter().any(|&(name, value)| match name {
        b"filter" => true,
        b"ident" => value == b"set",
        b"text" => value == b"set" || (value == b"unset" && (autocrlf || eol || crlf)),
        b"crlf" => value == b"set" || (value == b"unset" && (autocrlf || eol)),
        b"working-tree-encoding" => matches!(value, b"set" | b"unset"),
        _ => false,
    })
}

/// A path from the root of a working directory that is handed to git: not empty, no empty
/// level, no `.` or `..`.
fn plain_rel(rel: &str) -> bool {
    !rel.is_empty() && !rel.split('/').any(|p| p.is_empty() || p == "." || p == "..")
}

/// `items` in runs whose lengths together stay well below the longest command line of every
/// system (32,767 characters on Windows).
fn by_length(items: &[String]) -> Vec<&[String]> {
    const MAX: usize = 16 * 1024;
    let mut out = Vec::new();
    let (mut start, mut len) = (0, 0);
    for (i, it) in items.iter().enumerate() {
        if i > start && len + it.len() + 3 > MAX {
            out.push(&items[start..i]);
            start = i;
            len = 0;
        }
        len += it.len() + 3;
    }
    if start < items.len() {
        out.push(&items[start..]);
    }
    out
}

/// A command for messages: without the `-c` settings the tool always passes.
fn shown(args: &[&OsStr]) -> String {
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if *a == "-c" {
            skip = true;
            continue;
        }
        out.push(a.to_string_lossy());
    }
    out.join(" ")
}

/// End a process and every process it started (`proc`: the system's own interfaces).
fn kill_tree(child_id: u32) {
    crate::proc::kill_tree(child_id);
}

/// Ends a process tree when a timeout runs out, unless dropped first.
pub(crate) struct Watchdog {
    done: Option<mpsc::Sender<()>>,
    fired: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    pub(crate) fn start(child: &Child, timeout: Duration) -> Self {
        let (tx, rx) = mpsc::channel::<()>();
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        let deadline = std::time::Instant::now() + timeout;
        let mut tree = crate::proc::ProcessTree::for_child(child);
        let thread = std::thread::spawn(move || loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                if rx.try_recv().is_err() {
                    f.store(true, Ordering::SeqCst);
                    tree.end();
                }
                break;
            }
            match rx.recv_timeout(left.min(Duration::from_millis(10))) {
                Err(mpsc::RecvTimeoutError::Timeout) => tree.observe(),
                _ => break,
            }
        });
        Watchdog { done: Some(tx), fired, thread: Some(thread) }
    }
    pub(crate) fn fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        if let Some(tx) = self.done.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub(crate) fn wait_with_timeout(
    mut child: Child,
    timeout: Duration,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>, bool)> {
    let dog = Watchdog::start(&child, timeout);
    // each reader says when it is done, so that the end of git is seen at once, not at the next
    // look of a loop (gemini-11)
    let (done, finished) = mpsc::channel::<()>();
    let mut stderr = child.stderr.take();
    let said = done.clone();
    let err_thread = std::thread::spawn(move || {
        let r = (|| {
            let mut v = Vec::new();
            if let Some(e) = stderr.as_mut() {
                e.take(64 * 1024).read_to_end(&mut v)?;
                std::io::copy(e, &mut std::io::sink())?;
            }
            std::io::Result::Ok(v)
        })();
        let _ = said.send(());
        r
    });
    let stdout = child.stdout.take();
    let out_thread = std::thread::spawn(move || {
        let r = (|| {
            let mut v = Vec::new();
            if let Some(mut o) = stdout {
                o.read_to_end(&mut v)?;
            }
            std::io::Result::Ok(v)
        })();
        let _ = done.send(());
        r
    });
    let mut readers_left = 2;
    loop {
        if dog.fired() {
            // A descendant might still hold a pipe. Its reader is no longer awaited.
            drop(dog);
            let _ = child.kill();
            return Ok((child.wait()?, Vec::new(), Vec::new(), true));
        }
        if readers_left == 0 {
            // both pipes are closed: git has ended, or ends now; the watchdog still ends it
            // when the time runs out
            let status = child.wait()?;
            let out = out_thread.join().map_err(|_| std::io::Error::other("stdout reader stopped"))??;
            let err = err_thread.join().map_err(|_| std::io::Error::other("stderr reader stopped"))??;
            let fired = dog.fired();
            drop(dog);
            return Ok((status, out, err, fired));
        }
        match finished.recv_timeout(Duration::from_millis(10)) {
            Ok(()) => readers_left -= 1,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // both readers are gone; each sent before it went
            Err(mpsc::RecvTimeoutError::Disconnected) => readers_left = 0,
        }
    }
}

/// A long-running `git cat-file --batch` for one repository.
struct CatFile {
    repo: PathBuf,
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: Option<BufReader<ChildStdout>>,
    timeout: Duration,
}

impl CatFile {
    fn header(&mut self, id: &str) -> Result<Option<(String, u64)>> {
        let stdin = self.stdin.as_mut().expect("cat-file stdin");
        writeln!(stdin, "{id}")?;
        stdin.flush()?;
        let mut line = String::new();
        self.stdout.as_mut().expect("cat-file stdout").read_line(&mut line)?;
        let line = line.trim_end();
        if line.ends_with(" missing") || line.ends_with(" ambiguous") {
            return Ok(None);
        }
        let mut parts = line.split(' ');
        let (_, kind, size) = (parts.next(), parts.next(), parts.next());
        match (kind, size.and_then(|s| s.parse::<u64>().ok())) {
            (Some(k), Some(n)) => Ok(Some((k.to_string(), n))),
            _ => Err(GitError::Unreadable(format!("cat-file header {line:?}"))),
        }
    }
}

impl Drop for CatFile {
    fn drop(&mut self) {
        // Git for Windows may run cat-file through a launcher. Close both ends so the
        // actual Git process exits even if a reply was left unread, then wait for the
        // launcher under the existing local Git timeout.
        let watchdog = Watchdog::start(&self.child, self.timeout);
        drop(self.stdin.take());
        drop(self.stdout.take());
        let _ = self.child.wait();
        drop(watchdog);
    }
}

impl SystemGit {
    /// Run `f` on the `cat-file --batch` of `repo`, starting it when needed.
    fn with_cat<T>(&self, repo: &Path, f: impl FnOnce(&mut CatFile) -> Result<T>) -> Result<T> {
        self.version()?;
        let mut guard = self.cat.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_none_or(|c| c.repo != repo) {
            *guard = None;
            let mut c = self.command(Some(repo));
            c.args(["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            let mut child = c.spawn().map_err(|e| GitError::Missing(e.to_string()))?;
            let stdin = child.stdin.take().ok_or_else(|| GitError::Unreadable("cat-file stdin".into()))?;
            let stdout = BufReader::new(child.stdout.take().ok_or_else(|| GitError::Unreadable("cat-file".into()))?);
            *guard = Some(CatFile {
                repo: repo.to_path_buf(),
                child,
                stdin: Some(stdin),
                stdout: Some(stdout),
                timeout: self.timeout,
            });
        }
        let cat = guard.as_mut().expect("started above");
        // a watchdog over each request: a repository that is not trusted cannot hang the tool
        let dog = Watchdog::start(&cat.child, self.timeout);
        let r = f(cat);
        let fired = dog.fired();
        drop(dog);
        // after a failure, a blob not read or a timeout, what is left in the pipe is not read:
        // the process is ended and a new one started next time
        if fired || matches!(r, Err(GitError::Io(_) | GitError::Unreadable(_) | GitError::TooLarge(_))) {
            *guard = None;
        }
        if fired {
            return Err(GitError::TimedOut(format!("cat-file in {}", repo.display())));
        }
        r
    }
}

fn parse_list_record(rec: &[u8]) -> Result<ListEntry> {
    let bad = || GitError::Unreadable(format!("ls-tree record {:?}", String::from_utf8_lossy(rec)));
    let tab = rec.iter().position(|&b| b == b'\t').ok_or_else(bad)?;
    let head = std::str::from_utf8(&rec[..tab]).map_err(|_| bad())?;
    let mut f = head.split_ascii_whitespace();
    let (mode, kind, id, size) = (f.next(), f.next(), f.next(), f.next());
    let (Some(mode), Some(kind), Some(id), Some(size)) = (mode, kind, id, size) else { return Err(bad()) };
    let raw = &rec[tab + 1..];
    let (path, utf8) = match std::str::from_utf8(raw) {
        Ok(s) => (s.to_string(), true),
        Err(_) => (String::from_utf8_lossy(raw).into_owned(), false),
    };
    Ok(ListEntry {
        mode: mode.to_string(),
        kind: kind.to_string(),
        id: id.to_string(),
        size: size.parse().ok(),
        path,
        utf8,
    })
}

impl Git for SystemGit {
    fn toplevel(&self, dir: &Path) -> Result<Option<PathBuf>> {
        let absolute = std::path::absolute(dir)?;
        if !absolute.ancestors().any(|d| std::fs::symlink_metadata(d.join(".git")).is_ok()) {
            return Ok(None);
        }
        // A .git entry is here. A permission or ownership error from git is an error, not
        // evidence that there was no repository.
        self.run_text(Some(dir), &["rev-parse", "--show-toplevel"]).map(PathBuf::from).map(Some)
    }

    fn git_dir(&self, dir: &Path) -> Result<PathBuf> {
        let s = self.run_text(Some(dir), &["rev-parse", "--absolute-git-dir"])?;
        Ok(PathBuf::from(s))
    }

    fn object_format(&self, repo: &Path) -> Result<String> {
        self.need(MIN_OBJECT_FORMAT, "reading the object format of a repository")?;
        self.run_text(Some(repo), &["rev-parse", "--show-object-format"])
    }

    fn resolve_commit(&self, repo: &Path, rev: &str) -> Result<Option<String>> {
        let rev = safe_arg(rev)?;
        let spec = format!("{rev}^{{commit}}");
        self.run_maybe(Some(repo), &["rev-parse", "--verify", "--quiet", &spec])
    }

    fn object_at(&self, repo: &Path, commit: &str, path: &str) -> Result<Option<String>> {
        if !is_hex_id(commit) {
            return Err(GitError::BadArgument(format!("{commit:?} is not a commit id")));
        }
        if path.is_empty() || path.chars().any(char::is_control) {
            return Err(GitError::BadArgument(format!("{path:?}")));
        }
        let spec = format!("{commit}:{path}");
        self.run_maybe(Some(repo), &["rev-parse", "--verify", "--quiet", &spec])
    }

    fn is_ancestor(&self, repo: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
        let (a, d) = (safe_arg(ancestor)?, safe_arg(descendant)?);
        match self.run_text(Some(repo), &["merge-base", "--is-ancestor", a, d]) {
            Ok(_) => Ok(true),
            Err(GitError::Failed { code: Some(1), .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn list_tree(&self, repo: &Path, tree_ish: &str, max_entries: usize) -> Result<Vec<ListEntry>> {
        self.version()?;
        let t = safe_arg(tree_ish)?;
        let mut c = self.command(Some(repo));
        c.args(["ls-tree", "-r", "-t", "-l", "-z", t]).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| GitError::Missing(e.to_string()))?;
        let dog = Watchdog::start(&child, self.timeout);
        let mut stderr = child.stderr.take();
        let err_thread = std::thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(e) = stderr.as_mut() {
                let _ = e.take(64 * 1024).read_to_end(&mut v);
                let _ = std::io::copy(e, &mut std::io::sink());
            }
            v
        });
        let mut out = Vec::new();
        let mut too_many = false;
        let mut parse_error = None;
        if let Some(o) = child.stdout.take() {
            let mut r = BufReader::new(o);
            let mut rec = Vec::new();
            loop {
                rec.clear();
                // one record is at most a mode, a type, an id, a size and a path
                let n = r.by_ref().take(64 * 1024).read_until(0, &mut rec)?;
                if n == 0 {
                    break;
                }
                if rec.last() != Some(&0) {
                    parse_error = Some(GitError::Unreadable("an ls-tree record without its end".into()));
                    break;
                }
                rec.pop();
                if out.len() >= max_entries {
                    too_many = true;
                    break;
                }
                match parse_list_record(&rec) {
                    Ok(e) => out.push(e),
                    Err(e) => {
                        parse_error = Some(e);
                        break;
                    }
                }
            }
        }
        if too_many || parse_error.is_some() {
            kill_tree(child.id());
        }
        let status = child.wait()?;
        let err = err_thread.join().unwrap_or_default();
        let fired = dog.fired();
        drop(dog);
        if too_many {
            return Err(GitError::TooLarge(format!("the listing of {t} has more than {max_entries} entries")));
        }
        if let Some(e) = parse_error {
            return Err(e);
        }
        if fired {
            return Err(GitError::TimedOut(format!("ls-tree {t}")));
        }
        if !status.success() {
            return Err(GitError::Failed {
                command: format!("ls-tree -r -t -l -z {t}"),
                code: status.code(),
                stderr: String::from_utf8_lossy(&err).into_owned(),
            });
        }
        Ok(out)
    }

    fn object_size(&self, repo: &Path, id: &str) -> Result<Option<u64>> {
        if !is_hex_id(id) {
            return Err(GitError::BadArgument(format!("{id:?} is not an object id")));
        }
        // the size alone (`cat-file -s`): the content is never read for it
        let a: [&OsStr; 4] = ["cat-file".as_ref(), "-s".as_ref(), "--end-of-options".as_ref(), id.as_ref()];
        match self.run(Some(repo), &a, &[], self.timeout) {
            Ok(out) => {
                let t = String::from_utf8_lossy(&out).trim().to_string();
                t.parse::<u64>().map(Some).map_err(|_| GitError::Unreadable(format!("cat-file -s printed {t:?}")))
            }
            Err(GitError::Failed { code: Some(128), .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_blob(&self, repo: &Path, id: &str, max: u64) -> Result<Vec<u8>> {
        if !is_hex_id(id) {
            return Err(GitError::BadArgument(format!("{id:?} is not an object id")));
        }
        self.with_cat(repo, |cat| {
            let Some((kind, size)) = cat.header(id)? else {
                return Err(GitError::Failed {
                    command: format!("cat-file {id}"),
                    code: None,
                    stderr: "missing".into(),
                });
            };
            if kind != "blob" || size > max {
                // not read: with_cat ends the process rather than read what it would send
                return Err(if kind != "blob" {
                    GitError::Unreadable(format!("{id} is a {kind}, not a blob"))
                } else {
                    GitError::TooLarge(format!("blob {id} has {size} bytes, more than {max}"))
                });
            }
            let len = usize::try_from(size)
                .map_err(|_| GitError::TooLarge(format!("blob {id} has {size} bytes, more than {max}")))?;
            let mut buf = vec![0u8; len];
            let stdout = cat.stdout.as_mut().expect("cat-file stdout");
            stdout.read_exact(&mut buf)?;
            let mut lf = [0u8; 1];
            stdout.read_exact(&mut lf)?;
            Ok(buf)
        })
    }

    fn close_repository(&self, repo: &Path) {
        let mut guard = self.cat.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|cat| cat.repo == repo) {
            *guard = None;
        }
    }

    fn tree_of_dir(&self, root: &Path, rel: &str) -> Result<DirTree> {
        if rel.is_empty() || rel.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return Err(GitError::BadArgument(format!("{rel:?}")));
        }
        // a temporary index and a temporary object directory, in the system's temporary
        // directory: only the settings of the repository are borrowed; nothing is written into it
        // (7.1, step 3.4; docs/toa-commands.md 1.2)
        let tmp = crate::tmp::TempDir::new_in(&std::env::temp_dir())?;
        let index = tmp.path().join("index");
        let objects = tmp.path().join("objects");
        std::fs::create_dir(&objects)?;
        let env: [(&str, &OsStr); 3] = [
            ("GIT_INDEX_FILE", index.as_os_str()),
            ("GIT_OBJECT_DIRECTORY", objects.as_os_str()),
            ("GIT_LITERAL_PATHSPECS", OsStr::new("1")),
        ];
        let add: [&OsStr; 4] = ["add".as_ref(), "--all".as_ref(), "--".as_ref(), rel.as_ref()];
        self.run(Some(root), &add, &env, self.timeout)?;
        let t = self.written_tree(root, rel, &env);
        drop(tmp);
        t
    }

    fn tree_of_files(&self, root: &Path, rel: &str, files: &[FileAt<'_>]) -> Result<DirTree> {
        if rel.is_empty() || rel.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return Err(GitError::BadArgument(format!("{rel:?}")));
        }
        // as tree_of_dir: a temporary index and object directory; the files are hashed by git as
        // if they were at their paths (its filters and attributes), the ignore rules asked for
        // those paths, and the file mode as `git add` would take it
        let tmp = crate::tmp::TempDir::new_in(&std::env::temp_dir())?;
        let index = tmp.path().join("index");
        let objects = tmp.path().join("objects");
        std::fs::create_dir(&objects)?;
        let env: [(&str, &OsStr); 3] = [
            ("GIT_INDEX_FILE", index.as_os_str()),
            ("GIT_OBJECT_DIRECTORY", objects.as_os_str()),
            ("GIT_LITERAL_PATHSPECS", OsStr::new("1")),
        ];
        let paths: Vec<String> = files.iter().map(|(f, _, _)| format!("{rel}/{f}")).collect();
        let mut ignored: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for chunk in paths.chunks(64) {
            // one path a line (-z needs --stdin); names of objects hold no line ends, and the
            // others are not quoted
            let mut a: Vec<&OsStr> =
                vec!["-c".as_ref(), "core.quotePath=false".as_ref(), "check-ignore".as_ref(), "--no-index".as_ref()];
            a.push("--".as_ref());
            a.extend(chunk.iter().map(OsStr::new));
            // check-ignore takes no literal pathspecs; it is given paths, and only reads them
            match self.run(Some(root), &a, &env[..2], self.timeout) {
                Ok(out) => ignored.extend(String::from_utf8_lossy(&out).lines().map(str::to_string)),
                // none of them is ignored
                Err(GitError::Failed { code: Some(1), .. }) => {}
                Err(e) => return Err(e),
            }
        }
        let modes = self.run_maybe(Some(root), &["config", "--bool", "core.fileMode"])?.as_deref() != Some("false");
        let mut entries = Vec::new();
        for (i, ((_, bytes, exe), path)) in files.iter().zip(&paths).enumerate() {
            if ignored.contains(path) {
                continue;
            }
            let src = tmp.path().join(format!("f{i}"));
            std::fs::write(&src, bytes)?;
            let at = format!("--path={path}");
            let a: [&OsStr; 5] = ["hash-object".as_ref(), "-w".as_ref(), at.as_ref(), "--".as_ref(), src.as_os_str()];
            let id = String::from_utf8_lossy(&self.run(Some(root), &a, &env, self.timeout)?).trim().to_string();
            if !is_hex_id(&id) {
                return Err(GitError::Unreadable(format!("hash-object printed {id:?}")));
            }
            let mode = if *exe && modes { "100755" } else { "100644" };
            entries.push(format!("{mode},{id},{path}"));
        }
        if entries.is_empty() {
            return Err(GitError::Unreadable("every file of it is ignored by the settings of the repository".into()));
        }
        for chunk in entries.chunks(64) {
            let mut a: Vec<&OsStr> = vec!["update-index".as_ref(), "--add".as_ref()];
            for e in chunk {
                a.push("--cacheinfo".as_ref());
                a.push(e.as_ref());
            }
            self.run(Some(root), &a, &env, self.timeout)?;
        }
        let t = self.written_tree(root, rel, &env);
        drop(tmp);
        t
    }

    fn trees_of_dirs(&self, root: &Path, rels: &[String]) -> Vec<Result<DirTree>> {
        // one temporary index for all (gemini-11): each directory's tree is what it would be
        // alone, as only its own files are below it; anything unusual is done one by one, as
        // before, so that what is said of it stays the same
        let batch = if rels.len() > 1 { self.batch_trees_of_dirs(root, rels).ok() } else { None };
        match batch {
            Some(v) => v
                .into_iter()
                .zip(rels)
                .map(|(t, r)| match t {
                    Some(t) => Ok(t),
                    None => self.tree_of_dir(root, r),
                })
                .collect(),
            None => rels.iter().map(|r| self.tree_of_dir(root, r)).collect(),
        }
    }

    fn trees_of_files(&self, root: &Path, dirs: &[FilesAt]) -> Vec<Result<DirTree>> {
        let batch = if dirs.len() > 1 { self.batch_trees_of_files(root, dirs).ok() } else { None };
        match batch {
            Some(v) => v
                .into_iter()
                .zip(dirs)
                .map(|(t, (r, f))| match t {
                    Some(t) => t,
                    None => self.tree_of_files(root, r, f),
                })
                .collect(),
            None => dirs.iter().map(|(r, f)| self.tree_of_files(root, r, f)).collect(),
        }
    }

    fn init_bare(&self, dir: &Path) -> Result<()> {
        self.need(MIN_DOWNLOAD, "downloading")?;
        // no template of the user's: hooks and files of their own have no place in the tool's
        // temporary repository; the directory after --, so it is never read as an option
        let a: [&OsStr; 7] = [
            "init".as_ref(),
            "--bare".as_ref(),
            "--quiet".as_ref(),
            "--template=".as_ref(),
            "--object-format=sha1".as_ref(),
            "--".as_ref(),
            dir.as_os_str(),
        ];
        self.run(None, &a, &[], self.timeout).map(|_| ())
    }

    fn fetch(&self, repo: &Path, address: &str, wants: &[&str], depth: Depth) -> Result<()> {
        self.need(MIN_DOWNLOAD, "downloading")?;
        // the address keeps 5.1 (checked by the caller) or is a local test address
        if address.is_empty() || address.starts_with('-') {
            return Err(GitError::BadArgument(format!("{address:?}")));
        }
        let mut specs = Vec::new();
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
            } else {
                return Err(GitError::BadArgument(format!("{w:?}")));
            }
        }
        // redirects off for this very address, as given and as the user's settings rewrite it,
        // and over every setting of the user's for a URL that would come first: a more specific
        // `http.<url>.followRedirects` wins over a general one (git-config)
        let rewritten = self.effective_address(address).unwrap_or_else(|_| address.to_string());
        let mut no_redirect = std::collections::BTreeSet::from([
            format!("http.{address}.followRedirects"),
            format!("http.{rewritten}.followRedirects"),
        ]);
        match self.run(
            Some(repo),
            &["config".as_ref(), "-z".as_ref(), "--get-regexp".as_ref(), r"^http\..*\.followredirects$".as_ref()],
            &[],
            self.timeout,
        ) {
            Ok(set) => {
                let set = String::from_utf8(set).map_err(|_| GitError::Unreadable("redirect settings".into()))?;
                for field in set.split_terminator('\0') {
                    let (key, _) =
                        field.split_once('\n').ok_or_else(|| GitError::Unreadable("redirect setting".into()))?;
                    no_redirect.insert(key.to_owned());
                }
            }
            Err(GitError::Failed { code: Some(1), .. }) => {}
            Err(e) => return Err(e),
        }
        // Keep the key and value separate, including URLs with spaces or '='. An included
        // file works on the oldest supported fetching git and leaves user config alone.
        let settings = crate::tmp::TempDir::new_in(&std::env::temp_dir())?;
        let overrides = settings.path().join("redirects");
        for key in &no_redirect {
            self.run(
                None,
                &[
                    "config".as_ref(),
                    "--file".as_ref(),
                    overrides.as_os_str(),
                    "--replace-all".as_ref(),
                    key.as_ref(),
                    "false".as_ref(),
                ],
                &[],
                self.timeout,
            )?;
        }
        let mut include = std::ffi::OsString::from("include.path=");
        include.push(&overrides);
        let mut args: Vec<&OsStr> = vec!["-c".as_ref(), &include];
        for c in [
            "fetch.fsckObjects=true",
            "transfer.fsckObjects=true",
            "http.followRedirects=false",
            "protocol.version=2",
            "fetch.writeCommitGraph=false",
            "maintenance.auto=false",
            "gc.auto=0",
        ] {
            args.push("-c".as_ref());
            args.push(c.as_ref());
        }
        for a in ["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", "--no-recurse-submodules", "--no-auto-gc"] {
            args.push(a.as_ref());
        }
        match depth {
            Depth::Latest => args.push("--depth=1".as_ref()),
            // the whole history now, where only latest commits were fetched before: only the
            // fallback to the whole library (7.3)
            Depth::Whole if repo.join("shallow").is_file() => args.push("--unshallow".as_ref()),
            _ => {}
        }
        args.push("--".as_ref());
        args.push(address.as_ref());
        for s in &specs {
            args.push(s.as_ref());
        }
        // ssh never asks: the user's own command is kept, else one in batch mode
        let own_ssh = ssh_set_by_user()
            || self
                .run_maybe(Some(repo), &["config", "--get", "core.sshCommand"])
                .ok()
                .flatten()
                .is_some_and(|c| !c.is_empty());
        let mut env: Vec<(&str, &OsStr)> = vec![
            ("GIT_ALLOW_PROTOCOL", self.allow_protocol.as_ref()),
            ("GCM_INTERACTIVE", "never".as_ref()),
            ("SSH_ASKPASS_REQUIRE", "never".as_ref()),
        ];
        if !own_ssh {
            env.push(("GIT_SSH_COMMAND", SSH_COMMAND.as_ref()));
        }
        self.run(Some(repo), &args, &env, self.network_timeout).map(|_| ())
    }

    fn effective_address(&self, address: &str) -> Result<String> {
        self.effective_address_in(address, &std::env::temp_dir())
    }
}

impl SystemGit {
    fn effective_address_in(&self, address: &str, scratch: &Path) -> Result<String> {
        if address.is_empty() || address.starts_with('-') {
            return Err(GitError::BadArgument(format!("{address:?}")));
        }
        // git applies the user's insteadOf here, and connects nowhere; in an empty directory of
        // its own, so that no repository where toa runs puts its settings in (chapter 11)
        let empty = crate::tmp::TempDir::new_in(scratch)?;
        let ceiling = empty.path().parent().unwrap_or(empty.path()).as_os_str().to_owned();
        let args: [&OsStr; 3] = ["ls-remote".as_ref(), "--get-url".as_ref(), address.as_ref()];
        let out = self.run(Some(empty.path()), &args, &[("GIT_CEILING_DIRECTORIES", &ceiling)], self.timeout)?;
        String::from_utf8(out).map_err(|_| GitError::Unreadable(shown(&args))).map(|s| s.trim_end().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which attributes have a file hashed at its own path (codex-r1, codex-s3).
    #[test]
    fn attributes_asked_at_each_path() {
        let a = |pairs: &[(&str, &str)]| -> Vec<u8> {
            pairs.iter().flat_map(|(n, v)| [n.as_bytes(), b"\0", v.as_bytes(), b"\0"].concat()).collect()
        };
        for (pairs, autocrlf, want) in [
            (vec![("filter", "lfs")], false, true),
            (vec![("filter", "unset")], false, true),
            (vec![("filter", "unspecified")], false, true),
            (vec![("ident", "set")], false, true),
            (vec![("ident", "unset")], false, false),
            (vec![("text", "set")], false, true),
            (vec![("crlf", "set")], false, true),
            (vec![("text", "auto")], true, false),
            (vec![("text", "unset")], false, false),
            (vec![("text", "unset")], true, true),
            (vec![("text", "unset"), ("eol", "lf")], false, true),
            (vec![("text", "unset"), ("eol", "set")], false, false),
            (vec![("text", "unset"), ("crlf", "input")], false, true),
            (vec![("crlf", "unset"), ("text", "unset")], false, true),
            (vec![("crlf", "input")], false, false),
            (vec![("eol", "crlf")], false, false),
            (vec![("working-tree-encoding", "set")], false, true),
            (vec![("working-tree-encoding", "UTF-16")], false, false),
            (vec![("diff", "set"), ("merge", "unset")], true, false),
        ] {
            assert_eq!(by_path(&a(&pairs), autocrlf), want, "{pairs:?}, autocrlf {autocrlf}");
        }
    }

    #[test]
    fn arguments_that_look_like_options_are_refused() {
        assert!(safe_arg("--upload-pack=x").is_err());
        assert!(safe_arg("").is_err());
        assert!(safe_arg("a b").is_err());
        assert!(safe_arg("main").is_ok());
        let g = SystemGit::new();
        assert!(matches!(g.object_at(Path::new("."), "-x", "a"), Err(GitError::BadArgument(_))));
    }

    #[test]
    fn listing_records_are_read() {
        let e = parse_list_record(b"100644 blob 0123456789012345678901234567890123456789      12\ta/b c").unwrap();
        assert_eq!((e.mode.as_str(), e.size, e.path.as_str()), ("100644", Some(12), "a/b c"));
        let t = parse_list_record(b"040000 tree 0123456789012345678901234567890123456789       -\ta").unwrap();
        assert!(t.is_tree() && t.size.is_none());
        assert!(parse_list_record(b"garbage").is_err());
    }

    /// The minimum of git by its use (review 8, S12): what each use asks of it, said with the
    /// use; and outside a repository, a git missing or too old is not asked at all.
    #[test]
    fn git_too_old_by_its_use() {
        let old = |v: (u32, u32), text: &str| {
            let g = SystemGit::new();
            let _ = g.version.set(Ok((v, text.to_string())));
            g
        };
        let g = old((2, 25), "2.25.1");
        assert_eq!(g.version().unwrap(), (2, 25), "2.25 seals");
        let e = g.need(MIN_DOWNLOAD, "downloading").unwrap_err().to_string();
        assert_eq!(e, "git 2.25.1 is too old: downloading needs git 2.29 or later");
        let g = old((2, 17), "2.17.1");
        assert_eq!(g.version().unwrap_err().to_string(), "git 2.17.1 is too old: toa needs git 2.24 or later");
        // outside a repository: no git is needed to say so
        let out = crate::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
        assert!(!out.path().ancestors().any(|d| d.join(".git").exists()), "the temporary directory is in a repository");
        assert!(matches!(g.toplevel(out.path()), Ok(None)));
        let missing = SystemGit { exe: "toa-no-such-git".into(), ..SystemGit::new() };
        assert!(matches!(missing.toplevel(out.path()), Ok(None)));
        // inside one, it is needed, and its absence is said
        std::fs::create_dir(out.path().join(".git")).unwrap();
        std::fs::create_dir(out.path().join("sub")).unwrap();
        assert!(matches!(g.toplevel(&out.path().join("sub")), Err(GitError::TooOld { .. })));
        assert!(matches!(missing.toplevel(out.path()), Err(GitError::Missing(_))));
    }
    #[test]
    fn url_rewriting_does_not_read_the_scratch_parent_repository() {
        let mut git = SystemGit::new();
        git.env.extend([
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CONFIG_GLOBAL".into(), std::ffi::OsString::new()),
        ]);
        let root = crate::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
        let repo = root.path().join("parent");
        std::fs::create_dir(&repo).unwrap();
        let args = ["init".as_ref(), "-q".as_ref()];
        if matches!(git.run(Some(&repo), &args, &[], git.timeout), Err(GitError::Missing(_))) {
            return;
        }
        let original = "https://source.invalid/toa.git";
        let config = repo.join(".git/config");
        let mut options = std::fs::OpenOptions::new().append(true).open(config).unwrap();
        writeln!(options, "[url \"https://local.invalid/\"]\n\tinsteadOf = https://source.invalid/").unwrap();
        let rewrite = git.run_text(Some(&repo), &["ls-remote", "--get-url", original]).unwrap();
        assert_eq!(rewrite, "https://local.invalid/toa.git");
        assert_eq!(git.effective_address_in(original, &repo).unwrap(), original);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod process_tests {
    use super::*;

    #[test]
    fn timeout_ends_a_detached_descendant_and_preserves_unrelated_children() {
        use std::os::fd::{AsFd, AsRawFd};

        let script = "import os, sys, time\nif os.fork() == 0:\n    os.setsid()\n    print(os.getpid(), file=sys.stderr, flush=True)\n    time.sleep(60)";
        let mut command = Command::new("python3");
        command.args(["-c", script]).stdout(Stdio::piped()).stderr(Stdio::piped());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let Ok(mut child) = command.spawn() else { return };

        // Reap the direct child before the watchdog starts, and wait for its orphan to detach.
        assert!(child.wait().unwrap().success());
        let mut witness = BufReader::new(child.stderr.take().unwrap());
        let mut pid = String::new();
        witness.read_line(&mut pid).unwrap();
        let pid: u32 = pid.trim().parse().unwrap();

        // This process has the read end of the same pipe as the caller. It must be left alone.
        let reader = child.stdout.as_ref().unwrap().as_fd().try_clone_to_owned().unwrap();
        let mut unrelated = Command::new("sleep").arg("60").stdin(Stdio::from(reader)).spawn().unwrap();
        let started = std::time::Instant::now();
        let result = wait_with_timeout(child, Duration::from_millis(750));
        let elapsed = started.elapsed();

        // SIGKILL is asynchronous. Wait for the child's inherited stderr to close within the
        // test's existing deadline, without guessing when its state in /proc will change.
        let mut fd = libc::pollfd { fd: witness.get_ref().as_raw_fd(), events: 0, revents: 0 };
        let left = Duration::from_secs(5).saturating_sub(elapsed);
        // SAFETY: fd describes one live descriptor borrowed from witness.
        let ready =
            unsafe { libc::poll(&raw mut fd, 1, libc::c_int::try_from(left.as_millis()).unwrap_or(libc::c_int::MAX)) };
        let ended = ready == 1 && fd.revents & libc::POLLHUP != 0;
        if !ended {
            crate::proc::kill_tree(pid);
        }
        let alive = unrelated.try_wait().unwrap().is_none();
        let _ = unrelated.kill();
        let _ = unrelated.wait();

        assert!(result.unwrap().3);
        assert!(alive, "another library caller's process should still run");
        assert!(ended, "the detached child still holds its output pipe");
        assert!(elapsed < Duration::from_secs(5));
    }
}
