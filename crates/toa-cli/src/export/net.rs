//! Read the entry separately from its includes. Only the former exports definitions.
use super::catalog::{Catalog, Object};
use super::paths::{directory, member, relative};
use super::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use toa_types::netlist::{self, Instance, Lang};

pub struct Net {
    pub entry: String,
    pub definitions: Vec<String>,
    pub subckt: Option<String>,
    local: BTreeSet<String>,
    instances: Vec<Instance>,
}

pub fn literal(name: &str, lang: Lang) -> String {
    if lang != Lang::Spectre {
        return name.into();
    }
    let mut chars = name.chars();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        result.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    result
}

fn spice_models(path: &str, text: &str) -> Vec<Instance> {
    let mut devices = Vec::new();
    for s in toa_types::places::stmts(path, text).iter().filter(|s| s.lang == Lang::Spice) {
        let name = s.word(0);
        let index = match name.as_bytes().first().map(u8::to_ascii_lowercase) {
            Some(b'd') => 3,
            Some(b'j' | b'z' | b'w') => 4,
            Some(b'm' | b's') => 5,
            Some(b'q') => {
                let last = s.words.iter().take_while(|w| !w.text.contains('=')).count().saturating_sub(1);
                if last >= 5 && s.word(5).parse::<f64>().is_err() && !s.word(5).eq_ignore_ascii_case("off") {
                    5
                } else {
                    4
                }
            }
            _ => continue,
        };
        let model = s.word(index);
        if !model.is_empty() && !model.contains('=') {
            devices.push(Instance {
                name: name.into(),
                master: model.into(),
                terminals: Some(index - 1),
                line: s.line,
                lang: s.lang,
            });
        }
    }
    devices
}

impl Net {
    pub fn read(obj: &Object, cat: &Catalog, base: &Path, search: &mut BTreeSet<String>) -> Result<Option<Self>> {
        let files = toa_types::netlist_files(&obj.data);
        if files.is_empty() {
            return Err(format!("{}: missing files.netlist", obj.dir.display()));
        }
        for path in &files {
            if let Some(why) = toa_core::tree::rel_path_problem(path) {
                return Err(format!("{}: {path}: {why}", obj.dir.display()));
            }
        }
        let Some(entry) = files.iter().find(|p| matches!(netlist::lang(p), Lang::Spice | Lang::Spectre)) else {
            return Ok(None);
        };
        let mut net = Self {
            entry: entry.clone(),
            definitions: Vec::new(),
            subckt: None,
            local: BTreeSet::new(),
            instances: Vec::new(),
        };
        let mut todo = vec![(obj.dir.clone(), entry.clone())];
        let mut seen = BTreeSet::new();
        while let Some((root, path)) = todo.pop() {
            if !seen.insert(root.join(&path)) {
                continue;
            }
            let text = member(&root, &path)?;
            let lang = netlist::lang(&path);
            for def in netlist::defined(&path, &text) {
                let name = literal(&def.name, lang);
                if root == obj.dir && path == *entry && !net.definitions.contains(&name) {
                    net.definitions.push(name.clone());
                }
                net.local.insert(name);
            }
            for name in toa_types::models_defined(&path, &text) {
                net.local.insert(literal(&name, lang));
            }
            for mut instance in netlist::instances(&path, &text) {
                instance.master = literal(&instance.master, instance.lang);
                net.instances.push(instance);
            }
            // SPICE device cards carry a model name in addition to the X
            // subcircuit calls returned by netlist::instances.
            if lang == Lang::Spice || text.contains("lang=spice") {
                net.instances.extend(spice_models(&path, &text));
            }
            for include in netlist::includes(&path, &text) {
                let target = include.target;
                if netlist::SIMULATOR_HEADERS.contains(&target.as_str()) {
                    continue;
                }
                let rel = netlist::resolve(&path, &target).map_err(|why| format!("{path}: {target}: {why}"))?;
                if root.join(&rel).exists() {
                    todo.push((root.clone(), rel));
                } else if !target.contains('/') {
                    let shared = cat.shared.get(&target).and_then(BTreeSet::first);
                    let local = files
                        .iter()
                        .find(|f| Path::new(f).file_name().is_some_and(|n| n == target.as_str()))
                        .map(|p| obj.dir.join(p));
                    let file =
                        local.as_ref().or(shared).ok_or_else(|| format!("{path}: cannot find include {target}"))?;
                    let dir = directory(file.parent().unwrap())?;
                    if local.is_some() && !dir.starts_with(&obj.dir) {
                        return Err(format!("{}: include leaves the object", file.display()));
                    }
                    search.insert(relative(base, &dir)?);
                    todo.push((dir, target));
                } else {
                    return Err(format!("{path}: cannot find include {target}"));
                }
            }
        }
        if obj.kind() == "ckt" {
            let name = literal(obj.field("subckt")?, netlist::lang(entry));
            if !net.definitions.contains(&name) {
                return Err(format!(
                    "{}: subckt {name} must be defined in the entry {entry} itself",
                    obj.dir.display()
                ));
            }
            net.subckt = Some(name);
        }
        Ok(Some(net))
    }

    pub fn leaves(&self, bindings: &BTreeMap<String, PathBuf>, leaves: &mut BTreeSet<String>) {
        for instance in &self.instances {
            if !instance.is_primitive() && !self.local.iter().chain(bindings.keys()).any(|n| instance.refers_to(n)) {
                leaves.insert(instance.master.clone());
            }
        }
    }
}
