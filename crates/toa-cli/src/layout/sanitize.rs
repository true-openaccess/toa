//! Build a new Laylark draft from a private copy (toa-lay design, 3.4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;
use toa_core::manifest::{self, Key, Node, Span, Style, Value};
use toa_core::{name, object, tree, Problem};
use toa_repo::{find, fs as repo_fs, tmp};

use crate::{args::Parsed, global::Global, out::Out};

const LAY: &str = "lay.yaml";

pub(super) fn run(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), String> {
    let [target] = p.pos.as_slice() else {
        return Err("sanitize takes one lay object name or directory".into());
    };
    let output = p.value("out").ok_or("sanitize needs -o lay_draft-<tag>")?;
    let (parent, dest) = destination(Path::new(output))?;
    check_absent(&dest)?;

    let source = if lay_name(Path::new(target)).is_some() && repo_fs::is_real_dir(Path::new(target)) {
        PathBuf::from(target)
    } else if name::prefix_of(target) == Some("lay") && name::is_object_name(target) {
        g.finder(Vec::new())?
            .find(target)
            .ok_or_else(|| format!("{target} is not on this machine or did not verify"))?
    } else {
        return Err(format!("{target}: expected a lay object name or a real lay object or draft directory"));
    };
    if dest.starts_with(source.canonicalize().map_err(|e| format!("{target}: {e}"))?) {
        return Err("the output draft must be outside the input object".into());
    }
    let mut contents = repo_fs::read_dir(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    reject_hard("input object", &contents.problems)?;
    if lay_name(&source).is_some_and(name::is_object_name) {
        reject_hard("input object", &repo_fs::verify_contents(&source, &contents).problems)?;
    }

    let manifest_text = take_yaml(&mut contents, tree::MANIFEST)?;
    let lay_text = take_yaml(&mut contents, LAY)?;
    let mut manifest = parse(&manifest_text, tree::MANIFEST)?;
    let mut lay = parse(&lay_text, LAY)?;
    if string(&manifest, "type") != Some("lay") || string(&lay, "kind") != Some("laylark") {
        return Err("sanitize requires a lay object of kind laylark".into());
    }

    let before = used_dependencies(&lay);
    let stripped = strip_files(&mut contents, &mut lay, p.values("strip-entries"))?;
    let redact = p.values("redact-tech");
    let requests =
        if stripped.is_empty() && redact.is_empty() { BTreeSet::new() } else { scan_sources(&contents, &stripped)? };
    let externalized = redact_tech(&mut lay, &requests, redact)?;
    let after = used_dependencies(&lay);

    let mut reviews = Vec::new();
    let affected = clean_dependencies(&mut manifest, &before, &after, p.values("drop-file"), &mut reviews)?;
    review_references(&manifest, lay_name(&source), &stripped, &affected, &mut reviews);
    members_mut(&mut manifest).retain(|(key, _)| key.text != "base");
    contents.files.retain(|(path, _)| path != tree::HISTORY);
    contents.files.push((tree::MANIFEST.into(), yaml(&manifest, &manifest_text)?));
    contents.files.push((LAY.into(), yaml(&lay, &lay_text)?));
    contents.executable.retain(|file| contents.files.iter().any(|(path, _)| path == file));
    contents.dirs = contents
        .files
        .iter()
        .flat_map(|(path, _)| path.match_indices('/').map(|(i, _)| path[..i].to_owned()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let checked = repo_fs::verify_contents(&dest, &contents);
    reject_hard("output draft", &checked.problems)?;
    let lookup = crate::tool::Lookup::new(g.finder(vec![find::parent_of(&source), find::parent_of(&dest)])?);
    let m = checked.manifest.as_ref().ok_or("the output manifest could not be checked")?;
    let t = repo_fs::type_file("lay", &contents.files).ok_or("the output lay.yaml could not be checked")?;
    let candidate = toa_types::Object { manifest: m, type_file: Some(&t), files: &contents.files };
    reject_hard("output draft", &toa_types::check("lay", &candidate, &lookup, toa_types::Checked::Draft))?;

    publish(&parent, &dest, &contents)?;
    for review in reviews {
        out.line(
            "sanitize-review",
            json!({"field": review.field, "name": review.name, "reason": review.reason}),
            format!("Review {} {}: {}", review.field, review.name, review.reason),
        );
    }
    for request in requests.iter().filter(|r| {
        r.path.strip_prefix('@').and_then(|p| p.split_once('/')).is_some_and(|(slot, _)| externalized.contains(slot))
    }) {
        out.line(
            "sanitize-review",
            json!({
                "field": "src",
                "name": request.caller,
                "path": request.path,
                "symbol": request.symbol,
                "reason": "externalized load"
            }),
            format!("Review src/{}: load still requests {} from {}", request.caller, request.symbol, request.path),
        );
    }
    let risk = "Review retained source and documentation for private load paths, names, coordinates, \
                layer(L, D) numbers, member names, and comments before publishing.";
    out.line("sanitize-review", json!({"reason": risk}), risk);
    let shown = crate::out::slashed(output);
    out.line("sanitized", json!({"path": shown}), format!("Created sanitized draft {shown}"));
    Ok(())
}

fn lay_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str().filter(|n| {
        matches!(name::form(n), name::Form::Object | name::Form::Draft) && name::prefix_of(n) == Some("lay")
    })
}

fn reject_hard(what: &str, problems: &[Problem]) -> Result<(), String> {
    let errors: Vec<_> = problems.iter().filter(|p| p.is_error() && !p.forceable).map(ToString::to_string).collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("{what} failed its hard checks:\n{}", errors.join("\n")))
    }
}

fn take_yaml(contents: &mut repo_fs::DirContents, path: &str) -> Result<Vec<u8>, String> {
    let i = contents.files.iter().position(|(p, _)| p == path).ok_or_else(|| format!("input has no {path}"))?;
    Ok(contents.files.remove(i).1)
}

fn parse(bytes: &[u8], path: &str) -> Result<Node, String> {
    let node = manifest::parse_as(bytes, path).map_err(|ps| ps[0].to_string())?;
    if node.as_map().is_some() {
        Ok(node)
    } else {
        Err(format!("{path}: expected a mapping"))
    }
}

fn string<'a>(node: &'a Node, key: &str) -> Option<&'a str> {
    node.get(key)?.as_str()
}

fn members(node: Option<&Node>) -> &[(Key, Node)] {
    node.and_then(Node::as_map).unwrap_or_default()
}

fn members_mut(node: &mut Node) -> &mut Vec<(Key, Node)> {
    let Value::Map(map) = &mut node.value else {
        unreachable!("only a parsed mapping or a checked map member is edited")
    };
    map
}

fn get_mut<'a>(node: &'a mut Node, key: &str) -> Option<&'a mut Node> {
    let Value::Map(map) = &mut node.value else { return None };
    map.iter_mut().find(|(k, _)| k.text == key).map(|(_, v)| v)
}

fn retain_map(node: &mut Node, field: &str, keep: impl FnMut(&(Key, Node)) -> bool) {
    if let Some(Node { value: Value::Map(map), .. }) = get_mut(node, field) {
        map.retain(keep);
        if map.is_empty() {
            members_mut(node).retain(|(key, _)| key.text != field);
        }
    }
}

fn strip_files(
    contents: &mut repo_fs::DirContents,
    lay: &mut Node,
    requested: Vec<String>,
) -> Result<BTreeSet<String>, String> {
    let mut stripped = BTreeSet::new();
    for file in requested {
        if let Some(why) = tree::rel_path_problem(&file) {
            return Err(format!("--strip-entries {file}: {why}"));
        }
        let exists = |rel: &str| contents.files.iter().any(|(p, _)| p.strip_prefix("src/") == Some(rel));
        if exists(&file) {
            stripped.insert(file);
        } else if let Some(rel) = file.strip_prefix("src/").filter(|rel| exists(rel)) {
            stripped.insert(rel.to_owned());
        } else {
            return Err(format!("--strip-entries {file}: no such source file (paths are case-sensitive)"));
        }
    }
    if stripped.is_empty() {
        return Ok(stripped);
    }
    for field in ["entries", "cells", "classes"] {
        retain_map(lay, field, |(key, _)| !key.text.split_once(':').is_some_and(|(file, _)| stripped.contains(file)));
    }
    retain_map(lay, "gds", |(key, _)| !stripped.contains(&key.text));
    retain_map(lay, "techmap", |(_, item)| {
        !item.get("source").and_then(|s| string(s, "self")).is_some_and(|f| stripped.contains(f))
    });
    contents.files.retain(|(p, _)| !p.strip_prefix("src/").is_some_and(|f| stripped.contains(f)));
    Ok(stripped)
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Dependency {
    Object,
    File,
}

impl Dependency {
    fn column(self) -> &'static str {
        match self {
            Self::Object => "toa",
            Self::File => "file",
        }
    }

    fn field(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::File => "file",
        }
    }
}

type Counts = BTreeMap<(Dependency, String), usize>;

fn external_dependency(node: &Node) -> Option<(Dependency, &str)> {
    if let Some(file) = string(node, "file") {
        Some((Dependency::File, file))
    } else {
        string(node, "object").map(|name| (Dependency::Object, name))
    }
}

fn binding(node: &Node) -> Option<(Dependency, &str)> {
    if let Some(n) = node.as_str().filter(|n| name::prefix_of(n) == Some("lay")) {
        Some((Dependency::Object, n))
    } else {
        string(node, "file").map(|file| (Dependency::File, file))
    }
}

fn used_dependencies(lay: &Node) -> Counts {
    let mut counts = Counts::new();
    let mut add = |kind, name: &str| *counts.entry((kind, name.to_owned())).or_default() += 1;
    for (_, row) in members(lay.get("uses")) {
        if let Some((kind, name)) = binding(row) {
            add(kind, name);
        }
    }
    let gds = members(lay.get("gds")).iter().map(|(_, row)| row);
    let tech = members(lay.get("techmap")).iter().filter_map(|(_, row)| row.get("source"));
    for row in gds.chain(tech) {
        if let Some((kind, name)) = external_dependency(row) {
            add(kind, name);
        }
    }
    for (_, row) in members(lay.get("cells")) {
        for field in ["ifc", "ckt"] {
            if let Some(name) = string(row, field) {
                add(Dependency::Object, name);
            }
        }
    }
    for (_, entry) in members(lay.get("entries")) {
        for (_, netlist) in members(entry.get("netlists")) {
            if let Some(name) = netlist.as_str().or_else(|| string(netlist, "ckt")) {
                add(Dependency::Object, name);
            } else if let Some(file) = string(netlist, "file") {
                add(Dependency::File, file);
            }
        }
    }
    counts
}

fn synthetic(value: Value) -> Node {
    Node { value, span: Span { start: 0, end: 0 }, style: Style::Plain }
}

fn literal(text: &str) -> Node {
    synthetic(Value::Str(text.to_owned()))
}

fn redact_tech(lay: &mut Node, requests: &BTreeSet<Load>, keys: Vec<String>) -> Result<BTreeSet<String>, String> {
    let mut changed = BTreeSet::new();
    for key in keys.into_iter().collect::<BTreeSet<_>>() {
        let invalid = || format!("--redact-tech {key}: expected a techmap node with a private file or object source");
        let source = lay.get("techmap").and_then(|m| m.get(&key)).and_then(|m| m.get("source")).ok_or_else(invalid)?;
        let (kind, name) = external_dependency(source).ok_or_else(invalid)?;
        let slots: BTreeSet<_> = members(lay.get("uses"))
            .iter()
            .filter(|(_, row)| binding(row) == Some((kind, name)))
            .map(|(key, _)| key.text.clone())
            .collect();
        // Read all bindings from the original map. Several requested nodes may share one mount.
        changed.extend(slots.iter().cloned());
        let expected_path = string(source, "path");
        let symbol = string(source, "symbol").unwrap_or(&key);
        let coordinates: BTreeSet<_> = requests
            .iter()
            .filter_map(|load| {
                let (slot, path) = load.path.strip_prefix('@')?.split_once('/')?;
                (slots.contains(slot) && expected_path.is_none_or(|p| p == path) && load.symbol == symbol)
                    .then_some((slot, path))
            })
            .collect();
        let replacement = if coordinates.len() == 1 {
            let (slot, path) = coordinates.into_iter().next().expect("one known coordinate");
            let mut fields = vec![("slot", slot), ("path", path)];
            if symbol != key {
                fields.push(("symbol", symbol));
            }
            synthetic(Value::Map(
                fields
                    .into_iter()
                    .map(|(k, v)| (Key { text: k.into(), span: Span { start: 0, end: 0 } }, literal(v)))
                    .collect(),
            ))
        } else {
            literal("anonymous")
        };
        let slot = get_mut(lay, "techmap").and_then(|m| get_mut(m, &key)).and_then(|m| get_mut(m, "source"));
        *slot.ok_or("missing techmap source")? = replacement;
    }
    if let Some(Node { value: Value::Map(uses), .. }) = get_mut(lay, "uses") {
        for (slot, row) in uses {
            if changed.contains(&slot.text) {
                *row = literal("external");
            }
        }
    }
    Ok(changed)
}

struct Review {
    field: &'static str,
    name: String,
    reason: &'static str,
}

fn clean_dependencies(
    manifest: &mut Node,
    before: &Counts,
    after: &Counts,
    dropped: Vec<String>,
    reviews: &mut Vec<Review>,
) -> Result<BTreeSet<String>, String> {
    let mut remove = BTreeSet::new();
    let mut affected = BTreeSet::new();
    let declared = object::dependencies(manifest);
    for name in dropped {
        if !declared.file.iter().any(|f| f.file == name) {
            return Err(format!("--drop-file {name}: not listed in dependencies.file"));
        }
        let row = (Dependency::File, name);
        if after.contains_key(&row) {
            return Err(format!("--drop-file {}: still referenced in lay.yaml", row.1));
        }
        affected.insert(row.1.clone());
        remove.insert(row);
    }
    for (row, count) in before {
        let remaining = after.get(row).copied().unwrap_or(0);
        if remaining < *count {
            affected.insert(row.1.clone());
            if remaining == 0 && row.0 == Dependency::File && !remove.contains(row) {
                reviews.push(Review {
                    field: "dependencies.file",
                    name: row.1.clone(),
                    reason: "kept as a possible secondary dependency; confirm before removing with --drop-file",
                });
            } else if remaining == 0 {
                remove.insert(row.clone());
            } else {
                reviews.push(Review {
                    field: match row.0 {
                        Dependency::Object => "dependencies.toa",
                        Dependency::File => "dependencies.file",
                    },
                    name: row.1.clone(),
                    reason: "kept because retained metadata still references it",
                });
            }
        }
    }
    for file in declared.file {
        let row = (Dependency::File, file.file);
        if !before.contains_key(&row) && !remove.contains(&row) {
            reviews.push(Review {
                field: "dependencies.file",
                name: row.1,
                reason: "kept as a possible secondary dependency; confirm whether it belongs in the public draft",
            });
        }
    }

    if let Some(dependencies) = get_mut(manifest, "dependencies") {
        for kind in [Dependency::Object, Dependency::File] {
            if let Some(Node { value: Value::Seq(rows), .. }) = get_mut(dependencies, kind.column()) {
                rows.retain(|row| {
                    row.as_str()
                        .or_else(|| string(row, kind.field()))
                        .is_none_or(|name| !remove.contains(&(kind, name.to_owned())))
                });
                if rows.is_empty() {
                    members_mut(dependencies).retain(|(key, _)| key.text != kind.column());
                }
            }
        }
    }
    retain_map(manifest, "dependencies", |(_, _)| true);
    Ok(affected)
}

fn review_references(
    manifest: &Node,
    source: Option<&str>,
    stripped: &BTreeSet<String>,
    affected: &BTreeSet<String>,
    reviews: &mut Vec<Review>,
) {
    let basenames = stripped.iter().filter_map(|file| file.rsplit_once('/').map(|(_, name)| name));
    let names: BTreeSet<_> =
        source.into_iter().chain(stripped.iter().chain(affected).map(String::as_str)).chain(basenames).collect();
    let references = object::references(manifest);
    for (field, name, note) in references
        .toa
        .into_iter()
        .map(|row| ("references.toa", row.name, row.note))
        .chain(references.file.into_iter().map(|row| ("references.file", row.file, row.note)))
    {
        if names.contains(name.as_str())
            || note.as_deref().is_some_and(|note| names.iter().any(|name| note.contains(name)))
        {
            reviews.push(Review { field, name, reason: "mentions the input object or a scrubbed file or dependency" });
        }
    }
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Load {
    caller: String,
    path: String,
    symbol: String,
}

fn scan_sources(contents: &repo_fs::DirContents, stripped: &BTreeSet<String>) -> Result<BTreeSet<Load>, String> {
    let removed: BTreeMap<_, _> = stripped.iter().map(|path| (path.to_ascii_lowercase(), path)).collect();
    let mut requests = BTreeSet::new();
    for (file, bytes) in &contents.files {
        let Some(caller) = file.strip_prefix("src/").filter(|f| f.ends_with(".lyk")) else { continue };
        let source = std::str::from_utf8(bytes).map_err(|e| format!("{file}: {e}"))?;
        for (path, symbol) in super::modules::load_requests(source, caller).map_err(|e| format!("{file}: {e}"))? {
            if let Some(stripped_path) = path.strip_prefix("./").and_then(|p| removed.get(&p.to_ascii_lowercase())) {
                return Err(format!("{file}: retained load points to stripped file src/{stripped_path}"));
            }
            requests.insert(Load { caller: caller.to_owned(), path, symbol });
        }
    }
    Ok(requests)
}

/// Write edited mappings and lists in block form, keeping the original spelling of untouched
/// keys and simple values. Literal block strings are re-quoted independently of indentation.
fn yaml(root: &Node, original: &[u8]) -> Result<Vec<u8>, String> {
    let original = std::str::from_utf8(original).map_err(|e| e.to_string())?;
    let mut out = String::new();
    block(&mut out, root, original, 0);
    Ok(out.into_bytes())
}

fn block(out: &mut String, node: &Node, original: &str, indent: usize) {
    match &node.value {
        Value::Map(pairs) => {
            for (key, value) in pairs {
                let key =
                    if key.span.start < key.span.end { &original[key.span.start..key.span.end] } else { &key.text };
                let _ = write!(out, "{:indent$}{key}:", "");
                after_prefix(out, value, original, indent);
            }
        }
        Value::Seq(values) => {
            for value in values {
                let _ = write!(out, "{:indent$}-", "");
                after_prefix(out, value, original, indent);
            }
        }
        _ => unreachable!("a block contains a mapping or a sequence"),
    }
}

fn after_prefix(out: &mut String, value: &Node, original: &str, indent: usize) {
    let block_value = match &value.value {
        Value::Map(pairs) => !pairs.is_empty(),
        Value::Seq(items) => !items.is_empty(),
        _ => false,
    };
    if block_value {
        out.push('\n');
        block(out, value, original, indent + 2);
        return;
    }
    out.push(' ');
    match &value.value {
        Value::Map(_) => out.push_str("{}"),
        Value::Seq(_) => out.push_str("[]"),
        Value::Null => out.push_str("null"),
        Value::Str(text) if value.style == Style::Literal || value.span.start == value.span.end => {
            quoted(out, text);
        }
        _ => out.push_str(&original[value.span.start..value.span.end]),
    }
    out.push('\n');
}

fn quoted(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}') => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Locate the nearest existing parent so missing directories can be staged with the draft.
fn destination(path: &Path) -> Result<(PathBuf, PathBuf), String> {
    if !lay_name(path).is_some_and(name::is_draft_name) {
        return Err("-o must name a lay_draft-<tag> directory".into());
    }
    let absolute = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    for parent in absolute.ancestors().skip(1) {
        match parent.canonicalize() {
            Ok(real) => {
                repo_fs::check_real_dir(&real).map_err(|e| format!("{}: {e}", parent.display()))?;
                let tail = absolute.strip_prefix(parent).expect("an ancestor");
                if !tail.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                    return Err(format!("{}: invalid path through a missing directory", path.display()));
                }
                let dest = real.join(tail);
                return Ok((real, dest));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => check_absent(parent)?,
            Err(e) => return Err(format!("{}: {e}", parent.display())),
        }
    }
    Err(format!("{}: no existing parent directory", path.display()))
}

fn check_absent(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(_) => Err(format!("{}: output already exists", path.display())),
    }
}

fn check_interrupt() -> Result<(), String> {
    if toa_repo::interrupted() {
        Err("sanitize interrupted".into())
    } else {
        Ok(())
    }
}

fn publish(parent: &Path, dest: &Path, contents: &repo_fs::DirContents) -> Result<(), String> {
    crate::global::writing();
    check_interrupt()?;
    let tail = dest.strip_prefix(parent).map_err(|e| e.to_string())?;
    let first = tail.components().next().ok_or("output has no directory name")?.as_os_str();
    let temp = tmp::TempDir::new_in(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let stage = temp.path().join(tail);
    for (path, bytes) in &contents.files {
        check_interrupt()?;
        let member = stage.join(path);
        fs::create_dir_all(find::parent_of(&member))
            .and_then(|()| fs::write(&member, bytes))
            .map_err(|e| format!("{path}: {e}"))?;
    }
    check_interrupt()?;
    move_new(&temp.path().join(first), &parent.join(first)).map_err(|e| format!("{}: {e}", dest.display()))
}

// A plain Unix rename can replace an empty directory which appeared after validation.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let path = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (path(from)?, path(to)?);
    // Static musl builds may lack the renameat2 wrapper.
    // SAFETY: the arguments match renameat2 and both C strings live through the call.
    #[cfg(target_os = "linux")]
    let status: libc::c_long = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    // SAFETY: the two null-terminated paths are live until the call returns.
    #[cfg(target_os = "macos")]
    let status = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let path = |p: &Path| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<_>>();
    let (from, to) = (path(from), path(to));
    // SAFETY: the two null-terminated UTF-16 paths are live until the call returns.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn move_new(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "atomic creation of a new draft directory is unavailable"))
}
