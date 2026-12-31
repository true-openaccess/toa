//! Native library adapter for the desktop viewer and offline panel.
mod bridge;
mod cli;
mod http;
mod launch;
mod layout;
pub use bridge::Bridge;
pub use cli::run_cli;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};
use toa_core::{
    name,
    source::{self, Line, Source},
};
use toa_repo::{
    assemble::{self, Hashes, LocalFiles},
    fetch, fs,
};
use toa_viewer_core::{preview, External, Library, Match, Snapshot, Tree};

pub fn valid_key(key: &str) -> bool {
    (8..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub struct Viewer {
    pub snapshot: Snapshot,
    paths: BTreeMap<String, PathBuf>,
    root: PathBuf,
    list: Option<PathBuf>,
    handoffs: std::sync::Mutex<BTreeMap<String, PathBuf>>,
}
fn leaf(path: &Path) -> &str {
    path.file_name().and_then(|s| s.to_str()).unwrap_or_default()
}
fn object(id: &str) -> bool {
    name::is_object_name(id) || name::is_draft_name(id)
}

fn scan(root: &Path, paths: &mut BTreeMap<String, PathBuf>) -> io::Result<()> {
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        if object(leaf(&dir)) {
            paths.entry(leaf(&dir).into()).or_insert(dir);
            continue;
        }
        for item in std::fs::read_dir(dir)? {
            let p = item?.path();
            if !leaf(&p).starts_with('.') && fs::is_real_dir(&p) {
                pending.push(p)
            }
        }
    }
    Ok(())
}

// Read commit times in one pass, without spawning Git per object.
pub fn commits(root: &Path) -> BTreeMap<String, u64> {
    let mut times = BTreeMap::new();
    let mut git = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        git.creation_flags(0x0800_0000); // CREATE_NO_WINDOW in the GUI shell.
    }
    let Ok(log) = git
        .current_dir(root)
        .args([
            "--no-pager",
            "log",
            "-n",
            "1000",
            "--no-renames",
            "--format=@%ct",
            "--name-only",
            "--relative",
            "--",
            ".",
        ])
        .output()
    else {
        return times;
    };
    let mut time = None;
    for line in String::from_utf8_lossy(&log.stdout).lines() {
        if let Some(t) = line.strip_prefix('@') {
            time = t.parse().ok()
        } else if let (Some(t), Some(id)) = (time, line.split('/').find(|s| object(s))) {
            times.entry(id.into()).or_insert(t);
        }
    }
    times
}
impl Viewer {
    pub fn load(input: &Path) -> io::Result<Self> {
        Self::load_inner(input, true)
    }

    /// Desktop startup fills in optional Git history after the first render.
    pub fn load_without_git(input: &Path) -> io::Result<Self> {
        Self::load_inner(input, false)
    }

    fn load_inner(input: &Path, include_git: bool) -> io::Result<Self> {
        let entry = std::path::absolute(input)?;
        let single = object(leaf(&entry));
        if single {
            fs::check_real_dir(&entry)?;
        }
        let explicit = leaf(&entry).ends_with(source::SUFFIX);
        let root = if single || explicit {
            entry.parent().ok_or_else(|| io::Error::other("missing parent"))?.to_owned()
        } else {
            entry.clone()
        };
        fs::check_real_dir(&root)?;
        let list = if explicit {
            Some(entry.clone())
        } else if single {
            None
        } else {
            [source::WORKSPACE_LIST, source::LIBRARY_LIST]
                .map(|s| root.join(s))
                .into_iter()
                .find(|p| fs::is_real_file(p))
        };
        let mut paths = BTreeMap::new();
        let mut library = Library::default();
        let mut map = LocalFiles::default();
        if !explicit {
            scan(&entry, &mut paths)?
        }
        if let Some(file) = &list {
            let local = fetch::list_kind_of(file).0 == source::Kind::Local;
            let workspace = if local { fetch::read_workspace(file)? } else { fetch::read_library_as_workspace(file)? };
            if local {
                map = LocalFiles::of_workspace(&workspace)
            }
            library.warnings.extend(workspace.warnings);
            library.lines = workspace.lines;
            let (rows, remote, unread) = fetch::local_objects(file);
            library.warnings.extend(unread);
            library.warnings.extend(remote.into_iter().map(|s| format!("Not loaded: {s}")));
            for (row, dir) in rows {
                let id = &row.object;
                let candidates = row
                    .sources
                    .iter()
                    .filter_map(|s| if let Source::Local(p) = s { Some(dir.join(p)) } else { None })
                    .chain([dir.join(id)]);
                for p in candidates {
                    if leaf(&p) == id
                        && fs::is_real_dir(&p)
                        && (local || p.canonicalize()?.starts_with(root.canonicalize()?))
                    {
                        paths.entry(id.clone()).or_insert(p);
                        break;
                    }
                }
                library.lines.push(Line::Object(row));
            }
        }
        let times = if include_git { commits(&root) } else { BTreeMap::new() };
        for (id, path) in &paths {
            let c = fs::read_dir(path)?;
            let mtime = c
                .files
                .iter()
                .filter_map(|(p, _)| {
                    path.join(p).metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|t| t.as_secs())
                })
                .max();
            library.trees.insert(
                id.clone(),
                Tree {
                    files: c.files,
                    dirs: c.dirs,
                    executable: c.executable,
                    problems: c.problems,
                    mtime,
                    git: times.get(id).copied(),
                },
            );
        }
        let mut hashes = Hashes::new();
        let snapshot = library.snapshot(|id, item| {
            let mut row = External::unchecked(item);
            if !map.entries.is_empty() {
                match assemble::match_file(&map, id, item, &mut hashes) {
                    Ok(m) => {
                        row.tier = Some(m.tier);
                        if !row.unpinned {
                            row.status = Match::Matched
                        }
                    }
                    Err(e) => {
                        row.status = Match::Failed;
                        row.message = Some(e.to_string())
                    }
                }
            }
            row
        });
        Ok(Self { paths, root, list, snapshot, handoffs: Default::default() })
    }
    pub fn directory(&self, id: &str) -> Result<&Path, String> {
        self.paths.get(id).map(PathBuf::as_path).ok_or("unknown object".into())
    }
    pub fn request(&self, q: Query) -> Result<Value, String> {
        let path = self.directory(&q.id)?;
        let obj = self.snapshot.objects.iter().find(|o| o.id == q.id).ok_or("unknown object")?;
        if q.action == "reveal" {
            fs::check_real_dir(path).map_err(err)?;
            launch::open(path).map_err(err)?;
            return Ok(Value::Null);
        }
        if q.action == "handoff_folder" {
            let dirs = self.handoffs.lock().unwrap();
            let folder = dirs.get(&q.file).ok_or("unknown handoff")?;
            launch::open(folder).map_err(err)?;
            return Ok(Value::Null);
        }
        if matches!(q.action.as_str(), "file" | "open_file") {
            let src = member_path(path, obj, &q.file)?;
            if q.action == "open_file" {
                launch::open(&src).map_err(err)?;
                return Ok(Value::Null);
            }
            use io::Read;
            let mut bytes = Vec::new();
            fs::open_plain(&src)
                .map_err(err)?
                .take(toa_viewer_core::PREVIEW_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(err)?;
            return Ok(json!(preview(&bytes)));
        }
        if q.action == "open" && obj.kind == "lay" {
            let file = self.layout_path(path, obj, &q)?;
            return Ok(self.launch(false, &file));
        }
        self.project(&q, None)
    }

    /// Base directory for the native picker, relative exports and Git history.
    pub fn export_directory(&self) -> &Path {
        &self.root
    }

    pub fn save_export(&self, q: &Query, file: &Path) -> Result<(), String> {
        use std::io::Write;
        if q.action != "export" || !file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            return Err("Choose a JSON file for the export".into());
        }
        let dir = file.parent().ok_or("Missing output directory")?.canonicalize().map_err(err)?;
        if dir.ancestors().any(|p| object(leaf(p)) || p.join("toa.yaml").is_file()) {
            return Err("Choose a destination outside the TOA object or draft".into());
        }
        let data = self.project(q, Some(&dir))?;
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(err)?;
        serde_json::to_writer_pretty(&mut temp, &data).map_err(|e| e.to_string())?;
        temp.write_all(b"\n").map_err(err)?;
        temp.persist(file).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn project(&self, q: &Query, save_dir: Option<&Path>) -> Result<Value, String> {
        let path = self.directory(&q.id)?;
        let rnl = q.mode == "rnl";
        let kind = toa_core::name::prefix_of(&q.id).ok_or("unknown object")?;
        if !matches!(q.action.as_str(), "open" | "export")
            || !(rnl && matches!(kind, "ckt" | "tbn" | "tpl")
                || q.action == "export" && kind == "lay" && matches!(q.mode.as_str(), "mixed" | "embed" | "web"))
        {
            return Err("invalid request".into());
        }
        let tmp = tempfile::Builder::new().prefix("toa-viewer-").tempdir().map_err(err)?;
        let run = tmp.path().join("run");
        let base = self.root.canonicalize().map_err(err)?;
        let dest = if rnl { save_dir.unwrap_or(&base) } else { &run };
        let data = toa_cli::handoff(path, dest, self.list.as_deref(), &q.mode, q.entry.as_deref())?;
        // Format 3 uses relative src paths. Stage just the declared sources,
        // even when the OS temporary directory lives on another volume.
        if rnl && q.action == "open" {
            for file in data["files"].as_object().ok_or("missing RNL files")?.values() {
                let src = file["src"].as_str().ok_or("missing RNL src")?;
                if !Path::new(src).components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                    return Err("Download the manifest beside the library to use sources outside this folder".into());
                }
                let output = tmp.path().join(src);
                std::fs::create_dir_all(output.parent().unwrap()).map_err(err)?;
                let bytes = fs::read_member(&base, src, 256 * 1024 * 1024).map_err(err)?.ok_or("missing source")?;
                std::fs::write(output, bytes).map_err(err)?;
            }
        }
        let name = q.export_name();
        if q.action == "export" {
            if q.mode == "mixed" {
                let _ = tmp.keep();
            }
            if save_dir.is_some() {
                return Ok(data);
            }
            return Ok(json!({"data":data,"name":name,"base":self.root}));
        }
        let file = tmp.path().join(name);
        std::fs::write(&file, data.to_string()).map_err(err)?;
        let _ = tmp.keep();
        Ok(self.launch(true, &file))
    }

    fn launch(&self, rnl: bool, file: &Path) -> Value {
        let result = launch::handoff(rnl, file);
        self.handoffs.lock().unwrap().insert(file.to_string_lossy().into_owned(), file.parent().unwrap().to_owned());
        result
    }
}
fn member_path(path: &Path, obj: &toa_viewer_core::Object, member: &str) -> Result<PathBuf, String> {
    if !obj.files.contains_key(member) || toa_core::tree::rel_path_problem(member).is_some() {
        return Err("unknown member".into());
    }
    let mut src = path.to_owned();
    for part in member.split('/') {
        fs::check_real_dir(&src).map_err(err)?;
        src.push(part);
    }
    if !fs::is_real_file(&src) || !src.canonicalize().map_err(err)?.starts_with(path.canonicalize().map_err(err)?) {
        return Err("invalid member".into());
    }
    Ok(src)
}

fn err(e: io::Error) -> String {
    e.to_string()
}
#[derive(Deserialize)]
pub struct Query {
    pub action: String,
    pub id: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub mode: String,
    pub entry: Option<String>,
}

impl Query {
    pub fn export_name(&self) -> &'static str {
        if self.mode == "rnl" {
            "library.rnl.json"
        } else {
            "workspace-envelope.json"
        }
    }
}
