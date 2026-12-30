//! The type tools `toa-<prefix>`, as the core calls them (docs/toa-commands.md 5.2).
//!
//! - **Where:** only in the directory of the running `toa`, then in the absolute entries of
//!   `PATH`. Never the current directory, never a relative entry of `PATH`. On Windows only
//!   `.exe`: a `.cmd` or `.bat` goes through `cmd.exe`, which may read characters of the
//!   arguments as commands, so a `toa-ckt.cmd` in a cloned library is never run.
//! - **Version:** `toa-<prefix> -V --json` first; a tool of another TOA version is not called.
//! - **Calls:** `schema`, `template` and `check --json`. A tool that exits with 2, crashes or
//!   writes no last line has not done its check: the check is incomplete and cannot be let pass.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use serde_json::Value as J;
use toa_core::problem::{Level, Problem};
use toa_core::schema::Schema;

/// The version of TOA this tool implements.
pub const TOA_VERSION: &str = "0.3";

/// A type tool found and of the right version.
#[derive(Debug, Clone)]
pub struct Tool {
    pub prefix: String,
    pub path: PathBuf,
    pub version: String,
    pub toa: String,
}

/// What a type tool's `check` gave.
#[derive(Debug, Default)]
pub struct Checked {
    pub problems: Vec<Problem>,
    /// What it did not check: what, and why.
    pub unchecked: Vec<(String, String)>,
    /// Why the check could not be done: a crash, exit code 2, no last line.
    pub incomplete: Option<String>,
}

/// The minimum RNL core version that supports read-only `rnl dump --request`.
pub(crate) const MIN_RNL_VERSION: (u64, u64, u64) = (0, 6, 5);

/// The type tools of this run.
#[derive(Debug)]
pub struct Tools {
    dirs: Vec<PathBuf>,
    /// Global options to hand on: `-w`, `--offline`, `--allow-host`, `-y`, `--tool-timeout`.
    pub forward: Vec<OsString>,
    /// External layout roots for check only.
    pub lay_mounts: Vec<OsString>,
    /// Local package roots for name-based RNL checks only.
    pub rnl_paths: Vec<PathBuf>,
    /// How long one call may take (`--tool-timeout`); none when the user gives none. A call that
    /// runs over is ended, and the check is incomplete.
    pub timeout: Option<std::time::Duration>,
    found: RefCell<BTreeMap<String, Result<Tool, String>>>,
    schemas: RefCell<BTreeMap<String, Result<Definition, String>>>,
    rnl: RefCell<Option<Result<PathBuf, RnlError>>>,
}

/// A field definition: a built-in one, or one a type tool gave (code review A2: held while the
/// tools are, not leaked for the rest of the run).
#[derive(Clone, Debug)]
pub enum Definition {
    Standard(&'static Schema),
    Tool(Rc<Schema>),
}

impl std::ops::Deref for Definition {
    type Target = Schema;

    fn deref(&self) -> &Schema {
        match self {
            Definition::Standard(s) => s,
            Definition::Tool(s) => s,
        }
    }
}

/// The file name of a type tool on this system.
pub fn file_name(prefix: &str) -> String {
    if cfg!(windows) {
        format!("toa-{prefix}.exe")
    } else {
        format!("toa-{prefix}")
    }
}

#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

/// What is said of a program named `toa-…` that does not answer `-V --json`: not a type tool
/// (docs/toa-commands.md 2.1), such as one an older version left beside `toa`.
pub const NOT_A_TOOL: &str = "does not answer -V --json, so it is not a type tool";

/// Whether a call of a type tool ended as one that finished does (docs/toa-commands.md 2.6, 5.2):
/// exit 0 and, as the last line, a `result` whose `status` is `done`. What a tool wrote before it
/// failed is never taken (code review E7).
fn finished(t: &Path, sub: &str, out: &std::process::Output) -> Result<(), String> {
    let text = String::from_utf8_lossy(&out.stdout);
    let done = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<J>(l).ok())
        .is_some_and(|j| j["kind"] == "result" && j["status"] == "done");
    if out.status.success() && done {
        return Ok(());
    }
    let how = match out.status.code() {
        Some(0) => "exited 0 without a last line result done".to_string(),
        Some(c) => format!("exited {c}"),
        None => "was ended".to_string(),
    };
    Err(format!("{} {sub} did not finish: it {how}", t.display()))
}

/// RNL 16.2 searches the root and one level of version directories.
fn add_rnl_packages(request: &mut J, roots: &[PathBuf]) -> std::io::Result<()> {
    const FILE_LIMIT: u64 = 16 * 1024 * 1024;
    let mut remaining = 64 * 1024 * 1024;
    let mut scopes = Vec::new();
    for (index, root) in roots.iter().enumerate() {
        let scope = format!("rnl-path-{index}");
        let mut dirs = vec![(root.clone(), String::new())];
        while let Some((dir, prefix)) = dirs.pop() {
            crate::fs::check_real_dir(&dir)?;
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else { continue };
                if name.starts_with('.') || toa_core::tree::rel_path_problem(&name).is_some() {
                    continue;
                }
                let path = entry.path();
                if prefix.is_empty() && crate::fs::is_real_dir(&path) {
                    dirs.push((path, format!("{name}/")));
                } else if name.ends_with(".rnl") && crate::fs::is_real_file(&path) {
                    let bytes = crate::fs::read_plain(&path, FILE_LIMIT.min(remaining))?;
                    remaining -= bytes.len() as u64;
                    let Ok(text) = String::from_utf8(bytes) else { continue };
                    let key = format!("{scope}/{prefix}{name}");
                    request["files"][&key] = J::String(text);
                    request["formats"][&key] = J::String("rnl".into());
                }
            }
        }
        scopes.push(scope);
    }
    request["package_dirs"] = serde_json::json!(scopes);
    Ok(())
}

impl Tools {
    /// The places 5.2 allows: the directory of this program, then the absolute entries of `PATH`.
    pub fn from_env() -> Tools {
        let mut dirs = Vec::new();
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            dirs.push(d);
        }
        if let Some(path) = std::env::var_os("PATH") {
            for d in std::env::split_paths(&path) {
                if d.is_absolute() && !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
        }
        Tools::in_dirs(dirs)
    }

    pub fn in_dirs(dirs: Vec<PathBuf>) -> Tools {
        Tools {
            dirs,
            forward: Vec::new(),
            lay_mounts: Vec::new(),
            rnl_paths: Vec::new(),
            timeout: None,
            found: RefCell::default(),
            schemas: RefCell::default(),
            rnl: RefCell::default(),
        }
    }

    /// Where the tool for `prefix` would be, before its version is asked.
    pub fn locate(&self, prefix: &str) -> Option<PathBuf> {
        if !toa_core::name::is_prefix(prefix) {
            return None;
        }
        let f = file_name(prefix);
        self.dirs
            .iter()
            .map(|d| d.join(&f))
            .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file() || m.file_type().is_symlink()))
    }

    /// Every type tool in the places, by prefix, each asked for its version.
    pub fn all(&self) -> Vec<Result<Tool, (String, String)>> {
        let mut prefixes: Vec<String> = Vec::new();
        for d in &self.dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                let stem = if cfg!(windows) { n.strip_suffix(".exe") } else { Some(n.as_str()) };
                if let Some(p) = stem.and_then(|s| s.strip_prefix("toa-")) {
                    if toa_core::name::is_prefix(p) && !prefixes.iter().any(|x| x == p) {
                        prefixes.push(p.to_string());
                    }
                }
            }
        }
        prefixes.sort();
        prefixes.into_iter().map(|p| self.find(&p).map_err(|e| (p, e))).collect()
    }

    /// The type tool for `prefix`, found and of this version of TOA; `Err` says why not.
    pub fn find(&self, prefix: &str) -> Result<Tool, String> {
        if let Some(r) = self.found.borrow().get(prefix) {
            return r.clone();
        }
        let r = self.ask_version(prefix);
        self.found.borrow_mut().insert(prefix.to_string(), r.clone());
        r
    }

    fn ask_version(&self, prefix: &str) -> Result<Tool, String> {
        let name = file_name(prefix);
        let Some(path) = self.locate(prefix) else { return Err(format!("{name} is not installed")) };
        let mut c = Command::new(&path);
        c.args(["-V", "--json"]).stdin(std::process::Stdio::null());
        let out = self.output(c, &path)?;
        let text = String::from_utf8_lossy(&out.stdout);
        let v = text
            .lines()
            .filter_map(|l| serde_json::from_str::<J>(l).ok())
            .find(|j| j["kind"] == "version")
            .ok_or_else(|| format!("{} {NOT_A_TOOL}", path.display()))?;
        if !out.status.success() {
            return Err(format!("{} could not report its version: {}", path.display(), out.status));
        }
        let toa = v["toa"].as_str().unwrap_or("").to_string();
        if toa != TOA_VERSION {
            return Err(format!("{name} implements TOA {toa}, this toa implements {TOA_VERSION}"));
        }
        Ok(Tool { prefix: prefix.to_string(), path, version: v["version"].as_str().unwrap_or("").to_string(), toa })
    }

    /// Run a call to its end, within the timeout when there is one: the output, or why not.
    fn output(&self, mut c: Command, what: &Path) -> Result<std::process::Output, String> {
        let Some(limit) = self.timeout else {
            return c.output().map_err(|e| format!("{} could not be run: {e}", what.display()));
        };
        c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        // a group of its own, so that the end of the time ends what it started too: a child of
        // it holding the pipes would keep the call waiting
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        let child = c.spawn().map_err(|e| format!("{} could not be run: {e}", what.display()))?;
        let (status, stdout, stderr, fired) =
            crate::git::wait_with_timeout(child, limit).map_err(|e| format!("{}: {e}", what.display()))?;
        if fired {
            return Err(format!("{} ran over --tool-timeout ({} s) and was ended", what.display(), limit.as_secs()));
        }
        Ok(std::process::Output { status, stdout, stderr })
    }

    fn command(&self, t: &Tool, sub: &str) -> Command {
        let mut c = Command::new(&t.path);
        c.arg(sub).stdin(std::process::Stdio::null());
        c
    }

    /// The field definition of a type that is not one of the standard ones, from its tool
    /// (`toa-<prefix> schema`). Standard types use the built-in ones (`toa_types::definitions`).
    pub fn schema(&self, prefix: &str) -> Result<Definition, String> {
        if let Some(s) = toa_types::definition(prefix) {
            return Ok(Definition::Standard(s));
        }
        if toa_types::is_known(prefix) {
            return Err(format!("the type {prefix} has no type file and no field definition"));
        }
        if let Some(r) = self.schemas.borrow().get(prefix) {
            return r.clone();
        }
        let r = self.ask_schema(prefix);
        self.schemas.borrow_mut().insert(prefix.to_string(), r.clone());
        r
    }

    fn ask_schema(&self, prefix: &str) -> Result<Definition, String> {
        let t = self.find(prefix)?;
        let mut c = self.command(&t, "schema");
        c.arg("--json");
        let out = self.output(c, &t.path)?;
        finished(&t.path, "schema", &out)?;
        #[derive(serde::Deserialize)]
        struct Reply<'a> {
            kind: String,
            #[serde(borrow)]
            schema: Option<&'a serde_json::value::RawValue>,
        }

        let text = String::from_utf8_lossy(&out.stdout);
        let reply = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Reply<'_>>(l).ok())
            .find(|r| r.kind == "schema")
            .ok_or_else(|| format!("{} schema gave no field definition", t.path.display()))?;
        // A null or missing schema is a type without a field definition (docs/toa-commands.md 5.1).
        let raw = reply
            .schema
            .ok_or_else(|| format!("{} gives no field definition for the type {prefix}", t.path.display()))?;
        let s = Schema::parse_text(raw.get())
            .map_err(|e| format!("the field definition of {prefix} cannot be used: {e}"))?;
        Ok(Definition::Tool(Rc::new(s)))
    }

    /// The files of an empty draft of a type that is not one of the standard ones, from its tool.
    pub fn template(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        let t = self.find(prefix)?;
        let mut c = self.command(&t, "template");
        c.arg("--json");
        let out = self.output(c, &t.path)?;
        finished(&t.path, "template", &out)?;
        let text = String::from_utf8_lossy(&out.stdout);
        let files: Vec<(String, Vec<u8>)> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<J>(l).ok())
            .filter(|j| j["kind"] == "file")
            .filter_map(|j| Some((j["path"].as_str()?.to_string(), j["content"].as_str()?.as_bytes().to_vec())))
            .collect();
        if files.is_empty() {
            return Err(format!("{} template gave no files", t.path.display()));
        }
        Ok(files)
    }

    /// `toa-<prefix> check --json -w <dir>... <targets>...` (5.2). `Err` when the tool is not
    /// installed. An installed tool which could not finish is incomplete.
    pub fn check(&self, prefix: &str, workspaces: &[PathBuf], targets: &[PathBuf]) -> Result<Checked, String> {
        let tool = match self.find(prefix) {
            Ok(tool) => tool,
            Err(why) if self.locate(prefix).is_none() => return Err(why),
            Err(why) => return Ok(Checked { incomplete: Some(why), ..Checked::default() }),
        };
        let all = self.check_batch(&tool, workspaces, targets);
        if all.incomplete.is_none() || targets.len() < 2 {
            return Ok(all);
        }
        // the tool failed on the batch: each target alone, so that one object's failure leaves
        // the others checked, and says which object it was (chapter 11: one object's error
        // affects only itself)
        let mut r = Checked::default();
        let mut failed = Vec::new();
        for t in targets {
            let one = self.check_batch(&tool, workspaces, std::slice::from_ref(t));
            r.problems.extend(one.problems);
            r.unchecked.extend(one.unchecked);
            if let Some(why) = one.incomplete {
                let shown = t.display().to_string().replace('\\', "/");
                failed.push(format!("{shown}: {why}"));
            }
        }
        if !failed.is_empty() {
            r.incomplete = Some(failed.join("; "));
        }
        Ok(r)
    }

    fn check_batch(&self, t: &Tool, workspaces: &[PathBuf], targets: &[PathBuf]) -> Checked {
        let mut c = self.command(t, "check");
        c.arg("--json");
        if matches!(t.prefix.as_str(), "ckt" | "ifc") {
            for dir in &self.rnl_paths {
                c.arg("--rnl-path").arg(dir);
            }
        }
        if t.prefix == "lay" {
            for mount in &self.lay_mounts {
                c.arg("--mount").arg(mount);
            }
        }
        c.args(&self.forward);
        for w in workspaces {
            c.arg("-w").arg(w);
        }
        c.arg("--");
        c.args(targets);
        // found and of this version: from here on, a failure is a check begun and not finished
        match self.output(c, &t.path) {
            Ok(out) => read_check(&out.stdout, out.status.code(), &file_name(&t.prefix)),
            Err(why) => Checked { incomplete: Some(why), ..Checked::default() },
        }
    }
}

impl Tools {
    /// `toa-<prefix> label --json -w <dir>... <targets>...` (docs/toa-commands.md 4.1, 5.2): the
    /// readable name suggested for each target, by its directory name. Those it cannot make are
    /// left out.
    pub fn labels(
        &self,
        prefix: &str,
        workspaces: &[PathBuf],
        targets: &[PathBuf],
    ) -> Result<BTreeMap<String, String>, String> {
        let t = self.find(prefix)?;
        let mut c = self.command(&t, "label");
        c.arg("--json");
        c.args(&self.forward);
        for w in workspaces {
            c.arg("-w").arg(w);
        }
        c.arg("--");
        c.args(targets);
        let out = self.output(c, &t.path)?;
        let mut m = BTreeMap::new();
        for l in String::from_utf8_lossy(&out.stdout).lines() {
            let Ok(j) = serde_json::from_str::<J>(l) else { continue };
            if j["kind"] == "label" {
                if let (Some(o), Some(x)) = (j["object"].as_str(), j["label"].as_str()) {
                    m.insert(o.to_string(), x.to_string());
                }
            }
        }
        Ok(m)
    }
}

/// A diagnostic of RNL on a netlist (`rnl dump`): its severity (`error`, `warning`, `hint`…),
/// code, message, file and line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RnlDiag {
    pub severity: String,
    pub code: String,
    pub message: String,
    pub file: String,
    pub line: Option<u64>,
}

/// Why `rnl` could not read a netlist or symbol package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RnlError {
    /// `rnl` is not installed or is older than 0.6.5: record as `unchecked`, not `incomplete`.
    Unavailable(String),
    /// `rnl` failed to run, timed out, exited non-zero, or wrote invalid output: record as `incomplete`.
    Failed(String),
}

/// Parse `rnl --version` stdout (e.g. `rnl 0.6.5 (e048a69)`).
/// Returns `(major, minor, patch, is_prerelease, display_version)` when stdout starts with `rnl `.
fn parse_rnl_version(stdout: &str) -> Option<(u64, u64, u64, bool, String)> {
    let line = stdout.lines().map(str::trim).find(|l| !l.is_empty())?;
    let rest = line.strip_prefix("rnl ")?;
    let token = rest.split_whitespace().next()?;
    let trimmed = token.strip_prefix('v').unwrap_or(token);
    let no_build = trimmed.split('+').next()?;
    let (core, is_prerelease) = match no_build.split_once('-') {
        Some((c, _)) => (c, true),
        None => (no_build, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, is_prerelease, trimmed.to_string()))
}

fn rnl_version_supported(major: u64, minor: u64, patch: u64, is_prerelease: bool) -> bool {
    (major, minor, patch) > MIN_RNL_VERSION || ((major, minor, patch) == MIN_RNL_VERSION && !is_prerelease)
}

fn rnl_rejects_request(stderr: &str) -> bool {
    stderr.contains("--request")
        && (stderr.contains("RNL8011")
            || stderr.contains("RNL8033")
            || stderr.contains("unknown option")
            || stderr.contains("not an option"))
}

fn laylark_version(text: &str) -> bool {
    let text = text.trim();
    let raw = match text.split_once("(language ") {
        Some((_, tail)) => tail.strip_suffix(')').unwrap_or(""),
        None => text.split_whitespace().last().unwrap_or("").trim_start_matches('v'),
    };
    raw == "0.2" || raw.strip_prefix("0.2.").is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

type MissingSlots = BTreeSet<(String, String)>;

// Root numbers vary with the load graph. The innermost load frame identifies
// the caller by the CLI mount name, even for nested relative imports.
fn expected_missing_slot(diag: &J, missing: &MissingSlots) -> bool {
    let Some(slot) = diag["message"].as_str().and_then(|s| s.strip_prefix("unmounted slot ")) else { return false };
    let Some((root, _)) = diag["context"]["stack"]
        .as_array()
        .and_then(|s| s.last())
        .and_then(|f| f["name"].as_str())
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    diag["code"] == "E4-9" && missing.contains(&(root.to_owned(), slot.to_owned()))
}

fn laylark_report(bytes: &[u8], exit: Option<i32>, missing: &MissingSlots) -> Result<Option<String>, String> {
    let Some(code @ (0 | 1)) = exit else { return Err(format!("Laylark check aborted (exit {exit:?})")) };
    let mut lines = std::str::from_utf8(bytes).map_err(|_| "invalid Laylark UTF-8")?.lines();
    let result: J =
        serde_json::from_str(lines.next_back().ok_or("empty Laylark report")?).map_err(|_| "invalid Laylark result")?;
    if result["type"] != "result"
        || result["status"] != (if code == 0 { "ok" } else { "error" })
        || result.get("exit_code").is_some_and(|v| v.as_i64() != Some(i64::from(code)))
    {
        return Err("unrecognized Laylark result".into());
    }
    let mut errors = Vec::new();
    for line in lines {
        let record: J = serde_json::from_str(line).map_err(|_| "invalid Laylark JSONL")?;
        match record["type"].as_str() {
            Some("progress") => (),
            Some("diag") => {
                let diag = record.get("diagnostic").unwrap_or(&record);
                let level = diag
                    .get("kind")
                    .or_else(|| diag.get("severity"))
                    .and_then(J::as_str)
                    .ok_or("invalid Laylark diagnostic")?;
                if level.eq_ignore_ascii_case("error") || level.eq_ignore_ascii_case("fatal") {
                    errors.push(diag.clone());
                }
            }
            _ => return Err("unexpected Laylark record".into()),
        }
    }
    if (code == 0) != errors.is_empty() {
        return Err("inconsistent Laylark diagnostics and exit status".into());
    }
    if errors.is_empty() {
        return Ok(None);
    }
    let unavailable = errors.iter().all(|e| expected_missing_slot(e, missing));
    let message = format!("Laylark check: {}", J::Array(errors));
    if unavailable {
        Err(message)
    } else {
        Ok(Some(message))
    }
}

fn checker_path(path: &Path) -> Result<PathBuf, String> {
    let real = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(windows)]
    if let Some(s) = real.to_str() {
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return Ok(format!(r"\\{unc}").into());
        }
        if let Some(drive) = s.strip_prefix(r"\\?\").filter(|d| d.as_bytes().get(1) == Some(&b':')) {
            return Ok(drive.into());
        }
    }
    Ok(real)
}

fn laylark_command(path: &Path, source: &Path, root: &Path, mounts: &[(String, PathBuf)]) -> Command {
    let mut cmd = Command::new(path);
    cmd.args(["check", "--json", "--workspace-root"]).arg(root);
    for (slot, dir) in mounts {
        let mut value = OsString::from(format!("{slot}="));
        value.push(dir);
        cmd.arg("--mount").arg(value);
    }
    cmd.arg(source).stdin(std::process::Stdio::null());
    cmd
}

/// A version-checked read-only Laylark runner shared by one object's modules.
pub struct LaylarkChecker {
    runner: Tools,
    path: PathBuf,
}

/// Per-root grants for a read-only layout check. A flat CLI mount list
/// only grants access to the workspace, never to the imported modules.
#[derive(Default)]
pub struct CheckRoots {
    pub paths: BTreeMap<String, PathBuf>,
    pub mounts: BTreeMap<String, BTreeMap<String, String>>,
    pub missing: MissingSlots,
}

impl LaylarkChecker {
    /// A failed file check leaves the remaining modules eligible for checking.
    pub fn check(&self, source: &Path, graph: &CheckRoots) -> Result<Option<String>, String> {
        let root = checker_path(&graph.paths["workspace"])?;
        let source = checker_path(source)?;
        let rel = source.strip_prefix(&root).map_err(|_| "Laylark source outside workspace root")?;
        if !source.is_file() {
            return Err("missing Laylark source".into());
        }
        let temp;
        let cmd = if graph.mounts.keys().any(|id| id != "workspace") {
            // Only an evaluation config can express mounts of mounted objects.
            let mut roots = serde_json::Map::new();
            for (id, path) in &graph.paths {
                let path = checker_path(path)?;
                let mut row = serde_json::json!({"path":path.to_str().ok_or("non-UTF-8 root")?});
                if let Some(slots) = graph.mounts.get(id) {
                    row["mounts"] = serde_json::json!(slots);
                }
                roots.insert(id.clone(), row);
            }
            let config = serde_json::json!({"schema":"laylark.eval_config","schema_version":"0.2",
                "entry_root":"workspace","entry_file":crate::rundir::shown(rel),"roots":roots});
            temp = crate::tmp::TempDir::new_in(&std::env::temp_dir()).map_err(|e| e.to_string())?;
            let file = temp.path().join("check.json");
            std::fs::write(&file, config.to_string()).map_err(|e| e.to_string())?;
            let mut cmd = Command::new(&self.path);
            cmd.args(["check", "--json", "--config"]).arg(checker_path(&file)?).stdin(std::process::Stdio::null());
            cmd
        } else {
            let mounts = graph
                .mounts
                .get("workspace")
                .into_iter()
                .flatten()
                .map(|(slot, id)| Ok((slot.clone(), checker_path(&graph.paths[id])?)))
                .collect::<Result<Vec<_>, String>>()?;
            laylark_command(&self.path, &source, &root, &mounts)
        };
        let out = self.runner.output(cmd, &self.path)?;
        laylark_report(&out.stdout, out.status.code(), &graph.missing)
    }
}

impl Tools {
    /// Locate and probe the checker once, independently of per-file failures.
    pub fn laylark_checker(&self) -> Result<LaylarkChecker, String> {
        let exe = if cfg!(windows) { "laylark.exe" } else { "laylark" };
        let path = self
            .dirs
            .iter()
            .filter(|p| p.is_absolute())
            .map(|p| p.join(exe))
            .find(|p| runnable(p))
            .ok_or("laylark is not installed")?;
        let mut runner = Tools::in_dirs(Vec::new());
        runner.timeout = self.timeout.or(Some(std::time::Duration::from_secs(30)));
        let mut version = Command::new(&path);
        version.arg("--version").stdin(std::process::Stdio::null());
        let v = runner.output(version, &path)?;
        let text = String::from_utf8_lossy(&v.stdout);
        if !v.status.success() || !laylark_version(&text) {
            return Err("expected Laylark 0.2".into());
        }
        Ok(LaylarkChecker { runner, path })
    }

    /// `rnl`, in the same places as the type tools, only
    /// `rnl.exe` on Windows.
    pub(crate) fn locate_rnl(&self) -> Option<PathBuf> {
        let f = if cfg!(windows) { "rnl.exe" } else { "rnl" };
        self.dirs.iter().map(|d| d.join(f)).find(|p| runnable(p))
    }

    /// Check whether `rnl` is installed and new enough for read-only `rnl dump --request` (0.6.5+).
    /// Cached for this `Tools` instance.
    pub fn rnl_available(&self) -> Result<PathBuf, RnlError> {
        if let Some(cached) = self.rnl.borrow().as_ref() {
            return cached.clone();
        }
        let result = self.probe_rnl();
        *self.rnl.borrow_mut() = Some(result.clone());
        result
    }

    fn probe_rnl(&self) -> Result<PathBuf, RnlError> {
        let Some(rnl) = self.locate_rnl() else {
            return Err(RnlError::Unavailable("rnl is not installed".to_string()));
        };
        let mut c = Command::new(&rnl);
        c.arg("--version").stdin(std::process::Stdio::null());
        let out = self.output(c, &rnl).map_err(RnlError::Failed)?;
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some((maj, min, pat, pre, raw)) = parse_rnl_version(&text) {
                if !rnl_version_supported(maj, min, pat, pre) {
                    return Err(RnlError::Unavailable(format!(
                        "rnl {raw} is older than 0.6.5; rnl 0.6.5 or later is required"
                    )));
                }
            }
        }
        Ok(rnl)
    }

    /// Read through RNL's read-only in-memory provider (`rnl dump --request`, 0.6.5+).
    /// Its resolver receives only virtual files, so even an absolute package path
    /// cannot make it open a host file, and the layout solver is never run.
    pub fn rnl_read(
        &self,
        entry: &str,
        files: &[(String, Vec<u8>)],
        packages: &[crate::fs::DirContents],
    ) -> Result<Vec<RnlDiag>, RnlError> {
        let rnl = self.rnl_available()?;
        let mut texts = BTreeMap::new();
        let mut add = |root: &str, files: &[(String, Vec<u8>)]| {
            for (file, bytes) in files {
                if toa_core::tree::rel_path_problem(file).is_none() {
                    if let Ok(text) = std::str::from_utf8(bytes) {
                        texts.insert(format!("{root}/{file}"), text.to_string());
                    }
                }
            }
        };
        add("entry", files);
        let mut formats = BTreeMap::new();
        for (i, package) in packages.iter().enumerate() {
            let scope = format!("symbol-{i}");
            add(&scope, &package.files);
            formats.insert(format!("{scope}/symbol.rnl"), "rnl");
        }
        let entry = format!("entry/{entry}");
        if !texts.contains_key(&entry) {
            return Err(RnlError::Failed(format!("{entry}: RNL needs a readable UTF-8 file")));
        }
        let mut request = serde_json::json!({"entry": entry, "files": texts, "formats": formats});
        if !self.rnl_paths.is_empty() {
            // Resolve explicit paths without external scopes first. Even a path spelling
            // the virtual package directory must still fail under 13.4 item 3.
            let local = self.rnl_dump(&rnl, &request)?;
            if local.iter().any(|d| d.code == "RNL2207") {
                return Ok(local);
            }
            add_rnl_packages(&mut request, &self.rnl_paths).map_err(|e| RnlError::Failed(e.to_string()))?;
        }
        self.rnl_dump(&rnl, &request)
    }

    fn rnl_dump(&self, rnl: &Path, request: &J) -> Result<Vec<RnlDiag>, RnlError> {
        let temporary =
            crate::tmp::TempDir::new_in(&std::env::temp_dir()).map_err(|e| RnlError::Failed(e.to_string()))?;
        let file = temporary.path().join("request.json");
        std::fs::write(&file, request.to_string()).map_err(|e| RnlError::Failed(e.to_string()))?;
        let mut c = Command::new(rnl);
        c.arg("dump").arg(&file).arg("--request");
        c.stdin(std::process::Stdio::null());
        let out = self.output(c, rnl).map_err(RnlError::Failed)?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first_err = || stderr.lines().next().unwrap_or("").to_string();
        // Check the exit and the output: a failure that writes `{}` is
        // a failure, not a file without problems
        if !out.status.success() {
            if rnl_rejects_request(&stderr) {
                let err = RnlError::Unavailable(
                    "rnl does not support `rnl dump --request`; rnl 0.6.5 or later is required".to_string(),
                );
                *self.rnl.borrow_mut() = Some(Err(err.clone()));
                return Err(err);
            }
            return Err(RnlError::Failed(format!("{} ended with {}: {}", rnl.display(), out.status, first_err())));
        }
        let j: J = serde_json::from_slice(&out.stdout)
            .map_err(|_| RnlError::Failed(format!("{} did not write an RNL dump: {}", rnl.display(), first_err())))?;
        let Some(ds) = j["diagnostics"].as_array() else {
            return Err(RnlError::Failed(format!("{} wrote no list of diagnostics", rnl.display())));
        };
        Ok(ds
            .iter()
            .map(|d| RnlDiag {
                // RNL may still know a bundled package by name. A path explicitly given
                // by the object still has to resolve in the object (13.4 item 3).
                severity: if d["code"] == "RNL2207" { "error" } else { d["severity"].as_str().unwrap_or("") }.into(),
                code: d["code"].as_str().unwrap_or("").to_string(),
                message: d["message"].as_str().unwrap_or("").to_string(),
                file: d["file"].as_str().unwrap_or("").to_string(),
                line: d["line"].as_u64().filter(|&n| n > 0),
            })
            .collect())
    }
}

/// A problem a type tool reported, as a `diag` record (docs/toa-commands.md 2.6).
/// What the output of a type tool's `check --json` says (docs/toa-commands.md 2.6, 5.2). Only
/// an output that holds together counts as a check made: every line JSON, every problem with its
/// level and code, one last line `result` whose status, counts and exit code agree with the
/// problems. Anything else is an incomplete check, which `-f` does not let pass.
pub(crate) fn read_check(stdout: &[u8], code: Option<i32>, tool: &str) -> Checked {
    let mut r = Checked::default();
    let mut broken: Option<String> = None;
    let mut last: Option<J> = None;
    for l in String::from_utf8_lossy(stdout).lines().filter(|l| !l.trim().is_empty()) {
        if last.is_some() {
            broken.get_or_insert_with(|| "a line after its last line".into());
            continue;
        }
        let Ok(j) = serde_json::from_str::<J>(l) else {
            broken.get_or_insert_with(|| "a line that is not JSON".into());
            continue;
        };
        match j["kind"].as_str() {
            Some("diag") => {
                let known = matches!(j["level"].as_str(), Some("error" | "warning" | "info"));
                if !known || j["code"].as_str().is_none_or(str::is_empty) {
                    broken.get_or_insert_with(|| "a problem without its level or code".into());
                }
                r.problems.push(diag(&j, tool));
            }
            Some("result") => last = Some(j),
            _ => {}
        }
    }
    let exit = code.map_or("by a signal".into(), |c| c.to_string());
    let Some(j) = last else {
        r.incomplete = Some(format!("{tool} wrote no last line (exit {exit})"));
        return r;
    };
    // the last line as the protocol has it (4.4): its counts numbers, its unchecked a list
    let whole = j["errors"].is_u64() && j["warnings"].is_u64() && j["unchecked"].is_array() && j["ok"].is_boolean();
    if !whole {
        broken.get_or_insert_with(|| "a last line without its counts, ok or unchecked as the protocol has them".into());
    }
    for u in j["unchecked"].as_array().into_iter().flatten() {
        r.unchecked.push((u["what"].as_str().unwrap_or("").to_string(), u["why"].as_str().unwrap_or("").to_string()));
    }
    let errors = r.problems.iter().filter(|p| p.level == Level::Error).count() as u64;
    let warnings = r.problems.iter().filter(|p| p.level == Level::Warning).count() as u64;
    r.incomplete = match (j["status"].as_str(), code) {
        (_, None) => Some(format!("{tool} crashed")),
        (_, Some(2)) => Some(format!("{tool} stopped with a usage error")),
        (Some("incomplete"), _) => Some(format!("{tool} could not finish its check")),
        _ if broken.is_some() => Some(format!("{tool} wrote {}", broken.unwrap_or_default())),
        (Some("done"), Some(0)) | (Some("problems"), Some(1)) => {
            let said = (j["errors"].as_u64().unwrap_or(0), j["warnings"].as_u64().unwrap_or(0));
            if said != (errors, warnings) {
                Some(format!(
                    "{tool} counts {} error(s) and {} warning(s) and wrote {errors} and {warnings}",
                    said.0, said.1
                ))
            } else if (errors > 0) != (code == Some(1)) {
                Some(format!("{tool} exited with {exit} after {errors} error(s)"))
            } else {
                None
            }
        }
        (s, _) => Some(format!("{tool} ended with the status {} and exit {exit}", s.unwrap_or("(none)"))),
    };
    r
}

pub fn diag(j: &J, tool: &str) -> Problem {
    let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
    let level = match j["level"].as_str() {
        Some("warning") => Level::Warning,
        Some("info") => Level::Info,
        _ => Level::Error,
    };
    let mut p = Problem::error(s("code"), s("spec"), s("path"), s("message"));
    p.level = level;
    p.forceable = j["forceable"].as_bool().unwrap_or(false);
    p.more.object = j["object"].as_str().map(String::from);
    p.more.key = j["key"].as_str().map(String::from);
    p.more.line = j["line"].as_u64();
    p.more.tool = Some(j["tool"].as_str().unwrap_or(tool).to_string());
    p.more.statistics = j["statistics"]
        .as_object()
        .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect());
    p
}

#[cfg(test)]
mod check_output {
    use super::*;

    fn incomplete(out: &str, code: Option<i32>) -> Option<String> {
        read_check(out.as_bytes(), code, "toa-x").incomplete
    }

    #[test]
    fn only_an_output_that_holds_together() {
        let e = r#"{"kind":"diag","level":"error","code":"E_X","message":"m"}"#;
        let ok = r#"{"kind":"result","status":"problems","ok":false,"errors":1,"warnings":0,"unchecked":[]}"#;
        assert_eq!(incomplete(&format!("{e}\n{ok}\n"), Some(1)), None);
        // a problem line cut short, a line after the last, counts that differ, exit codes
        assert!(incomplete(&format!("{{\"kind\":\"di\n{ok}\n"), Some(1)).is_some());
        assert!(incomplete(&format!("{e}\n{ok}\n{e}\n"), Some(1)).is_some());
        assert!(incomplete(&format!("{ok}\n"), Some(1)).is_some(), "an error counted and not written");
        let done = r#"{"kind":"result","status":"done","ok":true,"errors":0,"warnings":0,"unchecked":[]}"#;
        // a last line without its counts, or with a count that is no number (review 8, M23)
        assert!(incomplete("{\"kind\":\"result\",\"status\":\"done\"}\n", Some(0)).is_some());
        let text = r#"{"kind":"result","status":"done","ok":true,"errors":"0","warnings":0,"unchecked":[]}"#;
        assert!(incomplete(&format!("{text}\n"), Some(0)).is_some());
        assert!(incomplete(&format!("{done}\n"), Some(1)).is_some(), "done, and exit 1");
        assert!(incomplete(&format!("{done}\n"), Some(2)).is_some());
        assert!(incomplete(&format!("{done}\n"), None).is_some());
        assert!(incomplete(r#"{"kind":"diag","level":"error","message":"m"}"#, Some(1)).is_some());
        assert_eq!(incomplete(&format!("{done}\n"), Some(0)), None);
    }

    #[test]
    fn rnl_package_scan_is_shallow_and_read_only() {
        let tmp = crate::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
        let root = tmp.path();
        for file in ["a.rnl", "1/b.rnl", "1/deep/c.rnl", ".hidden.rnl", ".hidden/c.rnl", "notes.txt"] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        std::fs::write(root.join("bad.rnl"), [0xff]).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("a.rnl", root.join("link.rnl")).unwrap();
            std::os::unix::fs::symlink("1", root.join("alias")).unwrap();
        }
        let mut request = serde_json::json!({"files":{}, "formats":{}});
        let paths = [root.to_owned()];
        add_rnl_packages(&mut request, &paths).unwrap();
        assert_eq!(request["files"], serde_json::json!({"rnl-path-0/a.rnl":"a.rnl","rnl-path-0/1/b.rnl":"1/b.rnl"}));
        assert_eq!(request["formats"]["rnl-path-0/1/b.rnl"], "rnl");
        assert_eq!(request["package_dirs"], serde_json::json!(["rnl-path-0"]));
        std::fs::File::create(root.join("large.rnl")).unwrap().set_len(16 * 1024 * 1024 + 1).unwrap();
        assert!(add_rnl_packages(&mut request, &paths).is_err());
    }

    #[test]
    fn rnl_version_and_request_rejection() {
        assert_eq!(parse_rnl_version("rnl 0.6.5 (e048a69)\n"), Some((0, 6, 5, false, "0.6.5".into())));
        assert_eq!(parse_rnl_version("rnl 0.6.4 (5f68174)\n"), Some((0, 6, 4, false, "0.6.4".into())));
        assert_eq!(parse_rnl_version("rnl 0.6.5-rc.1 (abc)\n"), Some((0, 6, 5, true, "0.6.5-rc.1".into())));
        assert_eq!(parse_rnl_version("rnl 0.6.5+local\n"), Some((0, 6, 5, false, "0.6.5+local".into())));
        assert_eq!(parse_rnl_version("toa-doc 0.2.1 (TOA 0.2)\n"), None);
        assert_eq!(parse_rnl_version(""), None);

        assert!(!rnl_version_supported(0, 6, 4, false));
        assert!(!rnl_version_supported(0, 5, 9, false));
        assert!(!rnl_version_supported(0, 6, 5, true));
        assert!(rnl_version_supported(0, 6, 5, false));
        assert!(rnl_version_supported(0, 6, 6, true));
        assert!(rnl_version_supported(0, 7, 0, false));
        assert!(rnl_version_supported(1, 0, 0, false));

        assert!(rnl_rejects_request(
            "error: RNL8011 cli-option-wrong-command: --request is not an option of dump; accepted by preview\n"
        ));
        assert!(rnl_rejects_request("error: RNL8033 cli-unknown-option: unknown option --request\n"));
        assert!(!rnl_rejects_request("toa-doc: unknown command: dump\n"));
        assert!(!rnl_rejects_request("error: RNL8000 cli-cannot-read: cannot read request.json\n"));
    }
}

#[cfg(test)]
mod laylark_tests {
    use super::*;
    #[test]
    fn checker_handshake() {
        for v in ["laylark 0.0.0 (language 0.2)", "laylark 0.0.0 (language 0.2.3)", "laylark 0.2", "laylark 0.2.4"] {
            assert!(laylark_version(v));
        }
        assert!(!laylark_version("laylark 0.2 (language 0.3)"));
        let cmd = laylark_command(
            Path::new("laylark"),
            Path::new("src/a.lyk"),
            Path::new("src"),
            &[("pdk".into(), "some dir/src".into())],
        );
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["check", "--json", "--workspace-root", "src", "--mount", "pdk=some dir/src", "src/a.lyk"]
        );
    }

    #[test]
    fn checker_json_lines() {
        let ok = "{\"type\":\"progress\"}\n{\"type\":\"result\",\"status\":\"ok\",\"steps\":2}\n";
        let fail = "{\"type\":\"result\",\"status\":\"error\",\"exit_code\":1}\n";
        let other = "{\"type\":\"diag\",\"kind\":\"error\",\"message\":\"bad\"}\n";
        let check = |s: &str, code| laylark_report(s.as_bytes(), Some(code), &MissingSlots::new());
        assert_eq!(check(ok, 0), Ok(None));
        assert!(check(&format!("{other}{fail}"), 1).unwrap().is_some());
        for code in [0, 1, 2, 4] {
            assert!(check(fail, code).is_err());
            assert!(check(&format!("{other}{ok}"), code).is_err());
        }
        assert!(check(ok, 1).is_err());
        assert!(check(&format!("{other}{}", fail.replace(":1", ":0")), 1).is_err());
        assert!(check("{\"type\":\"result\",\"status\":\"ok\",\"exit_code\":1}", 0).is_err());
        for invalid in [other, "oops\n", &format!("oops\n{ok}")] {
            assert!(check(invalid, 0).is_err());
        }
    }

    #[test]
    fn missing_slots_are_specific_to_the_loading_root() {
        let missing = MissingSlots::from([
            ("workspace".into(), "external".into()),
            ("pdk".into(), "base".into()),
            ("workspace".into(), "workspace".into()),
        ]);
        let diag = |root: &str, slot: &str| {
            serde_json::json!({"type":"diag","diagnostic":{"kind":"error","code":"E4-9",
            "message":format!("unmounted slot {slot}"), "context":{"stack":[{"name":"workspace/main.lyk"},{"name":format!("{root}/sub/a.lyk")}]}}}).to_string()
        };
        let check = |s: String| {
            laylark_report(format!("{s}\n{{\"type\":\"result\",\"status\":\"error\"}}\n").as_bytes(), Some(1), &missing)
        };
        for (root, slot) in &missing {
            assert!(check(diag(root, slot)).is_err());
        }
        for (root, slot) in [("workspace", "typo"), ("workspace", "base"), ("pdk", "external"), ("pdk", "typo")] {
            assert!(check(diag(root, slot)).unwrap().is_some());
        }
        assert!(check(format!("{}\n{}", diag("workspace", "external"), diag("workspace", "typo"))).unwrap().is_some());
    }
}
