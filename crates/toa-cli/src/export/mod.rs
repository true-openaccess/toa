//! Export a local TOA selection as an RNL Format 2 library, read in place.
mod catalog;
mod net;
mod paths;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Value};
use toa_core::{name, Problem};
use toa_types::netlist;

use crate::args::Parsed;
use crate::global::{self, Global};
use crate::out::{slashed, usage_error, Out};
use catalog::{Catalog, Object};
use net::{literal, Net};
use paths::{leaf, relative};

type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_UNITS: usize = 10_000;
const MAX_USES: usize = 100_000;

fn hint(out: &mut Out, message: String) {
    out.problem_later(Problem::info("I_EXPORT_RNL", "13.3", "", message));
}

pub fn command(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.first().map(String::as_str) != Some("rnl") {
        return Some(usage_error("toa", "expected toa export rnl [TARGET...]"));
    }
    let file = Path::new(p.value("out").unwrap_or("rnl.lib.json"));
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
    let args = &p.pos[1..];
    let default = [".".to_string()];
    let cat = Catalog::collect(if args.is_empty() { &default } else { args }, g)?;
    let mut lib = Library::default();
    lib.leaves.extend(p.values("leaf"));
    lib.build(&cat, base, out)?;
    check_graph(&lib.edges)?;
    let entries = lib.entries(&cat, &p.values("entry"))?;
    let title = p.value("title").or(cat.title.as_deref()).or_else(|| lib.units[&entries[0]]["label"].as_str());
    if lib.leaves.contains("") {
        return Err("an RNL leaf must have a name".into());
    }
    let mut manifest = json!({"format": 2, "entries": entries});
    if let Some(t) = title.filter(|s| !s.is_empty()) {
        manifest["title"] = json!(t);
    }
    for (key, values) in [("leaves", &lib.leaves), ("packageDirs", &lib.packages), ("searchPaths", &lib.search)] {
        if !values.is_empty() {
            manifest[key] = json!(values);
        }
    }
    if lib
        .units
        .values()
        .filter_map(|v| v["dir"].as_str())
        .chain(lib.packages.iter().chain(&lib.search).map(String::as_str))
        .any(|path| path.split('/').any(|s| s == ".."))
    {
        hint(
            out,
            "Paths with '..' work in local and desktop viewers. \
            For the web viewer, put the manifest in a common parent directory."
                .into(),
        );
    }
    let units = lib.units.len();
    let symbols = lib.units.values().filter(|v| v.get("symbol").is_some()).count();
    manifest["units"] = Value::Object(lib.units.into_iter().collect());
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
    let packages = lib.packages.len();
    let uses = lib.uses;
    let leaves = lib.leaves.len();
    let action = if dry { "would write" } else { "wrote" };
    out.line(
        "export",
        json!({"format": 2, "path": path, "dry_run": dry, "units": units, "entries": count,
               "uses": uses, "packageDirs": packages, "symbols": symbols, "leaves": leaves}),
        format!(
            "{action} {path}: {units} units, {count} entries, {uses} uses, \
                 {packages} packageDirs, {symbols} symbols, {leaves} leaves"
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
    units: BTreeMap<String, Value>,
    edges: BTreeMap<String, Vec<String>>,
    uses: usize,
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
        let mut symbols = BTreeMap::new();
        let mut plans = BTreeMap::<PathBuf, BTreeSet<PathBuf>>::new();
        let mut counts = BTreeMap::new();
        for obj in cat.objects.values() {
            match obj.kind() {
                "ifc" if obj.dir.join("symbol.rnl").try_exists().map_err(|e| e.to_string())? => {
                    let text = paths::member(&obj.dir, "symbol.rnl")?;
                    let dir = relative(base, &obj.dir)?;
                    if toa_types::defines_symbol(&text) {
                        symbols.insert(obj.dir.clone(), format!("{dir}/symbol.rnl"));
                    }
                    self.packages.insert(dir);
                }
                "ckt" | "tbn" => {
                    if let Some(net) = Net::read(obj, cat, base, &mut self.search)? {
                        *counts.entry(leaf(&obj.dir)).or_insert(0) += 1;
                        nets.insert(obj.dir.clone(), net);
                        if nets.len() > MAX_UNITS {
                            return Err("RNL limit: 10000 units".into());
                        }
                    } else {
                        hint(out, format!("{} has only Verilog files and is left external", leaf(&obj.dir)));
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
        for path in nets.keys() {
            let n = leaf(path);
            let id = if counts[n] > 1 { relative(base, path)? } else { n.to_owned() };
            self.ids.insert(path.clone(), id);
        }
        let mut used = BTreeSet::new();
        let mut pairs = BTreeMap::new();
        for (path, net) in &nets {
            let obj = &cat.objects[path];
            let id = &self.ids[path];
            let label = if obj.label.is_empty() { id } else { &obj.label };
            let mut unit =
                json!({"dir":relative(base,path)?,"entry":net.entry,"label":label,"definitions":net.definitions});
            let mut bindings = BTreeMap::new();
            let lang = netlist::lang(&net.entry);
            if obj.kind() == "ckt" {
                if let Some(symbol) = obj.interface().and_then(|d| symbols.get(d)) {
                    unit["symbol"] = json!(symbol);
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
                        let suffix = self.ids.get(&dut).cloned().unwrap_or(relative(base, &dut)?);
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
        self.roots = self.units.keys().filter(|id| !used.contains(*id)).cloned().collect();
        Ok(())
    }

    fn add(
        &mut self,
        path: &Path,
        id: String,
        mut unit: Value,
        bindings: BTreeMap<String, PathBuf>,
        nets: &BTreeMap<PathBuf, Net>,
    ) -> Result<()> {
        if self.units.len() >= MAX_UNITS {
            return Err("RNL limit: 10000 units".into());
        }
        if id.is_empty() || id.encode_utf16().count() > 256 || self.units.contains_key(&id) {
            return Err(format!("unit id must be unique and 1-256 characters: {id}"));
        }
        self.uses += bindings.len();
        if self.uses > MAX_USES {
            return Err("RNL limit: 100000 uses bindings".into());
        }
        nets[path].leaves(&bindings, &mut self.leaves);
        let mut edges = Vec::new();
        for (alias, target) in bindings {
            if alias.is_empty() {
                return Err(format!("{id}: empty binding name"));
            }
            let child = &nets[&target];
            let to = &self.ids[&target];
            let def = child.subckt.as_ref().ok_or_else(|| format!("{id}: {alias} does not name a circuit"))?;
            unit["uses"][&alias] = if child.definitions.len() == 1 && &alias == def {
                json!(to)
            } else {
                json!({"unit":to,"definition":def})
            };
            edges.push(to.clone());
        }
        self.entries_of.entry(path.to_owned()).or_default().push(id.clone());
        self.edges.insert(id.clone(), edges);
        self.units.insert(id, unit);
        Ok(())
    }

    fn entries(&self, cat: &Catalog, requested: &[String]) -> Result<Vec<String>> {
        let mut result = Vec::new();
        if !requested.is_empty() {
            for arg in requested {
                if self.units.contains_key(arg) {
                    result.push(arg.clone());
                    continue;
                }
                let real = Path::new(arg).canonicalize().ok();
                let by_name =
                    self.units.iter().filter(|(_, v)| v["label"] == *arg).map(|(id, _)| id).collect::<Vec<_>>();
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
        Ok(result)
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

/// Iterative depth-first traversal: the full 10,000-unit chain must fit.
fn check_graph(edges: &BTreeMap<String, Vec<String>>) -> Result<()> {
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
                return Err(format!("uses cycle: {}", cycle.join(" -> ")));
            }
            if !finished.contains(child) {
                active.insert(child, stack.len());
                stack.push((child, 0));
            }
        }
    }
    Ok(())
}
