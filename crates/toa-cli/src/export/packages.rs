//! Resolve explicit local packages first, then named references against the
//! registered packages. A directory by itself need not be enumerable by a host.
use super::{
    paths::{member, relative},
    Result, MAX_FILES,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use toa_types::netlist;

#[derive(Default)]
struct Call {
    name: String,
    version: String,
    path: Option<String>,
}

// Tokenize only header arguments we use. RNL strings escape a quote by doubling it.
fn token<'a>(s: &mut &'a str) -> &'a str {
    loop {
        *s = s.trim_start();
        if let Some(comment) = s.strip_prefix("/*") {
            *s = comment.split_once("*/").map_or("", |(_, rest)| rest);
        } else if let Some(comment) = s.strip_prefix("//") {
            *s = comment.split_once('\n').map_or("", |(_, rest)| rest);
        } else {
            break;
        }
    }
    let Some(first) = s.chars().next() else { return "" };
    let mut n = first.len_utf8();
    if first == '"' {
        while let Some(pos) = s[n..].find('"') {
            n += pos + 1;
            if !s[n..].starts_with('"') {
                break;
            }
            n += 1;
        }
    } else if first == '@' || first.is_ascii_alphabetic() {
        n += s[n..].bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'-').count();
    }
    let (value, rest) = s.split_at(n);
    *s = rest;
    value
}

#[derive(Default)]
struct Records {
    declaration: Option<Call>,
    refs: Vec<Call>,
    symbols: Vec<String>,
}

fn value(s: &mut &str) -> Result<String> {
    let mut out = String::new();
    loop {
        let literal = token(s);
        let piece =
            literal.strip_prefix('"').and_then(|v| v.strip_suffix('"')).ok_or("expected quoted package argument")?;
        out.push_str(&piece.replace("\"\"", "\""));
        let mut next = *s;
        if !token(&mut next).starts_with('"') {
            return Ok(out);
        }
    }
}

fn calls(text: &str, package: bool) -> Result<Records> {
    // Netlist records are carried in SPICE/Spectre comments. In a package
    // those same delimiters introduce comments which must be skipped.
    let carrier;
    let mut s = if package {
        text
    } else {
        carrier = text
            .lines()
            .skip(1)
            .filter_map(|l| {
                let line = l.trim_start();
                line.strip_prefix("//").or_else(|| line.strip_prefix('*'))
            })
            .collect::<Vec<_>>()
            .join("\n");
        &carrier
    };
    let mut records = Records::default();
    let mut index = 0;
    let mut header = false;
    let mut body = None;
    let mut depth = 0usize;
    loop {
        let kw = token(&mut s);
        match kw {
            "" => break,
            "@RNL" if depth == 0 => {
                index += 1;
                header = false;
            }
            "{" if index > 0 => {
                if depth == 0 {
                    body = Some(s);
                }
                depth += 1;
            }
            "}" if depth > 0 => {
                depth -= 1;
                if depth == 0 && package {
                    if let Some(start) = body.take() {
                        records.symbols.extend(toa_types::symbol_names(&start[..start.len() - s.len() - 1]));
                    }
                }
            }
            "type" | "\"type\"" if index > 0 && depth == 0 => {
                if token(&mut s) == "=" {
                    header = value(&mut s)? == "header";
                }
            }
            "@USE-PACKAGE" | "@USE-ALIASES" | "@PACKAGE" if depth > 0 => {
                if token(&mut s) != "(" {
                    return Err(format!("invalid {kw} arguments"));
                }
                let mut call = Call::default();
                loop {
                    let key = token(&mut s);
                    if key == ")" {
                        break;
                    }
                    if key == "," {
                        continue;
                    }
                    if key.is_empty() || token(&mut s) != "=" {
                        return Err(format!("invalid {kw} argument"));
                    }
                    let v = value(&mut s)?;
                    match key.trim_matches('"') {
                        "name" => call.name = v,
                        "version" => call.version = v,
                        "path" => call.path = Some(v),
                        _ => {}
                    }
                }
                if call.name.is_empty() {
                    return Err(format!("missing {kw} name"));
                }
                if kw == "@PACKAGE" {
                    if !header || index != 1 || depth != 1 || records.declaration.is_some() {
                        return Err("expected a single @PACKAGE in the first header".into());
                    }
                    records.declaration = Some(call);
                } else {
                    let mut next = s;
                    if token(&mut next) != "{" {
                        records.refs.push(call)
                    }
                }
            }
            _ => {}
        }
    }
    Ok(records)
}

// Compare decimal components numerically without imposing an integer width.
// Version zero has no compatible minor updates.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Version((usize, String), (usize, String));
impl Version {
    fn parse(v: &str) -> Result<Self> {
        fn part(v: &str) -> Result<(usize, String)> {
            if v.is_empty() || !v.bytes().all(|c| c.is_ascii_digit()) {
                return Err(format!("invalid package version component {v:?}"));
            }
            let digits = v.trim_start_matches('0');
            Ok((digits.len(), digits.into()))
        }
        let (a, b) = v.split_once('.').ok_or_else(|| format!("expected major.minor package version, got {v:?}"))?;
        Ok(Self(part(a)?, part(b)?))
    }
    fn accepts(&self, have: &Self) -> bool {
        self == have || (!self.0 .1.is_empty() && self.0 == have.0 && self.1 < have.1)
    }
}

#[derive(Default)]
pub struct Packages {
    pending: Vec<(PathBuf, String, String)>,
    refs: BTreeMap<String, Vec<Call>>,
    pub files: BTreeMap<String, Value>,
    declarations: BTreeMap<String, (String, Version)>,
    digests: BTreeMap<String, Vec<u8>>,
    names: BTreeMap<String, BTreeMap<Version, Vec<String>>>,
    symbols: BTreeMap<PathBuf, (String, Vec<String>)>,
}

impl Packages {
    pub fn interface(&mut self, dir: &Path, id: &str) {
        self.pending.push((dir.to_owned(), "symbol.rnl".into(), id.into()));
    }

    pub fn symbol(&self, dir: &Path, definition: &str, lang: netlist::Lang) -> Result<Option<&str>> {
        let Some((file, names)) = self.symbols.get(dir) else { return Ok(None) };
        if names.len() != 1
            && names
                .iter()
                .filter(|s| *s == definition || (lang == netlist::Lang::Spice && s.eq_ignore_ascii_case(definition)))
                .count()
                != 1
        {
            return Err(format!("{file}: ambiguous symbol for {definition}"));
        }
        Ok(Some(file))
    }

    pub fn references(&mut self, src: &str, root: &Path, path: &str, text: &str, id: &str) -> Result<()> {
        let refs = calls(text, false).map_err(|e| format!("{src}: {e}"))?.refs;
        self.enqueue(src, root, path, refs, id)
    }

    fn enqueue(&mut self, src: &str, root: &Path, path: &str, mut refs: Vec<Call>, id: &str) -> Result<()> {
        for call in &mut refs {
            if let Some(target) = &call.path {
                let rel = netlist::resolve(path, target).map_err(|e| format!("{src}: {target}: {e}"))?;
                call.path = Some(format!("{id}/{rel}"));
                self.pending.push((root.to_owned(), rel, id.into()));
            }
        }
        self.refs.insert(src.to_owned(), refs);
        Ok(())
    }

    pub fn load(&mut self, base: &Path) -> Result<()> {
        while let Some((root, path, id)) = self.pending.pop() {
            let key = format!("{id}/{path}");
            let src = relative(base, &root.join(&path))?;
            if let Some(file) = self.files.get(&key) {
                if file["src"] != src {
                    return Err(format!("conflicting package locations for {key}"));
                }
                continue;
            }
            if self.files.len() >= MAX_FILES {
                return Err("RNL file limit exceeded".into());
            }
            let text = member(&root, &path)?;
            let Records { declaration, refs, symbols } = calls(&text, true).map_err(|e| format!("{src}: {e}"))?;
            let decl = declaration.ok_or_else(|| format!("{src}: missing @PACKAGE in RNL header"))?;
            let version = Version::parse(&decl.version).map_err(|e| format!("{src}: {e}"))?;
            self.declarations.insert(key.clone(), (decl.name.clone(), version.clone()));
            self.names.entry(decl.name).or_default().entry(version).or_default().push(key.clone());
            self.digests.insert(
                key.clone(),
                toa_core::hash::digest(toa_core::hash::Algorithm::Sha256, text.as_bytes())
                    .map_err(|_| "package digest failed")?,
            );
            if path == "symbol.rnl" && !symbols.is_empty() {
                self.symbols.insert(root.clone(), (key.clone(), symbols));
            }
            self.enqueue(&src, &root, &path, refs, &id)?;
            self.files.insert(key, json!({"src":src,"format":"rnl"}));
        }
        Ok(())
    }

    pub fn redirects(&self, file: &mut Value) -> Result<usize> {
        let src = file["src"].as_str().unwrap();
        let Some(refs) = self.refs.get(src) else { return Ok(0) };
        let mut rules = BTreeMap::<&str, BTreeMap<&str, &str>>::new();
        for c in refs {
            let want = if c.version.is_empty() {
                None
            } else {
                Some(Version::parse(&c.version).map_err(|e| format!("{src}: {e}"))?)
            };
            let to = if let Some(path) = &c.path {
                let (name, version) = &self.declarations[path];
                if c.name != *name || want.as_ref().is_some_and(|w| !w.accepts(version)) {
                    return Err(format!("{src}: package {} {} does not match {path} ({name})", c.name, c.version));
                }
                path.as_str()
            } else {
                let Some(versions) = self.names.get(&c.name) else {
                    if c.name.starts_with("rnl-std-") {
                        continue;
                    }
                    return Err(format!("{src}: missing local package {}", c.name));
                };
                let choices = if let Some(w) = want {
                    versions.iter().find(|(v, _)| w.accepts(v))
                } else {
                    versions.last_key_value()
                }
                .ok_or_else(|| format!("{src}: no compatible version for {}", c.name))?
                .1;
                let first = &choices[0];
                if choices.iter().any(|path| self.digests[path] != self.digests[first]) {
                    return Err(format!("{src}: ambiguous named package {}, use an explicit path", c.name));
                }
                first
            };
            let version = if c.version.is_empty() { "*" } else { &c.version };
            if rules.entry(&c.name).or_default().insert(version, to).is_some_and(|prev| prev != to) {
                return Err(format!("{src}: conflicting targets for {}", c.name));
            }
        }
        let count = rules.len();
        for (name, versions) in rules {
            file["redirects"]["package"][name] = json!({"versions":versions});
        }
        Ok(count)
    }
}
