use super::*;

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Key {
    root: String,
    file: Option<String>,
    path: String,
    symbol: String,
}

impl Key {
    fn new(root: &str, file: Option<&str>, path: &str, symbol: &str) -> Self {
        Self { root: root.to_owned(), file: file.map(str::to_owned), path: path.to_owned(), symbol: symbol.to_owned() }
    }

    fn at(&self) -> String {
        format!(
            "{}{}:{}:{}",
            self.root,
            self.file.as_ref().map_or_else(String::new, |f| format!(":{f}")),
            self.path,
            self.symbol
        )
    }
}

pub(super) struct Rules(BTreeMap<Key, Symbol>);

impl Rules {
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn lookup(&self, caller: &File, path: &str, symbol: &str) -> Option<&Symbol> {
        self.0
            .get(&Key::new(&caller.root, Some(&caller.path), path, symbol))
            .or_else(|| self.0.get(&Key::new(&caller.root, None, path, symbol)))
    }

    pub fn take_json(&mut self, rename: impl Fn(&str) -> String) -> Value {
        let mut rules = Vec::new();
        for (key, target) in std::mem::take(&mut self.0) {
            let mut value = json!({
                "caller_root": rename(&key.root), "from_path": key.path, "from_symbol": key.symbol,
                "to_root": rename(&target.file.root), "to_path": target.file.path, "to_symbol": target.name
            });
            if let Some(file) = key.file {
                value["caller_file"] = file.into();
            }
            rules.push(value);
        }
        rules.into()
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Source {
    Defined(Symbol),
    Unbound { owner: String, path: String, symbol: String },
}

impl Graph<'_, '_> {
    pub fn tech_source(&mut self, owner: &str, key: &str, phase: Phase) -> Result<Source, String> {
        let source = self
            .data
            .get(owner)
            .and_then(|v| v["techmap"][key].get("source"))
            .ok_or_else(|| format!("unknown technology key {key:?} in {owner}"))?;
        if source == "anonymous" {
            return Err(format!("{owner}:{key} is anonymous and has no import to redirect or class to locate"));
        }
        let name = source["symbol"].as_str().unwrap_or(key);
        if !paths::identifier(name) {
            return Err(format!("invalid technology symbol {name:?} for {owner}:{key}"));
        }
        let file = if let Some(path) = source["self"].as_str() {
            config_file(owner, path)?
        } else if let Some(root) = source["object"].as_str() {
            config_file(root, string(source, "path")?)?
        } else if let Some(dep) = source["file"].as_str() {
            let representative = self.private_file(owner, dep)?;
            if let Some(path) = source["path"].as_str() {
                config_file(&representative.root, path)?
            } else {
                representative
            }
        } else if let Some(slot) = source["slot"].as_str() {
            let path = string(source, "path")?;
            let logical = paths::request(&format!("@{slot}/{path}"), None)
                .ok_or_else(|| format!("E4-10: invalid technology slot path {slot}/{path}"))?;
            if let Some(root) = self.mount(owner, slot, phase)? {
                config_file(&root, path)?
            } else {
                return Ok(Source::Unbound { owner: owner.to_owned(), path: logical, symbol: name.to_owned() });
            }
        } else {
            return Err(format!("invalid technology source for {owner}:{key}"));
        };
        if source.get("self").is_none() && (paths::private_path(&file.path) || name.starts_with('_')) {
            return Err(format!("E4-10: {owner}:{key} points to a private technology source"));
        }
        self.physical(&file, "E4-10")?;
        Ok(Source::Defined(Symbol { file, name: name.to_owned() }))
    }

    fn override_target(&self, root: &str, path: &str, name: &str) -> Result<Symbol, String> {
        let file = config_file(root, path)?;
        if !paths::identifier(name) || name.starts_with('_') || paths::private_path(&file.path) {
            return Err(format!("E4-10: override target {}:{name} must use a public file and identifier", file.at()));
        }
        self.physical(&file, "E4-10")?;
        Ok(Symbol { file, name: name.to_owned() })
    }

    fn raw_rule(&self, row: &Value) -> Result<(Key, Symbol), String> {
        const FIELDS: [&str; 7] =
            ["caller_root", "caller_file", "from_path", "from_symbol", "to_root", "to_path", "to_symbol"];
        let fields = row.as_object().ok_or("E4-10: raw override must be an object")?;
        if let Some(field) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!("E4-10: unknown raw override field {field:?}"));
        }
        let root = string(row, "caller_root")?;
        self.root(root)?;
        let caller_file = if row.get("caller_file").is_some_and(|v| !v.is_null()) {
            let file = config_file(root, string(row, "caller_file")?)?;
            self.physical(&file, "E4-10")?;
            Some(file.path)
        } else {
            None
        };
        let from_path = string(row, "from_path")?;
        let path = paths::request(from_path, None)
            .ok_or_else(|| format!("E4-10: invalid override source path {from_path:?}"))?;
        let symbol = string(row, "from_symbol")?;
        if !paths::identifier(symbol) || symbol.starts_with('_') {
            return Err(format!("E4-10: invalid override source symbol {symbol:?}"));
        }
        let key = Key::new(root, caller_file.as_deref(), &path, symbol);
        let target =
            self.override_target(string(row, "to_root")?, string(row, "to_path")?, string(row, "to_symbol")?)?;
        Ok((key, target))
    }

    fn original_roots(&self, entry: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![entry.to_owned()];
        while let Some(root) = todo.pop() {
            if seen.insert(root.clone()) {
                todo.extend(self.roots[&root].mounts.values().cloned());
            }
        }
        seen
    }

    fn scan_requests(&mut self, root: &str) -> Result<Vec<(File, String, String)>, String> {
        let root_path = self.root(root)?.path.clone();
        let mut requests = Vec::new();
        for file in source_files(root, &root_path) {
            // Unloaded files with unknown source facts do not make assembly fail. The final
            // graph validates each file actually reached, even if it was also in this scan.
            let Ok(module) = self.module(&file) else { continue };
            requests.extend(module.imports.iter().flatten().filter_map(|import| {
                paths::request(&import.path, Some(&file.path)).map(|path| (file.clone(), path, import.symbol.clone()))
            }));
            requests.extend(module.waivers.iter().map(|w| (file.clone(), w.path.clone(), w.symbol.clone())));
        }
        Ok(requests)
    }

    fn identity(&mut self, symbol: &Symbol) -> Option<Symbol> {
        match self.value(&symbol.file, &Expr::Name(symbol.name.clone()), usize::MAX, Phase::Original) {
            StaticValue::Class(class) => Some(class.symbol),
            _ => None,
        }
    }

    pub fn compile_rules(&mut self, spec: &Value, entry: &str) -> Result<(), String> {
        let mut raw = BTreeMap::new();
        for row in optional_list(spec, "raw_overrides")? {
            let (key, target) = self.raw_rule(row)?;
            insert(&mut raw, key, target)?;
        }
        let mut shorthands = Vec::new();
        for row in optional_list(spec, "overrides")? {
            let caller = row.get("caller_root").map(|_| string(row, "caller_root")).transpose()?;
            let owner = caller.unwrap_or(entry);
            self.root(owner)?;
            let key = string(row, "tech_key")?;
            let source = self.tech_source(owner, key, Phase::Original)?;
            let target = self.override_target(string(row, "target")?, string(row, "file")?, string(row, "class")?)?;
            shorthands.push((caller, key, source, target));
        }
        let original = self.original_roots(entry);
        let mut global_identities = BTreeSet::new();
        let mut global = BTreeMap::new();
        let mut scoped = BTreeMap::new();
        let mut scanned = BTreeMap::new();
        for (caller, tech_key, source, target) in shorthands {
            let identity = match source {
                Source::Defined(ref source) => {
                    if source.file.root != caller.unwrap_or(entry) && !self.module(&source.file)?.exported(&source.name)
                    {
                        return Err(format!("E4-2: {} does not export technology {:?}", source.file.at(), source.name));
                    }
                    Source::Defined(self.identity(source).ok_or_else(|| {
                        format!(
                            "cannot resolve technology {tech_key:?} to a class at {}:{}",
                            source.file.at(),
                            source.name
                        )
                    })?)
                }
                unbound => unbound,
            };
            if caller.is_none() && !global_identities.insert(identity.clone()) {
                return Err(format!("conflicting whole-tree overrides for technology {tech_key:?}"));
            }
            let roots = if let Some(caller) = caller { BTreeSet::from([caller.to_owned()]) } else { original.clone() };
            let mut keys = BTreeSet::new();
            for root in roots {
                if !scanned.contains_key(&root) {
                    scanned.insert(root.clone(), self.scan_requests(&root)?);
                }
                for (file, path, symbol) in &scanned[&root] {
                    if !paths::identifier(symbol) || symbol.starts_with('_') {
                        continue;
                    }
                    let matches = match &identity {
                        Source::Defined(identity) => {
                            self.target(file, path, symbol, Phase::Original)
                                .ok()
                                .flatten()
                                .filter(|target| self.module(&target.file).is_ok_and(|m| m.exported(&target.name)))
                                .and_then(|target| self.identity(&target))
                                .as_ref()
                                == Some(identity)
                        }
                        Source::Unbound { owner, path: request, symbol: name } => {
                            owner == &file.root && request == path && name == symbol
                        }
                    };
                    if matches {
                        keys.insert(Key::new(&file.root, None, path, symbol));
                    }
                }
            }
            let output = if caller.is_some() { &mut scoped } else { &mut global };
            for key in keys {
                insert(output, key, target.clone())?;
            }
        }
        global.extend(scoped);
        for (key, target) in raw {
            insert(&mut global, key, target)?;
        }
        self.rules = Rules(global);
        Ok(())
    }
}

fn insert(map: &mut BTreeMap<Key, Symbol>, key: Key, target: Symbol) -> Result<(), String> {
    match map.entry(key) {
        std::collections::btree_map::Entry::Occupied(entry) => {
            Err(format!("E4-10: conflicting load overrides for {}", entry.key().at()))
        }
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(target);
            Ok(())
        }
    }
}

fn source_files(root: &str, dir: &Path) -> Vec<File> {
    let mut files = Vec::new();
    let mut pending = vec![(String::new(), dir.to_owned(), Vec::new())];
    while let Some((prefix, directory, mut parents)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&directory) else { continue };
        parents.push(directory);
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.eq_ignore_ascii_case(".git") {
                continue;
            }
            let path = if prefix.is_empty() { name.to_owned() } else { format!("{prefix}/{name}") };
            let Ok(physical) = entry.path().canonicalize() else { continue };
            let Ok(relative) = physical.strip_prefix(dir) else { continue };
            if relative.components().any(|part| part.as_os_str().eq_ignore_ascii_case(".git")) {
                continue;
            }
            if physical.is_dir() {
                if !parents.contains(&physical) {
                    pending.push((path, physical, parents.clone()));
                }
            } else if physical.is_file() && paths::file(&path).is_some() {
                files.push(File { root: root.to_owned(), path });
            }
        }
    }
    files.sort();
    files
}
