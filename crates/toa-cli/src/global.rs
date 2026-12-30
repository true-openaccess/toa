//! The global options (docs/toa-commands.md 2.1) and what follows from them: the workspace (2.1,
//! 2.4), the hosts that may be connected to (2.5), the git used (2.1), the type tools (5.2) and
//! the handling of Ctrl-C (2.7).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use toa_repo::find::Finder;
use toa_repo::tools::Tools;

use crate::args::Parsed;

/// The global options as given.
#[derive(Debug, Clone, Default)]
pub struct Global {
    pub json: bool,
    rnl_paths: Vec<PathBuf>,
    pub offline: bool,
    pub hosts: Vec<String>,
    pub yes: bool,
    /// `-w`, as given.
    pub workspaces: Vec<String>,
    pub no_workspace: bool,
    pub git: toa_repo::git::Choice,
    /// `--tool-timeout SECONDS`: how long a call of a type tool may take; none when not given.
    pub tool_timeout: Option<std::time::Duration>,
}

/// The workspace: the lists, the directories and the addresses to look in.
#[derive(Debug, Clone, Default)]
pub struct Workspace {
    /// The user's own workspace lists: the default one (unless `--no-workspace`) and those given
    /// with `-w FILE`. Only these give file lines and hosts connected to without asking (2.5).
    pub lists: Vec<PathBuf>,
    /// The library lists of the directories given with `-w DIR` that have one: someone else's,
    /// read as a library's.
    pub libraries: Vec<PathBuf>,
    /// Directories given that have no library list: their objects at any depth.
    pub dirs: Vec<PathBuf>,
    /// Addresses of libraries given: taken as included by the list.
    pub addresses: Vec<String>,
}

impl Global {
    /// Read the global options; `-C` changes the directory now.
    pub fn of(p: &Parsed) -> Result<Global, String> {
        if let Some(dir) = p.value("C") {
            std::env::set_current_dir(dir).map_err(|e| format!("cannot change to {dir}: {e}"))?;
        }
        let git = match p.value("git") {
            Some(v) => v.parse::<toa_repo::git::Choice>()?,
            None => toa_repo::git::Choice::Auto,
        };
        let tool_timeout = match p.value("tool-timeout") {
            Some(v) => match v.parse::<u64>() {
                Ok(s) if s > 0 => Some(std::time::Duration::from_secs(s)),
                _ => return Err(format!("--tool-timeout takes a number of seconds, 1 or more, not {v:?}")),
            },
            None => None,
        };
        let mut rnl_paths = Vec::new();
        for dir in p.values("rnl-path") {
            let path = PathBuf::from(&dir);
            if !toa_repo::fs::is_real_dir(&path) {
                return Err(format!("--rnl-path expects a real directory: {dir}"));
            }
            rnl_paths.push(std::path::absolute(path).map_err(|e| format!("--rnl-path {dir}: {e}"))?);
        }
        Ok(Global {
            rnl_paths,
            tool_timeout,
            json: p.has("json"),
            offline: p.has("offline"),
            hosts: p.values("allow-host").into_iter().map(|h| h.to_ascii_lowercase()).collect(),
            yes: p.has("yes"),
            workspaces: p.values("workspace"),
            no_workspace: p.has("no-workspace"),
            git,
        })
    }

    /// The workspace (2.1): `-w` adds to the default list in the current directory,
    /// unless `--no-workspace`.
    pub fn workspace(&self) -> Result<Workspace, String> {
        let mut w = Workspace::default();
        if !self.no_workspace {
            let (found, skipped) = toa_repo::fetch::find_workspace(Path::new("."));
            // said once a run: which list was passed over, and which one is used (5.1)
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !skipped.is_empty() && !SAID.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let used = found.as_ref().map_or("none".to_string(), |f| format!("{:?}", f));
                for s in &skipped {
                    eprintln!(
                        "toa: {} is in a library, so it is not your own workspace list: passed over; the one used: {used}",
                        format_args!("{s:?}")
                    );
                }
            }
            if let Some(l) = found {
                w.lists.push(l);
            }
        }
        for given in &self.workspaces {
            if given.starts_with("https://") || given.starts_with("ssh://") {
                w.addresses.push(given.clone());
                continue;
            }
            let p = std::path::absolute(given).map_err(|e| format!("-w {given}: {e}"))?;
            // a list given by name is read as written, at once: a broken one is a usage error,
            // not a workspace taken for empty (2.7)
            if p.is_file() {
                let (kind, limit) = toa_repo::fetch::list_kind_of(&p);
                let bytes = toa_repo::fs::read_plain(&p, limit as u64).map_err(|e| format!("-w {given}: {e}"))?;
                // read strictly; in someone else's list its file lines are no reason to stop: they
                // are left out later, and said (5.1)
                let r = toa_core::source::read(&bytes, true, kind, limit, given);
                let others = toa_repo::fetch::is_others_list(&p);
                let fatal = r.problems.iter().find(|x| {
                    x.is_error()
                        && !(others && x.message.starts_with("a file line, which only a list of this machine has"))
                });
                if let Some(pr) = fatal {
                    return Err(format!("-w {given} cannot be read as a source list: {pr}"));
                }
            }
            if p.is_file() && toa_repo::fetch::is_others_list(&p) {
                // a library's list, or a list in a library: given to look in, not your own; its
                // hosts are asked as any other's, its file lines left out (5.1, 2.5)
                if !w.libraries.iter().any(|l| same_dir(l, &p)) {
                    w.libraries.push(p);
                }
            } else if p.is_file() {
                if !w.lists.iter().any(|l| same_dir(l, &p)) {
                    w.lists.push(p);
                }
            } else if p.is_dir() {
                // a library's list, and the checkout itself, which may be walked instead of
                // reading its list (8.1)
                let lib = p.join(toa_core::source::LIBRARY_LIST);
                if lib.is_file() && !w.libraries.iter().any(|l| same_dir(l, &lib)) {
                    w.libraries.push(lib);
                }
                if !w.dirs.iter().any(|d| same_dir(d, &p)) {
                    w.dirs.push(p);
                }
            } else {
                return Err(format!("-w {given}: no such list or directory, and not an https:// or ssh:// address"));
            }
        }
        Ok(w)
    }

    /// The finder of 2.4: right in `direct` (the directories of the arguments given as
    /// directories, then the current directory), then at any depth in the workspace.
    pub fn finder(&self, direct: Vec<PathBuf>) -> Result<Finder, String> {
        let w = self.workspace()?;
        let mut direct = direct;
        if let Ok(c) = std::env::current_dir() {
            if !direct.iter().any(|d| same_dir(d, &c)) {
                direct.push(c);
            }
        }
        Ok(Finder::new(direct, w.deep()))
    }

    /// What the type tools are given of these options: the workspace, the hosts.
    pub fn forward(&self) -> Vec<OsString> {
        let mut out: Vec<OsString> = Vec::new();
        for w in &self.workspaces {
            out.push("-w".into());
            match std::path::absolute(w) {
                Ok(p) if !w.contains("://") => out.push(p.into_os_string()),
                _ => out.push(w.into()),
            }
        }
        if self.no_workspace {
            out.push("--no-workspace".into());
        }
        if self.offline {
            out.push("--offline".into());
        }
        for h in &self.hosts {
            out.push("--allow-host".into());
            out.push(h.into());
        }
        if self.yes {
            out.push("-y".into());
        }
        if let Some(t) = self.tool_timeout {
            out.push("--tool-timeout".into());
            out.push(t.as_secs().to_string().into());
        }
        out
    }

    /// The type tools, with these options to hand on.
    pub fn tools(&self) -> Rc<Tools> {
        let mut t = Tools::from_env();
        t.forward = self.forward();
        t.rnl_paths.clone_from(&self.rnl_paths);
        t.timeout = self.tool_timeout;
        Rc::new(t)
    }

    /// The installed git for sealing and freezing (7.1), whatever the download backend.
    /// Repository discovery looks for a working tree before asking git for its version.
    pub fn sealing_git(&self) -> Box<dyn toa_repo::git::Git> {
        Box::new(toa_repo::git::SystemGit::new())
    }

    /// The git chosen by the download option, with a note when the built-in git stands in.
    pub fn open_git(&self) -> Result<Box<dyn toa_repo::git::Git>, String> {
        let (g, note) = toa_repo::git::choose(self.git)?;
        if let Some(n) = note {
            eprintln!("note: {n}");
        }
        Ok(g)
    }
}

impl Workspace {
    /// The directories explicitly given, with a library list retaining its library root.
    pub fn library_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = self.dirs.clone();
        for list in &self.libraries {
            if let Some(dir) = list.parent().filter(|_| {
                list.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(toa_core::source::LIBRARY_LIST))
            }) {
                if !dirs.iter().any(|d| same_dir(d, dir)) {
                    dirs.push(dir.to_path_buf());
                }
            }
        }
        dirs
    }

    /// The directories to look in at any depth: those given, and those the lists name by `local`
    /// sources.
    pub fn deep(&self) -> Vec<PathBuf> {
        let mut out = self.library_dirs();
        for l in &self.lists {
            if let Ok(w) = toa_repo::fetch::read_workspace(l) {
                for d in toa_repo::fetch::local_dirs(&w) {
                    if !out.contains(&d) {
                        out.push(d);
                    }
                }
            }
        }
        out
    }
}

/// Whether two paths name the same directory.
pub fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

static WRITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The command changes files: Ctrl-C then lets it undo what it did (2.7) instead of stopping at
/// once.
pub fn writing() {
    WRITING.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(not(target_os = "wasi"))]
fn on_interrupt() {
    toa_repo::interrupt();
    if !WRITING.load(std::sync::atomic::Ordering::SeqCst) {
        quit_now();
    }
}

#[cfg(unix)]
fn quit_now() {
    // only what is safe in a signal handler
    unsafe { libc::_exit(130) }
}

#[cfg(not(any(unix, target_os = "wasi")))]
fn quit_now() {
    std::process::exit(130)
}

/// Catch Ctrl-C (2.7): a command that changes files notes it and stops between steps, undoing
/// what it did; any other stops at once. Exit code 130 either way.
pub fn catch_interrupt() {
    #[cfg(unix)]
    {
        extern "C" fn handler(_: libc::c_int) {
            on_interrupt();
        }
        // a function pointer of the type `signal` calls, given as the address `sighandler_t` is
        let handler: extern "C" fn(libc::c_int) = handler;
        // SAFETY: the handler only stores to an atomic or ends the process (`on_interrupt`), and
        // `sighandler_t` is an integer as wide as a pointer on every Unix the tools build for
        unsafe {
            libc::signal(libc::SIGINT, handler as libc::sighandler_t);
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT};
        unsafe extern "system" fn handler(kind: u32) -> windows_sys::core::BOOL {
            if kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT {
                on_interrupt();
                return 1;
            }
            0
        }
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
}
