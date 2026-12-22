//! Verify the whole TOA graph before registering any source directories.
use super::*;
use toa_repo::assemble::{Found, Objects};
use toa_types::{Checked, Lookup, Object};

#[derive(Default)]
pub(super) struct Registry(pub BTreeMap<String, Found>);
impl Objects for Registry {
    fn find(&mut self, n: &str) -> Result<Found, String> {
        self.0.get(n).cloned().ok_or_else(|| format!("missing object {n}"))
    }
}
impl Lookup for Registry {
    fn lay_source_file(&self, name: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(dir) = self.0.get(name).map(|f| f.dir.clone()) else { return Ok(None) };
        crate::layout::source_file(&dir, name, path)
    }

    fn manifest(&self, n: &str) -> Option<Node> {
        Some(self.0.get(n)?.manifest.clone())
    }
    fn type_file(&self, n: &str) -> Option<Node> {
        self.0.get(n)?.type_file.clone()
    }
    fn file(&self, n: &str, p: &str) -> Option<Vec<u8>> {
        toa_repo::fs::read_member(&self.0.get(n)?.dir, p, u64::MAX).ok().flatten()
    }
}
fn object_name(s: &str) -> Option<&str> {
    let n = Path::new(s).file_name()?.to_str()?;
    (name::is_draft_name(n) || name::is_object_name(n)).then_some(n)
}
fn collect(
    s: &mut Value,
    dirs: &mut BTreeMap<String, PathBuf>,
    pending: &mut Vec<String>,
    prefix: &str,
) -> Result<(), String> {
    let target = string(s)?;
    if let Some(n) = object_name(target) {
        if name::prefix_of(n) != Some(prefix) {
            return Err(format!("expected {prefix}, got {n}"));
        }
        if Path::new(target).is_dir() {
            if !toa_repo::fs::is_real_dir(Path::new(target)) {
                return Err(format!("{target}: expected a real object directory"));
            }
            let path = physical(Path::new(target))?;
            if dirs.insert(n.into(), path.clone()).is_some_and(|old| old != path) {
                return Err(format!("ambiguous input {n}"));
            }
        } else if n != target {
            return Err(format!("missing directory {target}"));
        }
        pending.push(n.into());
        *s = json!(n);
    } else if prefix == "ckt" || !Path::new(target).exists() {
        return Err(format!("unknown input {target}"));
    }
    Ok(())
}
impl Registry {
    pub fn load(g: &Global, lay: &str, spec: &mut Value) -> Result<(Self, String), String> {
        let mut dirs = BTreeMap::new();
        let mut pending = vec![];
        let mut entry = json!(lay);
        collect(&mut entry, &mut dirs, &mut pending, "lay")?;
        let n = string(&entry)?.to_owned();
        if !pending.contains(&n) {
            return Err("expected a lay object or draft".into());
        }
        for (key, field) in [("mounts", "target"), ("overrides", "target"), ("raw_overrides", "to_root")] {
            if let Some(items) = spec.get_mut(key).and_then(Value::as_array_mut) {
                for v in items {
                    collect(&mut v[field], &mut dirs, &mut pending, "lay")?
                }
            }
        }
        if spec["single_cell"]["tech"].is_object() {
            collect(&mut spec["single_cell"]["tech"]["root"], &mut dirs, &mut pending, "lay")?
        }
        if let Some(items) = spec.get_mut("gds_files").and_then(Value::as_object_mut) {
            for v in items.values_mut() {
                collect(v, &mut dirs, &mut pending, "lay")?
            }
        }
        if let Some(items) = spec.get_mut("netlists").and_then(Value::as_object_mut) {
            for v in items.values_mut() {
                if v.is_string() {
                    collect(v, &mut dirs, &mut pending, "ckt")?
                } else if v.get("ckt").is_some() {
                    collect(&mut v["ckt"], &mut dirs, &mut pending, "ckt")?
                }
            }
        }
        let mut finder = g.finder(dirs.values().map(|d| toa_repo::find::parent_of(d)).collect())?;
        let mut db = Registry::default();
        while let Some(id) = pending.pop() {
            if db.0.contains_key(&id) {
                continue;
            }
            let dir =
                dirs.get(&id).cloned().or_else(|| finder.find(&id)).ok_or_else(|| format!("missing object {id}"))?;
            finder.look_first(toa_repo::find::parent_of(&dir));
            if !toa_repo::fs::is_real_dir(&dir) || physical(&dir)?.file_name() != Some(id.as_ref()) {
                return Err(format!("{id}: physical object identity mismatch"));
            }
            let c = toa_repo::fs::read_dir(&dir).map_err(|e| format!("{id}: {e}"))?;
            let v = toa_repo::fs::verify_contents(&dir, &c);
            if let Some(e) = v.problems.iter().find(|p| p.is_error()) {
                return Err(format!("{id}: {e}"));
            }
            let h = format!(
                "{}_{}",
                name::prefix_of(&id).ok_or("invalid object name")?,
                v.hash.ok_or("cannot hash object")?
            );
            if name::is_object_name(&id) && id != h {
                return Err(format!("{id}: computed identity {h}"));
            }
            let f = toa_repo::assemble::read_found(&id, &h, &dir)?;
            let deps = toa_core::object::dependencies(&f.manifest);
            if !deps.other.is_empty() {
                return Err(format!("{id}: unknown dependencies columns {:?}", deps.other));
            }
            pending.extend(deps.objects());
            db.0.insert(id, f);
        }
        for (id, f) in &db.0 {
            let c = toa_repo::fs::read_dir(&f.dir).map_err(|e| e.to_string())?;
            let obj = Object { manifest: &f.manifest, type_file: f.type_file.as_ref(), files: &c.files };
            let mode = if name::is_draft_name(id) { Checked::Draft } else { Checked::Object };
            if let Some(e) = toa_types::check(f.prefix(), &obj, &db, mode).iter().find(|e| e.is_error() && !e.forceable)
            {
                return Err(format!("{id}: {e}"));
            }
        }
        Ok((db, n))
    }
    pub fn register(&self, spec: &mut Value, entry: &str, config: &mut Value) -> Result<Data, String> {
        let mut data = Data::new();
        let mut ids = BTreeMap::new();
        let roots = &mut config["roots"];
        for (n, f) in &self.0 {
            if f.prefix() != "lay" {
                continue;
            }
            let d = manifest::to_json(f.type_file.as_ref().ok_or("missing lay.yaml")?);
            if d["kind"] == "laylark" {
                let path = physical(&f.dir.join("src"))?;
                let hist = self.file(n, tree::HISTORY).and_then(|b| toa_core::history::read(&b).ok());
                let gen = toa_types::readable::generation(hist.as_ref());
                let label = toa_types::readable::label(
                    "lay",
                    &f.manifest,
                    f.type_file.as_ref(),
                    n.strip_prefix("lay_draft-"),
                    gen,
                    None,
                    self,
                )
                .unwrap_or_else(|| n.clone());
                roots[n] = json!({"label":label,"path":json_path(&path)?,"mounts":{}});
                ids.insert(path, n.clone());
                for (slot, v) in pairs(&d["uses"]) {
                    if v.is_string() && v != "external" {
                        roots[n]["mounts"][slot] = v.clone()
                    }
                }
            }
            data.insert(n.clone(), d);
        }
        if roots.get(entry).is_none() {
            return Err(format!("{entry} is not a Laylark root"));
        }
        for (n, r) in pairs(roots) {
            for (_, v) in pairs(&r["mounts"]) {
                if roots.get(string(v)?).is_none() {
                    return Err(format!("{n}: {v} is not a Laylark root"));
                }
            }
        }
        let mut register = |v: &mut Value| -> Result<(), String> {
            let s = string(v)?;
            if roots.get(s).is_some() {
                return Ok(());
            }
            if self.0.contains_key(s) {
                return Err(format!("{s}: expected kind laylark"));
            }
            let p = physical(Path::new(s))?;
            if !p.is_dir() {
                return Err(format!("{s}: not a directory"));
            }
            let id = if let Some(id) = ids.get(&p) {
                id.clone()
            } else {
                let id = format!("dir_{:02}", ids.len() + 1);
                roots[&id] = json!({"label":id,"path":json_path(&p)?,"mounts":{}});
                ids.insert(p, id.clone());
                id
            };
            *v = json!(id);
            Ok(())
        };
        for (key, field) in [("mounts", "target"), ("overrides", "target"), ("raw_overrides", "to_root")] {
            if let Some(items) = spec.get_mut(key).and_then(Value::as_array_mut) {
                for v in items {
                    register(&mut v[field])?
                }
            }
        }
        if spec["single_cell"]["tech"].is_object() {
            register(&mut spec["single_cell"]["tech"]["root"])?
        }
        for m in spec["mounts"].as_array().into_iter().flatten() {
            let owner = m["caller_root"].as_str().unwrap_or(entry);
            let slot = string(&m["slot"])?;
            if roots.get(owner).is_none()
                || roots[owner]["mounts"].get(slot).is_some()
                || data.get(owner).is_some_and(|d| d["uses"][slot] != "external")
            {
                return Err(format!("{owner}: missing or already bound external slot {slot}"));
            }
            roots[owner]["mounts"][slot] = m["target"].clone();
        }
        Ok(data)
    }
}
