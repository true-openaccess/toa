//! The standard TOA types (chapters 12 to 20): their type files (3.5), the places of a type
//! file that name objects (2.4), the files an object of the type has (3.5), and the type checks
//! at sealing.
//!
//! Pure computation, like `toa-core`: the object's files and the objects it names are handed in.
//! A prefix not registered here is no error: such an object is checked by the common rules only
//! (chapter 9).
//!
//! Every problem is of one of four natures (the spec line's notes, 3.26): structure, format and
//! relations are errors; what a file says (content) is an error that sealing lets pass with `-f`
//! ([`Problem::content`]); files beyond those of the type specification are such errors too (3.5).

mod adp;
mod ckt;
pub mod definitions;
mod doc;
pub mod evd;
mod frozen;
mod ifc;
pub mod lay;
pub mod mc;
pub mod netlist;
pub mod places;
pub mod readable;
mod tbn;
pub mod templates;
mod tpl;
mod v;

pub use ckt::{models_defined, netlist_files};
pub use definitions::{definition, definition_text};
pub use evd::FORMATS;
pub use ifc::{defines_symbol, symbol_names};
pub use lay::lay_unchecked;
pub use tbn::{METHODS, MODES, RESULTS, SAMPLINGS};
pub use tpl::{expand, Test};

use toa_core::manifest::{Node, Value};
use toa_core::object::{self, Relations};
use toa_core::{name, tree, Problem};

// ------------------------------------------------------------------ the register (chapter 9)

/// Module definition (chapter 12).
pub const IFC: &str = "ifc";
/// Circuit netlist (chapter 13).
pub const CKT: &str = "ckt";
/// Testbench (chapter 14).
pub const TBN: &str = "tbn";
/// Test plan (chapter 15).
pub const TPL: &str = "tpl";
/// Evidence record (chapter 16).
pub const EVD: &str = "evd";
/// Adapter (chapter 17).
pub const ADP: &str = "adp";
/// Document (chapter 18).
pub const DOC: &str = "doc";
/// Frozen library (chapter 19).
pub const LIB: &str = "lib";
/// Layout (chapter 20).
pub const LAY: &str = "lay";

/// The types this crate knows: the standard types, in the order of the table of chapter 9.
pub const KNOWN: &[&str] = &[IFC, CKT, TBN, TPL, EVD, ADP, DOC, LIB, LAY];

pub fn is_known(prefix: &str) -> bool {
    KNOWN.contains(&prefix)
}

/// The forms of a circuit netlist the type specification names (13.2). Others may be used and
/// are shown as they are.
pub const FORMS: &[&str] = &["ideal", "va", "transistor", "passive", "gates", "composition", "mixed"];

/// The kind of evidence record of a simulation (16.2).
pub const SIM: &str = "sim";
/// The kind of evidence record of a Monte Carlo simulation (16.3).
pub const MC: &str = "mc";

/// What the checks of a type need of other objects, when they can be found. A check that needs
/// an object that cannot be found is skipped, never failed ("when the objects can be found").
pub trait Lookup {
    /// The manifest of a named object.
    fn manifest(&self, name: &str) -> Option<Node>;
    /// The type file `<prefix>.yaml` of a named object.
    fn type_file(&self, name: &str) -> Option<Node>;
    /// Optional object name and physical identity of a check-time external slot.
    fn lay_mount(&self, _slot: &str) -> Option<(Option<String>, String)> {
        None
    }
    /// Read a module from a mounted directory without object metadata.
    fn lay_mounted_file(&self, _slot: &str, _path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    /// Physical source directory identity, in the same namespace as ExternalFile::root.
    /// None as the argument denotes the object under check.
    fn lay_source_root(&self, _name: Option<&str>) -> Option<String> {
        None
    }

    /// Read an external layout dependency's representative file, or a module relative to its
    /// physical parent directory. The result includes the physical path relative to that directory.
    /// An unmapped dependency is Ok(None). A mapped file that cannot be read returns Err.
    /// The owner is None for the object under check.
    fn lay_external_file(
        &self,
        _owner: Option<&str>,
        _dependency: &str,
        _path: Option<&str>,
    ) -> Result<Option<lay::ExternalFile>, String> {
        Ok(None)
    }

    /// Read a layout module from another object. Return an error when the object is available
    /// and the exact source path is known to be missing. Ok(None) means it could not be checked.
    fn lay_source_file(&self, name: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.file(name, path))
    }

    /// A file of a named object, such as the `symbol.rnl` of a module definition (13.4 item 9).
    fn file(&self, _name: &str, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

/// No other object can be found.
pub struct Nothing;

impl Lookup for Nothing {
    fn manifest(&self, _: &str) -> Option<Node> {
        None
    }
    fn type_file(&self, _: &str) -> Option<Node> {
        None
    }
}

/// One object to check: its manifest, its type file when it has one, and its files (path relative
/// to its top, `/` between levels, and bytes).
pub struct Object<'a> {
    pub manifest: &'a Node,
    pub type_file: Option<&'a Node>,
    pub files: &'a [(String, Vec<u8>)],
}

impl Object<'_> {
    pub(crate) fn has(&self, path: &str) -> bool {
        self.files.iter().any(|(p, _)| p == path)
    }
    pub(crate) fn bytes(&self, path: &str) -> Option<&[u8]> {
        self.files.iter().find(|(p, _)| p == path).map(|(_, b)| b.as_slice())
    }
    pub(crate) fn dependencies(&self) -> Relations {
        object::dependencies(self.manifest)
    }
    pub(crate) fn references(&self) -> Relations {
        object::references(self.manifest)
    }
}

/// Whether a type has a type file: always, never (`doc`), or may (`lib`); `None` for a type not
/// known here.
pub fn type_file_kind(prefix: &str) -> Option<TypeFile> {
    match prefix {
        IFC | CKT | TBN | TPL | EVD | ADP | LAY => Some(TypeFile::Required),
        DOC => Some(TypeFile::None),
        LIB => Some(TypeFile::Optional),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeFile {
    Required,
    Optional,
    None,
}

/// What is checked: a draft, as sealing will check it, or a sealed object, read as readers read it
/// (the fields of its type file its field definition does not know pass, 3.2.4 and 6.4 item 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    Draft,
    Object,
}

/// The whole check of an object of the type `prefix` beyond the common rules that `toa-core`
/// checks (code review A1): its type file by the type's field definition (chapter 9, as
/// [`definitions::problems`]), then what the type's chapter asks ([`check_type`]). An error of the
/// field definition at a field where the type's own check found one is left out: each field is
/// said once, by the type's section (code review E11). For a draft, a draft name in a place that
/// may name one is not reported: it is sealed with the draft. Nothing for a type not known here.
/// The paths are relative to the object.
pub fn check(prefix: &str, o: &Object, lookup: &dyn Lookup, what: Checked) -> Vec<Problem> {
    // not known here: its field definition is not either, so nothing is checked by one (codex-r7)
    if type_file_kind(prefix).is_none() {
        return Vec::new();
    }
    let read = what == Checked::Object;
    let mut ps: Vec<Problem> =
        check_type(prefix, o, lookup).into_iter().filter(|x| !(read && x.code == "E_FIELD_UNKNOWN")).collect();
    if let Some(t) = o.type_file {
        let ignored = if read { "E_FIELD_UNKNOWN" } else { "E_SEAL_UNKNOWN_DRAFT" };
        let mut defined: Vec<Problem> = definitions::problems(prefix, definition(prefix), o.manifest, t, "", read)
            .into_iter()
            .filter(|x| x.code != ignored)
            .map(|mut x| {
                // a draft name outside its places is said at `at/`, here nothing
                if let Some(p) = x.path.strip_prefix('/') {
                    x.path = p.to_string();
                }
                x
            })
            .collect();
        definitions::once_per_field(&ps, &mut defined);
        ps.extend(defined);
    }
    ps
}

/// The checks the chapter of the type `prefix` asks (its type specification), beyond the common
/// rules that `toa-core` checks and the field definition: the type file, the files of the object,
/// and the agreement of the type file with the dependencies. For callers that check by the field
/// definition themselves; [`check`] makes both. Nothing for a type not known here.
pub fn check_type(prefix: &str, o: &Object, lookup: &dyn Lookup) -> Vec<Problem> {
    let mut out = Vec::new();
    let tf = tree::type_file(prefix);
    match (type_file_kind(prefix), o.type_file.is_some() || o.has(&tf)) {
        (None, _) => return out,
        (Some(TypeFile::Required), false) => out.push(Problem::error(
            "E_TYPE_FILE",
            "3.5",
            tf.clone(),
            format!("an object of the type {prefix} has {tf}"),
        )),
        // there, and not read: not written by the rules (3.2.3), which is no check passed
        (Some(TypeFile::Required | TypeFile::Optional), true) if o.type_file.is_none() => {
            let why = o
                .files
                .iter()
                .find(|(p, _)| *p == tf)
                .and_then(|(_, b)| toa_core::manifest::parse_as(b, &tf).err())
                .and_then(|ps| ps.into_iter().next())
                .map(|p| p.to_string())
                .unwrap_or_else(|| "it cannot be read".into());
            out.push(Problem::error(
                "E_TYPE_FILE",
                "3.5",
                tf.clone(),
                format!("{tf} is not written by the rules of 3.2.3: {why}"),
            ));
        }
        // a type file where the type has none is a file beyond those of the type (18.4, 3.5),
        // which the check of its files reports
        _ => {}
    }
    match prefix {
        IFC => ifc::check(o, &mut out),
        CKT => ckt::check(o, lookup, &mut out),
        TBN => tbn::check(o, lookup, &mut out),
        TPL => tpl::check(o, lookup, &mut out),
        EVD => evd::check(o, lookup, &mut out),
        ADP => adp::check(o, lookup, &mut out),
        DOC => doc::check(o, &mut out),
        LIB => frozen::check(o, &mut out),
        LAY => lay::check(o, lookup, &mut out),
        _ => {}
    }
    out
}

// ------------------------------------------------------------------ shared by the types

/// The files every type has (3.5): the manifest, the type file, `history.json`, `README.md`, and
/// license texts. No type has pictures (3.5).
pub(crate) fn common_file(prefix: &str, path: &str) -> bool {
    path == tree::MANIFEST
        || (path == tree::type_file(prefix) && type_file_kind(prefix) != Some(TypeFile::None))
        || path == tree::HISTORY
        || path == tree::README
        || object::is_license_file(path)
}

/// Report the files of `o` that are neither common nor `own` (3.5): errors of content, which
/// sealing lets pass with `-f`; `unjudged` are those the tool could not tell (a warning each).
pub(crate) fn files_beyond(
    prefix: &str,
    o: &Object,
    own: &dyn Fn(&str) -> bool,
    unjudged: &dyn Fn(&str) -> bool,
    section: &'static str,
    out: &mut Vec<Problem>,
) {
    let mut beyond = Vec::new();
    for (p, _) in o.files {
        if common_file(prefix, p) || own(p) {
            continue;
        }
        if unjudged(p) {
            out.push(Problem::warning(
                "W_FILE_UNJUDGED",
                "3.5",
                p.clone(),
                "this tool cannot tell whether this file belongs to the object (it could not read what includes it)",
            ));
        } else {
            beyond.push(p.clone());
        }
    }
    if !beyond.is_empty() {
        out.push(Problem::content(
            "E_FILES_EXTRA",
            section,
            "",
            format!(
                "files an object of the type {prefix} does not have (3.5): {}; seal with -f to keep them",
                beyond.join(", ")
            ),
        ));
    }
}

/// A Verilog or SystemVerilog file, not taken in 0.3 (Annex D.1).
pub(crate) fn is_verilog(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    l.ends_with(".v") || l.ends_with(".sv")
}

/// Problems of the type file, each at `<prefix>.yaml:<keys>`.
pub(crate) fn tf_path(prefix: &str, at: &str) -> String {
    let f = tree::type_file(prefix);
    if at.is_empty() {
        f
    } else {
        format!("{f}:{at}")
    }
}

/// That every object the type file uses is in `dependencies.toa` (3.5): an error of relations.
pub(crate) fn in_dependencies(
    prefix: &str,
    deps: &Relations,
    used: &[(String, String)],
    section: &'static str,
    out: &mut Vec<Problem>,
) {
    let have = deps.objects();
    for (at, n) in used {
        if !have.contains(n) {
            out.push(Problem::error(
                "E_TYPE_DEPENDENCY",
                section,
                tf_path(prefix, at),
                format!("{n} is used here, so it is listed in dependencies.toa of toa.yaml (3.5)"),
            ));
        }
    }
}

/// That every file the type file uses is in `dependencies.file` (3.5): an error of relations.
pub(crate) fn files_in_dependencies(
    prefix: &str,
    deps: &Relations,
    used: &[(String, String)],
    section: &'static str,
    out: &mut Vec<Problem>,
) {
    for (at, f) in used {
        if !deps.file.iter().any(|x| &x.file == f) {
            out.push(Problem::error(
                "E_TYPE_DEPENDENCY",
                section,
                tf_path(prefix, at),
                format!("the file {f} is used here, so it is listed in dependencies.file of toa.yaml (3.5)"),
            ));
        }
    }
}

/// The prefix of a name, for the checks of what kind of object a place names.
pub(crate) fn prefix(n: &str) -> Option<&str> {
    name::prefix_of(n)
}

/// The pins of a module definition, from its `ifc.yaml`: name, width, direction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub name: String,
    pub width: u64,
    pub direction: Option<String>,
}

/// The pins of a module definition's type file, leniently.
pub fn pins(ifc_yaml: &Node) -> Vec<Pin> {
    ifc_yaml
        .get("pins")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let name = p.get("name")?.as_str()?.to_string();
            let width = match p.get("width").map(|w| &w.value) {
                Some(Value::Int(w)) if *w >= 1 => w.unsigned_abs(),
                _ => 1,
            };
            Some(Pin { name, width, direction: p.get("direction").and_then(Node::as_str).map(str::to_string) })
        })
        .collect()
}

/// The number of ports of a module definition: its pins, counted by `width` (12.2).
/// The number of ports of the pins, by `width`; `None` when it cannot be counted (the widths add
/// up beyond what a number holds).
pub fn port_count(pins: &[Pin]) -> Option<u64> {
    pins.iter().try_fold(0u64, |a, p| a.checked_add(p.width))
}

/// The `module` of a module definition's type file.
pub fn module(ifc_yaml: &Node) -> Option<String> {
    ifc_yaml.get("module").and_then(Node::as_str).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use toa_core::manifest::parse;

    /// A type not known here is not checked at all (codex-r7): not even for a draft name in its
    /// type file, which its own field definition may let stand there.
    #[test]
    fn a_type_not_known_here_is_not_checked() {
        let m = parse(b"toa: 1\ntype: xyz\ntitle: x\ndependencies:\n  toa: [ifc_draft-a]\n").unwrap();
        let t = parse(b"uses: ifc_draft-a\n").unwrap();
        let files = vec![("xyz.yaml".to_string(), b"uses: ifc_draft-a\n".to_vec())];
        let o = Object { manifest: &m, type_file: Some(&t), files: &files };
        for what in [Checked::Draft, Checked::Object] {
            let ps = check("xyz", &o, &Nothing, what);
            assert!(ps.is_empty(), "{what:?}: {ps:?}");
        }
    }
}
