//! Read the entry separately from its includes. Only the former exports definitions.
use super::catalog::{Catalog, Object};
use super::paths::{directory, member, relative};
use super::{check_graph, packages::Packages, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use toa_types::netlist::{self, Instance, Lang};

pub struct Source {
    pub src: String,
    pub format: &'static str,
    pub definitions: Vec<String>,
    pub includes: BTreeMap<String, String>,
}

pub struct Net {
    pub entry: String,
    pub lang: Lang,
    pub files: BTreeMap<String, Source>,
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

// Shared bare includes are uniquely selected from the catalog. Keep the
// caller's namespace even when two callers use the same physical file.
fn local_key(obj: &Object, root: &Path, path: &str) -> String {
    if root == obj.dir {
        path.to_owned()
    } else {
        format!("_shared/{path}")
    }
}

impl Net {
    pub fn read(
        obj: &Object,
        cat: &Catalog,
        base: &Path,
        search: &mut BTreeSet<String>,
        packages: &mut Packages,
        id: &str,
    ) -> Result<Option<Self>> {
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
            lang: netlist::lang(entry),
            files: BTreeMap::new(),
            subckt: None,
            local: BTreeSet::new(),
            instances: Vec::new(),
        };
        let mut todo = vec![(obj.dir.clone(), entry.clone())];
        let mut declared = BTreeMap::new();
        while let Some((root, path)) = todo.pop() {
            let key = local_key(obj, &root, &path);
            let src = relative(base, &root.join(&path))?;
            if let Some(prev) = net.files.get(&key) {
                if prev.src != src {
                    return Err(format!("{id}: conflicting include files {} and {src}", prev.src));
                }
                continue;
            }
            let text = member(&root, &path)?;
            let mut lang = netlist::lang(&path);
            if lang == Lang::Spice
                && text.lines().take(50).any(|line| {
                    let mut words = line.split_whitespace();
                    words.next().is_some_and(|w| w.eq_ignore_ascii_case("simulator"))
                        && words.collect::<String>().to_ascii_lowercase().starts_with("lang=spectre")
                })
            {
                lang = Lang::Spectre;
            }
            if key == *entry {
                net.lang = lang;
                if lang == Lang::Spice {
                    // The main file's first line is a title, unlike a nested include.
                    let first = text.lines().next().unwrap_or("").trim_start();
                    let word = first.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                    if matches!(word.as_str(), ".subckt" | ".inc" | ".include" | ".lib")
                        || (word.starts_with('x') && !netlist::instances(&path, first).is_empty())
                    {
                        return Err(format!("{id}/{path}: add a title before the first SPICE statement"));
                    }
                }
            }
            let format = match lang {
                Lang::Spice => "spice",
                Lang::Spectre => "spectre",
                _ => "text",
            };
            if format != "text" {
                packages.references(&src, &root, &path, &text, id)?;
            }
            let mut source = Source { src, format, definitions: Vec::new(), includes: BTreeMap::new() };
            for def in netlist::defined(&path, &text) {
                let name = literal(&def.name, lang);
                if format != "text" {
                    let norm = if lang == Lang::Spice { name.to_ascii_lowercase() } else { name.clone() };
                    let here = format!("{key}:{}", def.line);
                    if let Some(first) = declared.insert(norm, here.clone()) {
                        return Err(format!("{id}: duplicate definition {name} at {first} and {here}"));
                    }
                    source.definitions.push(name.clone());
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
                let (dir, file) = if root.join(&rel).try_exists().map_err(|e| e.to_string())? {
                    (root.clone(), rel)
                } else if !target.contains('/') {
                    let mut local =
                        files.iter().filter(|f| Path::new(f).file_name().is_some_and(|n| n == target.as_str()));
                    if let Some(first) = local.next() {
                        if local.next().is_some() {
                            return Err(format!("{path}: ambiguous include {target}"));
                        }
                        if let Some(parent) = Path::new(first).parent().filter(|p| !p.as_os_str().is_empty()) {
                            search.insert(relative(base, &obj.dir.join(parent))?);
                        }
                        (obj.dir.clone(), first.clone())
                    } else {
                        let candidates =
                            cat.shared.get(&target).ok_or_else(|| format!("{path}: cannot find include {target}"))?;
                        if candidates.len() != 1 {
                            return Err(format!("{path}: ambiguous shared include {target}"));
                        }
                        let dir = directory(candidates.first().unwrap().parent().unwrap())?;
                        if !base.starts_with(&dir) {
                            search.insert(relative(base, &dir)?);
                        }
                        (dir, target.clone())
                    }
                } else {
                    return Err(format!("{path}: cannot find include {target}"));
                };
                source.includes.insert(target, local_key(obj, &dir, &file));
                todo.push((dir, file));
            }
            net.files.insert(key, source);
            if net.files.len() > super::MAX_FILES {
                return Err("RNL file limit exceeded".into());
            }
        }
        let graph =
            net.files.iter().map(|(path, file)| (path.clone(), file.includes.values().cloned().collect())).collect();
        check_graph(&graph, "include")?;
        if obj.kind() == "ckt" {
            let lang = net.lang;
            let name = literal(obj.field("subckt")?, lang);
            let matches = |s: &String| *s == name || (lang == Lang::Spice && s.eq_ignore_ascii_case(&name));
            let Some(actual) = net.files[entry].definitions.iter().find(|s| matches(s)) else {
                let location = net
                    .files
                    .iter()
                    .find(|(_, f)| f.definitions.iter().any(matches))
                    .map(|(p, _)| format!(" (defined in {p})"))
                    .unwrap_or_default();
                return Err(format!("{id}: subckt {name} must be defined in the entry {entry} itself{location}"));
            };
            let name = actual.clone();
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
