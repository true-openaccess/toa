//! An object as a whole: its manifest's ten fields (3.2), its dependencies and references (3.3),
//! and verifying a set of files against an object name (7.4).

use crate::draft::Named;
use crate::hash::{self, Algorithm};
use crate::manifest::{self, Node, Value};
use crate::name::{self, Form};
use crate::problem::Problem;
use crate::spdx;
use crate::tree::{self, Entry, Source};

/// The format of manifests this tool writes and knows, the value of `toa` (3.2.4).
pub const FORMAT: i64 = 1;

/// The ten fields of a manifest (3.2.1).
pub const FIELDS: [&str; 10] =
    ["toa", "type", "title", "description", "tags", "author", "license", "base", "dependencies", "references"];

/// The columns of `dependencies` and `references` that 0.2 defines (3.3.1).
pub const COLUMNS: [&str; 2] = ["toa", "file"];

/// An item of the column `toa`: an object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectItem {
    pub name: String,
    pub note: Option<String>,
}

/// An item of the column `file`: a file outside objects (3.3.1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileItem {
    pub file: String,
    pub matches: Vec<String>,
    pub sha256: Option<String>,
    pub note: Option<String>,
}

/// `dependencies` or `references` as read, leniently: items of the wrong shape are left out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Relations {
    pub toa: Vec<ObjectItem>,
    pub file: Vec<FileItem>,
    /// Columns this tool does not know, by name (3.3.1).
    pub other: Vec<String>,
}

impl Relations {
    /// The object names of the column `toa`.
    pub fn objects(&self) -> Vec<String> {
        self.toa.iter().map(|o| o.name.clone()).collect()
    }
}

fn str_of(n: Option<&Node>) -> Option<String> {
    n.and_then(Node::as_str).map(str::to_string)
}

/// Read `dependencies` or `references` of a manifest, leniently (3.3.1): extra keys of an item
/// are ignored, and so are items of the wrong shape; unknown columns are kept by name.
pub fn relations(root: &Node, field: &str) -> Relations {
    let mut r = Relations::default();
    let Some(cols) = root.get(field).and_then(Node::as_map) else { return r };
    for (k, v) in cols {
        match k.text.as_str() {
            "toa" => {
                for it in v.as_seq().unwrap_or(&[]) {
                    let (name, note) = match &it.value {
                        Value::Str(s) => (Some(s.clone()), None),
                        Value::Map(_) => (str_of(it.get("object")), str_of(it.get("note"))),
                        _ => (None, None),
                    };
                    if let Some(name) = name {
                        r.toa.push(ObjectItem { name, note });
                    }
                }
            }
            "file" => {
                for it in v.as_seq().unwrap_or(&[]) {
                    match &it.value {
                        Value::Str(s) => r.file.push(FileItem { file: s.clone(), ..Default::default() }),
                        Value::Map(_) => {
                            let Some(file) = str_of(it.get("file")) else { continue };
                            let matches = it
                                .get("match")
                                .and_then(Node::as_seq)
                                .map(|m| m.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                                .unwrap_or_default();
                            r.file.push(FileItem {
                                file,
                                matches,
                                sha256: str_of(it.get("sha256")),
                                note: str_of(it.get("note")),
                            });
                        }
                        _ => {}
                    }
                }
            }
            other => r.other.push(other.to_string()),
        }
    }
    r
}

/// The `dependencies` of a manifest.
pub fn dependencies(root: &Node) -> Relations {
    relations(root, "dependencies")
}

/// The `references` of a manifest.
pub fn references(root: &Node) -> Relations {
    relations(root, "references")
}

/// The `base` of a manifest, when it is a string.
pub fn base(root: &Node) -> Option<String> {
    str_of(root.get("base"))
}

/// The places of a manifest that name objects (2.4): `base`, and the items of `dependencies.toa`
/// and `references.toa` (the string, or `object` of a mapping).
pub fn naming(root: &Node) -> Vec<Named> {
    let mut out = Vec::new();
    if let Some(b) = root.get("base") {
        if let Value::Str(s) = &b.value {
            out.push(Named { path: "base".into(), text: s.clone(), span: b.span });
        }
    }
    for field in ["dependencies", "references"] {
        let Some(items) = root.get(field).and_then(|f| f.get("toa")).and_then(Node::as_seq) else { continue };
        for (i, it) in items.iter().enumerate() {
            let (node, path) = match &it.value {
                Value::Map(_) => (it.get("object"), format!("{field}/toa/{i}/object")),
                _ => (Some(it), format!("{field}/toa/{i}")),
            };
            if let Some(n) = node {
                if let Value::Str(s) = &n.value {
                    out.push(Named { path, text: s.clone(), span: n.span });
                }
            }
        }
    }
    out
}

/// How strictly a manifest is checked (3.2.4): at sealing, fields and columns beyond those of the
/// standard are errors, and draft names may stand where objects are named; on reading they are
/// ignored and kept, and every name is an object name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strictness {
    Sealing,
    Reading,
}

fn err(code: &'static str, section: &'static str, at: &str, msg: impl Into<String>) -> Problem {
    Problem::error(code, section, format!("toa.yaml:{at}"), msg)
}

fn warn(code: &'static str, section: &'static str, at: &str, msg: impl Into<String>) -> Problem {
    Problem::warning(code, section, format!("toa.yaml:{at}"), msg)
}

/// Whether a file of an object is a license text (3.2.2): at the object's top, its name starts
/// with `LICENSE`. One deeper is a file like any other.
pub fn is_license_file(path: &str) -> bool {
    !path.contains('/') && path.starts_with("LICENSE")
}

/// The fields of a manifest (3.2, 3.3). `prefix` is the prefix of the object's name or draft name;
/// `files` the paths of its files, for the license texts of `LicenseRef-` (3.2.2).
pub fn check_manifest(prefix: &str, root: &Node, files: &[&str], how: Strictness) -> Vec<Problem> {
    let mut out = Vec::new();
    let sealing = how == Strictness::Sealing;
    // toa (3.2.4)
    match root.get("toa").map(|n| &n.value) {
        Some(Value::Int(FORMAT)) => {}
        Some(Value::Int(n)) if *n > FORMAT && !sealing => out.push(warn(
            "W_FORMAT_NEWER",
            "3.2.4",
            "toa",
            format!(
                "toa: {n} is newer than this tool knows ({FORMAT}): the object may use what the tool does not know"
            ),
        )),
        Some(Value::Int(n)) if *n > FORMAT => {
            out.push(err("E_FORMAT", "3.2.4", "toa", format!("toa: {n}: this tool seals only format {FORMAT}")))
        }
        Some(_) => out.push(err("E_FORMAT", "3.2.4", "toa", "toa is the integer 1, the format of the manifest")),
        None => out.push(err(
            "E_FORMAT",
            "3.2.4",
            "toa",
            "a manifest has the field toa (toa: 1); without it the directory is not an object of 0.2",
        )),
    }
    // type
    match root.get("type").map(|n| &n.value) {
        Some(Value::Str(s)) if s == prefix => {}
        Some(Value::Str(s)) => {
            out.push(err("E_TYPE_PREFIX", "3.2.1", "type", format!("type '{s}' is not the prefix '{prefix}'")))
        }
        Some(_) => out.push(err("E_TYPE_PREFIX", "3.2.1", "type", "type is a string: the prefix")),
        None => out.push(err("E_FIELD_MISSING", "3.2.1", "type", "type is required")),
    }
    // title
    match root.get("title").map(|n| &n.value) {
        Some(Value::Str(t)) if t.chars().any(|c| c != ' ' && !c.is_control()) => {
            if t.contains('\n') {
                out.push(warn("W_TITLE", "3.2.1", "title", "title should be one short line"));
            }
        }
        Some(_) => out.push(err(
            "E_FIELD",
            "3.2.1",
            "title",
            "title is a string with a character other than a space or control character",
        )),
        None => out.push(err("E_FIELD_MISSING", "3.2.1", "title", "title is required")),
    }
    for f in ["description", "author"] {
        if root.get(f).is_some_and(|n| n.as_str().is_none()) {
            out.push(err("E_FIELD", "3.2.1", f, format!("{f} is a string")));
        }
    }
    if let Some(n) = root.get("tags") {
        match n.as_seq() {
            Some(items) => {
                for (i, it) in items.iter().enumerate() {
                    if it.as_str().is_none_or(str::is_empty) {
                        out.push(err(
                            "E_FIELD",
                            "3.2.1",
                            &format!("tags/{i}"),
                            "tags lists strings, none of them empty",
                        ));
                    }
                }
            }
            None => out.push(err("E_FIELD", "3.2.1", "tags", "tags is a list of strings")),
        }
    }
    // license (3.2.2): what it says is content, which sealing lets pass when forced
    if let Some(n) = root.get("license") {
        match n.as_str() {
            Some(s) => match spdx::parse(s) {
                Ok(expr) => {
                    if !expr.refs.is_empty() && !files.iter().any(|f| is_license_file(f)) {
                        out.push(Problem::content(
                            "E_LICENSE_TEXT",
                            "3.2.2",
                            "toa.yaml:license",
                            format!(
                                "{} needs the license text in a file whose name starts with LICENSE",
                                expr.refs.join(", ")
                            ),
                        ));
                    }
                }
                Err(m) => out.push(Problem::content("E_LICENSE", "3.2.2", "toa.yaml:license", m)),
            },
            None => out.push(err("E_LICENSE", "3.2.2", "license", "license is a string: an SPDX license expression")),
        }
    }
    // base (3.4)
    if let Some(n) = root.get("base") {
        match n.as_str() {
            // never a name of the reserved form (3.2.1)
            Some(s) if name_ok(s, sealing) && name::form(s) != Form::Reserved => {
                if name::prefix_of(s) != Some(prefix) {
                    out.push(warn(
                        "W_BASE_PREFIX",
                        "3.4",
                        "base",
                        format!("{s} is not of the type '{prefix}': base should name an object of the same prefix"),
                    ));
                }
            }
            _ => out.push(err("E_FIELD", "3.4", "base", "base is one object name, not of the reserved form")),
        }
    }
    // dependencies and references (3.3)
    for field in ["dependencies", "references"] {
        if let Some(n) = root.get(field) {
            check_relations(field, n, sealing, &mut out);
        }
    }
    // a draft name is written only where objects are named (2.4), in a draft and in an object
    out.extend(crate::draft::drafts_outside(root, &naming(root), "toa.yaml"));
    // fields beyond the ten (3.2.4)
    if let Some(entries) = root.as_map() {
        for (k, _) in entries {
            if !FIELDS.contains(&k.text.as_str()) && sealing {
                out.push(err(
                    "E_FIELD_UNKNOWN",
                    "3.2.4",
                    &k.text,
                    format!("'{}' is not one of the ten fields of a manifest (business information goes into the type file)", k.text),
                ));
            }
        }
    }
    // reading an object: a check of content, which sealing lets pass when forced, is a warning;
    // an object sealed with -f stays valid for verifying, finding, fetching and deriving (3.5)
    if !sealing {
        for p in out.iter_mut().filter(|p| p.forceable && p.level == crate::problem::Level::Error) {
            p.level = crate::problem::Level::Warning;
        }
    }
    out
}

/// A file name of `dependencies.file` (3.3.1): not empty, `.` or `..`; no `/`, `\` or `"`; no
/// control character (U+0000 to U+001F, U+007F to U+009F), U+2028, U+2029 or U+FEFF.
pub(crate) fn file_name_ok(f: &str) -> bool {
    !f.is_empty()
        && f != "."
        && f != ".."
        && !f.contains(['/', '\\', '"'])
        && !f.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'))
}

/// A name where objects are named: an object name, the reserved form, or (in a draft) a draft name.
fn name_ok(s: &str, sealing: bool) -> bool {
    match name::form(s) {
        Form::Object | Form::Reserved => true,
        Form::Draft => sealing,
        _ => false,
    }
}

fn is_column(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_lowercase())
}

fn check_relations(field: &str, n: &Node, sealing: bool, out: &mut Vec<Problem>) {
    let Some(cols) = n.as_map() else {
        out.push(err("E_RELATIONS", "3.3.1", field, format!("{field} is a mapping of columns, such as toa and file")));
        return;
    };
    for (k, v) in cols {
        let at = format!("{field}/{}", k.text);
        match k.text.as_str() {
            "toa" => {
                let Some(items) = v.as_seq() else {
                    out.push(err("E_RELATIONS", "3.3.1", &at, "the column toa is a list"));
                    continue;
                };
                let mut seen: Vec<&str> = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let here = format!("{at}/{i}");
                    let name = match &it.value {
                        Value::Str(s) => Some(s.as_str()),
                        Value::Map(_) => {
                            if it.get("note").is_some_and(|x| x.as_str().is_none()) {
                                out.push(err("E_RELATIONS", "3.3.1", &format!("{here}/note"), "note is a string"));
                            }
                            match it.get("object") {
                                Some(o) => o.as_str(),
                                None => {
                                    out.push(err(
                                        "E_RELATIONS",
                                        "3.3.1",
                                        &here,
                                        "an item that is a mapping has object",
                                    ));
                                    continue;
                                }
                            }
                        }
                        _ => None,
                    };
                    match name {
                        Some(s) if name_ok(s, sealing) => {
                            if seen.contains(&s) {
                                out.push(err("E_RELATIONS", "3.3.1", &here, format!("{s} is listed twice")));
                            }
                            seen.push(s);
                            if name::is_reserved(s) {
                                out.push(warn(
                                    "W_RESERVED_NAME",
                                    "3.3.1",
                                    &here,
                                    format!("{s} has the reserved form: an object this tool cannot fetch"),
                                ));
                            }
                        }
                        _ => out.push(err("E_RELATIONS", "3.3.1", &here, "an item of toa is an object name")),
                    }
                }
            }
            "file" => {
                let Some(items) = v.as_seq() else {
                    out.push(err("E_RELATIONS", "3.3.1", &at, "the column file is a list"));
                    continue;
                };
                let mut seen: Vec<String> = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let here = format!("{at}/{i}");
                    let (file, has_check) = match &it.value {
                        Value::Str(s) => (Some(s.clone()), false),
                        Value::Map(_) => {
                            if let Some(m) = it.get("match") {
                                let ok = m.as_seq().is_some_and(|v| {
                                    !v.is_empty() && v.iter().all(|x| x.as_str().is_some_and(|s| !s.is_empty()))
                                });
                                if !ok {
                                    out.push(err(
                                        "E_RELATIONS",
                                        "3.3.1",
                                        &format!("{here}/match"),
                                        "match is a list of one or more strings, none empty",
                                    ));
                                }
                            }
                            if let Some(h) = it.get("sha256") {
                                let ok = h.as_str().is_some_and(is_sha256);
                                if !ok {
                                    out.push(err(
                                        "E_RELATIONS",
                                        "3.3.1",
                                        &format!("{here}/sha256"),
                                        "sha256 is 64 lowercase hexadecimal digits",
                                    ));
                                }
                            }
                            if it.get("note").is_some_and(|x| x.as_str().is_none()) {
                                out.push(err("E_RELATIONS", "3.3.1", &format!("{here}/note"), "note is a string"));
                            }
                            let file = match it.get("file") {
                                Some(f) => f.as_str().map(str::to_string),
                                None => {
                                    out.push(err("E_RELATIONS", "3.3.1", &here, "an item that is a mapping has file"));
                                    continue;
                                }
                            };
                            (file, it.get("match").is_some() || it.get("sha256").is_some())
                        }
                        _ => (None, false),
                    };
                    match file {
                        Some(f) if file_name_ok(&f) => {
                            if seen.contains(&f) {
                                out.push(err("E_RELATIONS", "3.3.1", &here, format!("{f} is listed twice")));
                            }
                            if field == "dependencies" && !has_check {
                                out.push(warn(
                                    "W_FILE_UNCHECKED",
                                    "3.3.1",
                                    &here,
                                    format!("{f} has neither match nor sha256: only its name can be checked"),
                                ));
                            }
                            seen.push(f);
                        }
                        _ => out.push(err(
                            "E_RELATIONS",
                            "3.3.1",
                            &here,
                            "an item of file is a file name: not . or .., without '/', '\\' and '\"', and without control characters",
                        )),
                    }
                }
            }
            other if sealing => out.push(err(
                "E_COLUMN_UNKNOWN",
                "3.3.1",
                &at,
                if is_column(other) {
                    format!("the column '{other}' is not one this tool knows; it seals only what it knows")
                } else {
                    format!("'{other}' is not a column: a lowercase English word")
                },
            )),
            other if field == "dependencies" => out.push(warn(
                "W_COLUMN_UNKNOWN",
                "3.3.1",
                &at,
                format!("this object needs something more ('{other}'): the tool cannot tell whether it is all there"),
            )),
            _ => {}
        }
    }
}

/// 64 lowercase hexadecimal digits.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// The result of verifying a set of files.
#[derive(Debug, Clone)]
pub struct Verified {
    /// The hash of the files, when the tree is well-formed and the hash could be computed.
    pub hash: Option<String>,
    /// The manifest, when it could be read.
    pub manifest: Option<Node>,
    pub problems: Vec<Problem>,
}

/// Verify from the files (7.4): the tree is well-formed (3.1), the manifest is written by the
/// rules with valid fields (3.2, 3.3), `type` is the prefix, the type file (if any) is written by
/// the rules (3.5), and the hash is the hash in `name` when `name` is an object name. `name` may
/// also be a draft name, which skips the last test and lets draft names stand where objects are
/// named. `files` are paths and bytes; `dirs` the directories, so that empty ones are seen.
pub fn verify_files(name: &str, files: &[(&str, &[u8])], dirs: &[&str], executable: &[&str]) -> Verified {
    let members: Vec<Member> = files
        .iter()
        .map(|(p, b)| Member {
            path: p,
            size: b.len() as u64,
            id: hash::blob_id(Algorithm::Sha1, b).ok(),
            executable: executable.contains(p),
            bytes: Some(b),
        })
        .collect();
    verify_members(name, &members, dirs)
}

/// A file of an object as [`verify_members`] needs it: its path, size and git blob id (SHA-1;
/// `None` when it could not be computed), whether it has the executable bit, and its bytes when
/// they are read: those of the manifest and the type file are needed, the others are not.
#[derive(Debug, Clone)]
pub struct Member<'a> {
    pub path: &'a str,
    pub size: u64,
    pub id: Option<Vec<u8>>,
    pub executable: bool,
    pub bytes: Option<&'a [u8]>,
}

/// [`verify_files`] from the ids of the files, so that a file need not be held in memory to be
/// verified (7.6, "Implementation"): only the manifest and the type file are read.
pub fn verify_members(name: &str, files: &[Member], dirs: &[&str]) -> Verified {
    let mut problems = Vec::new();
    let Some(prefix) = name::prefix_of(name).filter(|_| !name::is_reserved(name)) else {
        problems.push(Problem::error("E_NAME", "2.1", name, "not an object name or a draft name"));
        return Verified { hash: None, manifest: None, problems };
    };
    let mut entries: Vec<Entry> = dirs.iter().map(|d| Entry::dir(*d)).collect();
    for f in files {
        let mut e = Entry::file(f.path, f.size);
        e.executable = Some(f.executable);
        entries.push(e);
    }
    problems.extend(tree::check_object(&entries, Source::FileSystem, Some(prefix)));
    let well_formed = problems.is_empty();

    let manifest =
        files.iter().find(|f| f.path == tree::MANIFEST).and_then(|f| f.bytes).and_then(|b| match manifest::parse(b) {
            Ok(n) => Some(n),
            Err(ps) => {
                problems.extend(ps);
                None
            }
        });
    let how = if name::is_draft_name(name) { Strictness::Sealing } else { Strictness::Reading };
    if let Some(m) = &manifest {
        let paths: Vec<&str> = files.iter().map(|f| f.path).collect();
        problems.extend(check_manifest(prefix, m, &paths, how));
    }
    let tf = tree::type_file(prefix);
    if let Some(b) = files.iter().find(|f| f.path == tf).and_then(|f| f.bytes) {
        if let Err(ps) = manifest::parse_as(b, &tf) {
            problems.extend(ps);
        }
    }

    // the hash exists only for a well-formed tree (2.2)
    let hash = if well_formed {
        let mut dir = hash::Dir::new();
        let mut failed = None;
        for f in files {
            match &f.id {
                Some(id) => {
                    if let Err(e) = dir.insert_file(f.path, id.clone()) {
                        failed = Some(e.to_string());
                    }
                }
                None => failed = Some(format!("{}: the id of the file could not be computed", f.path)),
            }
        }
        match failed.map(Err).unwrap_or_else(|| dir.id(Algorithm::Sha1).map_err(|e| e.to_string())) {
            Ok(id) => Some(hash::hex(&id)),
            Err(e) => {
                problems.push(Problem::error("E_HASH", "2.2", "", e));
                None
            }
        }
    } else {
        None
    };
    if let (Some(h), Some((_, want))) = (&hash, name::split(name)) {
        if h != want {
            problems.push(Problem::error(
                "E_NAME_MISMATCH",
                "7.4",
                "",
                format!("the files hash to {h}, not to the hash in the name"),
            ));
        }
    }
    Verified { hash, manifest, problems }
}

#[cfg(test)]
mod tests {
    use super::*;

    const I: &str = "ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5";
    const C: &str = "ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1";

    fn codes(prefix: &str, text: &str, how: Strictness) -> Vec<&'static str> {
        let root = manifest::parse(text.as_bytes()).unwrap();
        check_manifest(prefix, &root, &["toa.yaml"], how).into_iter().map(|p| p.code).collect()
    }

    #[test]
    fn the_ten_fields() {
        let ok = format!(
            "toa: 1\ntype: ckt\ntitle: A comparator\nlicense: MIT\nbase: {C}\ndependencies:\n  toa:\n  - {I}\n  - {{object: {C}, note: x}}\n  file:\n  - {{file: dev.spice, match: ['v1']}}\nreferences:\n  file:\n  - paper.pdf\n"
        );
        assert!(codes("ckt", &ok, Strictness::Reading).is_empty(), "{:?}", codes("ckt", &ok, Strictness::Reading));
        assert_eq!(codes("ckt", "type: ckt\ntitle: x\n", Strictness::Reading), ["E_FORMAT"]);
        assert_eq!(codes("ckt", "toa: 1\ntype: ifc\ntitle: x\n", Strictness::Reading), ["E_TYPE_PREFIX"]);
        assert_eq!(codes("ckt", "toa: 1\ntype: ckt\n", Strictness::Reading), ["E_FIELD_MISSING"]);
        // fields and columns beyond: errors at sealing, ignored on reading
        let extra = "toa: 1\ntype: ckt\ntitle: x\nname: z\ndependencies:\n  env: [a]\n";
        assert_eq!(codes("ckt", extra, Strictness::Sealing), ["E_COLUMN_UNKNOWN", "E_FIELD_UNKNOWN"]);
        assert_eq!(codes("ckt", extra, Strictness::Reading), ["W_COLUMN_UNKNOWN"]);
        // a newer format is read with a warning
        assert_eq!(codes("ckt", "toa: 2\ntype: ckt\ntitle: x\n", Strictness::Reading), ["W_FORMAT_NEWER"]);
        // a file dependency without match or sha256
        let f = "toa: 1\ntype: ckt\ntitle: x\ndependencies:\n  file: [a.spice]\n";
        assert_eq!(codes("ckt", f, Strictness::Reading), ["W_FILE_UNCHECKED"]);
        // twice, a path, a draft name in an object
        let bad =
            format!("toa: 1\ntype: ckt\ntitle: x\ndependencies:\n  toa: [{I}, {I}, ifc_draft-a]\n  file: [a/b]\n");
        assert_eq!(codes("ckt", &bad, Strictness::Reading), ["E_RELATIONS", "E_RELATIONS", "E_RELATIONS"]);
        assert_eq!(codes("ckt", &bad, Strictness::Sealing), ["E_RELATIONS", "E_RELATIONS"]);
        // an empty tag, a reserved base, file names the definitions refuse (3.2.1, 3.3.1)
        assert_eq!(codes("doc", "toa: 1\ntype: doc\ntitle: x\ntags: ['']\n", Strictness::Reading), ["E_FIELD"]);
        let reserved = format!("doc_{}", "a".repeat(64));
        assert_eq!(
            codes("doc", &format!("toa: 1\ntype: doc\ntitle: x\nbase: {reserved}\n"), Strictness::Reading),
            ["E_FIELD"]
        );
        let draft_base = "toa: 1\ntype: doc\ntitle: x\nbase: doc_draft-parent\n";
        assert!(codes("doc", draft_base, Strictness::Sealing).is_empty());
        assert_eq!(codes("doc", draft_base, Strictness::Reading), ["E_FIELD"]);
        for f in ["'.'", "'..'", "'a\"b'", "\"a\\tb\""] {
            let m = format!("toa: 1\ntype: ckt\ntitle: x\ndependencies:\n  file: [{f}]\n");
            assert_eq!(codes("ckt", &m, Strictness::Reading), ["E_RELATIONS"], "{f}");
        }
        // LicenseRef- without its text: forceable
        let root = manifest::parse(b"toa: 1\ntype: doc\ntitle: x\nlicense: LicenseRef-mine\n").unwrap();
        let p = check_manifest("doc", &root, &["toa.yaml"], Strictness::Sealing);
        assert!(p.len() == 1 && p[0].forceable, "{p:?}");
        assert!(check_manifest("doc", &root, &["toa.yaml", "LICENSE.mine"], Strictness::Sealing).is_empty());
        // only at the object's top (3.2.2): one deeper is no licence text
        assert_eq!(check_manifest("doc", &root, &["toa.yaml", "docs/LICENSE.mine"], Strictness::Sealing).len(), 1);
    }

    #[test]
    fn naming_places() {
        let text = format!("toa: 1\nbase: ckt_draft-a\ndependencies:\n  toa:\n  - {I}\n  - {{object: ckt_draft-b}}\nreferences:\n  toa: [{C}]\n  file: [x.pdf]\n");
        let root = manifest::parse(text.as_bytes()).unwrap();
        let paths: Vec<String> = naming(&root).into_iter().map(|n| n.path).collect();
        assert_eq!(paths, ["base", "dependencies/toa/0", "dependencies/toa/1/object", "references/toa/0"]);
        assert_eq!(dependencies(&root).objects(), [I, "ckt_draft-b"]);
        assert_eq!(references(&root).file[0].file, "x.pdf");
    }

    #[test]
    fn the_vector_of_2_3() {
        let files: [(&str, &[u8]); 2] = [("toa.yaml", b"toa: 1\ntype: doc\ntitle: Hello\n"), ("README.md", b"hello\n")];
        let v = verify_files("doc_423d2049b4789ceddf09078513c8b3edbedfc267", &files, &[], &[]);
        assert!(v.problems.is_empty(), "{:?}", v.problems);
        assert_eq!(v.hash.as_deref(), Some("423d2049b4789ceddf09078513c8b3edbedfc267"));
    }
}
