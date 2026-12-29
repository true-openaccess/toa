//! Resolve source definitions first, then check their projection and the separate full C3 graph.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use toa_core::manifest::Node;
use toa_core::name;

use super::source::{self, Expr, FunctionKind, Module, PathUse};
use super::{at, bool_at, entries, names, path_problem, str_at, Lookup, Object, Report, BASE, LAY};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Root {
    Local,
    Object(String),
    Mounted(String),
    External { owner: Option<String>, file: String },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Location {
    root: Root,
    path: String,
}

impl Location {
    fn shown(&self) -> String {
        match &self.root {
            Root::Local => format!("src/{}", self.path),
            Root::Mounted(slot) => format!("@{slot}/{}", self.path),
            Root::Object(name) => format!("{name}/src/{}", self.path),
            Root::External { file, .. } => format!("{file} root/{}", self.path),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Identity {
    Base,
    Class(Location, String),
}

#[derive(Clone, Debug)]
enum Resolution {
    Known(Identity),
    Other,
    Invalid(String),
    Unchecked(String),
    Projected { tech: bool, reason: String },
}

impl Resolution {
    fn identity(&self) -> Option<&Identity> {
        match self {
            Self::Known(id) => Some(id),
            _ => None,
        }
    }

    fn report(&self, at: &str, report: &mut Report) {
        match self {
            Self::Invalid(why) => report.content(at, why),
            Self::Unchecked(why) | Self::Projected { reason: why, .. } => report.unchecked(at, why),
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tech,
    Ordinary,
    Unchecked,
}

#[derive(Clone, Debug)]
enum C3 {
    Order(Vec<Identity>),
    Invalid,
    Unchecked,
}

struct Graph<'a> {
    lookup: &'a dyn Lookup,
    local: &'a Node,
    local_files: BTreeSet<String>,
    physical: BTreeMap<String, Root>,
    modules: BTreeMap<Location, Result<Module, Resolution>>,
    metadata: BTreeMap<String, Option<Node>>,
    direct: BTreeMap<Identity, Vec<Resolution>>,
    kinds: BTreeMap<Identity, Kind>,
    linear: BTreeMap<Identity, C3>,
}

pub(super) fn check(o: &Object, t: &Node, lookup: &dyn Lookup, report: &mut Report) {
    let mut graph = Graph {
        lookup,
        local: t,
        physical: BTreeMap::new(),
        local_files: o.dependencies().file.into_iter().map(|dep| dep.file).collect(),
        modules: BTreeMap::new(),
        metadata: BTreeMap::new(),
        direct: BTreeMap::new(),
        kinds: BTreeMap::new(),
        linear: BTreeMap::new(),
    };
    let mut classes_to_check = BTreeSet::new();
    let mut paths = Vec::new();
    if let Some(root) = lookup.lay_source_root(None) {
        graph.physical.insert(root, Root::Local);
    }
    let mut pending = o.dependencies().objects();
    let mut registered = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if !registered.insert(name.clone()) {
            continue;
        }
        if let Some(manifest) = lookup.manifest(&name) {
            pending.extend(toa_core::object::dependencies(&manifest).objects());
        }
        if name::prefix_of(&name) == Some(LAY) {
            if let Some(root) = lookup.lay_source_root(Some(&name)) {
                graph.physical.entry(root).or_insert(Root::Object(name));
            }
        }
    }
    for (file, bytes) in o.files {
        let Some(path) = file.strip_prefix("src/").filter(|p| p.ends_with(".lyk")) else { continue };
        let parsed = match source::parse(bytes) {
            Ok(mut module) => {
                paths.push((path, std::mem::take(&mut module.paths)));
                Ok(module)
            }
            Err((line, why)) => {
                report.content(&format!("{file}:{line}"), &why);
                Err(Resolution::Unchecked(format!("could not parse {file}: {why}")))
            }
        };
        let loc = Location { root: Root::Local, path: path.into() };
        if let Ok(m) = &parsed {
            classes_to_check.extend(m.classes.keys().map(|n| Identity::Class(loc.clone(), n.to_owned())));
        }
        graph.modules.insert(loc, parsed);
    }

    for (file, calls) in paths {
        check_paths(o, t, file, &calls, &mut graph, report);
    }
    let mut techs = BTreeMap::new();
    for (key, value) in entries(t, "techmap") {
        let where_ = at("techmap", key);
        let Some(source) = value.get("source") else { continue };
        let resolved = graph.source(&Root::Local, key, source);
        resolved.report(&where_, report);
        match &resolved {
            Resolution::Known(id @ Identity::Class(..)) => {
                classes_to_check.insert(id.clone());
            }
            Resolution::Known(Identity::Base) => {
                report.content(&where_, "the built-in BaseTech cannot be declared as a techmap source");
            }
            Resolution::Other => report.content(&where_, "techmap source does not define a class"),
            _ => {}
        }
        techs.insert(key, resolved);
    }
    for (key, value) in entries(t, "techmap") {
        check_tech(key, value, &techs, &mut graph, report);
    }
    check_resources(t, &techs, &mut graph, &mut classes_to_check, report);

    for id in classes_to_check {
        let Identity::Class(loc, name) = &id else { continue };
        let Some(Ok(module)) = graph.modules.get(loc) else { continue };
        let Some(class) = module.classes.get(name) else { continue };
        let where_ = format!("{}:{}", loc.shown(), class.line);
        if loc.root == Root::Local && !module.functions.is_empty() {
            match graph.kind(&id) {
                Kind::Tech => report.content(&where_, format!(
                    "technology class '{name}' must be in a different file from module-level @cell and @entry definitions",
                )),
                Kind::Ordinary => report.warning(&where_, format!(
                    "ordinary class '{name}' shares a file with module-level @cell or @entry definitions",
                )),
                Kind::Unchecked => report.unchecked(&where_, format!(
                    "cannot classify '{name}' for the class placement rule because a base class could not be resolved",
                )),
            }
        }
        for base in graph.bases(&id) {
            if matches!(base, Resolution::Other) {
                report.content(&where_, format!("class '{name}' has a base expression that is not a class"));
            }
            base.report(&where_, report);
        }
        match graph.linearize(&id) {
            C3::Invalid => {
                report.content(&where_, format!("class '{name}' has no consistent full C3 order (Laylark E3-9)"))
            }
            C3::Unchecked => report.unchecked(
                &where_,
                format!("C3 for '{name}' requires a complete source class graph, including ordinary mixins",),
            ),
            C3::Order(_) => {}
        }
    }
}

fn check_paths(o: &Object, t: &Node, file: &str, calls: &[(usize, PathUse)], graph: &mut Graph, report: &mut Report) {
    for (line, path_use) in calls {
        let resolved;
        let path_use = if let PathUse::ImportedCall(expr, target) = path_use {
            let loc = Location { root: Root::Local, path: file.into() };
            if !matches!(graph.follow_imports(loc, expr.clone()), Ok((_, Expr::Waiver))) {
                continue;
            }
            resolved = PathUse::Waiver(target.clone());
            &resolved
        } else {
            path_use
        };
        let where_ = format!("src/{file}:{line}");
        let cross = match path_use {
            PathUse::Load(p) if p.starts_with('@') => Some(p.as_str()),
            PathUse::Waiver(Some(p)) if p.starts_with('@') => p.split(':').next(),
            PathUse::Waiver(None) => {
                report.unchecked(&where_, "waiver target is not a static string");
                None
            }
            PathUse::Gds(Some(p)) => {
                let local =
                    source::normalize_relative(p, file, false).is_some_and(|path| o.has(&format!("src/{path}")));
                let mapped = source::normalize_relative(p, "", false)
                    .is_some_and(|path| t.get("gds").and_then(|g| g.get(&path)).is_some());
                if !local && !mapped {
                    report.warning(
                        &where_,
                        format!("gds_file path '{p}' is absent next to its module and from lay.yaml:gds"),
                    );
                }
                None
            }
            PathUse::Gds(None) => {
                report.unchecked(&where_, "gds_file path is not a static string");
                None
            }
            _ => None,
        };
        if let Some(cross) = cross {
            match mount_path(cross) {
                Ok((slot, _)) => {
                    if t.get("uses").and_then(|uses| uses.get(slot)).is_none() {
                        report.content(&where_, format!("cross-root slot '{slot}' must be declared in uses"));
                    }
                }
                Err(why) => report.content(&where_, why),
            }
        }
    }
}

fn mount_path(path: &str) -> Result<(&str, String), String> {
    let bad = || format!("'{path}' is not a valid public cross-root .lyk path");
    let (slot, rel) = path.strip_prefix('@').and_then(|path| path.split_once('/')).ok_or_else(bad)?;
    if !slot.as_bytes().first().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        || !slot.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return Err(bad());
    }
    let rel = source::normalize(rel, "", true).ok_or_else(bad)?;
    if rel.split('/').any(|p| p.starts_with('_')) {
        return Err(format!("cross-root path '{path}' exposes a private '_' component"));
    }
    Ok((slot, rel))
}

fn tech_ref(techs: &BTreeMap<&str, Resolution>, key: &str) -> Resolution {
    if key == BASE {
        return Resolution::Known(Identity::Base);
    }
    techs.get(key).cloned().unwrap_or_else(|| Resolution::Unchecked(format!("techmap has no usable node for '{key}'")))
}

fn check_tech(key: &str, value: &Node, techs: &BTreeMap<&str, Resolution>, graph: &mut Graph, report: &mut Report) {
    let where_ = at("techmap", key);
    let listed: Vec<_> = value.get("bases").into_iter().flat_map(names).map(|base| tech_ref(techs, base)).collect();
    let mut seen = BTreeSet::new();
    for base in &listed {
        if let Some(id) = base.identity() {
            if !seen.insert(id) {
                report.hard(&where_, "bases resolve to the same class definition more than once");
            }
        }
    }
    if listed.iter().any(|ref_| ref_.identity().is_none()) {
        report.unchecked(&where_, "could not verify all base identities in this techmap node");
    }

    let Some(source) = value.get("source") else { return };
    check_upstream_metadata(source, key, value, &listed, graph, &where_, report);
    let Some(id @ Identity::Class(loc, name)) = techs.get(key).and_then(Resolution::identity) else { return };
    if let Some(abstract_) = graph.abstract_(loc, name) {
        if bool_at(value, "abstract").is_some_and(|a| a != abstract_) {
            report.content(&where_, "techmap abstract disagrees with the source @abstract declaration");
        }
    }

    match graph.kind(id) {
        Kind::Ordinary => {
            report.content(&where_, "techmap source is an ordinary class that does not inherit BaseTech");
            return;
        }
        Kind::Unchecked => {
            report.unchecked(&where_, "could not verify that techmap source inherits BaseTech");
            return;
        }
        Kind::Tech => {}
    }

    let mut actual = Vec::new();
    for base in graph.bases(id) {
        match graph.resolved_kind(&base) {
            Kind::Tech => actual.push(base),
            Kind::Ordinary => {}
            Kind::Unchecked => {
                report
                    .unchecked(&where_, "cannot verify projected bases because a source base could not be classified");
                return;
            }
        }
    }
    compare_bases(&listed, &actual, &where_, "source", report);
}

fn compare_bases(listed: &[Resolution], actual: &[Resolution], at: &str, source: &str, report: &mut Report) {
    let different = listed.len() != actual.len()
        || listed.iter().zip(actual).any(|(a, b)| matches!((a.identity(), b.identity()), (Some(a), Some(b)) if a != b));
    if different {
        report.content(at, format!("techmap bases disagree with the ordered {source} technology projection"));
    } else if listed.iter().chain(actual).any(|r| r.identity().is_none()) {
        report.unchecked(at, format!("could not compare every base identity in the {source} projection"));
    }
}

fn check_upstream_metadata(
    source: &Node,
    key: &str,
    value: &Node,
    listed: &[Resolution],
    graph: &mut Graph,
    where_: &str,
    report: &mut Report,
) {
    let (Some(object), Some(path)) = (str_at(source, "object"), str_at(source, "path")) else { return };
    let symbol = str_at(source, "symbol").unwrap_or(key);
    let root = Root::Object(object.into());
    let Some(metadata) = graph.metadata(&root) else { return };
    let export = format!("{path}:{symbol}");
    let Some(class) = metadata.get("classes").and_then(|c| c.get(&export)) else { return };
    let Some(upstream_key) = str_at(class, "tech") else {
        report.content(where_, format!("'{export}' is declared an ordinary class by {object}"));
        return;
    };
    let Some(upstream) = metadata.get("techmap").and_then(|m| m.get(upstream_key)) else {
        report.content(where_, format!("{object} has no techmap definition for '{upstream_key}'"));
        return;
    };
    if let (Some(a), Some(b)) = (bool_at(value, "abstract"), bool_at(upstream, "abstract")) {
        if a != b {
            report.content(where_, format!("techmap abstract disagrees with {object}"));
        }
    }
    let bases: Vec<_> = upstream
        .get("bases")
        .into_iter()
        .flat_map(names)
        .map(|base| {
            if base == BASE {
                Resolution::Known(Identity::Base)
            } else if let Some(source) = metadata.get("techmap").and_then(|m| m.get(base)).and_then(|b| b.get("source"))
            {
                graph.source(&root, base, source)
            } else {
                Resolution::Unchecked(format!("missing base '{base}' in {object}"))
            }
        })
        .collect();
    compare_bases(listed, &bases, where_, "upstream", report);
}

fn check_resources(
    t: &Node,
    techs: &BTreeMap<&str, Resolution>,
    graph: &mut Graph,
    classes_to_check: &mut BTreeSet<Identity>,
    report: &mut Report,
) {
    for field in ["classes", "cells", "entries"] {
        for (resource, node) in entries(t, field) {
            let Some((file, symbol)) = resource.split_once(':') else { continue };
            let loc = Location { root: Root::Local, path: file.into() };
            let where_ = at(field, resource);
            let Some(Ok(m)) = graph.modules.get(&loc) else { continue };
            if field == "classes" {
                let result = graph.export(loc.clone(), symbol);
                result.report(&where_, report);
                match graph.resolved_kind(&result) {
                    Kind::Ordinary => {
                        if !matches!(result, Resolution::Known(_) | Resolution::Projected { .. }) {
                            report.content(&where_, format!("'{symbol}' is not an exported class"));
                        } else if node.get("tech").is_some() {
                            report.content(&where_, "an ordinary exported class cannot declare tech");
                        }
                    }
                    Kind::Tech => {
                        if let Some(id) = result.identity() {
                            classes_to_check.insert(id.clone());
                        }
                        let Some(tech) = str_at(node, "tech") else {
                            report.content(&where_, "an exported technology class must declare tech");
                            continue;
                        };
                        if matches!(result.identity(), Some(Identity::Class(def_loc, def_name)) if *def_loc == loc && def_name == symbol)
                        {
                            let same_source = t
                                .get("techmap")
                                .and_then(|map| map.get(tech))
                                .and_then(|v| v.get("source"))
                                .is_some_and(|s| {
                                    str_at(s, "self") == Some(file) && str_at(s, "symbol").unwrap_or(tech) == symbol
                                });
                            if !same_source {
                                report.content(
                                    &where_,
                                    "a class defined here must name its own file and symbol in techmap source.self",
                                );
                            }
                        }
                        compare_class(&tech_ref(techs, tech), &result, &where_, report);
                    }
                    Kind::Unchecked => report.unchecked(&where_, "could not verify the exported class type"),
                }
                continue;
            }
            let (expected_kind, decorator) =
                if field == "cells" { (FunctionKind::Cell, "@cell") } else { (FunctionKind::Entry, "@entry") };
            let Some(function) = m.functions.get(symbol).filter(|f| f.kind == expected_kind) else {
                report.content(&where_, format!("'{symbol}' must be defined directly at module level as {decorator}"));
                continue;
            };
            if field == "entries" {
                for (logical, _) in entries(node, "netlists") {
                    match &function.netlists {
                        Some(keys) if !keys.iter().any(|k| k == logical) => {
                            report.content(&where_, format!("'{logical}' is not declared in @entry netlists"));
                        }
                        None => report.unchecked(&where_, "could not determine the @entry netlist keys statically"),
                        _ => {}
                    }
                }
            }
            let Some(metadata) = node.get("tech") else { continue };
            let Some(expr) = function.tech.clone() else {
                report.content(&where_, format!("{decorator} does not bind tech"));
                continue;
            };
            let (loc, expr) = match graph.follow_imports(loc, expr) {
                Ok((_, Expr::Unknown)) => {
                    report.unchecked(&where_, "source tech binding requires expression evaluation");
                    continue;
                }
                Ok(found) => found,
                Err(why) => {
                    why.report(&where_, report);
                    continue;
                }
            };
            let listed: Vec<_> = names(metadata).map(|name| tech_ref(techs, name)).collect();
            let (tuple, exprs) = match &expr {
                Expr::Tuple(exprs) => (true, exprs.as_ref()),
                _ => (false, std::slice::from_ref(&expr)),
            };
            if tuple != metadata.as_seq().is_some() || listed.len() != exprs.len() {
                report.content(&where_, format!("{decorator} tech binding has a different shape from lay.yaml"));
                continue;
            }
            let actual: Vec<_> = exprs.iter().map(|expr| graph.resolve(loc.clone(), expr.clone())).collect();
            for r in &actual {
                r.report(&where_, report);
            }
            compare_binding(&listed, &actual, &where_, report);
        }
    }
}

fn compare_class(expected: &Resolution, actual: &Resolution, at: &str, report: &mut Report) {
    match (expected.identity(), actual.identity()) {
        (Some(a), Some(b)) if a != b => report.content(at, "exported class does not match the techmap class identity"),
        (Some(_), Some(_)) => {}
        _ => report.unchecked(at, "could not compare the exported class and techmap class identities"),
    }
}

fn compare_binding(expected: &[Resolution], actual: &[Resolution], at: &str, report: &mut Report) {
    let identities =
        |rs: &[Resolution]| -> Option<BTreeSet<Identity>> { rs.iter().map(|r| r.identity().cloned()).collect() };
    if actual.iter().any(|r| matches!(r, Resolution::Other)) {
        report.content(at, "source tech binding contains a value that is not a class");
    } else if let (Some(a), Some(b)) = (identities(expected), identities(actual)) {
        if a != b || b.len() != actual.len() {
            report.content(at, "source tech binding does not match the techmap class identities");
        }
    } else {
        report.unchecked(at, "could not resolve all identities in the source tech binding");
    }
}

impl Graph<'_> {
    fn metadata(&mut self, root: &Root) -> Option<Node> {
        match root {
            Root::Local => Some(self.local.clone()),
            Root::Object(name) if name::prefix_of(name) == Some(LAY) => {
                self.metadata.entry(name.clone()).or_insert_with(|| self.lookup.type_file(name)).clone()
            }
            _ => None,
        }
    }

    fn source(&mut self, root: &Root, key: &str, source: &Node) -> Resolution {
        let symbol = str_at(source, "symbol").unwrap_or(key);
        if let Some(path) = str_at(source, "self") {
            let loc = Location { root: root.clone(), path: path.into() };
            return match self.module(&loc) {
                Ok(m) if m.classes.contains_key(symbol) => Resolution::Known(Identity::Class(loc, symbol.into())),
                Ok(_) => Resolution::Invalid(format!("{} does not directly define class '{symbol}'", loc.shown())),
                Err(why) => why,
            };
        }
        if let (Some(name), Some(path)) = (str_at(source, "object"), str_at(source, "path")) {
            if name::prefix_of(name) != Some(LAY) {
                return Resolution::Invalid(format!("'{name}' is not a lay object name"));
            }
            let root = Root::Object(name.into());
            if self.metadata(&root).is_some_and(|m| str_at(&m, "kind") != Some("laylark")) {
                return Resolution::Invalid(format!("{name} is not a Laylark layout"));
            }
            return self.export(Location { root, path: path.into() }, symbol);
        }
        if let Some(file) = str_at(source, "file") {
            let path = str_at(source, "path");
            let owner = match root {
                Root::Local => None,
                Root::Object(n) => Some(n.clone()),
                Root::External { .. } | Root::Mounted(_) => {
                    return Resolution::Unchecked("nested private mount source is unavailable".into())
                }
            };
            let root = Root::External { owner, file: file.into() };
            let loc = match self.read_external(&root, path) {
                Ok(loc) => loc,
                Err(why) => return why,
            };
            return self.export(loc, symbol);
        }
        if let (Some(slot), Some(path)) = (str_at(source, "slot"), str_at(source, "path")) {
            return match self.mounted_root(root, slot) {
                Some(root) => self.export(Location { root, path: path.into() }, symbol),
                None => Resolution::Unchecked(format!(
                    "external slot '{slot}' has no source bytes for its class identity or C3"
                )),
            };
        }
        Resolution::Unchecked("anonymous or unknown techmap source has no complete source class graph for C3".into())
    }

    fn mounted_root(&mut self, caller: &Root, slot: &str) -> Option<Root> {
        if self.metadata(caller)?.get("uses")?.get(slot)?.as_str()? != "external" {
            return None;
        }
        let (object, physical) = self.lookup.lay_mount(slot)?;
        Some(
            self.physical
                .entry(physical)
                .or_insert_with(|| object.map_or_else(|| Root::Mounted(slot.into()), Root::Object))
                .clone(),
        )
    }

    fn module(&mut self, loc: &Location) -> Result<&Module, Resolution> {
        if !self.modules.contains_key(loc) {
            if !loc.path.ends_with(".lyk") || path_problem(&loc.path).is_some() {
                return Err(Resolution::Invalid(format!("{} is not a portable .lyk path", loc.shown())));
            }
            match &loc.root {
                Root::Local => return Err(Resolution::Invalid(format!("{} is missing", loc.shown()))),
                Root::Object(_) | Root::Mounted(_) => {
                    let bytes = if let Root::Mounted(slot) = &loc.root {
                        self.lookup.lay_mounted_file(slot, &loc.path)
                    } else if let Root::Object(object) = &loc.root {
                        self.lookup.lay_source_file(object, &format!("src/{}", loc.path))
                    } else {
                        unreachable!()
                    };
                    let parsed = match bytes {
                        Ok(Some(bytes)) => parsed_module(loc, &bytes),
                        Ok(None) => Err(Resolution::Unchecked(format!("{} is unavailable", loc.shown()))),
                        Err(why) => Err(Resolution::Invalid(why)),
                    };
                    self.modules.insert(loc.clone(), parsed);
                }
                Root::External { .. } => {
                    self.read_external(&loc.root, Some(&loc.path))?;
                }
            }
        }
        self.modules.get(loc).expect("module was cached").as_ref().map_err(Clone::clone)
    }

    fn read_external(&mut self, root: &Root, path: Option<&str>) -> Result<Location, Resolution> {
        let Root::External { owner, file } = root else { unreachable!("external root required") };
        if let Some(path) = path {
            let loc = Location { root: root.clone(), path: path.to_owned() };
            if self.modules.contains_key(&loc) {
                return Ok(loc);
            }
            if !path.ends_with(".lyk") || path_problem(path).is_some() {
                return Err(Resolution::Invalid(format!("{} is not a portable .lyk path", loc.shown())));
            }
        }
        let declared = match owner {
            None => self.local_files.contains(file),
            Some(name) => self.lookup.manifest(name).is_some_and(|manifest| {
                toa_core::object::dependencies(&manifest).file.iter().any(|dep| dep.file == *file)
            }),
        };
        if !declared {
            return Err(Resolution::Unchecked(format!(
                "no declared external file '{file}' is available for source checks"
            )));
        }
        let Some(super::ExternalFile { root: physical, path: actual, bytes }) = self
            .lookup
            .lay_external_file(owner.as_deref(), file, path)
            .map_err(|why| Resolution::Invalid(format!("cannot read private class source '{file}': {why}")))?
        else {
            return Err(Resolution::Unchecked(format!("external file '{file}' is not mapped to readable source")));
        };
        if path.is_some_and(|p| p != actual) || !actual.ends_with(".lyk") || path_problem(&actual).is_some() {
            return Err(Resolution::Invalid(format!(
                "external class source '{file}' resolves to '{actual}', inconsistent with the declared portable module path",
            )));
        }
        let physical = physical.ok_or_else(|| Resolution::Unchecked(format!("unknown physical root for {file}")))?;
        let canonical = self.physical.entry(physical).or_insert_with(|| root.clone()).clone();
        let loc = Location { root: canonical, path: actual };
        self.modules.entry(loc.clone()).or_insert_with(|| parsed_module(&loc, &bytes));
        Ok(loc)
    }

    fn export_expr(&mut self, loc: &Location, symbol: &str) -> Result<Expr, Resolution> {
        if symbol.starts_with('_') || source::reserved(symbol) {
            return Err(Resolution::Invalid(format!("'{symbol}' is not a public symbol")));
        }
        match self.module(loc) {
            Ok(m) => m
                .exports
                .get(symbol)
                .cloned()
                .ok_or_else(|| Resolution::Invalid(format!("{} does not export '{symbol}'", loc.shown()))),
            Err(Resolution::Unchecked(reason)) => {
                let key = format!("{}:{symbol}", loc.path);
                if let Some(t) = self.metadata(&loc.root) {
                    if let Some(class) = t.get("classes").and_then(|c| c.get(&key)) {
                        return Err(Resolution::Projected {
                            tech: str_at(class, "tech").is_some(),
                            reason: format!("{reason}; only the upstream class projection is available"),
                        });
                    }
                }
                Err(Resolution::Unchecked(reason))
            }
            Err(other) => Err(other),
        }
    }

    fn export(&mut self, loc: Location, symbol: &str) -> Resolution {
        match self.export_expr(&loc, symbol) {
            Ok(expr) => self.resolve(loc, expr),
            Err(why) => why,
        }
    }

    fn resolve(&mut self, loc: Location, expr: Expr) -> Resolution {
        match self.follow_imports(loc, expr) {
            Ok((_, Expr::Base)) => Resolution::Known(Identity::Base),
            Ok((loc, Expr::Class(name))) => Resolution::Known(Identity::Class(loc, name)),
            Ok((loc, Expr::Unknown)) => {
                Resolution::Unchecked(format!("a class expression in {} requires evaluation", loc.shown()))
            }
            Ok(_) => Resolution::Other,
            Err(why) => why,
        }
    }

    fn follow_imports(&mut self, mut loc: Location, mut expr: Expr) -> Result<(Location, Expr), Resolution> {
        let mut visited = BTreeSet::new();
        while let Expr::Import { path, symbol } = expr {
            loc = self.import_location(&loc, &path)?;
            if !visited.insert((loc.clone(), symbol.clone())) {
                return Err(Resolution::Invalid(format!("cyclic imported class binding at {}:{symbol}", loc.shown())));
            }
            expr = self.export_expr(&loc, &symbol)?;
        }
        Ok((loc, expr))
    }

    fn import_location(&mut self, caller: &Location, path: &str) -> Result<Location, Resolution> {
        if !path.starts_with('@') {
            let path = source::normalize(path, &caller.path, false)
                .ok_or_else(|| Resolution::Invalid(format!("invalid relative load path '{path}'")))?;
            return Ok(Location { root: caller.root.clone(), path });
        }
        let (slot, path) = mount_path(path).map_err(Resolution::Invalid)?;
        let unavailable =
            || Resolution::Unchecked(format!("slot '{slot}' in {} has no readable class source", caller.shown()));
        let metadata = self.metadata(&caller.root).ok_or_else(unavailable)?;
        let use_ = metadata.get("uses").and_then(|uses| uses.get(slot)).ok_or_else(unavailable)?;
        let root = match (use_.as_str(), str_at(use_, "file")) {
            (Some("external"), _) => self.mounted_root(&caller.root, slot).ok_or_else(unavailable)?,
            (Some(name), _) if name::prefix_of(name) == Some(LAY) => Root::Object(name.into()),
            (_, Some(file)) => Root::External {
                owner: match &caller.root {
                    Root::Object(name) => Some(name.clone()),
                    _ => None,
                },
                file: file.into(),
            },
            _ => return Err(unavailable()),
        };
        if matches!(root, Root::External { .. }) {
            return self.read_external(&root, Some(&path));
        }
        Ok(Location { root, path })
    }

    fn abstract_(&self, loc: &Location, name: &str) -> Option<bool> {
        Some(self.modules.get(loc)?.as_ref().ok()?.classes.get(name)?.abstract_)
    }

    fn bases(&mut self, id: &Identity) -> Vec<Resolution> {
        if let Some(bases) = self.direct.get(id) {
            return bases.clone();
        }
        let bases = match id {
            Identity::Base => Vec::new(),
            Identity::Class(loc, name) => {
                let exprs = self
                    .modules
                    .get(loc)
                    .and_then(|m| m.as_ref().ok())
                    .and_then(|m| m.classes.get(name))
                    .map(|c| c.bases.clone());
                match exprs {
                    Some(exprs) => exprs.into_iter().map(|e| self.resolve(loc.clone(), e)).collect(),
                    None => {
                        vec![Resolution::Unchecked(format!("definition '{name}' in {} is unavailable", loc.shown()))]
                    }
                }
            }
        };
        self.direct.insert(id.clone(), bases.clone());
        bases
    }

    fn resolved_kind(&mut self, r: &Resolution) -> Kind {
        match r {
            Resolution::Known(id) => self.kind(id),
            Resolution::Projected { tech: true, .. } => Kind::Tech,
            Resolution::Other | Resolution::Projected { tech: false, .. } => Kind::Ordinary,
            _ => Kind::Unchecked,
        }
    }

    fn kind(&mut self, id: &Identity) -> Kind {
        let mut pending = vec![Resolution::Known(id.clone())];
        let mut visited = BTreeSet::new();
        let mut result = Kind::Ordinary;
        while let Some(base) = pending.pop() {
            match base {
                Resolution::Known(Identity::Base) | Resolution::Projected { tech: true, .. } => {
                    result = Kind::Tech;
                    break;
                }
                Resolution::Known(base) if visited.insert(base.clone()) => match self.kinds.get(&base) {
                    Some(Kind::Tech) => {
                        result = Kind::Tech;
                        break;
                    }
                    Some(Kind::Unchecked) => result = Kind::Unchecked,
                    Some(Kind::Ordinary) => {}
                    None => pending.extend(self.bases(&base)),
                },
                Resolution::Known(_) | Resolution::Other | Resolution::Projected { tech: false, .. } => {}
                _ => result = Kind::Unchecked,
            }
        }
        self.kinds.insert(id.clone(), result);
        result
    }

    fn linearize(&mut self, id: &Identity) -> C3 {
        if let Some(result) = self.linear.get(id) {
            return result.clone();
        }
        // First establish that the whole graph is available, including all ordinary bases.
        // An inconsistent branch cannot establish a result for a partially known descendant.
        let mut pending = vec![id.clone()];
        let mut edges = BTreeMap::new();
        let mut children: BTreeMap<Identity, Vec<Identity>> = BTreeMap::new();
        while let Some(class) = pending.pop() {
            match self.linear.get(&class) {
                Some(C3::Unchecked) => {
                    self.linear.insert(id.clone(), C3::Unchecked);
                    return C3::Unchecked;
                }
                Some(_) => continue,
                None if edges.contains_key(&class) => continue,
                None => {}
            }
            let mut direct = Vec::new();
            let mut remaining = 0;
            for base in self.bases(&class) {
                let Resolution::Known(base) = base else {
                    self.linear.insert(id.clone(), C3::Unchecked);
                    return C3::Unchecked;
                };
                match self.linear.get(&base) {
                    Some(C3::Unchecked) => {
                        self.linear.insert(id.clone(), C3::Unchecked);
                        return C3::Unchecked;
                    }
                    Some(_) => {}
                    None => {
                        children.entry(base.clone()).or_default().push(class.clone());
                        pending.push(base.clone());
                        remaining += 1;
                    }
                }
                direct.push(base);
            }
            edges.insert(class, (remaining, direct));
        }

        // Process direct bases before their children. Remaining vertices after the worklist is
        // exhausted are in or depend on an inheritance cycle, so they have no C3 order.
        let mut ready: Vec<_> = edges.iter().filter(|(_, (count, _))| *count == 0).map(|(id, _)| id.clone()).collect();
        while let Some(class) = ready.pop() {
            let (_, direct) = edges.remove(&class).expect("class with resolved bases is in graph");
            let result = self.merge_class(&class, direct);
            for derived in children.get(&class).into_iter().flatten() {
                let (remaining, _) = edges.get_mut(derived).expect("dependent class is in graph");
                *remaining -= 1;
                if *remaining == 0 {
                    ready.push(derived.clone());
                }
            }
            self.linear.insert(class, result);
        }
        for class in edges.into_keys() {
            self.linear.insert(class, C3::Invalid);
        }
        self.linear.get(id).expect("requested class is in graph").clone()
    }

    fn merge_class(&self, id: &Identity, direct: Vec<Identity>) -> C3 {
        let unique: BTreeSet<_> = direct.iter().collect();
        if unique.len() != direct.len() {
            return C3::Invalid;
        }
        let mut orders = Vec::new();
        for base in &direct {
            match self.linear.get(base).expect("base already processed") {
                C3::Unchecked => return C3::Unchecked,
                C3::Invalid => return C3::Invalid,
                C3::Order(order) => orders.push(VecDeque::from(order.clone())),
            }
        }
        orders.push(direct.into());
        merge_c3(id, orders)
    }
}

fn parsed_module(loc: &Location, bytes: &[u8]) -> Result<Module, Resolution> {
    source::parse(bytes).map_err(|(line, why)| {
        Resolution::Unchecked(format!("cannot inspect source class definitions in {}:{line}: {why}", loc.shown(),))
    })
}

fn merge_c3(id: &Identity, mut orders: Vec<VecDeque<Identity>>) -> C3 {
    let mut order = vec![id.clone()];
    orders.retain(|o| !o.is_empty());
    while !orders.is_empty() {
        let Some(next) = orders
            .iter()
            .filter_map(VecDeque::front)
            .find(|candidate| !orders.iter().any(|o| o.iter().skip(1).any(|node| node == *candidate)))
            .cloned()
        else {
            return C3::Invalid;
        };
        for pending in &mut orders {
            if pending.front() == Some(&next) {
                pending.pop_front();
            }
        }
        orders.retain(|o| !o.is_empty());
        order.push(next);
    }
    C3::Order(order)
}
