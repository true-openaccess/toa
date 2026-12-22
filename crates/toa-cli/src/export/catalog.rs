//! Resolve only local objects. Draft names are scoped to the directory that holds them.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use toa_core::{
    manifest::{self, Node},
    name, object, source,
};
use toa_repo::{fetch, find::Finder, fs};

use super::paths::{directory, leaf, member};
use super::Result;
use crate::global::Global;

pub struct Object {
    pub dir: PathBuf,
    pub label: String,
    pub latest: bool,
    pub data: Node,
    pub links: BTreeMap<String, PathBuf>,
    pub tests: Vec<(String, String)>,
}

impl Object {
    pub fn kind(&self) -> &str {
        name::prefix_of(leaf(&self.dir)).unwrap_or("")
    }
    pub fn field(&self, key: &str) -> Result<&str> {
        self.data.get(key).and_then(Node::as_str).ok_or_else(|| format!("{}: missing {key}", self.dir.display()))
    }
    pub fn interface(&self) -> Option<&PathBuf> {
        self.links.get(self.data.get("ifc")?.as_str()?)
    }
    pub fn uses(&self) -> &[(manifest::Key, Node)] {
        self.data.get("uses").and_then(Node::as_map).unwrap_or_default()
    }
}

fn yaml(dir: &Path, file: &str) -> Result<Node> {
    let text = member(dir, file)?;
    manifest::parse_as(text.as_bytes(), file)
        .map_err(|errors| format!("{}: {}", dir.join(file).display(), errors[0].message))
}

#[derive(Default)]
pub struct Catalog {
    pub objects: BTreeMap<PathBuf, Object>,
    pub targets: Vec<PathBuf>,
    pub shared: BTreeMap<String, BTreeSet<PathBuf>>,
    pub title: Option<String>,
    names: BTreeMap<String, BTreeSet<PathBuf>>,
    metadata: BTreeMap<String, source::ObjectLine>,
    lists: BTreeSet<PathBuf>,
    finder: Finder,
}

fn supported(n: &str) -> bool {
    matches!(name::prefix_of(n), Some("ifc" | "ckt" | "tbn" | "tpl" | "lib")) && !name::is_reserved(n)
}

impl Catalog {
    fn remember(&mut self, path: &Path) -> Result<PathBuf> {
        let dir = directory(path)?;
        let n = leaf(&dir);
        if !supported(n) {
            return Err(format!("{}: not an exportable TOA object", dir.display()));
        }
        let paths = self.names.entry(n.into()).or_default();
        if name::is_object_name(n) {
            if let Some(first) = paths.first() {
                return Ok(first.clone());
            }
        }
        paths.insert(dir.clone());
        Ok(dir)
    }

    fn list(&mut self, file: &Path, select: bool) -> Result<Vec<PathBuf>> {
        let mut roots = Vec::new();
        if !self.lists.insert(file.to_path_buf()) && !select {
            return Ok(roots);
        }
        let (lines, _, unread) = fetch::local_objects(file);
        if select && !unread.is_empty() {
            return Err(unread.join(", "));
        }
        for (line, base) in lines {
            if !supported(&line.object) {
                continue;
            }
            if select {
                let local = line
                    .sources
                    .iter()
                    .filter_map(|s| match s {
                        source::Source::Local(p) => Some(base.join(p)),
                        _ => None,
                    })
                    .find(|p| leaf(p) == line.object && fs::is_real_dir(p));
                if let Some(dir) = local.or_else(|| self.finder.find(&line.object)) {
                    roots.push(self.remember(&dir)?);
                }
            }
            let saved = self.metadata.entry(line.object.clone()).or_default();
            if saved.label.is_none() {
                saved.label = line.label;
            }
            saved.latest |= line.latest;
        }
        Ok(roots)
    }

    fn scan(&mut self, root: &Path) -> Result<Vec<PathBuf>> {
        let mut roots = Vec::new();
        let mut todo = vec![root.to_owned()];
        while let Some(dir) = todo.pop() {
            let list = dir.join(source::LIBRARY_LIST);
            if fs::is_real_file(&list) {
                self.list(&list, false)?;
            }
            let mut paths = std::fs::read_dir(&dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .map(|e| e.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            paths.sort_by(|a, b| b.cmp(a));
            for path in paths {
                let n = leaf(&path);
                if n.starts_with('.') || n.ends_with(".notes") || n.ends_with(".stamps") {
                    continue;
                }
                if fs::is_real_dir(&path) {
                    if supported(n) {
                        roots.push(self.remember(&path)?);
                    } else if name::form(n) == name::Form::Other {
                        todo.push(path);
                    }
                } else if fs::is_real_file(&path) {
                    self.shared.entry(n.into()).or_default().insert(path);
                }
            }
        }
        Ok(roots)
    }

    fn resolve(&mut self, base: &Path, n: &str) -> Result<Option<PathBuf>> {
        if !supported(n) {
            return Ok(None);
        }
        let sibling = base.join(n);
        if fs::is_real_dir(&sibling) {
            return self.remember(&sibling).map(Some);
        }
        // A draft dependency is meaningful only beside its owner. Explicit
        // command-line targets can still use workspace discovery.
        if name::is_draft_name(n) && base != Path::new(".") {
            return Ok(None);
        }
        if let Some(paths) = self.names.get(n) {
            if paths.len() > 1 {
                return Err(format!("ambiguous draft {n} from {}", base.display()));
            }
            return Ok(paths.first().cloned());
        }
        if let Some(path) = self.finder.find(n) {
            return self.remember(&path).map(Some);
        }
        Ok(None)
    }

    pub fn collect(args: &[String], g: &Global) -> Result<Self> {
        let mut this = Self::default();
        let workspace = g.workspace()?;
        let mut deep = workspace.deep();
        let mut direct = vec![std::env::current_dir().map_err(|e| e.to_string())?];
        for arg in args {
            let p = Path::new(arg);
            if p.is_dir() {
                let dir = directory(p)?;
                if supported(leaf(&dir)) {
                    direct.push(dir.parent().unwrap().to_owned());
                    if let Some(lib) = dir.ancestors().skip(1).find(|a| a.join(source::LIBRARY_LIST).is_file()) {
                        deep.push(lib.into());
                    }
                } else {
                    deep.push(dir);
                }
            } else if p.is_file() && arg.ends_with(source::SUFFIX) {
                let w = fetch::read_workspace(p).map_err(|e| e.to_string())?;
                deep.extend(fetch::local_dirs(&w));
                if leaf(p) == source::LIBRARY_LIST {
                    deep.push(p.parent().unwrap().to_owned());
                }
            }
        }
        for list in workspace.lists.iter().chain(&workspace.libraries) {
            this.list(list, false)?;
        }
        for root in &deep {
            let list = root.join(source::LIBRARY_LIST);
            if fs::is_real_file(&list) {
                this.list(&list, false)?;
            }
        }
        // Finder normally resolves drafts beside an explicit argument. For an
        // export, a workspace checkout can also be the directory of a draft.
        direct.extend(deep.iter().cloned());
        this.finder = Finder::new(direct, deep);
        let mut todo = VecDeque::new();
        let mut whole = false;
        for arg in args {
            let p = Path::new(arg);
            if p.is_file() && arg.ends_with(source::SUFFIX) {
                todo.extend(this.list(p, true)?);
                whole = true;
                continue;
            }
            let dir = if p.is_dir() {
                directory(p)?
            } else {
                this.resolve(Path::new("."), arg)?.ok_or_else(|| format!("{arg}: local target not found"))?
            };
            if supported(leaf(&dir)) {
                let path = this.remember(&dir)?;
                this.targets.push(path.clone());
                todo.push_back(path);
            } else {
                if args.len() == 1 {
                    this.title = Some(leaf(&dir).to_owned());
                }
                todo.extend(this.scan(&dir)?);
                whole = true;
            }
        }
        if whole {
            this.targets.clear();
        }
        while let Some(dir) = todo.pop_front() {
            if this.objects.contains_key(&dir) {
                continue;
            }
            let n = leaf(&dir);
            let kind = name::prefix_of(n).unwrap();
            let manifest = yaml(&dir, "toa.yaml")?;
            let data = if matches!(kind, "ckt" | "tbn" | "tpl") {
                yaml(&dir, &format!("{kind}.yaml"))?
            } else {
                manifest.clone()
            };
            if manifest.get("type").and_then(Node::as_str) != Some(kind) {
                return Err(format!("{n}: toa.yaml type must be {kind}"));
            }
            let meta = this.metadata.get(n);
            let label = meta
                .and_then(|m| m.label.clone())
                .or_else(|| manifest.get("title").and_then(Node::as_str).map(str::to_owned))
                .unwrap_or_default();
            let mut obj = Object {
                dir: dir.clone(),
                label,
                latest: meta.is_some_and(|m| m.latest),
                data,
                links: BTreeMap::new(),
                tests: Vec::new(),
            };
            let mut names = object::dependencies(&manifest).objects();
            if matches!(kind, "ckt" | "tbn") {
                if let Ok(ifc) = obj.field("ifc") {
                    names.push(ifc.to_owned());
                }
                for (_, target) in obj.uses() {
                    names.push(target.as_str().ok_or("expected a circuit name in uses")?.into());
                }
            }
            if kind == "tpl" {
                let (tests, errors) = toa_types::expand(&obj.data);
                if let Some(err) = errors.iter().find(|e| e.is_error()) {
                    return Err(format!("{n}: {}", err.message));
                }
                for test in tests {
                    let (Some(tb), Some(dut)) = (test.str("tbn"), test.str("dut")) else {
                        return Err(format!("{n}: {} needs tbn and dut", test.name));
                    };
                    if name::prefix_of(tb) != Some("tbn") || name::prefix_of(dut) != Some("ckt") {
                        return Err(format!("{n}: {} must bind a tbn to a ckt", test.name));
                    }
                    names.extend([tb.into(), dut.into()]);
                    obj.tests.push((tb.into(), dut.into()));
                }
            }
            for target in names {
                if let Some(path) = this.resolve(dir.parent().unwrap(), &target)? {
                    todo.push_back(path.clone());
                    obj.links.insert(target, path);
                }
            }
            this.objects.insert(dir, obj);
        }
        Ok(this)
    }
}
