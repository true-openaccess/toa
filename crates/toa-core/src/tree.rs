//! Well-formed object trees (3.1).
//!
//! The rules look only at names, kinds and sizes, never at contents, so the same check runs on a
//! directory read from disk and on a git listing. A listing needs two more checks (3.1): no path
//! twice, and every directory on the way to a path listed as a directory, which is how a git tree
//! member whose name holds a `/` is found.

use std::collections::{BTreeMap, BTreeSet};

use crate::name;
use crate::problem::Problem;

/// The name of the manifest of every object (3.2).
pub const MANIFEST: &str = "toa.yaml";
/// The lineage file at the top of an object (3.4).
pub const HISTORY: &str = "history.json";
/// The text for people at the top of an object (3.5).
pub const README: &str = "README.md";

/// The type file of a prefix, `<prefix>.yaml` at the top of an object (3.5).
pub fn type_file(prefix: &str) -> String {
    format!("{prefix}.yaml")
}

/// The longest name of a file or directory (3.1 item 3). Nothing else of an object is limited
/// in size (3.1 item 6).
pub const MAX_COMPONENT: usize = 64;

/// What a member of a tree is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// A symbolic link, a junction, a submodule, a device: never allowed in an object.
    Other,
}

/// One member of a tree, with its path relative to the object directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub kind: Kind,
    /// Size in bytes; only read for files.
    pub size: u64,
    /// `Some(true)` for a file with the executable bit, `None` where the file system cannot say
    /// (Windows): then the bit is left to the git pass of sealing and the library check (3.1).
    pub executable: Option<bool>,
}

impl Entry {
    pub fn file(path: impl Into<String>, size: u64) -> Self {
        Entry { path: path.into(), kind: Kind::File, size, executable: Some(false) }
    }

    pub fn dir(path: impl Into<String>) -> Self {
        Entry { path: path.into(), kind: Kind::Dir, size: 0, executable: Some(false) }
    }
}

/// Where the entries come from: a listing gets the two extra checks of 3.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    FileSystem,
    Listing,
}

const RESERVED_WINDOWS: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Why a single name breaks 3.1 item 3, or `None` when it is fine. `leading_dot` allows the
/// names outside objects that may start with a dot (6.2), such as `.gitattributes`.
pub fn component_problem(name: &str, leading_dot: bool) -> Option<String> {
    let b = name.as_bytes();
    if b.is_empty() || b.len() > MAX_COMPONENT {
        return Some(format!("a name has 1 to {MAX_COMPONENT} characters"));
    }
    if let Some(c) = b.iter().find(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))) {
        return Some(format!("the character {:?} is not allowed in a name", *c as char));
    }
    let first_ok = b[0].is_ascii_alphanumeric() || b[0] == b'_' || (leading_dot && b[0] == b'.');
    if !first_ok {
        return Some("a name starts with a letter, a digit or an underscore".into());
    }
    if b[b.len() - 1] == b'.' {
        return Some("the name ends with a dot, which a name does not (3.1)".into());
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    if is_windows_device(&stem) {
        return Some(format!("'{stem}' is a reserved name on Windows"));
    }
    None
}

/// Whether a stem (a name up to its first dot, in lower case) is one Windows keeps for a device:
/// `con`, `prn`, `aux`, `nul`, and `com` or `lpt` with one digit, `0` to `9`. One rule for every
/// place a name is judged (review 8, S20).
pub fn is_windows_device(stem: &str) -> bool {
    RESERVED_WINDOWS.contains(&stem)
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

/// Why a path written in a file cannot name a file inside an object or a run directory, or `None`
/// when it can: relative, `/` between levels, and every level a name of 3.1 item 3 (so no `..`,
/// no drive, no device name, no control character). Every path read from a file a tool did not
/// write itself is checked so before it is opened, made or removed (chapter 11).
pub fn rel_path_problem(path: &str) -> Option<String> {
    if path.is_empty() {
        return Some("an empty path".into());
    }
    if path.starts_with('/') || path.contains('\\') || path.as_bytes().get(1) == Some(&b':') {
        return Some(format!("'{}' is not a relative path with '/' between levels", path.escape_debug()));
    }
    for c in path.split('/') {
        if let Some(why) = component_problem(c, false) {
            return Some(format!("'{}': {why}", path.escape_debug()));
        }
    }
    None
}

/// The problems of a set of entries as an object tree (3.1). An empty result means the tree is
/// well-formed. Every problem names the path it is about.
pub fn check(entries: &[Entry], source: Source) -> Vec<Problem> {
    check_object(entries, source, None)
}

/// As [`check`], and with the object's prefix its type file `<prefix>.yaml` is a plain file too
/// (3.1 item 2).
pub(crate) fn check_object(entries: &[Entry], source: Source, prefix: Option<&str>) -> Vec<Problem> {
    let type_file = prefix.map(type_file);
    let mut problems = Vec::new();
    let mut err = |code, path: &str, msg: String| problems.push(Problem::error(code, "3.1", path, msg));

    let mut seen = BTreeSet::new();
    let mut dirs: BTreeSet<&str> = BTreeSet::new();
    let mut nonempty: BTreeSet<&str> = BTreeSet::new();
    // per directory: lowercased name -> first spelling, for item 4
    let mut folded: BTreeMap<(&str, String), &str> = BTreeMap::new();
    let mut has_manifest = false;

    for e in entries {
        let path = e.path.as_str();
        if !seen.insert(path) {
            err("E_TREE_DUPLICATE_PATH", path, "the path is listed twice".into());
            continue;
        }
        if path.is_empty() || path.split('/').any(str::is_empty) {
            err("E_TREE_NAME", path, "the path has an empty level, which a path does not have (3.1)".into());
            continue;
        }
        let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
        nonempty.insert(parent);

        // item 3 and item 5, on the last level; the levels above are their own entries
        if let Some(why) = component_problem(leaf, false) {
            err("E_TREE_NAME", path, why);
        }
        if matches!(name::form(leaf), name::Form::Object | name::Form::Draft | name::Form::Reserved) {
            err("E_TREE_NESTED_OBJECT", path, "a name inside an object is an object name or a draft name".into());
        }
        // item 4
        let key = (parent, leaf.to_ascii_lowercase());
        if let Some(other) = folded.get(&key) {
            err("E_TREE_CASE", path, format!("'{leaf}' and '{other}' differ only in case"));
        } else {
            folded.insert(key, leaf);
        }

        match e.kind {
            Kind::Dir => {
                dirs.insert(path);
            }
            Kind::File => {
                if e.executable == Some(true) {
                    err(
                        "E_TREE_EXECUTABLE",
                        path,
                        format!(
                            "the file has the executable bit, which a file in an object does not have (3.1): clear it \
                             with chmod a-x {path}, in git also with git update-index --chmod=-x {path} (files \
                             copied from Windows, by tar for example, often have it, a script that starts with #! in \
                             particular)"
                        ),
                    );
                }
                if path == MANIFEST {
                    has_manifest = true;
                }
            }
            Kind::Other => {
                err("E_TREE_KIND", path, "only plain files and directories are allowed in an object".into());
            }
        }
        // item 2: the files with a fixed meaning at the top are plain files
        if (path == MANIFEST || path == HISTORY || type_file.as_deref() == Some(path)) && e.kind != Kind::File {
            err("E_TREE_KIND", path, format!("'{path}' at the top of an object is a plain file"));
        }
    }

    if !has_manifest {
        err("E_TREE_NO_MANIFEST", "", format!("an object has a '{MANIFEST}' at its top"));
    }
    for d in &dirs {
        if !nonempty.contains(d) {
            err("E_TREE_EMPTY_DIR", d, "the directory is empty: an object has no empty directories (3.1)".into());
        }
    }
    if source == Source::Listing {
        for e in entries {
            let mut p = e.path.as_str();
            while let Some((parent, _)) = p.rsplit_once('/') {
                if !dirs.contains(parent) {
                    err(
                        "E_TREE_UNLISTED_DIR",
                        &e.path,
                        format!("'{parent}' is not listed as a directory: a member's name may hold a '/'"),
                    );
                    break;
                }
                p = parent;
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(entries: &[Entry], source: Source) -> Vec<String> {
        check(entries, source).into_iter().map(|p| p.code.to_string()).collect()
    }

    /// A message says what is wrong with the file it names, then the rule: never the rule alone,
    /// which reads as the opposite of what was found.
    #[test]
    fn messages_say_what_was_found() {
        let mut x = Entry::file("run.sh", 5);
        x.executable = Some(true);
        let e = [Entry::file("toa.yaml", 20), x, Entry::dir("empty")];
        let ps = check(&e, Source::FileSystem);
        let msg = |c: &str| ps.iter().find(|p| p.code == c).map(|p| p.message.clone()).unwrap_or_default();
        assert!(msg("E_TREE_EXECUTABLE").starts_with("the file has the executable bit"), "{ps:?}");
        assert!(msg("E_TREE_EXECUTABLE").contains("chmod a-x"));
        assert!(msg("E_TREE_EMPTY_DIR").starts_with("the directory is empty"), "{ps:?}");
        assert!(component_problem("x.", false).is_some_and(|m| m.starts_with("the name ends with a dot")));
        let m = crate::manifest::parse(b"toa: 1\r\n").unwrap_err();
        assert!(m[0].message.starts_with("the manifest has a CR"), "{m:?}");
    }

    #[test]
    fn a_small_object_is_well_formed() {
        let e = [Entry::file("toa.yaml", 20), Entry::dir("net"), Entry::file("net/a.scs", 10)];
        assert!(check(&e, Source::FileSystem).is_empty());
        assert!(check(&e, Source::Listing).is_empty());
    }

    #[test]
    fn names() {
        assert!(component_problem("aux.scs", false).is_some());
        assert!(component_problem("AUX", false).is_some());
        assert!(component_problem("com1.txt", false).is_some());
        assert!(component_problem("com10", false).is_none());
        assert!(component_problem("auxiliary.scs", false).is_none());
        assert!(component_problem(".gitignore", false).is_some());
        assert!(component_problem(".gitignore", true).is_none());
        assert!(component_problem("a.", false).is_some());
        assert!(component_problem("a b", false).is_some());
        assert!(component_problem("_x", false).is_none());
        assert!(component_problem(&"a".repeat(65), false).is_some());
    }

    #[test]
    fn problems_found() {
        let e = [Entry::file("toa.yaml", 1), Entry::file("README.md", 1), Entry::file("readme.md", 1)];
        assert_eq!(codes(&e, Source::FileSystem), ["E_TREE_CASE"]);
        let e = [Entry::file("toa.yaml", 1), Entry::dir("empty")];
        assert_eq!(codes(&e, Source::FileSystem), ["E_TREE_EMPTY_DIR"]);
        let e = [Entry::file("toa.yaml", 1), Entry::file("a/b", 1)];
        assert_eq!(codes(&e, Source::Listing), ["E_TREE_UNLISTED_DIR"]);
        assert!(codes(&e, Source::FileSystem).is_empty());
        let e = [Entry::file("README.md", 1)];
        assert_eq!(codes(&e, Source::FileSystem), ["E_TREE_NO_MANIFEST"]);
        let e = [Entry::file("toa.yaml", 1), Entry::dir("imp_draft-x"), Entry::file("imp_draft-x/a", 1)];
        assert_eq!(codes(&e, Source::FileSystem), ["E_TREE_NESTED_OBJECT"]);
        let mut x = Entry::file("run.sh", 1);
        x.executable = Some(true);
        assert_eq!(codes(&[Entry::file("toa.yaml", 1), x], Source::FileSystem), ["E_TREE_EXECUTABLE"]);
        // no limit on depth, length, count or size (3.1 item 6)
        let deep = "a/b/c/d/e/f/g/h.txt";
        let mut e = vec![Entry::file("toa.yaml", 1), Entry::file(deep, 1 << 30)];
        for d in ["a", "a/b", "a/b/c", "a/b/c/d", "a/b/c/d/e", "a/b/c/d/e/f", "a/b/c/d/e/f/g"] {
            e.push(Entry::dir(d));
        }
        assert!(codes(&e, Source::Listing).is_empty());
        // the type file is a plain file
        let e = [Entry::file("toa.yaml", 1), Entry::dir("ckt.yaml"), Entry::file("ckt.yaml/x", 1)];
        assert_eq!(check_object(&e, Source::Listing, Some("ckt")).len(), 1);
    }
}
