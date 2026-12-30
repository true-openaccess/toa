//! Export a local TOA selection as an RNL Format 3 library, read in place.
mod catalog;
mod net;
mod packages;
pub(crate) mod paths;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Value};
use toa_core::{name, Problem};

use crate::args::Parsed;
use crate::global::{self, Global};
use crate::out::{slashed, usage_error, Out};
use catalog::{Catalog, Object};
use net::{literal, Net};
use paths::{leaf, relative};

type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_FILES: usize = 50_000;
const MAX_REDIRECTS: usize = 200_000;

fn hint(out: &mut Out, message: String) {
    out.problem_later(Problem::info("I_EXPORT_RNL", "13.3", "", message));
}

pub fn command(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.first().map(String::as_str) != Some("rnl") {
        return Some(usage_error("toa", "expected toa export rnl [TARGET...]"));
    }
    let file = Path::new(p.value("out").unwrap_or("library.rnl.json"));
    if file.is_dir() {
        return Some(usage_error("toa", "--out requires a file, not a directory"));
    }
    if let Err(message) = export(out, p, g, file) {
        out.problem(&Problem::error("E_EXPORT_RNL", "13.3", slashed(&file.to_string_lossy()), message));
    }
    None
}

fn export(out: &mut Out, p: &Parsed, g: &Global, file: &Path) -> Result<()> {
    let dest = paths::output(file)?;
    let base = dest.parent().unwrap();
    let (lib, mut manifest, entries) = project(out, p, g, base)?;
    let existing = if dest.try_exists().map_err(|e| e.to_string())? {
        Some(dest.canonicalize().map_err(|e| e.to_string())?)
    } else {
        None
    };
    let mut parent = false;
    for f in lib.files.values() {
        let src = f["src"].as_str().unwrap();
        parent |= src.starts_with("../");
        if let Some(existing) = &existing {
            if base.join(src).canonicalize().map_err(|e| e.to_string())? == *existing {
                return Err(format!("cannot overwrite input {src}"));
            }
        }
    }
    if parent {
        hint(out,"Paths with '..' work in local and desktop viewers. For the web viewer, put the manifest in a common parent directory.".into());
    }
    let files = lib.files.len();
    let symbols = lib.files.values().filter(|v| v.get("symbol").is_some()).count();
    manifest["files"] = Value::Object(lib.files.into_iter().collect());
    let mut bytes = ManifestBytes(Vec::new());
    serde_json::to_writer_pretty(&mut bytes, &manifest).map_err(|e| e.to_string())?;
    bytes.0.push(b'\n');
    let dry = p.has("dry-run");
    if !dry {
        global::writing();
        paths::write(&dest, &bytes.0).map_err(|e| e.to_string())?;
    }
    let path = slashed(&file.to_string_lossy());
    let count = entries.len();
    let bindings = lib.bindings;
    let leaves = lib.leaves.len();
    let action = if dry { "would write" } else { "wrote" };
    out.line(
        "export",
        json!({"format":3,"path":path,"dry_run":dry,"files":files,"entries":count,
               "bindings":bindings,"symbols":symbols,"leaves":leaves}),
        format!(
            "{action} {path}: {files} files, {count} entries, {bindings} bindings, {symbols} symbols, {leaves} leaves"
        ),
    );
    Ok(())
}

/// Enforce the serialized size limit, including the final LF, during encoding.
struct ManifestBytes(Vec<u8>);

impl std::io::Write for ManifestBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() >= MAX_BYTES - self.0.len() {
            return Err(std::io::Error::other("RNL manifest exceeds 256 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Library {
    files: BTreeMap<String, Value>,
    starts: BTreeMap<String, String>,
    folded: BTreeSet<String>,
    redirects: usize,
    edges: BTreeMap<String, Vec<String>>,
    bindings: usize,
    packages: BTreeSet<String>,
    search: BTreeSet<String>,
    leaves: BTreeSet<String>,
    ids: BTreeMap<PathBuf, String>,
    entries_of: BTreeMap<PathBuf, Vec<String>>,
    roots: BTreeSet<String>,
}

impl Library {
    fn build(&mut self, cat: &Catalog, base: &Path, out: &mut Out) -> Result<()> {
        let mut nets = BTreeMap::new();
        let mut registry = packages::Packages::default();
        let mut plans = BTreeMap::<PathBuf, BTreeSet<PathBuf>>::new();
        self.ids = paths::namespaces(cat.objects.keys())?;
        for obj in cat.objects.values() {
            let id = &self.ids[&obj.dir];
            match obj.kind() {
                "ifc" if obj.dir.join("symbol.rnl").try_exists().map_err(|e| e.to_string())? => {
                    registry.interface(&obj.dir, id);
                    self.packages.insert(relative(base, &obj.dir)?);
                }
                "ckt" | "tbn" => {
                    if let Some(net) = Net::read(obj, cat, base, &mut self.search, &mut registry, id)? {
                        nets.insert(obj.dir.clone(), net);
                    } else {
                        hint(out, format!("{id} has only Verilog files and is left external"));
                    }
                }
                "tpl" => {
                    for (tb, dut) in &obj.tests {
                        let bench = obj
                            .links
                            .get(tb)
                            .ok_or_else(|| format!("{}: missing local testbench {tb}", leaf(&obj.dir)))?;
                        let implementation =
                            obj.links.get(dut).ok_or_else(|| format!("{}: missing local DUT {dut}", leaf(&obj.dir)))?;
                        plans.entry(bench.clone()).or_default().insert(implementation.clone());
                    }
                }
                _ => {}
            }
        }
        registry.load(base)?;
        for (key, file) in std::mem::take(&mut registry.files) {
            self.insert(key, file)?;
        }
        let mut used = BTreeSet::new();
        let mut pairs = BTreeMap::new();
        for (path, net) in &nets {
            let obj = &cat.objects[path];
            let id = &self.ids[path];
            let label = if obj.label.is_empty() { id } else { &obj.label };
            let mut unit = json!({"label":label});
            let mut bindings = BTreeMap::new();
            let lang = net.lang;
            if obj.kind() == "ckt" {
                if let Some(dir) = obj.interface() {
                    if let Some(symbol) = registry.symbol(dir, net.subckt.as_deref().unwrap(), lang)? {
                        unit["symbol"] = json!(symbol);
                    }
                }
                for (k, v) in obj.uses() {
                    let alias = literal(&k.text, lang);
                    let target = v.as_str().ok_or("expected a circuit in uses")?;
                    let dir =
                        obj.links.get(target).ok_or_else(|| format!("{id}: missing circuit {target} for {alias}"))?;
                    if cat.objects[dir].kind() != "ckt" {
                        return Err(format!("{id}: {target} is not a circuit"));
                    }
                    if nets.contains_key(dir) {
                        used.insert(self.ids[dir].clone());
                        if bindings.insert(alias.clone(), dir.clone()).is_some() {
                            return Err(format!("{id}: duplicate binding {alias}"));
                        }
                    } else {
                        self.leaves.insert(alias);
                    }
                }
                self.add(path, id.clone(), unit, bindings, &nets)?;
            } else {
                let socket = literal(obj.field("socket")?, lang);
                let choices = plans.get(path).cloned().unwrap_or_else(|| infer(obj, cat, &nets));
                if choices.is_empty() {
                    self.leaves.insert(socket.clone());
                    hint(out, format!("{id}: no unique DUT for {socket}, left external"));
                    self.add(path, id.clone(), unit, bindings, &nets)?;
                    continue;
                }
                let multiple = choices.len() > 1;
                let id = id.clone();
                let label = label.clone();
                for dut in choices {
                    let mut variant = unit.clone();
                    let key = if multiple {
                        let suffix = &self.ids[&dut];
                        variant["label"] = json!(format!("{label} ({suffix})"));
                        format!("{id}@{suffix}")
                    } else {
                        id.clone()
                    };
                    let mut binding = BTreeMap::new();
                    if nets.contains_key(&dut) {
                        binding.insert(socket.clone(), dut.clone());
                    } else {
                        self.leaves.insert(socket.clone());
                    }
                    pairs.insert((path.clone(), dut), key.clone());
                    self.add(path, key, variant, binding, &nets)?;
                }
            }
        }
        for obj in cat.objects.values().filter(|o| o.kind() == "tpl") {
            let ids = self.entries_of.entry(obj.dir.clone()).or_default();
            for (tb, dut) in &obj.tests {
                let pair = (obj.links[tb].clone(), obj.links[dut].clone());
                if let Some(key) = pairs.get(&pair) {
                    if !ids.contains(key) {
                        ids.push(key.clone());
                    }
                }
            }
        }
        self.roots = self.starts.keys().filter(|id| !used.contains(*id)).cloned().collect();
        for file in self.files.values_mut() {
            self.redirects += registry.redirects(file)?;
            if self.redirects > MAX_REDIRECTS {
                return Err("RNL limit: 200000 redirect keys".into());
            }
        }
        Ok(())
    }

    fn insert(&mut self, key: String, file: Value) -> Result<()> {
        if self.files.len() >= MAX_FILES {
            return Err("RNL limit: 50000 files".into());
        }
        if !self.folded.insert(key.to_lowercase()) {
            return Err(format!("duplicate or case-colliding logical path {key}"));
        }
        self.files.insert(key, file);
        Ok(())
    }

    fn add(
        &mut self,
        path: &Path,
        id: String,
        unit: Value,
        bindings: BTreeMap<String, PathBuf>,
        nets: &BTreeMap<PathBuf, Net>,
    ) -> Result<()> {
        let net = &nets[path];
        net.leaves(&bindings, &mut self.leaves);
        let mut edges = Vec::new();
        let mut rules = BTreeMap::new();
        let mut folded = BTreeSet::new();
        for (alias, target) in bindings {
            if alias.is_empty() || !folded.insert(alias.to_lowercase()) {
                return Err(format!("{id}: empty or case-colliding binding {alias}"));
            }
            let child = &nets[&target];
            let to = &self.ids[&target];
            let definition = child.subckt.as_ref().ok_or_else(|| format!("{id}: {alias} does not name a circuit"))?;
            rules.insert(alias, json!({"to":format!("{to}/{}",child.entry),"definition":definition}));
            edges.push(to.clone());
        }
        // Native rules apply at the instance's file. Give every netlist in
        // this variant its own rule table, even for shared nested includes.
        for (rel, source) in &net.files {
            let mut f = if *rel == net.entry { unit.clone() } else { json!({}) };
            f["src"] = json!(source.src);
            // Let RNL detect ambiguous include suffixes (.inc, .lib, ...).
            let suffix = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            if source.format != "spice" || matches!(suffix.as_str(), "sp" | "spi" | "spice" | "cir" | "ckt") {
                f["format"] = json!(source.format);
            }
            let bind = source.format != "text";
            let count = if bind { rules.len() } else { 0 };
            self.bindings += count;
            self.redirects += count + source.includes.len();
            if self.redirects > MAX_REDIRECTS {
                return Err("RNL limit: 200000 redirect keys".into());
            }
            if bind {
                f["definitions"] = json!(source.definitions);
            }
            if count > 0 {
                f["redirects"]["subckt"] = json!(rules);
            }
            for (name, target) in &source.includes {
                f["redirects"]["include"][name] = json!(format!("{id}/{target}"));
            }
            self.insert(format!("{id}/{rel}"), f)?;
        }
        self.entries_of.entry(path.to_owned()).or_default().push(id.clone());
        self.edges.insert(id.clone(), edges);
        let entry = format!("{id}/{}", net.entry);
        self.starts.insert(id, entry);
        Ok(())
    }

    fn entries(&self, cat: &Catalog, requested: &[String]) -> Result<Vec<String>> {
        let mut result = Vec::new();
        if !requested.is_empty() {
            for arg in requested {
                if self.starts.contains_key(arg) {
                    result.push(arg.clone());
                    continue;
                }
                if let Some((id, _)) = self.starts.iter().find(|(_, v)| *v == arg) {
                    result.push(id.clone());
                    continue;
                }
                let real = Path::new(arg).canonicalize().ok();
                let by_name = self
                    .starts
                    .iter()
                    .filter(|(_, v)| self.files[*v]["label"] == *arg)
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>();
                if let [only] = by_name.as_slice() {
                    result.push((*only).clone());
                    continue;
                }
                let mut found = cat
                    .objects
                    .values()
                    .filter(|o| leaf(&o.dir) == arg || o.label == *arg || real.as_ref() == Some(&o.dir));
                let Some(obj) = found.next() else {
                    return Err(format!("unknown entry {arg}"));
                };
                if found.next().is_some() {
                    return Err(format!("ambiguous entry {arg}"));
                }
                let ids = self
                    .entries_of
                    .get(&obj.dir)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("{arg}: no RNL entry"))?;
                result.extend(ids.iter().cloned());
            }
        } else if cat.targets.is_empty() || cat.targets.iter().any(|d| name::prefix_of(leaf(d)) == Some("lib")) {
            result.extend(self.roots.iter().cloned());
        } else {
            for target in &cat.targets {
                if let Some(ids) = self.entries_of.get(target) {
                    result.extend(ids.iter().cloned());
                }
            }
        }
        let mut seen = BTreeSet::new();
        result.retain(|id| seen.insert(id.clone()));
        if result.is_empty() {
            return Err("no exportable circuit or testbench entries".into());
        }
        Ok(result.into_iter().map(|id| self.starts[&id].clone()).collect())
    }
}

fn infer(bench: &Object, cat: &Catalog, nets: &BTreeMap<PathBuf, Net>) -> BTreeSet<PathBuf> {
    let Some(ifc) = bench.interface() else { return BTreeSet::new() };
    let candidates: Vec<_> = cat
        .objects
        .values()
        .filter(|o| o.kind() == "ckt" && o.interface() == Some(ifc) && nets.contains_key(&o.dir))
        .collect();
    if let [only] = candidates.as_slice() {
        return BTreeSet::from([only.dir.clone()]);
    }
    let latest: Vec<_> = candidates.into_iter().filter(|o| o.latest).collect();
    if let [only] = latest.as_slice() {
        return BTreeSet::from([only.dir.clone()]);
    }
    BTreeSet::new()
}

/// Iterative traversal keeps long dependency chains off the call stack.
fn check_graph(edges: &BTreeMap<String, Vec<String>>, kind: &str) -> Result<()> {
    let mut finished = BTreeSet::new();
    for root in edges.keys() {
        if finished.contains(root) {
            continue;
        }
        let mut active = BTreeMap::new();
        let mut stack = vec![(root, 0)];
        active.insert(root, 0);
        while let Some((id, next)) = stack.last_mut() {
            let Some(child) = edges[*id].get(*next) else {
                finished.insert(*id);
                active.remove(id);
                stack.pop();
                continue;
            };
            *next += 1;
            if let Some(&at) = active.get(child) {
                let mut cycle: Vec<_> = stack[at..].iter().map(|(n, _)| n.as_str()).collect();
                cycle.push(child);
                return Err(format!("{kind} cycle: {}", cycle.join(" -> ")));
            }
            if !finished.contains(child) {
                active.insert(child, stack.len());
                stack.push((child, 0));
            }
        }
    }
    Ok(())
}

fn project(out: &mut Out, p: &Parsed, g: &Global, base: &Path) -> Result<(Library, Value, Vec<String>)> {
    let args = &p.pos[1..];
    let default = [".".to_string()];
    let cat = Catalog::collect(if args.is_empty() { &default } else { args }, g)?;
    let mut lib = Library::default();
    lib.leaves.extend(p.values("leaf"));
    lib.build(&cat, base, out)?;
    check_graph(&lib.edges, "uses")?;
    let entries = lib.entries(&cat, &p.values("entry"))?;
    let title = p.value("title").or(cat.title.as_deref()).or_else(|| lib.files[&entries[0]]["label"].as_str());
    if lib.leaves.contains("") {
        return Err("an RNL leaf must have a name".into());
    }
    let mut manifest = json!({"format": 3, "kind":"library","entries": entries, "config":{"autoInclude":false}});
    if let Some(t) = title.filter(|s| !s.is_empty()) {
        manifest["name"] = json!(t);
    }
    if !lib.leaves.is_empty() {
        manifest["leaves"] = json!(lib.leaves);
    }
    let paths: Vec<_> = lib
        .packages
        .iter()
        .map(|p| json!({"path":p,"for":["package"]}))
        .chain(lib.search.iter().map(|p| json!({"path":p,"for":["include"]})))
        .collect();
    if !paths.is_empty() {
        manifest["paths"] = Value::Array(paths)
    }
    Ok((lib, manifest, entries))
}

/// Build the same in-place Format 3 manifest without touching its destination.
pub(crate) fn handoff(target: String, base: &Path, g: &Global) -> Result<Value> {
    let mut p = Parsed::default();
    p.pos = vec!["rnl".into(), target];
    let (lib, mut manifest, _) = project(&mut Out::new(false), &p, g, base)?;
    manifest["files"] = Value::Object(lib.files.into_iter().collect());
    let mut bytes = ManifestBytes(Vec::new());
    serde_json::to_writer(&mut bytes, &manifest).map_err(|e| e.to_string())?;
    Ok(manifest)
}
