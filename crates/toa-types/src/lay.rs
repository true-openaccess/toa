//! Layout type checks (chapter 20). All inputs, including readable external files, come from
//! the object and its lookup. No source is executed.

mod classes;
mod source;

use std::collections::{BTreeMap, BTreeSet};
use toa_core::manifest::{Node, Value};
use toa_core::{name, spdx, tree, Problem};

use crate::{files_beyond, files_in_dependencies, module, netlist, Lookup, Object, LAY};

const SECTION: &str = "20";
/// Physical identity is opaque to the type checker. None means that
/// comparing class identities is not possible for this input.
pub struct ExternalFile {
    pub root: Option<String>,
    pub path: String,
    pub bytes: Vec<u8>,
}

const ERROR: &str = "E_LAYOUT";
const BASE: &str = "BaseTech";

#[derive(Default)]
struct Report {
    problems: Vec<Problem>,
    unchecked: BTreeSet<(String, String)>,
}

impl Report {
    fn hard(&mut self, at: &str, why: impl Into<String>) {
        self.problems.push(Problem::error(ERROR, SECTION, at, why));
    }

    fn content(&mut self, at: &str, why: impl Into<String>) {
        self.problems.push(Problem::content(ERROR, SECTION, at, why));
    }

    fn warning(&mut self, at: &str, why: impl Into<String>) {
        self.problems.push(Problem::warning("W_LAYOUT", SECTION, at, why));
    }

    fn unchecked(&mut self, at: &str, why: impl Into<String>) {
        self.unchecked.insert((at.to_owned(), why.into()));
    }
}

pub(crate) fn check(o: &Object, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    out.extend(inspect(o, lookup).problems);
}

/// Layout checks skipped because an external input or a complete static definition was unavailable.
pub fn lay_unchecked(o: &Object, lookup: &dyn Lookup) -> Vec<(String, String)> {
    inspect(o, lookup).unchecked.into_iter().collect()
}

/// Lowercase MD5 of the input bytes, for the optional Laylark external GDS check.
pub fn md5_hex(bytes: &[u8]) -> String {
    format!("{:x}", md5::compute(bytes))
}

/// Normalize physical line endings before either source scanner tokenizes.
pub fn normalize_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub(crate) fn unique_ifc(t: &Node, lookup: &dyn Lookup) -> Option<String> {
    let field = match str_at(t, "kind")? {
        "laylark" => "cells",
        "gds" => "tops",
        _ => return None,
    };
    let names: BTreeSet<_> = entries(t, field)
        .filter_map(|(_, v)| {
            if let Some(n) = str_at(v, "ifc") {
                return Some(n.to_owned());
            }
            let ckt = lookup.type_file(str_at(v, "ckt")?)?;
            str_at(&ckt, "ifc").map(str::to_owned)
        })
        .collect();
    if names.len() != 1 {
        return None;
    }
    lookup.type_file(names.first()?).and_then(|t| module(&t))
}

fn inspect(o: &Object, lookup: &dyn Lookup) -> Report {
    let mut report = Report::default();
    let Some(t) = o.type_file else { return report };
    match str_at(t, "kind") {
        Some("laylark") => check_laylark(o, t, lookup, &mut report),
        Some("gds") => check_gds(o, t, lookup, &mut report),
        _ => return report,
    }
    check_licenses(o, &mut report);
    report
}

fn str_at<'a>(n: &'a Node, key: &str) -> Option<&'a str> {
    n.get(key).and_then(Node::as_str)
}

fn bool_at(n: &Node, key: &str) -> Option<bool> {
    match n.get(key)?.value {
        Value::Bool(value) => Some(value),
        _ => None,
    }
}

fn entries<'a>(n: &'a Node, field: &str) -> impl Iterator<Item = (&'a str, &'a Node)> {
    n.get(field).and_then(Node::as_map).unwrap_or_default().iter().map(|(k, v)| (k.text.as_str(), v))
}

fn names(n: &Node) -> impl Iterator<Item = &str> {
    n.as_str().into_iter().chain(n.as_seq().unwrap_or_default().iter().filter_map(Node::as_str))
}

fn at(field: &str, key: &str) -> String {
    let key = key.replace('~', "~0").replace('/', "~1");
    format!("lay.yaml:{field}/{key}")
}

fn path_problem(path: &str) -> Option<String> {
    tree::rel_path_problem(path).or_else(|| {
        path.split('/')
            .find(|c| name::form(c) != name::Form::Other)
            .map(|c| format!("'{c}' is a nested object name, draft name or reserved name"))
    })
}

fn object_path(o: &Object, at: &str, rel: &str, source: bool, report: &mut Report) {
    if let Some(why) = path_problem(rel) {
        report.hard(at, why);
        return;
    }
    let path = if source { format!("src/{rel}") } else { rel.to_owned() };
    if !o.has(&path) {
        report.hard(at, format!("'{path}' must be an object file with that exact spelling"));
    }
}

fn check_laylark(o: &Object, t: &Node, lookup: &dyn Lookup, report: &mut Report) {
    let is_src = |p: &str| p.starts_with("src/");
    if !o.files.iter().any(|(p, _)| is_src(p) && p.ends_with(".lyk")) {
        report.hard("src", "a Laylark layout must have at least one .lyk file under src/");
    }
    files_beyond(LAY, o, &is_src, &|_| false, SECTION, &mut report.problems);

    let mut file_refs = Vec::new();
    for (slot, v) in entries(t, "uses") {
        if let Some(file) = str_at(v, "file") {
            file_refs.push((format!("uses/{slot}/file"), file.to_owned()));
        }
        if let Some(name) = v.as_str().filter(|n| *n != "external") {
            target_kind(name, "laylark", &at("uses", slot), lookup, report);
        }
    }

    check_inline_gds(o, t, lookup, report, &mut file_refs);

    for field in ["cells", "classes", "entries"] {
        for (key, v) in entries(t, field) {
            let where_ = at(field, key);
            if let Some((path, symbol)) = key.split_once(':') {
                object_path(o, &where_, path, true, report);
                if source::reserved(symbol) {
                    report.hard(&where_, format!("'{symbol}' is a reserved Laylark symbol"));
                }
            }
            for prop in ["tech", "minreq"] {
                if let Some(list) = v.get(prop) {
                    for tech in names(list) {
                        let require_concrete = field == "entries" && prop == "tech";
                        let allow_base = !require_concrete && field != "classes";
                        check_tech_key(t, tech, &where_, allow_base, require_concrete, report);
                    }
                }
            }
            if field == "cells" {
                check_ifc(v, &where_, lookup, report);
            }
            for (logical, netlist) in entries(v, "netlists") {
                if field == "entries" {
                    if let Some(file) = str_at(netlist, "file") {
                        let logical = logical.replace('~', "~0").replace('/', "~1");
                        let key = key.replace('~', "~0").replace('/', "~1");
                        file_refs.push((format!("entries/{key}/netlists/{logical}/file"), file.to_owned()));
                    }
                }
            }
        }
    }

    for (key, tech) in entries(t, "techmap") {
        let where_ = at("techmap", key);
        let Some(source) = tech.get("source") else { continue };
        if source.as_map().is_some() {
            let symbol = str_at(source, "symbol").unwrap_or(key);
            if source::reserved(symbol) {
                report.hard(&where_, format!("source symbol '{symbol}' is reserved in Laylark"));
            }
            if str_at(source, "self").is_none() && symbol.starts_with('_') {
                report.hard(&where_, format!("source symbol '{symbol}' must be public"));
            }
        }
        if let Some(path) = str_at(source, "self") {
            object_path(o, &where_, path, true, report);
        }
        if let Some(file) = str_at(source, "file") {
            file_refs.push((format!("techmap/{key}/source/file"), file.to_owned()));
        }
        if let Some(slot) = str_at(source, "slot") {
            if t.get("uses").and_then(|uses| str_at(uses, slot)) != Some("external") {
                report.hard(&where_, format!("source.slot '{slot}' must be declared as external in uses"));
            }
        }
        for field in ["object", "file", "slot"] {
            if source.get(field).is_some() {
                if let Some(why) = str_at(source, "path").and_then(path_problem) {
                    report.hard(&where_, why);
                }
            }
        }
    }
    files_in_dependencies(LAY, &o.dependencies(), &file_refs, SECTION, &mut report.problems);
    check_projection(t, report);
    classes::check(o, t, lookup, report);
}

fn check_tech_key(t: &Node, key: &str, at: &str, allow_base: bool, require_concrete: bool, report: &mut Report) {
    if allow_base && key == BASE {
        return;
    }
    match t.get("techmap").and_then(|m| m.get(key)) {
        Some(tech) if require_concrete && bool_at(tech, "abstract") != Some(false) => {
            report.hard(at, format!("entry tech '{key}' must be a concrete techmap class"));
        }
        Some(_) => {}
        None => report.hard(at, format!("'{key}' must be defined in techmap")),
    }
}

/// Resolve the projection bottom-up. Every base must lead to BaseTech. C3 uses the actual class
/// graph in classes.rs because the projection drops ordinary mixins.
fn check_projection(t: &Node, report: &mut Report) {
    let mut remaining = BTreeMap::new();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut ready = Vec::new();
    for (key, tech) in entries(t, "techmap") {
        let mut count = 0;
        for base in tech.get("bases").into_iter().flat_map(names).filter(|b| *b != BASE) {
            children.entry(base).or_default().push(key);
            count += 1;
        }
        remaining.insert(key, count);
        if count == 0 && tech.get("bases").into_iter().flat_map(names).any(|b| b == BASE) {
            ready.push(key);
        }
    }
    while let Some(key) = ready.pop() {
        remaining.remove(key);
        for child in children.get(key).into_iter().flatten() {
            if let Some(count) = remaining.get_mut(child) {
                *count -= 1;
                if *count == 0 {
                    ready.push(child);
                }
            }
        }
    }
    for key in remaining.keys() {
        report.hard(&at("techmap", key), "the techmap bases contain a cycle or do not all lead to BaseTech");
    }
}

fn target_kind(name: &str, want: &str, at: &str, lookup: &dyn Lookup, report: &mut Report) {
    if name::prefix_of(name) != Some(LAY) {
        return;
    }
    if let Some(t) = lookup.type_file(name) {
        if str_at(&t, "kind") != Some(want) {
            report.hard(at, format!("{name} must have kind '{want}'"));
        }
    }
}

fn check_ifc(n: &Node, at: &str, lookup: &dyn Lookup, report: &mut Report) {
    let (Some(ifc), Some(ckt)) = (str_at(n, "ifc"), str_at(n, "ckt")) else { return };
    if name::prefix_of(ckt) != Some(crate::CKT) {
        return;
    }
    if let Some(t) = lookup.type_file(ckt) {
        if str_at(&t, "ifc") != Some(ifc) {
            report.hard(at, format!("ifc '{ifc}' does not agree with the interface of {ckt}"));
        }
    }
}

fn check_inline_gds(
    o: &Object,
    t: &Node,
    lookup: &dyn Lookup,
    report: &mut Report,
    file_refs: &mut Vec<(String, String)>,
) {
    let mut folded = BTreeMap::new();
    let mut files = BTreeSet::new();
    let deps = o.dependencies();
    for (path, v) in entries(t, "gds") {
        let where_ = at("gds", path);
        if let Some(why) = path_problem(path) {
            report.hard(&where_, why);
        } else {
            for (end, _) in path.match_indices('/').chain(std::iter::once((path.len(), ""))) {
                let part = &path[..end];
                let lower = part.to_ascii_lowercase();
                if let Some(other) = folded.insert(lower.clone(), part) {
                    if part != other {
                        report.hard(&where_, format!("GDS staging paths '{part}' and '{other}' differ only in case"));
                    }
                    if files.contains(&lower) || end == path.len() {
                        report.hard(
                            &where_,
                            format!("GDS staging path '{part}' is both a file and a directory or aliases another file"),
                        );
                    }
                }
                if end == path.len() {
                    files.insert(lower);
                }
            }
        }
        if let Some(name) = str_at(v, "object") {
            target_kind(name, "gds", &where_, lookup, report);
        }
        if let Some(file) = str_at(v, "file") {
            let key = path.replace('~', "~0").replace('/', "~1");
            file_refs.push((format!("gds/{key}/file"), file.to_owned()));
            if external_gds_warning(&deps, file, &where_, report) {
                check_external_gds(v, file, &where_, lookup, v.get("tops").into_iter().flat_map(names), report);
            }
        }
    }
}

fn check_gds(o: &Object, t: &Node, lookup: &dyn Lookup, report: &mut Report) {
    let path = str_at(t, "path");
    files_beyond(LAY, o, &|p| Some(p) == path, &|_| false, SECTION, &mut report.problems);
    for (top, v) in entries(t, "tops") {
        check_ifc(v, &at("tops", top), lookup, report);
    }

    let tops = entries(t, "tops").map(|(key, _)| key);
    if let Some(path) = path {
        object_path(o, "lay.yaml:path", path, false, report);
        if let Some(bytes) = o.bytes(path) {
            check_gds_bytes(t, path, bytes, tops, report);
        }
    } else if let Some(file) = str_at(t, "file") {
        let deps = o.dependencies();
        files_in_dependencies(LAY, &deps, &[("file".into(), file.into())], SECTION, &mut report.problems);
        if external_gds_warning(&deps, file, "lay.yaml:file", report) {
            check_external_gds(t, file, "lay.yaml:file", lookup, tops, report);
        }
    }
}

fn external_gds_warning(deps: &toa_core::object::Relations, file: &str, at: &str, report: &mut Report) -> bool {
    let Some(dep) = deps.file.iter().find(|dep| dep.file == file) else { return false };
    if dep.sha256.is_none() {
        report.warning(at, format!("'{file}' is an unlocked external GDS input without SHA-256"));
    }
    true
}

fn check_external_gds<'a>(
    t: &Node,
    file: &str,
    at: &str,
    lookup: &dyn Lookup,
    tops: impl Iterator<Item = &'a str>,
    report: &mut Report,
) {
    match lookup.lay_external_file(None, file, None) {
        Ok(Some(ExternalFile { bytes, .. })) => check_gds_bytes(t, at, &bytes, tops, report),
        Ok(None) => report.unchecked(at, format!("external GDS '{file}' is unavailable for byte and structure checks")),
        Err(why) => report.unchecked(at, format!("external GDS '{file}' could not be read: {why}")),
    }
}

fn check_gds_bytes<'a>(t: &Node, at: &str, bytes: &[u8], mut tops: impl Iterator<Item = &'a str>, report: &mut Report) {
    if let Some(Value::Int(size)) = t.get("size").map(|n| &n.value) {
        if u64::try_from(*size).ok() != u64::try_from(bytes.len()).ok() {
            report.content(at, format!("GDS size is {} bytes, expected {size}", bytes.len()));
        }
    }
    if let Some(md5) = str_at(t, "md5") {
        if md5_hex(bytes) != md5 {
            report.content(at, "GDS bytes do not match md5");
        }
    }
    let valid_header = matches!(bytes.get(..6), Some([0, 6, 0, 2, 0, 3..=5] | [0, 6, 0, 2, 2, 88]));
    if !valid_header {
        report.content(at, "GDS must start with a six-byte HEADER record with a supported version (3, 4, 5 or 600)");
        return;
    }
    let first = tops.next();
    match gds_structure_names(&bytes[6..]) {
        Ok((found, omitted)) => {
            for name in first.into_iter().chain(tops) {
                if !found.contains(name.as_bytes()) {
                    report.content(at, format!("declared GDS structure '{name}' does not exist"));
                }
            }
            if omitted != 0 {
                report.warning(at, format!("{omitted} GDS structure name(s) cannot be represented as TOA YAML names"));
            }
        }
        Err(why) if first.is_some() => {
            report.content(at, why);
            report.unchecked(at, "GDS structure names could not be checked because the record stream is malformed");
        }
        Err(_) => {}
    }
}

/// Scan record boundaries and collect STRNAME records that immediately follow BGNSTR. Match raw
/// bytes so an unrepresentable name never prevents checking names that were declared in YAML.
fn gds_structure_names(mut records: &[u8]) -> Result<(BTreeSet<&[u8]>, usize), &'static str> {
    let mut names = BTreeSet::new();
    let mut omitted = 0;
    let mut need_name = false;
    while let Some(&[hi, lo, kind, ty]) = records.first_chunk::<4>() {
        let len = usize::from(u16::from_be_bytes([hi, lo]));
        if len < 4 || len % 2 != 0 || len > records.len() {
            return Err("GDS contains a malformed or truncated record");
        }
        let body = &records[4..len];
        records = &records[len..];
        if need_name {
            if (kind, ty) != (0x06, 0x06) || body.is_empty() {
                return Err("GDS BGNSTR is not followed by a STRNAME record");
            }
            let name = body.strip_suffix(&[0]).unwrap_or(body);
            if !gds_yaml_name(name) {
                omitted += 1;
            }
            names.insert(name);
        }
        if (kind, ty, len) == (0x04, 0, 4) {
            return Ok((names, omitted));
        }
        need_name = kind == 0x05;
        if need_name && (ty, len) != (0x02, 28) {
            return Err("GDS contains a malformed BGNSTR record");
        }
    }
    Err("GDS structure scan did not reach the ENDLIB record")
}

fn gds_yaml_name(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|s| {
        !s.is_empty()
            && !s.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'))
            && s.chars().count() <= 1024
            && !name::is_draft_name(s)
    })
}

fn check_licenses(o: &Object, report: &mut Report) {
    let allowed = str_at(o.manifest, "license").and_then(|s| spdx::parse(s).ok());
    for (path, bytes) in o.files {
        if path == tree::MANIFEST || toa_core::object::is_license_file(path) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else { continue };
        let Some(header) = netlist::license_header(text) else { continue };
        let matches = allowed.as_ref().is_some_and(|a| {
            spdx::parse(&header).is_ok_and(|h| {
                h.licenses.iter().all(|x| a.licenses.contains(x))
                    && h.refs.iter().all(|x| a.refs.contains(x))
                    && h.exceptions.iter().all(|x| a.exceptions.contains(x))
            })
        });
        if !matches {
            report.problems.push(Problem::content(
                "E_LICENSE_HEADER",
                SECTION,
                format!("{path}:1"),
                format!("the license header '{header}' names a license the object's license does not"),
            ));
        }
    }
}
