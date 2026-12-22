//! Portable circuit assembly for the Laylark netlist adapters.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use toa_core::{tree, Problem};
use toa_types::netlist::{self, Lang};
use toa_types::places::{self, Stmt, Word};

use super::names::{objects_of, src_of, Rep};
use super::{apply, circuit_tree, netlist_list, quoted, stop, unsafe_path, Circuit, Found, Objects, UsedFile};

/// The starting dialect of a portable assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelativeFormat {
    Spectre,
    Spice,
    Cdl,
}

impl RelativeFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Spectre => "spectre",
            Self::Spice => "spice",
            Self::Cdl => "cdl",
        }
    }

    fn top(self) -> &'static str {
        match self {
            Self::Spectre => "input.scs",
            Self::Spice => "input.sp",
            Self::Cdl => "input.cdl",
        }
    }

    fn syntax(self) -> Lang {
        match self {
            Self::Spectre => Lang::Spectre,
            Self::Spice | Self::Cdl => Lang::Spice,
        }
    }

    fn include(self) -> &'static str {
        match self {
            Self::Spectre => "include",
            Self::Spice | Self::Cdl => ".include",
        }
    }

    fn key(self, name: &str) -> String {
        if self == Self::Spice {
            name.to_ascii_lowercase()
        } else {
            name.to_owned()
        }
    }

    fn of_root(self, path: &str) -> Self {
        if self == Self::Cdl {
            Self::Cdl
        } else if netlist::lang(path) == Lang::Spectre {
            Self::Spectre
        } else {
            Self::Spice
        }
    }

    fn at(self, stmt: &Stmt) -> Self {
        if self == Self::Cdl {
            Self::Cdl
        } else if stmt.lang == Lang::Spectre {
            Self::Spectre
        } else {
            Self::Spice
        }
    }
}

/// A write plan for a self-contained circuit netlist. All paths in the netlists, and all paths
/// in circuit.written, are POSIX paths relative to the appropriate containing directory.
#[derive(Debug, Clone)]
pub struct RelativeCircuit {
    pub format: RelativeFormat,
    pub circuit: Circuit,
}

type AssemblyResult<T> = Result<T, Vec<Problem>>;

fn issue(code: &'static str, at: impl Into<String>, message: impl Into<String>) -> Vec<Problem> {
    vec![stop(code, at, message)]
}

#[derive(Debug)]
struct Definition {
    format: RelativeFormat,
    name: Word,
    end_name: Option<Word>,
}

#[derive(Debug)]
struct Instance {
    format: RelativeFormat,
    name: String,
    master: Word,
    can_bind_subckt: bool,
    line: usize,
}

type IncludeKey = (String, RelativeFormat);

#[derive(Default)]
struct Parsed {
    definitions: Vec<Definition>,
    instances: Vec<Instance>,
    models: Vec<String>,
    includes: Vec<IncludeKey>,
    include_edits: Vec<Rep>,
}

struct Source {
    object: String,
    path: String,
    initial: RelativeFormat,
    text: Arc<str>,
    parsed: Parsed,
}

fn lookup_name_matches(format: RelativeFormat, a: &str, b: &str) -> bool {
    if format == RelativeFormat::Spice {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn parse(object: &str, path: &str, initial: RelativeFormat, text: &str) -> AssemblyResult<Parsed> {
    let mut parsed = Parsed::default();
    let mut open: Vec<usize> = Vec::new();
    let mut control = false;
    let mut ignored_braces = None;
    for stmt in places::portable_stmts(text, initial.syntax(), initial == RelativeFormat::Cdl) {
        let format = initial.at(&stmt);
        let at = || format!("{object}:{path}:{}", stmt.line);
        if let Some(next) = places::portable_language_switch(&stmt) {
            if initial == RelativeFormat::Cdl && matches!(next, "spice" | "spectre") {
                return Err(issue("E_RUN_LANGUAGE", at(), "CDL assembly does not allow simulator lang switches"));
            }
            continue;
        }
        let spice_keyword;
        let kw = if format == RelativeFormat::Spectre {
            stmt.word(0)
        } else {
            spice_keyword = stmt.word(0).to_ascii_lowercase();
            &spice_keyword
        };
        if let Some(depth) = ignored_braces {
            if stmt.braces_after <= depth {
                ignored_braces = None;
            }
            continue;
        }
        if kw == ".control" && format != RelativeFormat::Spectre {
            control = true;
        }
        if control {
            if kw == ".endc" {
                control = false;
            }
            continue;
        }
        if format == RelativeFormat::Spectre
            && stmt.braces_after > stmt.braces
            && (kw == "statistics" || stmt.words.get(1).is_some_and(|word| word.text == "montecarlo"))
        {
            ignored_braces = Some(stmt.braces);
            continue;
        }
        if let Some(keyword) = places::include_keyword(&stmt) {
            let p = places::include_place(&stmt)
                .ok_or_else(|| issue("E_RUN_READ", at(), "an include must name a file of this object"))?;
            let target = netlist::resolve(path, &p.text)
                .map_err(|why| issue("E_RUN_READ", at(), format!("{keyword} {:?}: {why}", p.text)))?;
            check_language(object, &target, initial)?;
            if matches!(keyword.as_str(), "ahdl_include" | ".hdl") {
                return Err(unsupported_hdl(at()));
            }
            // Process library sections stay outside a TOA circuit (13.4).
            if keyword == ".lib" || stmt.words.len() > 2 {
                return Err(issue("E_RUN_LANGUAGE", at(), "a TOA circuit cannot include a process library section"));
            }
            let file = &target[path.rfind('/').map_or(0, |slash| slash + 1)..];
            let name = quoted(file);
            if text[p.word.0..p.word.1] != name {
                parsed.include_edits.push((p.word.0, p.word.1, name));
            }
            let word = &stmt.words[0];
            if word.text != format.include() {
                parsed.include_edits.push((word.at, word.at + word.text.len(), format.include().into()));
            }
            parsed.includes.push((target, format));
            continue;
        }
        let name_index = match (format, kw) {
            (RelativeFormat::Spectre, "subckt") | (RelativeFormat::Spice | RelativeFormat::Cdl, ".subckt") => Some(1),
            (RelativeFormat::Spectre, "inline") if stmt.word(1) == "subckt" => Some(2),
            _ => None,
        };
        if let Some(index) = name_index {
            let name = stmt.words.get(index).filter(|w| super::safe_netlist_token(&w.text)).ok_or_else(|| {
                issue("E_RUN_SUBCKT", at(), "a subcircuit definition must have a name that can be written")
            })?;
            open.push(parsed.definitions.len());
            parsed.definitions.push(Definition { format, name: name.clone(), end_name: None });
        } else if matches!(
            (format, kw),
            (RelativeFormat::Spectre, "ends") | (RelativeFormat::Spice | RelativeFormat::Cdl, ".ends")
        ) {
            let index = open.pop().ok_or_else(|| issue("E_RUN_SUBCKT", at(), "ends has no open subcircuit"))?;
            let def = &mut parsed.definitions[index];
            if let Some(end) = stmt.words.get(1) {
                if !lookup_name_matches(format, &def.name.text, &end.text) {
                    return Err(issue(
                        "E_RUN_SUBCKT",
                        at(),
                        format!("ends names {}, but subcircuit {} is open", end.text, def.name.text),
                    ));
                }
                def.end_name = Some(end.clone());
            }
        } else if matches!(
            (format, kw),
            (RelativeFormat::Spectre, "model") | (RelativeFormat::Spice | RelativeFormat::Cdl, ".model")
        ) {
            if let Some(model) = stmt.words.get(1) {
                parsed.models.push(format.key(&model.text));
            }
        } else if format == RelativeFormat::Spectre && matches!(kw, "section" | "endsection" | "library" | "endlibrary")
        {
            return Err(issue("E_RUN_LANGUAGE", at(), "a TOA circuit cannot contain a process model library"));
        } else if let Some((master, can_bind_subckt)) = places::portable_master(&stmt) {
            parsed.instances.push(Instance {
                format,
                name: stmt.word(0).to_owned(),
                master: master.clone(),
                can_bind_subckt,
                line: stmt.line,
            });
        }
    }
    if let Some(&index) = open.last() {
        let name = &parsed.definitions[index].name.text;
        return Err(issue("E_RUN_SUBCKT", format!("{object}:{path}"), format!("subcircuit {name} is not closed")));
    }
    Ok(parsed)
}

fn unsupported_hdl(at: String) -> Vec<Problem> {
    issue("E_RUN_LANGUAGE", at, "Laylark 0.2 does not provide Verilog-A or Verilog netlist adapters")
}

fn check_language(object: &str, path: &str, format: RelativeFormat) -> AssemblyResult<()> {
    let at = || format!("{object}:{path}");
    match netlist::lang(path) {
        Lang::Verilog | Lang::VerilogA => Err(unsupported_hdl(at())),
        Lang::Spectre if format == RelativeFormat::Cdl => {
            Err(issue("E_RUN_LANGUAGE", at(), "CDL assembly does not allow Spectre (.scs) files"))
        }
        _ if netlist::is_rnl(path) => Err(issue("E_RUN_LANGUAGE", at(), "an RNL package is not a circuit netlist")),
        _ => Ok(()),
    }
}

enum Visit {
    Enter(IncludeKey),
    Leave(usize),
}

fn read_sources(
    object: &Found,
    roots: &[String],
    start: RelativeFormat,
    sources: &mut Vec<Source>,
) -> AssemblyResult<()> {
    let mut pending: Vec<_> = roots.iter().rev().map(|p| Visit::Enter((p.clone(), start.of_root(p)))).collect();
    let mut active = BTreeSet::new();
    let mut done: BTreeMap<IncludeKey, bool> = BTreeMap::new();
    let mut texts: BTreeMap<String, Arc<str>> = BTreeMap::new();
    while let Some(visit) = pending.pop() {
        let (path, initial) = match visit {
            Visit::Enter(key) => key,
            Visit::Leave(index) => {
                let source = &sources[index];
                let has_definitions =
                    !source.parsed.definitions.is_empty() || source.parsed.includes.iter().any(|key| done[key]);
                done.insert((source.path.clone(), source.initial), has_definitions);
                active.remove(&source.path);
                continue;
            }
        };
        let at = || format!("{}:{path}", object.name);
        if active.contains(&path) {
            return Err(issue("E_RUN_READ", at(), "a circuit netlist includes itself through a cycle"));
        }
        if let Some(has_definitions) = done.get(&(path.clone(), initial)) {
            if *has_definitions {
                return Err(issue(
                    "E_RUN_NAMES",
                    at(),
                    "including this file again would repeat a subcircuit definition",
                ));
            }
            continue;
        }
        check_language(&object.name, &path, start)?;
        let text = match texts.get(&path) {
            Some(text) => Arc::clone(text),
            None => {
                let bytes = crate::fs::read_member(&object.dir, &path, u64::MAX)
                    .map_err(|err| issue("E_RUN_READ", at(), err.to_string()))?
                    .ok_or_else(|| issue("E_RUN_READ", at(), "not a file of the object"))?;
                let text = String::from_utf8(bytes).map_err(|err| issue("E_RUN_READ", at(), err.to_string()))?;
                let text: Arc<str> = text.into();
                texts.insert(path.clone(), Arc::clone(&text));
                text
            }
        };
        let parsed = parse(&object.name, &path, initial, &text)?;
        active.insert(path.clone());
        pending.push(Visit::Leave(sources.len()));
        pending.extend(parsed.includes.iter().rev().cloned().map(Visit::Enter));
        sources.push(Source { object: object.name.clone(), path, initial, text, parsed });
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct DefId(usize, usize);

#[derive(Default)]
struct LocalNames<'a> {
    lookup: BTreeMap<String, DefId>,
    written: BTreeMap<&'a str, Option<DefId>>,
    folded: BTreeMap<String, Option<DefId>>,
}

impl LocalNames<'_> {
    fn resolve(&self, format: RelativeFormat, name: &str) -> Result<Option<DefId>, ()> {
        let key = format.key(name);
        if let Some(&id) = self.lookup.get(&key) {
            return Ok(Some(id));
        }
        // Before flattening, TOA matches a local name as written with the caller's case rules.
        let fallback = match format {
            RelativeFormat::Spice => self.folded.get(&key),
            RelativeFormat::Spectre => self.written.get(name),
            RelativeFormat::Cdl => None,
        };
        fallback.map_or(Ok(None), |id| id.ok_or(()).map(Some))
    }
}

fn local_names(sources: &[Source]) -> AssemblyResult<BTreeMap<&str, LocalNames<'_>>> {
    let mut by_object: BTreeMap<&str, LocalNames<'_>> = BTreeMap::new();
    for (file, source) in sources.iter().enumerate() {
        let names = by_object.entry(&source.object).or_default();
        for (index, def) in source.parsed.definitions.iter().enumerate() {
            let id = DefId(file, index);
            let written = def.name.text.as_str();
            let key = def.format.key(written);
            if names.lookup.insert(key.clone(), id).is_some() {
                return Err(issue(
                    "E_RUN_NAMES",
                    &source.object,
                    format!("subcircuit {key} is defined twice in this object"),
                ));
            }
            names.written.entry(written).and_modify(|prev| *prev = None).or_insert(Some(id));
            names.folded.entry(written.to_ascii_lowercase()).and_modify(|prev| *prev = None).or_insert(Some(id));
        }
    }
    Ok(by_object)
}

fn designated(object: &Found, names: &LocalNames<'_>, sources: &[Source], protected: bool) -> AssemblyResult<DefId> {
    let name = object.tf_str("subckt").unwrap_or("");
    let lower = name.to_ascii_lowercase();
    let id = names.lookup.get(name).copied().or_else(|| {
        names.lookup.get(&lower).copied().filter(|&id| definition(sources, id).format == RelativeFormat::Spice)
    });
    let id = if protected {
        id
    } else {
        // Dependency metadata is used to find the TOA target. Its final spelling is written
        // at the caller, so only the exposed top name requires exact case in the metadata.
        id.or_else(|| names.folded.get(&lower).copied().flatten())
    };
    id.ok_or_else(|| {
        let expected = if protected { " (Spectre and CDL require exact case)" } else { "" };
        issue(
            "E_RUN_SUBCKT",
            &object.name,
            format!("its ckt.subckt {name:?} does not match a unique definition in files.netlist{expected}"),
        )
    })
}

fn definition(sources: &[Source], id: DefId) -> &Definition {
    &sources[id.0].parsed.definitions[id.1]
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Binding {
    Local(DefId),
    Used(DefId),
    Model,
    External,
}

impl Binding {
    fn definition(&self) -> Option<DefId> {
        match *self {
            Self::Local(id) | Self::Used(id) => Some(id),
            Self::Model | Self::External => None,
        }
    }
}

type Uses<'a> = BTreeMap<String, (&'a str, DefId)>;

fn instance_error(source: &Source, inst: &Instance, why: &str) -> Vec<Problem> {
    issue(
        "E_RUN_SUBCKT",
        format!("{}:{}:{}", source.object, source.path, inst.line),
        format!("instance {} (master {:?}): {why}", inst.name, inst.master.text),
    )
}

fn original_binding(
    source: &Source,
    inst: &Instance,
    local: &LocalNames<'_>,
    uses: &Uses<'_>,
    models: &BTreeSet<String>,
) -> AssemblyResult<Binding> {
    let master = inst.master.text.as_str();
    if inst.can_bind_subckt {
        let local_id = local
            .resolve(inst.format, master)
            .map_err(|()| instance_error(source, inst, "the original local binding is ambiguous"))?;
        let used =
            uses.get(&master.to_ascii_lowercase()).filter(|(key, _)| lookup_name_matches(inst.format, key, master));
        match (local_id, used) {
            (Some(_), Some(_)) => {
                return Err(instance_error(source, inst, "a local subcircuit and a uses key both bind it"))
            }
            (Some(id), None) => return Ok(Binding::Local(id)),
            (None, Some((_, id))) => return Ok(Binding::Used(*id)),
            _ => {}
        }
    }
    Ok(if models.contains(&inst.format.key(master)) { Binding::Model } else { Binding::External })
}

#[derive(Default)]
struct Reserved {
    exact: BTreeSet<String>,
    cdl_folded: BTreeSet<String>,
}

impl Reserved {
    fn conflicts(&self, key: &str) -> bool {
        self.exact.contains(key) || self.cdl_folded.contains(&key.to_ascii_lowercase())
    }
}

fn final_names(
    sources: &[Source],
    objects: &BTreeMap<String, Found>,
    protected: DefId,
    called_from_spice: &BTreeSet<DefId>,
    reserved: &Reserved,
) -> AssemblyResult<Vec<Vec<String>>> {
    let mut counts = BTreeMap::new();
    for def in sources.iter().flat_map(|s| &s.parsed.definitions) {
        *counts.entry(def.name.text.to_ascii_lowercase()).or_insert(0usize) += 1;
    }
    let mut taken: BTreeSet<String> = counts.keys().cloned().collect();
    let mut result = Vec::with_capacity(sources.len());
    for (file, source) in sources.iter().enumerate() {
        let mut names = Vec::new();
        for (index, def) in source.parsed.definitions.iter().enumerate() {
            let id = DefId(file, index);
            let written = &def.name.text;
            let low = written.to_ascii_lowercase();
            let key = def.format.key(written);
            let final_name = if id == protected
                || (counts[&low] == 1 && !reserved.conflicts(&key) && (!called_from_spice.contains(&id) || key == low))
            {
                written.clone()
            } else {
                let hash = objects[&source.object].hash();
                let short = format!("{low}__{}", &hash[..8]);
                let long = format!("{low}__{hash}");
                [short, long]
                    .into_iter()
                    .find(|candidate| !reserved.conflicts(candidate) && taken.insert(candidate.clone()))
                    .ok_or_else(|| {
                        issue(
                            "E_RUN_NAMES",
                            format!("{}:{}", source.object, source.path),
                            format!("cannot give subcircuit {written} a unique name even with its full object hash"),
                        )
                    })?
            };
            names.push(final_name);
        }
        result.push(names);
    }
    Ok(result)
}

fn replace(word: &Word, replacement: &str, edits: &mut Vec<Rep>) {
    if word.text != replacement {
        edits.push((word.at, word.at + word.text.len(), replacement.to_owned()));
    }
}

fn rewrite(
    source: &Source,
    definitions: &[String],
    binding: &[Binding],
    sources: &[Source],
    names: &[Vec<String>],
) -> String {
    let mut edits = source.parsed.include_edits.clone();
    for (def, final_name) in source.parsed.definitions.iter().zip(definitions) {
        if def.name.text != *final_name {
            replace(&def.name, final_name, &mut edits);
            if let Some(end) = &def.end_name {
                replace(end, final_name, &mut edits);
            }
        }
    }
    for (inst, binding) in source.parsed.instances.iter().zip(binding) {
        if let Some(id) = binding.definition() {
            let canonical = definition(sources, id).format.key(&names[id.0][id.1]);
            replace(&inst.master, &canonical, &mut edits);
        }
    }
    apply(&source.text, edits)
}

fn verify_bindings(
    source: &Source,
    written: &Parsed,
    original: &[Binding],
    definitions: &BTreeMap<String, DefId>,
    folded: &BTreeSet<String>,
    models: &BTreeSet<String>,
) -> AssemblyResult<()> {
    if written.instances.len() != original.len() {
        return Err(issue(
            "E_RUN_SUBCKT",
            &source.object,
            format!("{}: rewriting changed the instance list", source.path),
        ));
    }
    for ((before, after), binding) in source.parsed.instances.iter().zip(&written.instances).zip(original) {
        let key = after.format.key(&after.master.text);
        let target = after.can_bind_subckt.then(|| definitions.get(&key).copied()).flatten();
        let model = models.contains(&key);
        let valid = before.name == after.name
            && before.format == after.format
            && before.can_bind_subckt == after.can_bind_subckt
            && match binding {
                Binding::Local(id) | Binding::Used(id) => target == Some(*id),
                Binding::Model => before.master.text == after.master.text && target.is_none() && model,
                Binding::External => {
                    before.master.text == after.master.text
                        && target.is_none()
                        && !model
                        && (after.format != RelativeFormat::Cdl
                            || !after.can_bind_subckt
                            || !folded.contains(&key.to_ascii_lowercase()))
                }
            };
        if !valid {
            return Err(instance_error(
                source,
                before,
                "portable assembly cannot preserve its original binding with the final subcircuit names",
            ));
        }
    }
    Ok(())
}

/// Plan a portable assembly of one circuit closure, with explicit or automatically chosen
/// starting dialect. The caller writes the plan when its entire output is ready.
pub fn assemble_circuit_relative(
    ckt: &str,
    objects: &mut dyn Objects,
    format: Option<RelativeFormat>,
) -> Result<RelativeCircuit, Vec<Problem>> {
    let (top_ckt, tree, circuits) = circuit_tree(ckt, objects)?;
    let mut sources = Vec::new();
    let mut roots = Vec::new();
    let traversal = format.unwrap_or(RelativeFormat::Spice);
    for name in &circuits {
        let object = &tree[name];
        if object.hash().len() != 40 {
            return Err(issue("E_RUN_NAMES", name, "a portable circuit needs a full object hash"));
        }
        let files = netlist_list(object);
        for p in &files {
            if let Some(why) = tree::rel_path_problem(p) {
                return Err(issue("E_RUN_READ", name, format!("files.netlist: {why}")));
            }
        }
        read_sources(object, &files, traversal, &mut sources)?;
        roots.extend(files.into_iter().map(|path| (name.as_str(), path)));
    }
    let format = format.unwrap_or_else(|| {
        if sources.iter().any(|s| netlist::lang(&s.path) == Lang::Spectre) {
            RelativeFormat::Spectre
        } else {
            RelativeFormat::Spice
        }
    });

    let local = local_names(&sources)?;
    let mut designations = BTreeMap::new();
    let empty_local = LocalNames::default();
    for name in &circuits {
        let id =
            designated(&tree[name], local.get(name.as_str()).unwrap_or(&empty_local), &sources, name == &top_ckt.name)?;
        designations.insert(name.as_str(), id);
    }
    let protected = designations[top_ckt.name.as_str()];

    let mut uses: BTreeMap<&str, Uses<'_>> = BTreeMap::new();
    for name in &circuits {
        let mut keys = BTreeMap::new();
        for (key, value) in tree[name].tf("uses").and_then(|node| node.as_map()).unwrap_or_default() {
            let target = value.as_str().and_then(|value| designations.get(value)).ok_or_else(|| {
                issue("E_RUN_SUBCKT", name, format!("uses.{} must name a circuit of the dependency tree", key.text))
            })?;
            if keys.insert(key.text.to_ascii_lowercase(), (key.text.as_str(), *target)).is_some() {
                return Err(issue(
                    "E_RUN_SUBCKT",
                    name,
                    format!("uses.{} differs from another key only in case", key.text),
                ));
            }
        }
        uses.insert(name, keys);
    }

    let models: BTreeSet<String> = sources.iter().flat_map(|s| s.parsed.models.iter().cloned()).collect();
    let mut reserved = Reserved { exact: models.clone(), cdl_folded: BTreeSet::new() };
    let mut called_from_spice = BTreeSet::new();
    let mut originals = Vec::with_capacity(sources.len());
    for source in &sources {
        let mut bindings = Vec::new();
        for inst in &source.parsed.instances {
            let binding =
                original_binding(source, inst, &local[source.object.as_str()], &uses[source.object.as_str()], &models)?;
            if let Some(id) = binding.definition() {
                if inst.format == RelativeFormat::Spice {
                    called_from_spice.insert(id);
                }
            } else {
                reserved.exact.insert(inst.format.key(&inst.master.text));
                if binding == Binding::External && inst.format == RelativeFormat::Cdl && inst.can_bind_subckt {
                    reserved.cdl_folded.insert(inst.master.text.to_ascii_lowercase());
                }
            }
            bindings.push(binding);
        }
        originals.push(bindings);
    }
    let names = final_names(&sources, &tree, protected, &called_from_spice, &reserved)?;

    let mut definitions = BTreeMap::new();
    let mut folded: BTreeSet<_> = models.iter().map(|name| name.to_ascii_lowercase()).collect();
    let mut renamed = Vec::new();
    let mut parsed = Vec::new();
    let mut copies = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for (file, source) in sources.iter().enumerate() {
        let text = rewrite(source, &names[file], &originals[file], &sources, &names);
        let final_file = parse(&source.object, &source.path, source.initial, &text)?;
        if final_file.definitions.len() != names[file].len()
            || final_file.models != source.parsed.models
            || final_file.includes != source.parsed.includes
        {
            return Err(issue(
                "E_RUN_NAMES",
                &source.object,
                format!("{}: rewriting changed the netlist structure", source.path),
            ));
        }
        for (index, def) in final_file.definitions.iter().enumerate() {
            let old = &source.parsed.definitions[index];
            if def.name.text != names[file][index] || def.format != old.format {
                return Err(issue(
                    "E_RUN_SUBCKT",
                    &source.object,
                    format!("{}: rewriting changed a subcircuit header", source.path),
                ));
            }
            let key = def.format.key(&def.name.text);
            if definitions.insert(key.clone(), DefId(file, index)).is_some() {
                return Err(issue(
                    "E_RUN_NAMES",
                    &source.object,
                    format!("the final subcircuit name {key} is ambiguous"),
                ));
            }
            folded.insert(key.to_ascii_lowercase());
            if def.name.text != old.name.text {
                renamed.push((source.object.clone(), old.name.text.clone(), def.name.text.clone()));
            }
        }
        parsed.push(final_file);
        let object = &tree[&source.object];
        let path = format!("{}/{}", src_of(object), source.path);
        let low = path.to_ascii_lowercase();
        match paths.entry(low) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((source.object.as_str(), path.clone()));
            }
            std::collections::btree_map::Entry::Occupied(entry)
                if *entry.get() != (source.object.as_str(), path.clone()) =>
            {
                return Err(issue("E_RUN_NAMES", &source.object, format!("two portable files collide at {path}")));
            }
            _ => {}
        }
        match copies.entry(path.clone()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                let file = UsedFile {
                    object: object.hashed.clone(),
                    file: source.path.clone(),
                    path,
                    rewritten: text != *source.text,
                };
                entry.insert((file, text));
            }
            std::collections::btree_map::Entry::Occupied(entry) if entry.get().1 != text => {
                return Err(issue(
                    "E_RUN_LANGUAGE",
                    &source.object,
                    format!("{} needs different rewrites in different including dialects", source.path),
                ));
            }
            _ => {}
        }
    }
    for ((source, parsed), original) in sources.iter().zip(&parsed).zip(&originals) {
        verify_bindings(source, parsed, original, &definitions, &folded, &models)?;
    }

    let comment = if format == RelativeFormat::Spectre { "//" } else { "*" };
    let mut top = format!("{comment} toa: the tree of {}\n", top_ckt.hashed);
    let mut current = format;
    for (name, path) in roots {
        let next = format.of_root(&path);
        if next != current {
            let _ = writeln!(top, "simulator lang={}", next.as_str());
            current = next;
        }
        let path = format!("{}/{}", src_of(&tree[name]), path);
        if unsafe_path(&path) {
            return Err(super::unsafe_paths(&[path]));
        }
        let _ = writeln!(top, "{} {}", current.include(), quoted(&path));
    }
    let mut written = vec![(format.top().to_owned(), top)];
    let mut files = Vec::with_capacity(copies.len());
    for (path, (file, text)) in copies {
        files.push(file);
        written.push((path, text));
    }
    let subckt = definition(&sources, protected).format.key(&names[protected.0][protected.1]);
    Ok(RelativeCircuit {
        format,
        circuit: Circuit {
            name: top_ckt.name,
            hashed: top_ckt.hashed,
            top: format.top().to_owned(),
            lang: format.syntax(),
            subckt,
            circuits: circuits.into_iter().map(|name| (tree[&name].name.clone(), tree[&name].hashed.clone())).collect(),
            renamed,
            files,
            check_only: Vec::new(),
            notices: Vec::new(),
            objects: objects_of(&tree),
            written,
        },
    })
}
