//! The field definitions of the eight types this standard defines (chapter 9), as published with
//! it in `spec/0.2/types/`, built in: the one copy the tools have (code review A1). The core takes a
//! field definition as data only: it replaces names and checks by their marks, never by knowing a
//! type (docs/toa-commands.md 5.1). For other prefixes, the field definition comes from the type
//! tool `toa-<prefix> schema`.

use std::collections::HashSet;
use std::sync::OnceLock;

use toa_core::manifest::Node;
use toa_core::schema::Schema;
use toa_core::{draft, name, object, tree, Problem};

use crate::KNOWN;

/// The text of the field definition of a standard type; `doc` has none (18.2).
pub fn definition_text(prefix: &str) -> Option<&'static str> {
    Some(match prefix {
        "ifc" => include_str!("../../../spec/0.2/types/ifc.schema.json"),
        "ckt" => include_str!("../../../spec/0.2/types/ckt.schema.json"),
        "tbn" => include_str!("../../../spec/0.2/types/tbn.schema.json"),
        "tpl" => include_str!("../../../spec/0.2/types/tpl.schema.json"),
        "evd" => include_str!("../../../spec/0.2/types/evd.schema.json"),
        "adp" => include_str!("../../../spec/0.2/types/adp.schema.json"),
        "lib" => include_str!("../../../spec/0.2/types/lib.schema.json"),
        _ => return None,
    })
}

/// The field definition of a standard type, read once.
pub fn definition(prefix: &str) -> Option<&'static Schema> {
    static READ: [OnceLock<Option<Schema>>; KNOWN.len()] = [const { OnceLock::new() }; KNOWN.len()];
    let i = KNOWN.iter().position(|p| *p == prefix)?;
    READ[i]
        .get_or_init(|| {
            definition_text(prefix).map(|t| Schema::parse_text(t).expect("the built-in field definitions are read"))
        })
        .as_ref()
}

/// The checks a field definition makes on a type file, knowing no type (docs/toa-commands.md 5.1,
/// chapter 9): the type file against the definition, the marks, and no draft name outside the
/// places that may hold one. All hard rules: `-f` does not let them pass. With no definition
/// (`None`, or one whose marks conflict), no place is known, so a draft name anywhere stops sealing
/// (3.5). `reading` is for a sealed object read: the fields the definition does not know pass
/// (3.2.4, 6.4 item 4), and a draft name stands where drafts may; a draft is checked as sealing
/// will check it. The paths are in `tf`, but those of a draft name outside its places, which start
/// with `at/`.
#[allow(clippy::too_many_arguments)]
pub fn check_type_file(
    prefix: &str,
    def: Option<&Schema>,
    manifest: &Node,
    type_node: &Node,
    tf: &str,
    at: &str,
    reading: bool,
    ps: &mut Vec<Problem>,
) {
    let s = match def {
        Some(s) => s,
        None => {
            // no field definition: no place is known, so a draft name anywhere stops sealing (3.5)
            ps.extend(draft::drafts_outside(type_node, &[], tf));
            return;
        }
    };
    let marks = s.marks(type_node);
    for (pointer, at_) in &marks.conflicts {
        ps.push(Problem::error(
            "E_FIELD_DEFINITION",
            "9",
            format!("{tf}:{}", pointer.trim_start_matches('/')),
            format!(
                "the marks of the field definition of {} conflict on this {}: the definition is at fault, and is not used",
                prefix,
                at_.as_str()
            ),
        ));
    }
    if !marks.conflicts.is_empty() {
        // the definition is at fault and not used: as without one, a draft name anywhere stops
        // sealing (Gemini R7-85)
        ps.extend(draft::drafts_outside(type_node, &[], tf));
        return;
    }
    let named = draft::named_places(&marks.places);
    for n in &named {
        if name::is_draft_name(&n.text) {
            ps.push(Problem::error(
                "E_SEAL_UNKNOWN_DRAFT",
                "7.1",
                format!("{at}/{tf}:{}", n.path),
                format!("names the draft {}, which is not sealed with it", n.text),
            ));
        }
    }
    let invalid = if reading { s.validate_reading(type_node) } else { s.validate(type_node) };
    for mut p in draft::drafts_outside(type_node, &named, tf) {
        if invalid.iter().any(|i| p.path.ends_with(i.pointer.trim_start_matches('/'))) {
            p.message
                .push_str("; where an object must already be named (toaName sealed), a draft name stops sealing (7.1)");
        }
        ps.push(p);
    }
    for i in invalid {
        // a field the definition does not know, told apart: a later version may add it (3.2.4)
        let (code, section) = if i.unknown { ("E_FIELD_UNKNOWN", "3.2.4") } else { ("E_TYPE_FIELD", "9") };
        ps.push(Problem::error(
            code,
            section,
            format!("{tf}:{}", i.pointer.trim_start_matches('/')),
            format!("{} (the field definition of {})", i.message, prefix),
        ));
    }
    let deps = object::dependencies(manifest).objects();
    for p in &marks.places {
        let path = format!("{tf}:{}", p.pointer.trim_start_matches('/'));
        if p.mark.dependency && !deps.contains(&p.text) {
            ps.push(Problem::error(
                "E_TYPE_DEPENDENCY",
                "3.5",
                path.clone(),
                format!("{} is named here, so it must also be in dependencies.toa of toa.yaml", p.text),
            ));
        }
        if let Some(allowed) = &p.mark.prefix {
            let pre = name::prefix_of(&p.text).unwrap_or("");
            if !allowed.contains(pre) {
                let all: Vec<&str> = allowed.iter().map(String::as_str).collect();
                ps.push(Problem::error(
                    "E_TYPE_PREFIX",
                    "9",
                    path,
                    format!("names {}, but only {} may be named here", p.text, all.join(", ")),
                ));
            }
        }
    }
}

/// The checks a field definition makes on a type file (docs/toa-commands.md 5.1), as
/// [`check_type_file`]: what sealing, `verify --types` and `check --types` make. Every path starts
/// with `at`, the object's directory as shown, when one is given.
pub fn problems(
    prefix: &str,
    def: Option<&Schema>,
    manifest: &Node,
    type_node: &Node,
    at: &str,
    reading: bool,
) -> Vec<Problem> {
    let mut ps = Vec::new();
    let tf = tree::type_file(prefix);
    check_type_file(prefix, def, manifest, type_node, &tf, at, reading, &mut ps);
    for p in &mut ps {
        if !at.is_empty() && !p.path.starts_with(at) {
            p.path = format!("{at}/{}", p.path);
        }
    }
    ps
}

/// The file and the field of a type file a problem is about: its key, or the pointer after the
/// file's name; for `must have 'x'`, the field missing.
fn field_of(p: &Problem) -> (String, String) {
    let path = p.path.replace('\\', "/");
    let (file, at) = match path.find(".yaml:") {
        Some(i) => (path[..i + 5].to_string(), path[i + 6..].trim_start_matches('/').to_string()),
        None => (path.clone(), String::new()),
    };
    let mut key = p.more.key.clone().unwrap_or(at);
    if let Some(x) = p.message.split("must have '").nth(1).and_then(|r| r.split('\'').next()) {
        key = if key.is_empty() { x.to_string() } else { format!("{key}/{x}") };
    }
    (file, key)
}

/// The errors of the field definition at a field where the type check found an error already:
/// taken out, so that each field is said once (code review E11). The type check's own error is
/// kept: it names the type's section. Only an error that `-f` does not let pass takes one out:
/// with one `-f` lets pass, the field definition's is still said, or it would go unseen and pass
/// with `-f` too (as `toa run` does it).
pub fn once_per_field(checked: &[Problem], defined: &mut Vec<Problem>) {
    let said: HashSet<(String, String)> =
        checked.iter().filter(|p| p.is_error() && !p.forceable).map(field_of).collect();
    defined.retain(|p| !(p.is_error() && said.contains(&field_of(p))));
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_built_in_definition_is_read() {
        for &p in crate::KNOWN {
            assert_eq!(super::definition(p).is_some(), p != "doc", "{p}");
        }
        assert!(super::definition("evd").unwrap().sealed_manifest);
        assert!(!super::definition("tpl").unwrap().sealed_manifest);
    }

    /// Only an error `-f` does not let pass takes the field definition's out at its field.
    #[test]
    fn once_per_field_by_a_hard_error_only() {
        use toa_core::Problem;
        let defined = || vec![Problem::error("E_TYPE_FIELD", "14.3", "tbn.yaml:socket", "x")];
        let mut d = defined();
        super::once_per_field(&[Problem::content("E_SOCKET", "14.4", "tbn.yaml:socket", "y")], &mut d);
        assert_eq!(d.len(), 1, "an error -f lets pass leaves it");
        let mut d = defined();
        super::once_per_field(&[Problem::error("E_FIELD", "14.3", "tbn.yaml:socket", "y")], &mut d);
        assert!(d.is_empty(), "a hard one at the same field takes it out");
        let mut d = defined();
        super::once_per_field(&[Problem::error("E_FIELD", "14.3", "tbn.yaml:ifc", "y")], &mut d);
        assert_eq!(d.len(), 1, "one at another field leaves it");
    }
}
