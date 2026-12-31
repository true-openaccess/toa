//! Local file lines and the physical files reached through secondary imports.
use super::*;
use toa_core::object::{dependencies, FileItem};
use toa_repo::assemble::{match_file, Hashes, LocalFiles, Unmatched};
use toa_types::Lookup;

fn local(out: &mut Out, g: &Global) -> LocalFiles {
    let mut map = LocalFiles::default();
    for l in crate::sources::read_lists(out, &g.workspace().unwrap_or_default()) {
        map.entries.extend(LocalFiles::of_workspace(&l).entries);
    }
    map
}
fn item(m: &Node, dep: &str) -> Result<FileItem, String> {
    let mut items = dependencies(m).file.into_iter().filter(|i| i.file == dep);
    let one = items.next().ok_or_else(|| format!("undeclared dependency {dep}"))?;
    if items.next().is_some() {
        return Err(format!("ambiguous dependency {dep}"));
    }
    Ok(one)
}
fn fingerprint(i: &FileItem, b: &[u8]) -> Result<(), String> {
    if i.sha256.as_ref().is_some_and(|s| *s != rundir::sha256(b))
        || i.matches.iter().any(|s| !s.is_empty() && !b.windows(s.len()).any(|w| w == s.as_bytes()))
    {
        return Err(format!("{}: actual bytes fail sha256 or match", i.file));
    }
    Ok(())
}
pub(crate) struct External {
    pub(crate) dir: PathBuf,
    owner: String,
    m: Node,
    map: LocalFiles,
}
impl External {
    pub(crate) fn new(dir: &Path, n: &str, m: &Node, g: &Global, out: &mut Out) -> Self {
        Self { dir: dir.to_owned(), owner: n.into(), m: m.clone(), map: local(out, g) }
    }
    pub(crate) fn mount(&self, lookup: &dyn Lookup, owner: Option<&str>, dep: &str) -> Option<PathBuf> {
        let file = self.read(lookup, owner, dep, None).ok()??;
        file.root.map(PathBuf::from)
    }
    pub(crate) fn read(
        &self,
        l: &dyn Lookup,
        owner: Option<&str>,
        dep: &str,
        path: Option<&str>,
    ) -> Result<Option<toa_types::lay::ExternalFile>, String> {
        let n = owner.unwrap_or(&self.owner);
        let m = if n == self.owner {
            self.m.clone()
        } else if let Some(m) = l.manifest(n) {
            m
        } else {
            return Ok(None);
        };
        let i = item(&m, dep)?;
        let p = match match_file(&self.map, n, &i, &mut Hashes::new()) {
            Ok(f) => physical(&f.path)?,
            Err(Unmatched::NoLine(_) | Unmatched::Empty(_)) => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let root = p.parent().ok_or("missing file parent")?;
        let actual = match path {
            Some(rel) => inside(root, rel)?,
            None => p.clone(),
        };
        let b = read(&actual)?;
        if actual == p {
            fingerprint(&i, &b)?
        }
        Ok(Some(toa_types::lay::ExternalFile {
            root: root.to_str().map(str::to_owned),
            path: rundir::shown(actual.strip_prefix(root).unwrap()),
            bytes: b,
        }))
    }
}
pub(super) fn inside(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = physical(&root.join(rel))?;
    if !p.starts_with(root) || !p.is_file() {
        return Err(format!("{rel}: not a file inside {}", root.display()));
    }
    Ok(p)
}

pub(super) struct Inputs {
    map: LocalFiles,
    manifests: BTreeMap<String, Node>,
    // One physical root may be authorized by several objects. Keep every owner.
    private: BTreeMap<PathBuf, BTreeSet<String>>,
    seen: BTreeMap<(String, String), String>,
    pub coverage: Coverage,
    // A workspace line may map a declared name to a differently named module.
    representatives: BTreeMap<PathBuf, bool>,
    pub records: Vec<Value>,
    pub unlocked: Vec<Value>,
}
impl Inputs {
    pub fn new(out: &mut Out, g: &Global, db: &Registry) -> Self {
        Self {
            map: local(out, g),
            manifests: db.0.iter().map(|(n, f)| (n.clone(), f.manifest.clone())).collect(),
            private: BTreeMap::new(),
            seen: BTreeMap::new(),
            coverage: Coverage::default(),
            representatives: BTreeMap::new(),
            records: vec![],
            unlocked: vec![],
        }
    }
    fn record(&mut self, n: &str, i: &FileItem, p: &Path, b: &[u8]) -> Result<(), String> {
        fingerprint(i, b)?;
        let hash = rundir::sha256(b);
        if let Some(prev) = self.seen.insert((n.into(), i.file.clone()), hash.clone()) {
            if prev != hash {
                return Err(format!("{n}: different files for {}", i.file));
            }
            return Ok(());
        }
        let r = json!({"owner":n,"file":i.file,"path":json_path(p)?,"sha256":hash});
        if i.sha256.is_none() {
            self.unlocked.push(r.clone())
        }
        self.records.push(r);
        Ok(())
    }
    pub fn declared(&self, owner: &str, dep: &str) -> bool {
        self.manifests.get(owner).is_some_and(|m| dependencies(m).file.iter().any(|i| i.file == dep))
    }
    pub fn mapped(&mut self, n: &str, dep: &str) -> Result<(PathBuf, Vec<u8>), String> {
        self.lookup_file(n, dep, Assembly::Strict)?.ok_or_else(|| format!("missing mapping for {dep}"))
    }
    pub fn lookup_file(
        &mut self,
        n: &str,
        dep: &str,
        assembly: Assembly,
    ) -> Result<Option<(PathBuf, Vec<u8>)>, String> {
        let i = item(self.manifests.get(n).ok_or("missing file owner")?, dep)?;
        let f = match match_file(&self.map, n, &i, &mut Hashes::new()) {
            Ok(f) => f,
            Err(Unmatched::NoLine(_) | Unmatched::Empty(_)) if assembly == Assembly::Viewer => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let p = physical(&f.path)?;
        let b = read(&p)?;
        self.record(n, &i, &p, &b)?;
        Ok(Some((p, b)))
    }
    pub fn declared_origin(&self, owner: &str, dep: &str) -> Result<Origin, String> {
        let i = item(&self.manifests[owner], dep)?;
        Ok(Origin::external(Some(i.sha256.is_some())))
    }
    pub fn private(&mut self, n: &str, dep: &str) -> Result<PathBuf, String> {
        let (p, _) = self.mapped(n, dep)?;
        let locked = matches!(self.declared_origin(n, dep)?, Origin::Locked);
        *self.representatives.entry(p.clone()).or_default() |= locked;
        self.private.entry(p.parent().ok_or("missing private root")?.into()).or_default().insert(n.into());
        Ok(p)
    }
    // None means no matching declaration. Check every match, even after a lock.
    pub fn reverse(
        &mut self,
        n: &str,
        requested: &Path,
        actual: &Path,
        b: &[u8],
        record: bool,
    ) -> Result<Option<bool>, String> {
        let Some(m) = self.manifests.get(n) else { return Ok(None) };
        let mut lock = None;
        for i in dependencies(m).file {
            if ![requested, actual].iter().any(|p| p.file_name() == Some(i.file.as_ref())) {
                continue;
            }
            if record {
                self.record(n, &i, actual, b)?;
            } else {
                // Local GDS reads were never part of the legacy file ledger.
                fingerprint(&i, b)?;
            }
            lock = lock.max(Some(i.sha256.is_some()));
            match match_file(&self.map, n, &i, &mut Hashes::new()) {
                Ok(f) if read(&f.path)? != b => return Err(format!("{n}: {} differs from the mapped file", i.file)),
                Ok(_) | Err(Unmatched::NoLine(_)) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(lock)
    }

    pub fn local_input(&mut self, root: &Path, id: &str, rel: &str, kind: &'static str) -> Result<(), String> {
        let path = inside(root, rel)?;
        let bytes = read(&path)?;
        let mut lock = self.representatives.get(&path).copied();
        if let Some(owners) = self.private.get(root).cloned() {
            for owner in owners {
                lock = lock.max(self.reverse(&owner, &root.join(rel), &path, &bytes, kind == "laylark")?);
            }
        }
        let origin = if id.starts_with("file_") {
            Origin::external(lock)
        } else if id.starts_with("dir_") {
            Origin::Unlocked("local_dir")
        } else {
            Origin::object(id)
        };
        self.coverage.add(kind, &path, &bytes, origin, json!({"root":id,"rel":rel}))
    }

    pub fn secondary(&mut self, loaded: &[modules::Loaded], config: &Value, data: &Data) -> Result<(), String> {
        let mut owners = BTreeSet::new();
        for l in loaded {
            owners.insert(l.root.clone());
            let root = physical(Path::new(string(&config["roots"][&l.root]["path"])?))?;
            if let Some(ns) = self.private.get(&root) {
                owners.extend(ns.iter().cloned());
            }
            self.local_input(&root, &l.root, &l.file, "laylark")?;
        }
        // Primary declarations belonging to inactive entries and private slots
        // must not become required just because they appear in dependencies.file.
        for n in owners {
            let Some(d) = data.get(&n) else { continue };
            let mut direct = BTreeSet::new();
            for k in ["uses", "gds", "techmap"] {
                for (_, v) in pairs(&d[k]) {
                    if let Some(s) = v["file"].as_str().or_else(|| v["source"]["file"].as_str()) {
                        direct.insert(s);
                    }
                }
            }
            for (_, e) in pairs(&d["entries"]) {
                for (_, v) in pairs(&e["netlists"]) {
                    if let Some(s) = v["file"].as_str() {
                        direct.insert(s);
                    }
                }
            }
            for i in dependencies(&self.manifests[&n]).file {
                if !direct.contains(i.file.as_str()) && !self.seen.contains_key(&(n.clone(), i.file.clone())) {
                    self.mapped(&n, &i.file)?;
                }
            }
        }
        Ok(())
    }
}
