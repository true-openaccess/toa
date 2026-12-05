//! Rules tables, `toa check --rules FILE` (docs/toa-commands.md 6): rules a deployment adds to the
//! library check. They can only add checks and raise hints and warnings; nothing of 6.4 can be
//! turned off or lowered by them. The format is the tool's own (`rules/1`), not the standard's.
//!
//! A table is read strictly: a header of an unknown version, a field not known, a pattern that
//! cannot be read, a rule named twice, a raising rule that names an error or lowers: the whole
//! table is refused, and the check makes nothing at all (exit code 2). Better no check than one
//! that only looks made.

use std::collections::BTreeSet;

use regex::bytes::Regex as BytesRegex;
use regex::Regex;
use serde_json::Value as J;
use toa_core::library::{self, Listed};
use toa_core::manifest::{self, Node, Value};
use toa_core::name;
use toa_core::problem::{Level, Problem};

/// The largest rules table read.
pub const MAX_BYTES: usize = 1024 * 1024;

/// The largest file of a library a rule reads; a larger one is said not checked.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;

/// Where a screening rule looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum In {
    /// Files inside objects, relative to the object directory.
    Object,
    /// Files outside objects, relative to the root of the library.
    Library,
}

/// A screening rule (6.2.1).
#[derive(Debug, Clone)]
pub struct Screen {
    pub rule: String,
    pub message: String,
    pub level: Level,
    pub within: In,
    pub prefix: Option<Vec<String>>,
    pub file: Vec<String>,
    pub key: Option<Vec<String>>,
    pub require: bool,
    pub matches: Option<(String, Regex, BytesRegex)>,
    pub forbid: Option<(String, Regex, BytesRegex)>,
}

/// A raising rule (6.2.2).
#[derive(Debug, Clone)]
pub struct Raise {
    pub rule: String,
    pub message: String,
    pub code: String,
    pub level: Level,
}

/// A table, read.
#[derive(Debug, Clone)]
pub struct Table {
    /// Its file name, as given.
    pub file: String,
    pub title: String,
    pub version: String,
    pub screens: Vec<Screen>,
    pub raises: Vec<Raise>,
}

impl Table {
    pub fn count(&self) -> usize {
        self.screens.len() + self.raises.len()
    }
}

fn level(s: &str) -> Option<Level> {
    match s {
        "error" => Some(Level::Error),
        "warning" => Some(Level::Warning),
        "info" => Some(Level::Info),
        _ => None,
    }
}

fn rank(l: Level) -> u8 {
    match l {
        Level::Info => 0,
        Level::Warning => 1,
        Level::Error => 2,
    }
}

fn regexes(s: &str) -> Result<(String, Regex, BytesRegex), String> {
    let a = Regex::new(s).map_err(|e| e.to_string())?;
    let b = BytesRegex::new(s).map_err(|e| e.to_string())?;
    Ok((s.to_string(), a, b))
}

/// Read a rules table (6.2.5): `Err` says why the whole table is refused.
pub fn read(file: &str, bytes: &[u8]) -> Result<Table, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("{} bytes; a rules table is at most 1 MiB", bytes.len()));
    }
    if !file.ends_with(".rules.jsonl") {
        return Err("the name of a rules table ends in .rules.jsonl".into());
    }
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return Err("a byte order mark".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
    if text.contains('\r') {
        return Err("a CR: lines end with LF".into());
    }
    let mut lines = text.split('\n').enumerate().filter(|(_, l)| !l.trim().is_empty());
    let Some((_, head)) = lines.next() else { return Err("empty: the first line is the header".into()) };
    let h: J = serde_json::from_str(head).map_err(|e| format!("line 1: not JSON: {e}"))?;
    let ho = h.as_object().ok_or("line 1: the header is a JSON object")?;
    for k in ho.keys() {
        if !matches!(k.as_str(), "toa" | "title" | "version") {
            return Err(format!("line 1: the header has a field this tool does not know: {k}"));
        }
    }
    if h["toa"] != "rules/1" {
        return Err(format!("line 1: a rules table of a version this tool does not know: {}", h["toa"]));
    }
    let text_of = |v: &J, what: &str, at: usize| -> Result<String, String> {
        v.as_str().map(str::to_string).ok_or_else(|| format!("line {at}: {what} is a string"))
    };
    let title = text_of(&h["title"], "title", 1)?;
    let version = text_of(&h["version"], "version", 1)?;
    let mut t = Table { file: file.to_string(), title, version, screens: Vec::new(), raises: Vec::new() };
    let mut names = BTreeSet::new();
    for (i, l) in lines {
        let at = i + 1;
        let v: J = serde_json::from_str(l).map_err(|e| format!("line {at}: not JSON: {e}"))?;
        let o = v.as_object().ok_or_else(|| format!("line {at}: a rule is a JSON object"))?;
        let rule = text_of(&v["rule"], "rule", at)?;
        if rule.is_empty() || !rule.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            return Err(format!("line {at}: the rule name '{rule}' is lowercase letters, digits and hyphens"));
        }
        if !names.insert(rule.clone()) {
            return Err(format!("line {at}: the rule '{rule}' is named twice"));
        }
        let message = text_of(&v["message"], "message", at)?;
        if o.contains_key("raise") {
            for k in o.keys() {
                if !matches!(k.as_str(), "rule" | "message" | "raise" | "level") {
                    return Err(format!("line {at}: a raising rule has no field {k}"));
                }
            }
            let code = text_of(&v["raise"], "raise", at)?;
            let to =
                v["level"].as_str().and_then(level).ok_or_else(|| format!("line {at}: level is warning or error"))?;
            // the codes the table of codes marks: the hints and warnings toa check gives, and the
            // checks of content it gives as warnings (3.7), which a table may raise back to errors
            match toa_core::codes::get(&code) {
                Some(c) if c.raise => {}
                Some(_) => {
                    return Err(format!(
                        "line {at}: {code} is not one a table may raise: toa check does not give it as a hint or a warning (the table of codes)"
                    ))
                }
                None => return Err(format!("line {at}: {code} is not in the table of codes of this tool")),
            }
            let from = if code.starts_with("I_") { Level::Info } else { Level::Warning };
            if rank(to) <= rank(from) || to == Level::Info {
                return Err(format!("line {at}: {code} is raised only to a higher level"));
            }
            t.raises.push(Raise { rule, message, code, level: to });
            continue;
        }
        for k in o.keys() {
            if !matches!(
                k.as_str(),
                "rule" | "message" | "level" | "in" | "prefix" | "file" | "key" | "require" | "match" | "forbid"
            ) {
                return Err(format!("line {at}: a rule has no field {k}"));
            }
        }
        let level = match v.get("level") {
            None => Level::Error,
            Some(x) => {
                x.as_str().and_then(level).ok_or_else(|| format!("line {at}: level is error, warning or info"))?
            }
        };
        let within = match v.get("in").map(|x| x.as_str()) {
            None | Some(Some("object")) => In::Object,
            Some(Some("library")) => In::Library,
            _ => return Err(format!("line {at}: in is object or library")),
        };
        let prefix = match v.get("prefix") {
            None => None,
            Some(x) => {
                if within == In::Library {
                    return Err(format!("line {at}: prefix is only for in: object"));
                }
                let ps: Option<Vec<String>> = x.as_array().and_then(|a| {
                    a.iter().map(|p| p.as_str().filter(|p| name::is_prefix(p)).map(String::from)).collect()
                });
                Some(ps.filter(|p| !p.is_empty()).ok_or_else(|| format!("line {at}: prefix is a list of prefixes"))?)
            }
        };
        let file: Vec<String> = match &v["file"] {
            J::String(s) => vec![s.clone()],
            J::Array(a) if !a.is_empty() => a
                .iter()
                .map(|p| p.as_str().map(String::from))
                .collect::<Option<Vec<_>>>()
                .ok_or(format!("line {at}: file holds strings"))?,
            _ => return Err(format!("line {at}: file is a path pattern or a list of them")),
        };
        for f in &file {
            if f.is_empty() || f.starts_with('/') || f.split('/').any(str::is_empty) {
                return Err(format!("line {at}: '{f}' is not a path pattern"));
            }
        }
        let key = match v.get("key") {
            None => None,
            Some(x) => {
                let k = x.as_str().filter(|k| !k.is_empty() && !k.split('.').any(str::is_empty));
                Some(
                    k.ok_or_else(|| format!("line {at}: key is field names joined by dots"))?
                        .split('.')
                        .map(String::from)
                        .collect(),
                )
            }
        };
        let require = match v.get("require") {
            None => false,
            Some(J::Bool(true)) => true,
            _ => return Err(format!("line {at}: require is true")),
        };
        let pattern = |k: &str| -> Result<Option<(String, Regex, BytesRegex)>, String> {
            match v.get(k) {
                None => Ok(None),
                Some(x) => {
                    let s = x.as_str().ok_or_else(|| format!("line {at}: {k} is a regular expression"))?;
                    regexes(s).map(Some).map_err(|e| format!("line {at}: {k} cannot be read: {e}"))
                }
            }
        };
        let matches = pattern("match")?;
        let forbid = pattern("forbid")?;
        if matches.is_some() && forbid.is_some() {
            return Err(format!("line {at}: match and forbid are not written together"));
        }
        if !require && matches.is_none() && forbid.is_none() {
            return Err(format!("line {at}: a rule has require, match or forbid"));
        }
        t.screens.push(Screen { rule, message, level, within, prefix, file, key, require, matches, forbid });
    }
    Ok(t)
}

/// Whether a path matches a pattern (6.2.1): `*` any characters within one level, `**` any
/// levels, none too, `?` one character; case counts.
pub(crate) fn path_matches(pattern: &str, path: &str) -> bool {
    // by tables, not by backtracking: time in proportion to the size of the pattern times that of
    // the path, whatever the pattern (6.2.4: a rules table cannot make the check slow)
    fn seg(p: &[char], s: &[char]) -> bool {
        // m[j]: whether p[..i] matches s[..j], row by row
        let mut m = vec![false; s.len() + 1];
        m[0] = true;
        for c in p {
            let mut next = vec![false; s.len() + 1];
            match c {
                '*' => {
                    let mut any = false;
                    for j in 0..=s.len() {
                        any |= m[j];
                        next[j] = any;
                    }
                }
                '?' => {
                    next[1..=s.len()].copy_from_slice(&m[..s.len()]);
                }
                c => {
                    for j in 1..=s.len() {
                        next[j] = m[j - 1] && s[j - 1] == *c;
                    }
                }
            }
            m = next;
        }
        m[s.len()]
    }
    let p: Vec<&str> = pattern.split('/').collect();
    let s: Vec<Vec<char>> = path.split('/').map(|x| x.chars().collect()).collect();
    // the same over levels: `**` any number of levels, zero too
    let mut m = vec![false; s.len() + 1];
    m[0] = true;
    for x in &p {
        let mut next = vec![false; s.len() + 1];
        if *x == "**" {
            let mut any = false;
            for j in 0..=s.len() {
                any |= m[j];
                next[j] = any;
            }
        } else {
            let pc: Vec<char> = x.chars().collect();
            for j in 1..=s.len() {
                next[j] = m[j - 1] && seg(&pc, &s[j - 1]);
            }
        }
        m = next;
    }
    m[s.len()]
}

/// A value found by a key: its text, or `None` for a mapping or a list (which only exist).
#[derive(Debug, Clone)]
struct Found {
    text: Option<String>,
    line: Option<u64>,
}

fn yaml_values(root: &Node, key: &[String], bytes: &[u8]) -> Vec<Found> {
    let mut nodes: Vec<&Node> = vec![root];
    for k in key {
        let mut next = Vec::new();
        for n in nodes {
            match &n.value {
                Value::Map(m) if k == "*" => next.extend(m.iter().map(|(_, v)| v)),
                Value::Seq(v) if k == "*" => next.extend(v.iter()),
                Value::Map(m) => next.extend(m.iter().filter(|(x, _)| &x.text == k).map(|(_, v)| v)),
                Value::Seq(v) => {
                    if let Some(x) = k.parse::<usize>().ok().and_then(|i| v.get(i)) {
                        next.push(x)
                    }
                }
                _ => {}
            }
        }
        nodes = next;
    }
    let line_of = |start: usize| bytes[..start.min(bytes.len())].iter().filter(|b| **b == b'\n').count() as u64 + 1;
    nodes
        .into_iter()
        .filter(|n| !matches!(n.value, Value::Null))
        .map(|n| {
            let text = match &n.value {
                Value::Str(s) => Some(s.clone()),
                Value::Seq(_) | Value::Map(_) => None,
                // a number or a boolean as written
                _ => std::str::from_utf8(&bytes[n.span.start.min(bytes.len())..n.span.end.min(bytes.len())])
                    .ok()
                    .map(str::to_string),
            };
            Found { text, line: Some(line_of(n.span.start)) }
        })
        .collect()
}

fn json_values(v: &J, key: &[String], line: Option<u64>) -> Vec<Found> {
    let mut vals: Vec<&J> = vec![v];
    for k in key {
        let mut next = Vec::new();
        for x in vals {
            match x {
                J::Object(m) if k == "*" => next.extend(m.values()),
                J::Array(a) if k == "*" => next.extend(a.iter()),
                J::Object(m) => next.extend(m.get(k)),
                J::Array(a) => next.extend(k.parse::<usize>().ok().and_then(|i| a.get(i))),
                _ => {}
            }
        }
        vals = next;
    }
    vals.into_iter()
        .filter(|x| !x.is_null())
        .map(|x| Found {
            text: match x {
                J::String(s) => Some(s.clone()),
                J::Array(_) | J::Object(_) => None,
                other => Some(other.to_string()),
            },
            line,
        })
        .collect()
}

/// The values a key selects in a file (6.2.3); why not, when the file cannot be read so: of no
/// kind a key is read in, not in the YAML subset (or too large for it), not JSON, a line of JSON
/// Lines that is not JSON. What is not read is said, never passed over (6.3).
fn values(path: &str, bytes: &[u8], key: &[String]) -> Result<Vec<Found>, String> {
    if path.ends_with(".yaml") {
        let root = manifest::parse(bytes).map_err(|ps| {
            format!(
                "not read as YAML of the subset of 3.2.3: {}",
                ps.first().map_or(String::new(), |p| p.message.clone())
            )
        })?;
        return Ok(yaml_values(&root, key, bytes));
    }
    if path.ends_with(".jsonl") {
        let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
        let mut out = Vec::new();
        for (i, l) in text.split('\n').enumerate().skip(1) {
            if l.trim().is_empty() {
                continue;
            }
            let v = serde_json::from_str::<J>(l).map_err(|e| format!("line {} is not JSON: {e}", i + 1))?;
            out.extend(json_values(&v, key, Some(i as u64 + 1)));
        }
        return Ok(out);
    }
    if path.ends_with(".json") {
        let v: J = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
        return Ok(json_values(&v, key, None));
    }
    Err("a key is read in files of YAML, JSON and JSON Lines only (6.2.3)".into())
}

/// What a rule looks at: the files of one scope (an object, or the library): their paths relative
/// to it, their entries in the listing, and whether each is new or changed since the base. That a
/// file is there is known from the listing; its bytes are read only when a rule needs them.
pub struct Scope<'a> {
    /// The object it is, for `in: object`.
    pub object: Option<&'a str>,
    /// Where its paths are relative to, in the library.
    pub at: &'a str,
    pub files: Vec<(String, &'a Listed, bool)>,
}

/// The problems a screening rule finds in one scope; what it could not read goes to `unchecked`.
fn screen(
    t: &Table,
    r: &Screen,
    scope: &Scope,
    lib: &Library,
    out: &mut Vec<Problem>,
    unchecked: &mut Vec<(String, String)>,
) {
    let code: &'static str = match r.level {
        Level::Error => "E_RULE",
        Level::Warning => "W_RULE",
        Level::Info => "I_RULE",
    };
    let mk = |path: &str, key: Option<&str>, line: Option<u64>, what: String| {
        let full = if scope.at.is_empty() { path.to_string() } else { format!("{}/{path}", scope.at) };
        let mut p = Problem::error(code, "6", full, format!("{} ({what})", r.message));
        p.level = r.level;
        p.more.rules = Some(t.file.clone());
        p.more.rule = Some(r.rule.clone());
        p.more.object = scope.object.map(String::from);
        p.more.key = key.map(String::from);
        p.more.line = line;
        p
    };
    let chosen: Vec<&(String, &Listed, bool)> =
        scope.files.iter().filter(|(p, _, _)| r.file.iter().any(|f| path_matches(f, p))).collect();
    if r.require && chosen.is_empty() {
        out.push(mk(&r.file.join(", "), None, None, "no such file".into()));
    }
    let key = r.key.as_ref().map(|k| k.join("."));
    let what = |path: &str| {
        let full = if scope.at.is_empty() { path.to_string() } else { format!("{}/{path}", scope.at) };
        format!("{full}, by the rule {} of {}", r.rule, t.file)
    };
    for (path, entry, _) in chosen {
        match &r.key {
            Some(k) => {
                let bytes = match (lib.read)(entry) {
                    Ok(b) => b,
                    Err(why) => {
                        if r.require {
                            let mut problem = mk(path, key.as_deref(), None, why);
                            problem.level = Level::Error;
                            out.push(problem);
                        } else {
                            unchecked.push((what(path), why));
                        }
                        continue;
                    }
                };
                let bytes = &bytes;
                let vals = match values(path, bytes, k) {
                    Ok(v) => v,
                    Err(why) => {
                        if r.require {
                            let mut problem = mk(path, key.as_deref(), None, why);
                            problem.level = Level::Error;
                            out.push(problem);
                        } else {
                            unchecked.push((what(path), why));
                        }
                        continue;
                    }
                };
                if r.require && vals.is_empty() {
                    out.push(mk(path, key.as_deref(), None, "the key is not there".into()));
                }
                for v in vals {
                    let Some(text) = &v.text else { continue };
                    if let Some((src, re, _)) = &r.matches {
                        if !re.is_match(text) {
                            out.push(mk(path, key.as_deref(), v.line, format!("'{text}' does not match {src}")));
                        }
                    }
                    if let Some((src, re, _)) = &r.forbid {
                        if re.is_match(text) {
                            out.push(mk(path, key.as_deref(), v.line, format!("'{text}' matches {src}")));
                        }
                    }
                }
            }
            None => {
                // by bytes, line by line, read as a stream: a file of any size
                let mut reader = match (lib.stream)(entry) {
                    Ok(r) => r,
                    Err(why) => {
                        if r.require {
                            let mut problem = mk(path, key.as_deref(), None, why);
                            problem.level = Level::Error;
                            out.push(problem);
                        } else {
                            unchecked.push((what(path), why));
                        }
                        continue;
                    }
                };
                let mut buf: Vec<u8> = Vec::new();
                let mut i: u64 = 0;
                loop {
                    buf.clear();
                    match std::io::BufRead::read_until(&mut reader, b'\n', &mut buf) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(e) => {
                            if r.require {
                                let mut problem = mk(path, None, None, e.to_string());
                                problem.level = Level::Error;
                                out.push(problem);
                            } else {
                                unchecked.push((what(path), e.to_string()));
                            }
                            break;
                        }
                    }
                    if buf.last() == Some(&b'\n') {
                        buf.pop();
                    }
                    let l: &[u8] = &buf;
                    i += 1;
                    let line = Some(i);
                    if let Some((src, _, re)) = &r.matches {
                        if !re.is_match(l) {
                            out.push(mk(path, None, line, format!("the line does not match {src}")));
                        }
                    }
                    if let Some((src, _, re)) = &r.forbid {
                        if re.is_match(l) {
                            out.push(mk(path, None, line, format!("the line matches {src}")));
                        }
                    }
                }
            }
        }
    }
}

/// A file read as a stream, line by line.
pub type Lines = Box<dyn std::io::BufRead>;

/// The library as the rules see it.
pub struct Library<'a> {
    /// The listing of the checkout.
    pub listing: &'a [Listed],
    /// Reads a file of the listing whole, for a rule with `key` (at most [`MAX_FILE`] bytes).
    pub read: &'a dyn Fn(&Listed) -> Result<Vec<u8>, String>,
    /// Reads a file of the listing as a stream, for a rule without `key`.
    pub stream: &'a dyn Fn(&Listed) -> Result<Lines, String>,
    /// The paths of the listing new or changed since the base; `None` without a base.
    pub changed: Option<&'a BTreeSet<String>>,
    /// The objects in the base; `None` without a base.
    pub base_objects: Option<&'a BTreeSet<String>>,
}

/// Apply the screening rules of a table (6.3): the problems, and what could not be read (file,
/// why). With a base: `in: object` only to the objects new since; `in: library` only to the files
/// new or changed, but a rule with `require: true` to the whole library as it is (docs/toa-commands.md
/// 6.3).
pub fn apply(t: &Table, lib: &Library) -> (Vec<Problem>, Vec<(String, String)>) {
    let found = library::objects(lib.listing);
    let mut out = Vec::new();
    let mut unchecked = Vec::new();
    // in: object, one scope per object (each copy)
    for f in &found {
        if lib.base_objects.is_some_and(|b| b.contains(&f.name)) {
            continue;
        }
        let prefix = name::prefix_of(&f.name).unwrap_or("");
        let rules: Vec<&Screen> = t
            .screens
            .iter()
            .filter(|r| r.within == In::Object && r.prefix.as_ref().is_none_or(|p| p.iter().any(|x| x == prefix)))
            .collect();
        if rules.is_empty() {
            continue;
        }
        let files = f
            .members
            .iter()
            .map(|&i| &lib.listing[i])
            .filter(|e| e.is_blob())
            .map(|e| (e.path[f.path.len() + 1..].to_string(), e, true))
            .collect();
        let scope = Scope { object: Some(&f.name), at: &f.path, files };
        for r in rules {
            screen(t, r, &scope, lib, &mut out, &mut unchecked);
        }
    }
    // in: library
    let rules: Vec<&Screen> = t.screens.iter().filter(|r| r.within == In::Library).collect();
    if !rules.is_empty() {
        let paths = library::ObjectPaths::of(&found);
        let files: Vec<(String, &Listed, bool)> = lib
            .listing
            .iter()
            .filter(|e| e.is_blob() && !paths.inside(&e.path))
            .map(|e| (e.path.clone(), e, lib.changed.is_none_or(|c| c.contains(&e.path))))
            .collect();
        for r in rules {
            // with a base, only what is new or changed; a rule that requires something looks at
            // the library as it is (docs/toa-commands.md 6.3)
            let scope_files: Vec<(String, &Listed, bool)> = if lib.changed.is_some() && !r.require {
                files.iter().filter(|(_, _, c)| *c).cloned().collect()
            } else {
                files.clone()
            };
            screen(t, r, &Scope { object: None, at: "", files: scope_files }, lib, &mut out, &mut unchecked);
        }
    }
    (out, unchecked)
}

/// Apply the raising rules of the tables to the problems found (6.3): only those not found in the
/// base too (the same code, object and path), when a base is given.
pub fn raise(tables: &[Table], problems: &mut [Problem], before: Option<&BTreeSet<(String, String, String)>>) {
    for p in problems.iter_mut() {
        let key = key_of(p);
        if before.is_some_and(|b| b.contains(&key)) {
            continue;
        }
        for t in tables {
            for r in &t.raises {
                if r.code == p.code && rank(r.level) > rank(p.level) {
                    p.level = r.level;
                    p.message = format!("{} ({})", r.message, p.message);
                    p.more.rules = Some(t.file.clone());
                    p.more.rule = Some(r.rule.clone());
                }
            }
        }
    }
}

/// The key a problem has in the base, for [`raise`]: its code, its object, and its path inside
/// the object, so that an object moved to another directory as it is keeps the problems it had,
/// which are then not new (Fable R8-17). A problem of no object keeps its whole path.
pub fn key_of(p: &Problem) -> (String, String, String) {
    let object = p.more.object.clone().unwrap_or_default();
    let path = p.path.replace('\\', "/");
    let inside = if object.is_empty() {
        path
    } else if let Some(i) = path.find(&format!("{object}/")).filter(|i| *i == 0 || path[..*i].ends_with('/')) {
        path[i + object.len() + 1..].to_string()
    } else if path == object || path.ends_with(&format!("/{object}")) {
        String::new()
    } else {
        path
    };
    (p.code.to_string(), object, inside)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file a rule with `key` cannot read is said, never passed over (review 8, M35; Fable
    /// r7-16): of a kind no key is read in, YAML outside the subset, a line that is not JSON.
    #[test]
    fn what_a_key_cannot_read() {
        let k = vec!["license".to_string()];
        assert!(values("a.toml", b"license = 'x'\n", &k).is_err());
        assert!(values("a.yaml", b"a: &x 1\n", &k).is_err(), "an anchor: outside the subset");
        assert!(values("a.jsonl", b"{\"toa\": 1}\nnot json\n", &k).is_err());
        assert!(values("a.json", b"{", &k).is_err());
        assert_eq!(values("a.yaml", b"license: MIT\n", &k).unwrap().len(), 1);
    }

    /// An object moved as it is keeps its key (review 8, S15; Fable R8-17).
    #[test]
    fn a_moved_object_keeps_its_problems() {
        let o = "ckt_0123456789abcdef0123456789abcdef01234567";
        let at = |path: &str| {
            let mut p = Problem::warning("W_TOP_LEVEL", "13.4", path, "x");
            p.more.object = Some(o.into());
            key_of(&p)
        };
        assert_eq!(at(&format!("{o}/n.scs:3")), at(&format!("cells/a/{o}/n.scs:3")));
        assert_eq!(at(o), at(&format!("cells/{o}")));
        assert_ne!(at(&format!("{o}/n.scs:3")), at(&format!("{o}/m.scs:3")));
        let lone = Problem::warning("W_RULE", "", "docs/x.md", "x");
        assert_eq!(key_of(&lone).2, "docs/x.md");
    }

    #[test]
    fn patterns_in_linear_time() {
        assert!(path_matches("**/*.scs", "a.scs") && path_matches("**/*.scs", "x/y/a.scs"));
        assert!(
            path_matches("ckt/*/toa.yaml", "ckt/a/toa.yaml") && !path_matches("ckt/*/toa.yaml", "ckt/a/b/toa.yaml")
        );
        assert!(path_matches("a?c", "abc") && !path_matches("a?c", "ac"));
        assert!(path_matches("**", "") && path_matches("x/**", "x"));
        // a pattern that backtracking takes exponential time over, at once
        let long = "a".repeat(200);
        assert!(!path_matches(&format!("{}b", "*a".repeat(30)), &long));
        assert!(!path_matches(&format!("{}y", "**/".repeat(40)), &format!("{}x", "x/".repeat(60))));
    }

    #[test]
    fn patterns() {
        assert!(path_matches("**/*.scs", "a.scs"));
        assert!(path_matches("**/*.scs", "x/y/a.scs"));
        assert!(path_matches("toa.yaml", "toa.yaml"));
        assert!(!path_matches("toa.yaml", "x/toa.yaml"));
        assert!(path_matches("a?.txt", "ab.txt"));
        assert!(!path_matches("*.SCS", "a.scs"), "case counts");
        assert!(path_matches("**", "a/b"));
    }

    #[test]
    fn a_table_is_read_strictly() {
        let head = "{\"toa\": \"rules/1\", \"title\": \"T\", \"version\": \"1\"}\n";
        let ok = format!("{head}{{\"rule\": \"lic\", \"message\": \"m\", \"file\": \"toa.yaml\", \"key\": \"license\", \"require\": true}}\n");
        assert_eq!(read("p.rules.jsonl", ok.as_bytes()).unwrap().count(), 1);
        for bad in [
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"file\": \"a\", \"require\": true, \"what\": 1}}\n"),
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"file\": \"a\", \"match\": \"(\"}}\n"),
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"raise\": \"E_X\", \"level\": \"error\"}}\n"),
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"raise\": \"W_TITLE\", \"level\": \"warning\"}}\n"),
            // not in the table of codes; in it, but not one toa check gives
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"raise\": \"W_X\", \"level\": \"error\"}}\n"),
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"raise\": \"W_LEFTOVER\", \"level\": \"error\"}}\n"),
            format!("{head}{{\"rule\": \"x\", \"message\": \"m\", \"file\": \"a\", \"require\": true}}\n{{\"rule\": \"x\", \"message\": \"m\", \"file\": \"a\", \"require\": true}}\n"),
            "{\"toa\": \"rules/2\", \"title\": \"T\", \"version\": \"1\"}\n".to_string(),
        ] {
            assert!(read("p.rules.jsonl", bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(read("p.jsonl", ok.as_bytes()).is_err());
    }
}
