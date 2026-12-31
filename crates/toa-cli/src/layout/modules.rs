//! Compile Laylark redirects from the original design and preflight the effective load graph.

mod overrides;
pub(super) mod paths;
mod source;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{json, Value};

use super::Assembly;
use overrides::{Rules, Source};
use source::{Binding, Expr, Module};

#[derive(Debug)]
pub(super) struct Loaded {
    pub root: String,
    pub file: String,
    pub gds: Vec<String>,
    pub dynamic_gds: bool,
    pub dynamic_waiver: bool,
    pub local_gds: Vec<String>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct File {
    root: String,
    path: String,
}

impl File {
    fn new(root: &str, path: &str) -> Self {
        Self { root: root.to_owned(), path: path.to_owned() }
    }

    fn symbol(&self, name: &str) -> Symbol {
        Symbol { file: self.clone(), name: name.into() }
    }

    fn at(&self) -> String {
        format!("{}:{}", self.root, self.path)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Symbol {
    file: File,
    name: String,
}

impl Symbol {
    fn new(root: &str, path: &str, name: &str) -> Self {
        Self { file: File::new(root, path), name: name.to_owned() }
    }
}

type Aliases = BTreeMap<Symbol, BTreeSet<Symbol>>;

#[derive(Clone)]
struct Class {
    symbol: Symbol,
    position: usize,
    abstract_: bool,
    bases: Vec<Expr>,
}

enum StaticValue {
    Class(Class),
    BaseTech,
    Dict(BTreeSet<String>),
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Original,
    Final,
}

struct Root {
    path: PathBuf,
    mounts: BTreeMap<String, String>,
}

type PrivateFile<'a> = dyn FnMut(&str, &str) -> Result<PathBuf, String> + 'a;

struct Graph<'a, 'p> {
    assembly: Assembly,
    data: &'a BTreeMap<String, Value>,
    private: &'a mut PrivateFile<'p>,
    roots: BTreeMap<String, Root>,
    root_by_path: BTreeMap<PathBuf, String>,
    private_files: BTreeMap<(String, String), Result<File, String>>,
    new_roots: BTreeSet<String>,
    used_private: BTreeSet<String>,
    parsed: BTreeMap<File, Result<Rc<Module>, String>>,
    rules: Rules,
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| format!("E4-10: {key} must be a nonempty string"))
}

fn optional_list<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value
        .get(key)
        .map_or(Ok(&[]), |v| v.as_array().map(Vec::as_slice).ok_or_else(|| format!("E4-10: {key} must be an array")))
}

fn config_file(root: &str, path: &str) -> Result<File, String> {
    let path = paths::file(path).ok_or_else(|| format!("E4-10: invalid module file {path:?}"))?;
    Ok(File { root: root.to_owned(), path })
}

impl<'a, 'p> Graph<'a, 'p> {
    fn new(
        assembly: Assembly,
        config: &Value,
        data: &'a BTreeMap<String, Value>,
        private: &'a mut PrivateFile<'p>,
    ) -> Result<Self, String> {
        let mut graph = Self {
            assembly,
            data,
            private,
            roots: BTreeMap::new(),
            root_by_path: BTreeMap::new(),
            private_files: BTreeMap::new(),
            new_roots: BTreeSet::new(),
            used_private: BTreeSet::new(),
            parsed: BTreeMap::new(),
            rules: Rules::new(),
        };
        let roots = config["roots"].as_object().ok_or("E4-10: roots must be an object")?;
        for (id, value) in roots {
            if !paths::slot_name(id) {
                return Err(format!("E4-10: invalid root id {id:?}"));
            }
            let path =
                Path::new(string(value, "path")?).canonicalize().map_err(|e| format!("E4-10: root {id}: {e}"))?;
            if !path.is_dir() {
                return Err(format!("E4-10: root {id} is not a directory"));
            }
            let mut mounts = BTreeMap::new();
            if let Some(bindings) = value.get("mounts").filter(|v| !v.is_null()) {
                let bindings = bindings.as_object().ok_or_else(|| format!("E4-10: invalid mounts for {id}"))?;
                for (slot, target) in bindings {
                    let target = target.as_str().filter(|target| roots.contains_key(*target));
                    if let Some(target) = target.filter(|_| paths::slot_name(slot)) {
                        mounts.insert(slot.clone(), target.to_owned());
                    } else {
                        return Err(format!("E4-10: invalid mount {id}:{slot}"));
                    }
                }
            }
            if let Some(uses) = data.get(id).and_then(|v| v["uses"].as_object()) {
                for (slot, binding) in uses {
                    if let Some(target) = binding.as_str().filter(|target| *target != "external") {
                        if !paths::slot_name(slot) || !roots.contains_key(target) {
                            return Err(format!("E4-10: invalid static mount {id}:{slot} to {target}"));
                        }
                        if mounts.insert(slot.clone(), target.to_owned()).is_some_and(|old| old != target) {
                            return Err(format!("E4-10: mount {id}:{slot} conflicts with uses"));
                        }
                    } else if binding.get("file").is_some() && mounts.contains_key(slot) {
                        return Err(format!("E4-10: mount {id}:{slot} conflicts with private uses"));
                    }
                }
            }
            // Prefer the TOA identity when the caller also registered a local directory.
            let chosen = graph.root_by_path.entry(path.clone()).or_insert_with(|| id.clone());
            if data.contains_key(id) && !data.contains_key(chosen) {
                chosen.clone_from(id);
            }
            graph.roots.insert(id.clone(), Root { path, mounts });
        }
        Ok(graph)
    }

    fn root(&self, id: &str) -> Result<&Root, String> {
        self.roots.get(id).ok_or_else(|| format!("E4-10: unknown root {id:?}"))
    }

    fn physical(&self, file: &File, code: &str) -> Result<PathBuf, String> {
        paths::physical(&self.root(&file.root)?.path, &file.path)
            .map_err(|error| format!("{code}: {}: {error}", file.at()))
    }

    fn module(&mut self, file: &File) -> Result<Rc<Module>, String> {
        if let Some(result) = self.parsed.get(file) {
            return result.clone();
        }
        let result = self.physical(file, "E4-1").and_then(|path| {
            let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", file.at()))?;
            source::scan(&text).map(Rc::new).map_err(|e| format!("{}: {e}", file.at()))
        });
        self.parsed.insert(file.clone(), result.clone());
        result
    }

    fn private_file(&mut self, owner: &str, dep: &str) -> Result<File, String> {
        let key = (owner.to_owned(), dep.to_owned());
        if let Some(result) = self.private_files.get(&key) {
            return result.clone();
        }
        let result = (self.private)(owner, dep)
            .and_then(|path| self.register_private(&path))
            .map_err(|e| format!("private dependency {owner}:{dep}: {e}"));
        self.private_files.insert(key, result.clone());
        result
    }

    fn register_private(&mut self, representative: &Path) -> Result<File, String> {
        if !representative.is_absolute() {
            return Err(format!("expected an absolute path for {}", representative.display()));
        }
        let physical = representative.canonicalize().map_err(|e| format!("{}: {e}", representative.display()))?;
        if !physical.is_file() {
            return Err(format!("{} is not a regular file", physical.display()));
        }
        let file = physical
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(paths::file)
            .ok_or_else(|| format!("invalid representative module filename {}", physical.display()))?;
        let dir = physical.parent().ok_or("private module has no parent directory")?;
        let root = if let Some(id) = self.root_by_path.get(dir) {
            id.clone()
        } else {
            let id = (1..).map(|n| format!("file_{n:02}")).find(|id| !self.roots.contains_key(id)).unwrap();
            self.roots.insert(id.clone(), Root { path: dir.to_owned(), mounts: BTreeMap::new() });
            self.root_by_path.insert(dir.to_owned(), id.clone());
            self.new_roots.insert(id.clone());
            id
        };
        Ok(File { root, path: file })
    }

    fn mount(&mut self, owner: &str, slot: &str, phase: Phase) -> Result<Option<String>, String> {
        if let Some(root) = self.root(owner)?.mounts.get(slot) {
            return Ok(Some(root.clone()));
        }
        let Some(dep) = self.data.get(owner).and_then(|v| v["uses"][slot]["file"].as_str()) else {
            return Ok(None);
        };
        let representative = self.private_file(owner, dep);
        if phase == Phase::Original {
            // A shorthand can compare a private facade if its file row is available.
            // Only final requests require the file row to verify successfully.
            return Ok(representative.ok().map(|file| file.root));
        }
        let root = representative?.root;
        self.used_private.insert(root.clone());
        self.roots.get_mut(owner).expect("registered owner").mounts.insert(slot.to_owned(), root.clone());
        Ok(Some(root))
    }

    fn target(&mut self, caller: &File, path: &str, symbol: &str, phase: Phase) -> Result<Option<Symbol>, String> {
        if phase == Phase::Final {
            if let Some(target) = self.rules.lookup(caller, path, symbol) {
                return Ok(Some(target.clone()));
            }
        }
        if let Some(rest) = path.strip_prefix('@') {
            let (slot, rel) = rest.split_once('/').expect("canonical slot request");
            let target = self.mount(&caller.root, slot, phase)?;
            let deferred = self.assembly == Assembly::Viewer
                && self.data.get(&caller.root).is_some_and(|d| d["uses"][slot] == "external");
            if target.is_none() && !deferred {
                return Err(format!(
                    "E4-9: {} requests {path}:{symbol}; mount slot {slot:?} with --mount",
                    caller.at()
                ));
            }
            if paths::private_path(rel) {
                return Err(format!("E4-2: {} requests private module {path}", caller.at()));
            }
            Ok(target.map(|root| Symbol::new(&root, rel, symbol)))
        } else {
            Ok(Some(Symbol::new(&caller.root, path.strip_prefix("./").expect("canonical local request"), symbol)))
        }
    }

    fn import_target(&mut self, file: &File, import: &source::Import, phase: Phase) -> Result<Option<Symbol>, String> {
        let path = paths::request(&import.path, Some(&file.path))
            .ok_or_else(|| format!("E4-1: {}: invalid load path {:?}", file.at(), import.path))?;
        self.target(file, &path, &import.symbol, phase)
    }

    fn dynamic_waivers(&mut self, file: &File) -> Result<(), String> {
        if let Some(uses) = self.data.get(&file.root).and_then(|v| v["uses"].as_object()) {
            for (slot, source) in uses {
                if ((source == "external" && self.assembly == Assembly::Strict) || source.get("file").is_some())
                    && self.mount(&file.root, slot, Phase::Final)?.is_none()
                {
                    return Err(format!("E4-9: {} uses a dynamic waiver; bind slot {slot:?} with --mount", file.at()));
                }
            }
        }
        Ok(())
    }

    fn visit(&mut self, seed: &File, seen: &mut BTreeSet<File>, loaded: &mut Vec<Loaded>) -> Result<(), String> {
        enum Event {
            Enter(File),
            Exit(File),
            Load(File, Vec<source::Import>),
            CheckExport(File, Symbol),
        }
        let mut active = Vec::new();
        let mut pending = vec![Event::Enter(seed.clone())];
        while let Some(event) = pending.pop() {
            let file = match event {
                Event::Exit(file) => {
                    active.pop();
                    seen.insert(file);
                    continue;
                }
                Event::Load(caller, imports) => {
                    let targets = imports
                        .iter()
                        .map(|import| self.import_target(&caller, import, Phase::Final))
                        .collect::<Result<Vec<_>, _>>()?;
                    for target in targets.into_iter().rev().flatten() {
                        let file = target.file.clone();
                        pending.push(Event::CheckExport(caller.clone(), target));
                        pending.push(Event::Enter(file));
                    }
                    continue;
                }
                Event::CheckExport(caller, target) => {
                    if !self.module(&target.file)?.exported(&target.name) {
                        return Err(format!(
                            "E4-2: {} does not export {:?}, requested by {}",
                            target.file.at(),
                            target.name,
                            caller.at()
                        ));
                    }
                    continue;
                }
                Event::Enter(file) => file,
            };
            let module = self.module(&file)?;
            let mut gds = BTreeSet::new();
            let mut local_gds = Vec::new();
            for literal in &module.gds {
                if let Some(key) = paths::gds_search_path(literal) {
                    gds.insert(key);
                } else {
                    // A parent-relative path that leaves the shared search directory
                    // can only resolve beside its lexical module, within that root.
                    let local = paths::gds_local_path(literal, &file.path)
                        .ok_or_else(|| format!("E12-1: {}: invalid GDS path {literal:?}", file.at()))?;
                    self.physical(&File::new(&file.root, &local), "E12-1")?;
                    local_gds.push(local);
                }
            }
            loaded.push(Loaded {
                root: file.root.clone(),
                file: file.path.clone(),
                gds: gds.into_iter().collect(),
                dynamic_gds: module.dynamic_gds,
                dynamic_waiver: module.dynamic_waiver || module.escapes_waiver,
                local_gds,
            });
            self.used_private.insert(file.root.clone());
            if seen.contains(&file) {
                continue;
            }
            if let Some(cycle) = active.iter().position(|parent| parent == &file) {
                let detail = active[cycle..].iter().chain([&file]).map(File::at).collect::<Vec<_>>().join(" -> ");
                return Err(format!("E4-5: module load cycle: {detail}"));
            }
            for waiver in &module.waivers {
                self.target(&file, &waiver.path, &waiver.symbol, Phase::Final)?;
            }
            if module.dynamic_waiver {
                self.dynamic_waivers(&file)?;
            }
            active.push(file.clone());
            pending.push(Event::Exit(file.clone()));
            pending.extend(module.imports.iter().rev().cloned().map(|import| Event::Load(file.clone(), import)));
        }
        Ok(())
    }

    fn value(&mut self, file: &File, expr: &Expr, before: usize, phase: Phase) -> StaticValue {
        let mut expr = expr.clone();
        let mut file = file.clone();
        let mut before = before;
        let mut followed = BTreeSet::new();
        loop {
            let name = match expr {
                Expr::Name(name) => name,
                Expr::Dict(keys) => return StaticValue::Dict(keys),
                Expr::Unknown => return StaticValue::Unknown,
            };
            if !followed.insert((file.clone(), name.clone(), before)) {
                return StaticValue::Unknown;
            }
            let Ok(module) = self.module(&file) else { return StaticValue::Unknown };
            let Some((position, binding)) = module.binding(&name, before) else {
                return if name == "BaseTech" { StaticValue::BaseTech } else { StaticValue::Unknown };
            };
            match binding {
                Binding::Assign(value) => {
                    before = *position;
                    expr = value.clone();
                }
                Binding::Import(import) => {
                    let Ok(Some(target)) = self.import_target(&file, import, phase) else {
                        return StaticValue::Unknown;
                    };
                    if !self.module(&target.file).is_ok_and(|m| m.exported(&target.name)) {
                        return StaticValue::Unknown;
                    }
                    file = target.file;
                    before = usize::MAX;
                    expr = Expr::Name(target.name);
                }
                Binding::Class { abstract_, bases } => {
                    return StaticValue::Class(Class {
                        symbol: Symbol { file, name },
                        position: *position,
                        abstract_: *abstract_,
                        bases: bases.clone(),
                    });
                }
                _ => return StaticValue::Unknown,
            }
        }
    }

    // Resolve aliases and forwarding calls against the effective imports only.
    fn escaped_calls(&mut self, seen: &BTreeSet<File>, loaded: &mut [Loaded]) -> Result<(), String> {
        let mut callers: BTreeMap<File, Vec<File>> = BTreeMap::new();
        let mut aliases = Aliases::new();
        let mut waivers = vec![];
        let mut pending = vec![];
        for file in seen {
            let module = self.module(file)?;
            if module.escapes_waiver {
                waivers.push(file.clone());
            }
            if module.escapes_gds {
                pending.push(file.symbol("gds_file"));
            }
            for (name, values) in &module.callbacks.aliases {
                aliases.insert(file.symbol(name), values.iter().map(|v| file.symbol(v)).collect());
            }
            for import in module.imports.iter().flatten() {
                self.check_private_tech(file, import)?;
                let Some(target) = self.import_target(file, import, Phase::Final)? else { continue };
                callers.entry(target.file.clone()).or_default().push(file.clone());
                aliases.entry(file.symbol(&import.local)).or_default().insert(target);
            }
        }
        let mut visited = BTreeSet::new();
        while let Some(file) = waivers.pop() {
            if visited.insert(file.clone()) {
                self.dynamic_waivers(&file)?;
                waivers.extend(callers.get(&file).into_iter().flatten().cloned());
            }
        }
        for m in loaded.iter_mut() {
            m.dynamic_waiver |= visited.contains(&File::new(&m.root, &m.file));
        }
        if pending.is_empty() {
            return Ok(());
        }
        // Resolve precise calls before falling back: a returned parameter may not
        // acquire its actual argument until a later pass over the load graph.
        for fallback in [false, true] {
            while self.bind_callbacks(seen, &mut aliases, fallback)? {}
        }
        let mut flows: BTreeMap<Symbol, Vec<Symbol>> = BTreeMap::new();
        for (name, values) in aliases {
            for value in values {
                flows.entry(value).or_default().push(name.clone());
            }
        }
        let mut dynamic = BTreeSet::new();
        while let Some(value) = pending.pop() {
            dynamic.insert(value.file.clone());
            if let Some(next) = flows.remove(&value) {
                pending.extend(next);
            }
        }
        for item in loaded {
            item.dynamic_gds |= dynamic.contains(&File::new(&item.root, &item.file));
        }
        Ok(())
    }

    fn bind_callbacks(&mut self, seen: &BTreeSet<File>, aliases: &mut Aliases, fallback: bool) -> Result<bool, String> {
        let mut changed = false;
        for file in seen {
            let module = self.module(file)?;
            for call in &module.callbacks.calls {
                let callee = call.callee.as_ref().map(|name| file.symbol(name));
                let mut todo: Vec<_> = callee.iter().cloned().collect();
                let mut checked = BTreeSet::new();
                let mut unresolved = callee.is_none();
                loop {
                    while let Some(target) = todo.pop() {
                        if !checked.insert(target.clone()) {
                            continue;
                        }
                        let dest = self.module(&target.file)?;
                        let Some(params) = dest.callbacks.params.get(&target.name) else {
                            if let Some(next) = aliases.get(&target).filter(|s| !s.is_empty()) {
                                todo.extend(next.iter().cloned());
                            } else if target.name != "gds_file"
                                && (Some(&target) != callee.as_ref()
                                    || target.name.contains(':')
                                    || aliases.contains_key(&target))
                            {
                                unresolved = true;
                            }
                            continue;
                        };
                        if let Some(name) = &call.callee {
                            let result = file.symbol(&format!("{name}()"));
                            let original = target.file.symbol(&format!("{}()", target.name));
                            if result != original {
                                changed |= aliases.entry(result).or_default().insert(original);
                            }
                        }
                        for (i, (key, args)) in call.args.iter().enumerate() {
                            let param = match key {
                                Some(k) => params.iter().find(|p| p.rsplit(':').next() == Some(k)),
                                None => params.get(i),
                            };
                            let selected = param.map_or(params.as_slice(), std::slice::from_ref);
                            for p in selected {
                                let values = aliases.entry(target.file.symbol(p)).or_default();
                                for arg in args {
                                    changed |= values.insert(file.symbol(arg));
                                }
                            }
                        }
                    }
                    if !fallback || !unresolved {
                        break;
                    }
                    // Only imported function definitions have parameters. A technology
                    // class, even in the same root, cannot receive a callback here.
                    todo.extend(
                        module.imports.iter().flatten().map(|i| file.symbol(&i.local)).filter(|s| !checked.contains(s)),
                    );
                    if todo.is_empty() {
                        break;
                    }
                    unresolved = false;
                }
            }
        }
        Ok(changed)
    }

    fn check_private_tech(&mut self, file: &File, import: &source::Import) -> Result<(), String> {
        let Some(path) = paths::request(&import.path, Some(&file.path)) else { return Ok(()) };
        let Some((slot, _)) = path.strip_prefix('@').and_then(|p| p.split_once('/')) else { return Ok(()) };
        if self.rules.lookup(file, &path, &import.symbol).is_some() {
            return Ok(());
        }
        let Some(data) = self.data.get(&file.root) else { return Ok(()) };
        let Some(dep) = data["uses"][slot]["file"].as_str() else { return Ok(()) };
        let Some(actual) = self.import_target(file, import, Phase::Final)? else { return Ok(()) };
        let identity = |graph: &mut Self, s: &Symbol| match graph.value(
            &s.file,
            &Expr::Name(s.name.clone()),
            usize::MAX,
            Phase::Final,
        ) {
            StaticValue::Class(c) => Some(c.symbol),
            _ => None,
        };
        let StaticValue::Class(class) =
            self.value(&actual.file, &Expr::Name(actual.name.clone()), usize::MAX, Phase::Final)
        else {
            return Ok(());
        };
        let found = class.symbol.clone();
        if !self.is_technology(class) {
            return Ok(());
        }
        let mut mismatch = None;
        for (key, node) in super::pairs(&data["techmap"]) {
            let src = &node["source"];
            if src["file"] != dep {
                continue;
            }
            let Source::Defined(expected) = self.tech_source(&file.root, key, Phase::Final)? else {
                return Err("private technology not bound".into());
            };
            let defined = identity(self, &expected);
            // A facade can rename a class. The declaring module and original
            // symbol together distinguish sibling classes with the same name.
            if defined.as_ref() == Some(&found) {
                return Ok(());
            }
            if expected.name == actual.name
                || found.name == expected.name
                || defined.as_ref().is_some_and(|d| d.name == found.name)
            {
                mismatch = Some(key);
            }
        }
        if let Some(key) = mismatch {
            return Err(format!(
                "{}: private technology {key} from {dep} does not match {}",
                file.at(),
                actual.file.at()
            ));
        }
        Ok(())
    }

    fn check_entries(&mut self, seen: &BTreeSet<File>) -> Result<(), String> {
        for file in seen {
            for (name, position, tech, _) in self.module(file)?.entries() {
                let resolved = self.value(file, tech, position, Phase::Final);
                if !self.rules.is_empty()
                    && !matches!(&resolved, StaticValue::Class(c) if self.is_technology(c.clone()))
                {
                    return Err(format!(
                        "E18-11: cannot prove concrete technology for @entry {}:{name} after overrides",
                        file.at()
                    ));
                }
                if matches!(resolved, StaticValue::BaseTech | StaticValue::Class(Class { abstract_: true, .. })) {
                    return Err(format!("E18-11: @entry {}:{name} binds an abstract technology class", file.at()));
                }
            }
        }
        Ok(())
    }

    fn is_technology(&mut self, class: Class) -> bool {
        let mut todo = vec![class];
        let mut seen = BTreeSet::new();
        while let Some(class) = todo.pop() {
            if !seen.insert((class.symbol.clone(), class.position)) {
                continue;
            }
            for base in &class.bases {
                match self.value(&class.symbol.file, base, class.position, Phase::Final) {
                    StaticValue::BaseTech => return true,
                    StaticValue::Class(base) => todo.push(base),
                    _ => (),
                }
            }
        }
        false
    }

    fn check_cell_tech(&mut self, cell: &File, tech: &Symbol) -> Result<(), String> {
        let module = self.module(&tech.file)?;
        let cross_root = tech.file.root != cell.root;
        let direct = module.binding(&tech.name, usize::MAX).is_some_and(|(_, b)| !matches!(b, Binding::Import(_)));
        if !direct || (cross_root && !module.exported(&tech.name)) {
            return Err(format!("E4-2: {} does not define technology class {:?}", tech.file.at(), tech.name));
        }
        let class = match self.value(&tech.file, &Expr::Name(tech.name.clone()), usize::MAX, Phase::Final) {
            StaticValue::Class(class) if self.is_technology(class.clone()) => class,
            StaticValue::BaseTech => return Err("E18-11: single_cell binds abstract BaseTech".into()),
            _ => {
                return Err(format!(
                    "E18-7: {}:{:?} could not be resolved to a BaseTech subclass",
                    tech.file.at(),
                    tech.name
                ))
            }
        };
        if class.abstract_ {
            return Err(format!("E18-11: {}:{:?} is an abstract technology class", tech.file.at(), tech.name));
        }
        Ok(())
    }

    fn check_netlists(&mut self, file: &File, config: &Value) -> Result<(), String> {
        let module = self.module(file)?;
        let selected = config["entry_name"].as_str();
        let mut entries = module.entries().filter(|(name, ..)| selected.is_none_or(|selected| selected == *name));
        let (name, position, _, netlists) = entries
            .next()
            .filter(|_| entries.next().is_none())
            .ok_or_else(|| format!("E5-5: {} must select a directly defined @entry", file.at()))?;
        if let Some(map) = config["netlist_map"].as_object() {
            if let StaticValue::Dict(keys) = self.value(file, netlists, position, Phase::Final) {
                for logical in map.keys() {
                    if !keys.contains(logical) {
                        return Err(format!(
                            "E14-4: netlist {logical:?} is not declared by @entry {}:{name}",
                            file.at()
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn write(mut self, config: &mut Value, loaded: &mut [Loaded], tech: Option<Symbol>) -> Result<(), String> {
        let roots = config["roots"].as_object_mut().expect("checked roots");
        let mut files: Vec<_> = self.new_roots.intersection(&self.used_private).cloned().collect();
        files.sort_by(|a, b| self.roots[a].path.cmp(&self.roots[b].path));
        let ids = (1..).map(|n| format!("file_{n:02}")).filter(|id| !roots.contains_key(id));
        let names: BTreeMap<_, _> = files.into_iter().zip(ids).collect();
        let rename = |id: &str| names.get(id).map_or_else(|| id.to_owned(), Clone::clone);
        for (id, root) in self.roots {
            let id = if self.new_roots.contains(&id) {
                let Some(new_id) = names.get(&id) else { continue };
                roots.insert(new_id.clone(), json!({"path": super::json_path(&root.path)?, "label": new_id}));
                new_id.clone()
            } else {
                id
            };
            if !root.mounts.is_empty() || roots[&id].get("mounts").is_some() {
                roots.get_mut(&id).unwrap()["mounts"] = root
                    .mounts
                    .into_iter()
                    .map(|(slot, target)| (slot, Value::String(rename(&target))))
                    .collect::<serde_json::Map<String, Value>>()
                    .into();
            }
        }
        for file in loaded {
            file.root = rename(&file.root);
        }
        if let Some(tech) = tech {
            config["single_cell"]["tech"] =
                json!({"root": rename(&tech.file.root), "file": tech.file.path, "class": tech.name});
        }
        if self.rules.is_empty() {
            config.as_object_mut().expect("config object").remove("load_overrides");
        } else {
            config["load_overrides"] = self.rules.take_json(rename);
        }
        Ok(())
    }
}

pub(super) fn resolve(
    assembly: Assembly,
    config: &mut Value,
    spec: &Value,
    entry_root: &str,
    data: &BTreeMap<String, Value>,
    private: &mut dyn FnMut(&str, &str) -> Result<PathBuf, String>,
) -> Result<Vec<Loaded>, String> {
    let mut graph = Graph::new(assembly, config, data, private)?;
    graph.root(entry_root)?;
    graph.compile_rules(spec, entry_root)?;
    let mut seen = BTreeSet::new();
    let mut loaded = Vec::new();
    let tech = if let Some(cell) = config.get("single_cell") {
        if ["entry_root", "entry_file", "entry_name"].iter().any(|key| config.get(key).is_some()) {
            return Err("E4-10: single_cell and entry fields are mutually exclusive".into());
        }
        let cell_file = config_file(string(cell, "root")?, string(cell, "file")?)?;
        let name = string(cell, "cell")?;
        let tech = if let Some(key) = cell["tech"].as_str() {
            match graph.tech_source(entry_root, key, Phase::Final)? {
                Source::Defined(tech) => tech,
                Source::Unbound { path, .. } => {
                    return Err(format!("E4-9: single_cell technology {key:?} requires a mount for {path}"))
                }
            }
        } else {
            let tech = &cell["tech"];
            Symbol {
                file: config_file(string(tech, "root")?, string(tech, "file")?)?,
                name: string(tech, "class")?.to_owned(),
            }
        };
        if !paths::identifier(name)
            || !paths::identifier(&tech.name)
            || (tech.file.root != cell_file.root
                && (tech.name.starts_with('_') || paths::private_path(&tech.file.path)))
        {
            return Err("E4-10: invalid single_cell cell or technology locator".into());
        }
        graph.physical(&cell_file, "E4-10")?;
        graph.physical(&tech.file, "E4-10")?;
        graph.visit(&cell_file, &mut seen, &mut loaded)?;
        graph.visit(&tech.file, &mut seen, &mut loaded)?;
        match graph.module(&cell_file)?.binding(name, usize::MAX) {
            Some((_, Binding::Cell)) => (),
            Some(_) => return Err(format!("E5-5: {}:{name} is not a directly defined @cell", cell_file.at())),
            None => return Err(format!("E4-2: {} does not define @cell {name:?}", cell_file.at())),
        }
        graph.check_cell_tech(&cell_file, &tech)?;
        graph.check_entries(&seen)?;
        Some(tech)
    } else {
        let file = config_file(entry_root, string(config, "entry_file")?)?;
        if config.get("entry_name").is_some_and(|v| !v.as_str().is_some_and(paths::identifier)) {
            return Err("E4-10: entry_name must be a Laylark identifier".into());
        }
        graph.physical(&file, "E4-10")?;
        graph.visit(&file, &mut seen, &mut loaded)?;
        graph.check_entries(&seen)?;
        graph.check_netlists(&file, config)?;
        None
    };
    graph.escaped_calls(&seen, &mut loaded)?;
    graph.write(config, &mut loaded, tech)?;
    Ok(loaded)
}

pub(super) fn load_requests(source: &str, file: &str) -> Result<Vec<(String, String)>, String> {
    let file = paths::file(file).ok_or_else(|| format!("E4-10: invalid caller file {file:?}"))?;
    source::scan(source)?
        .imports
        .into_iter()
        .flatten()
        .map(|import| {
            paths::request(&import.path, Some(&file))
                .map(|path| (path, import.symbol))
                .ok_or_else(|| format!("E4-1: {file}: invalid load path {:?}", import.path))
        })
        .collect()
}
