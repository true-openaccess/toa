//! Helpers of the tests that build git repositories: a temporary directory per test, and the
//! system git with the user's own settings kept out.

#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Stdio};

use toa_repo::builtin::BuiltinGit;
use toa_repo::git::{Git, SystemGit};

#[path = "scratch.rs"]
mod scratch;
#[allow(unused_imports)]
pub use scratch::{copy_exe, Scratch};

/// A fresh, empty directory under the system's temporary directory.
pub fn temp(label: &str) -> Scratch {
    Scratch::new("toa-tests", label)
}

/// The environment that keeps the user's and the system's git settings out of a test.
pub fn env(home: &Path) -> Vec<(String, String)> {
    let cfg = home.join("gitconfig");
    if !cfg.exists() {
        std::fs::write(&cfg, b"").unwrap();
    }
    let h = home.to_string_lossy().to_string();
    vec![
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), cfg.to_string_lossy().to_string()),
        ("HOME".into(), h.clone()),
        ("XDG_CONFIG_HOME".into(), h),
        ("GIT_AUTHOR_NAME".into(), "Test".into()),
        ("GIT_AUTHOR_EMAIL".into(), "test@example.org".into()),
        ("GIT_COMMITTER_NAME".into(), "Test".into()),
        ("GIT_COMMITTER_EMAIL".into(), "test@example.org".into()),
        ("GIT_AUTHOR_DATE".into(), "2026-11-23T12:00:00Z".into()),
        ("GIT_COMMITTER_DATE".into(), "2026-11-23T12:00:00Z".into()),
    ]
}

/// The system git as the tool runs it, with the test's environment.
pub fn system_git(home: &Path) -> SystemGit {
    // a git too old for the tests says so, rather than failing somewhere in a fixture
    if let Err(e) = SystemGit::new().version() {
        panic!("these tests need git {}.{} or later: {e}", toa_repo::git::MIN_VERSION.0, toa_repo::git::MIN_VERSION.1);
    }
    let mut g = SystemGit::new();
    g.env = env(home).into_iter().map(|(k, v)| (k.into(), v.into())).collect();
    g
}

/// The built-in git as the tests run it: only each repository's own settings, and local
/// addresses allowed for fetching.
pub fn builtin_git() -> BuiltinGit {
    let mut g = BuiltinGit::new();
    g.isolated = true;
    g.allow_protocol = "https:ssh:file".into();
    g
}

/// The git that reads libraries and fetches in this run: the built-in one when
/// `TOA_TEST_GIT=builtin`, else the system git. CI runs the tests both ways (tools.md 9.5).
/// Sealing's second computation and committing always use the system git.
pub fn reader(home: &Path) -> Box<dyn Git> {
    match std::env::var("TOA_TEST_GIT").as_deref() {
        Ok("builtin") => Box::new(builtin_git()),
        _ => {
            let mut g = system_git(home);
            g.allow_protocol = "https:ssh:file".into();
            Box::new(g)
        }
    }
}

/// Run git in `dir` for the test itself; the trimmed standard output.
pub fn git(home: &Path, dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> String {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).args(args);
    for (k, v) in env(home) {
        c.env(k, v);
    }
    c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().expect("git runs");
    if let Some(b) = stdin {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(b).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Write a file, making its directories; bytes as they are.
pub fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A new repository with a `.gitattributes` of a library (6.1) and a branch `main`.
pub fn library(home: &Path, dir: &Path) {
    git(home, dir, &["init", "--quiet", "--object-format=sha1"], None);
    git(home, dir, &["symbolic-ref", "HEAD", "refs/heads/main"], None);
    write(&dir.join(".gitattributes"), b"* -text\n");
}

pub fn commit_all(home: &Path, dir: &Path, msg: &str) -> String {
    git(home, dir, &["add", "--all"], None);
    git(home, dir, &["commit", "--quiet", "-m", msg], None);
    git(home, dir, &["rev-parse", "HEAD"], None)
}

/// A module definition draft of TOA 0.2 (chapter 12) in `dir`: its manifest and `ifc.yaml`.
pub fn ifc_draft(dir: &Path, module: &str) {
    write(&dir.join("toa.yaml"), format!("toa: 1\ntype: ifc\ntitle: {module}\nlicense: MIT\n").as_bytes());
    write(&dir.join("ifc.yaml"), format!("module: {module}\npins:\n- {{name: a}}\n").as_bytes());
}

/// A circuit netlist draft of TOA 0.2 (chapter 13) in `dir`, implementing `ifc` (a draft name or an
/// object name), with `base` when given, and its netlist `n.scs`.
pub fn ckt_draft(dir: &Path, ifc: &str, base: Option<&str>) {
    let base = base.map(|b| format!("base: {b}\n")).unwrap_or_default();
    write(
        &dir.join("toa.yaml"),
        format!("toa: 1\ntype: ckt\ntitle: S\nlicense: MIT\n{base}dependencies:\n  toa: [{ifc}]\n").as_bytes(),
    );
    write(
        &dir.join("ckt.yaml"),
        format!("ifc: {ifc}\nsubckt: x\nform: ideal\nfiles:\n  netlist: [n.scs]\n").as_bytes(),
    );
    write(&dir.join("n.scs"), b"subckt x a\nends x\n");
}

/// The directory holding the workspace executables (`toa`, `toa-ifc`…): Cargo puts final binaries
/// beside `CARGO_BIN_EXE_toa-fake-tool` even when `build.build-dir` separates intermediate test
/// executables from the target directory. Falls back to searching above `current_exe()`.
#[allow(dead_code)]
pub fn bin_dir() -> std::path::PathBuf {
    let ifc = format!("toa-ifc{}", std::env::consts::EXE_SUFFIX);
    if let Some(dir) = option_env!("CARGO_BIN_EXE_toa-fake-tool")
        .map(Path::new)
        .and_then(Path::parent)
        .filter(|d| d.join(&ifc).is_file())
    {
        return dir.to_path_buf();
    }
    let exe = std::env::current_exe().unwrap();
    if let Some(dir) = exe.ancestors().skip(1).find(|d| d.join(&ifc).is_file()) {
        return dir.to_path_buf();
    }
    panic!(
        "the type tools are not built in {} or above {}: run cargo test --workspace, or cargo build -p toa-cli, first",
        option_env!("CARGO_BIN_EXE_toa-fake-tool")
            .and_then(|p| Path::new(p).parent())
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "<unknown>".into()),
        exe.display()
    );
}

/// The type tools as built for these tests (`cargo test --workspace` builds them); each must answer
/// `-V --json`, or the tests stop saying so.
#[allow(dead_code)]
pub fn tools() -> std::rc::Rc<toa_repo::tools::Tools> {
    let dir = bin_dir();
    let tools = toa_repo::tools::Tools::in_dirs(vec![dir.clone()]);
    for p in ["ifc", "ckt", "tbn", "tpl", "evd", "adp", "doc", "lib"] {
        if let Err(why) = tools.find(p) {
            panic!("toa-{p} in {}: {why}", dir.display());
        }
    }
    std::rc::Rc::new(tools)
}
