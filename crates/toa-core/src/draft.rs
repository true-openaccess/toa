//! Putting object names in place of draft names, as sealing and freezing do (7.1, step 3.1): only
//! at the places that name objects, and only the characters of each value; every other byte of
//! the file stays as it is.

use std::collections::BTreeMap;

use crate::manifest::{Node, Span, Value};
use crate::name;
use crate::problem::Problem;

/// A place of a manifest or type file that names an object (2.4): `base`, the items of
/// `dependencies.toa` and `references.toa`, and the places a type specification names. `span` is
/// that of the scalar as written (with its quotes, if any); a mapping key is one too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// Keys and indexes from the top, such as `dependencies/toa/0`.
    pub path: String,
    /// The name as read.
    pub text: String,
    pub span: Span,
}

/// One replacement: bytes `start..end` become `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    start: usize,
    end: usize,
    text: String,
}

fn apply(bytes: &[u8], mut edits: Vec<Edit>) -> Vec<u8> {
    edits.sort_by_key(|e| e.start);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    for e in edits {
        out.extend_from_slice(&bytes[at..e.start]);
        out.extend_from_slice(e.text.as_bytes());
        at = e.end;
    }
    out.extend_from_slice(&bytes[at..]);
    out
}

/// Replace the names that `map` has at the places `named` of a file (`bytes`), changing only the
/// characters of each name. Returns the new bytes, or `None` when nothing changes. A name of
/// `map` written other than as itself, plain or in quotes without escapes, is an error (7.1).
pub fn replace_at(
    bytes: &[u8],
    named: &[Named],
    map: &BTreeMap<String, String>,
    file: &str,
) -> Result<Option<Vec<u8>>, Vec<String>> {
    let mut edits = Vec::new();
    let mut errors = Vec::new();
    for n in named {
        let Some(to) = map.get(&n.text) else { continue };
        let raw = &bytes[n.span.start.min(bytes.len())..n.span.end.min(bytes.len())];
        let name = n.text.as_bytes();
        let start = if raw == name {
            Some(n.span.start)
        } else if raw.len() == name.len() + 2
            && matches!((raw[0], raw[raw.len() - 1]), (b'\'', b'\'') | (b'"', b'"'))
            && &raw[1..raw.len() - 1] == name
        {
            Some(n.span.start + 1)
        } else {
            None
        };
        match start {
            Some(s) => edits.push(Edit { start: s, end: s + name.len(), text: to.clone() }),
            None => errors.push(format!(
                "{file}:{}: '{}' must be written as it is, a scalar on one line without escapes (7.1)",
                n.path, n.text
            )),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok((!edits.is_empty()).then(|| apply(bytes, edits)))
}

/// The values of a file that are, as a whole string, of the form of a draft name but not at a
/// place that names objects (2.4): sealing does not replace them, so they are errors.
pub fn drafts_outside(root: &Node, named: &[Named], file: &str) -> Vec<Problem> {
    let mut out = Vec::new();
    root.walk(&mut Vec::new(), &mut |path, n| {
        if let Value::Str(s) = &n.value {
            if name::is_draft_name(s) && !named.iter().any(|x| x.span == n.span) {
                out.push(Problem::error(
                    "E_DRAFT_NAME",
                    "2.4",
                    format!("{file}:{}", path.join("/")),
                    format!("'{s}' has the form of a draft name, which is only written where objects are named"),
                ));
            }
        }
    });
    // the keys of mappings too
    root.keys(&mut |path, k| {
        if name::is_draft_name(&k.text) && !named.iter().any(|x| x.span == k.span) {
            out.push(Problem::error(
                "E_DRAFT_NAME",
                "2.4",
                format!("{file}:{}", path.join("/")),
                format!(
                    "the key '{}' has the form of a draft name, which is only written where objects are named",
                    k.text
                ),
            ));
        }
    });
    out
}

/// The draft names among the places that name objects, each once, in order.
pub fn drafts_in(named: &[Named]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in named {
        if name::is_draft_name(&n.text) && !out.contains(&n.text) {
            out.push(n.text.clone());
        }
    }
    out
}

/// The end of the last character written for a node, its children included.
fn end_of(n: &Node) -> usize {
    match &n.value {
        Value::Seq(v) => v.iter().map(end_of).fold(n.span.end, usize::max),
        Value::Map(m) => m.iter().map(|(k, v)| k.span.end.max(end_of(v))).fold(n.span.end, usize::max),
        _ => n.span.end,
    }
}

/// Where the line after the top-level `toa` ends its line end: the place a `base` line is added.
fn line_after_toa(bytes: &[u8], root: &Node) -> Option<usize> {
    let (key, value) = root.as_map()?.iter().find(|(k, _)| k.text == "toa")?;
    let last = end_of(value).max(key.span.end).min(bytes.len());
    let nl = bytes[last..].iter().position(|&b| b == b'\n')?;
    Some(last + nl + 1)
}

/// `base` pointed at `name`, as copying an object to a draft as its next generation does (7.1):
/// a `base` written has only the characters of its value replaced (as sealing replaces names);
/// without one, the line `base: <name>` is added right after the line of `toa` (or at the end).
/// Every other byte stays, so that [`without_base_line`] or replacing the value back gives the
/// bytes of the object again.
pub fn base_as(bytes: &[u8], root: &Node, name: &str) -> Result<Vec<u8>, String> {
    let named: Vec<Named> = crate::object::naming(root).into_iter().filter(|n| n.path == "base").collect();
    match named.first() {
        Some(b) => {
            let map: BTreeMap<String, String> = [(b.text.clone(), name.to_string())].into();
            match replace_at(bytes, &named, &map, "toa.yaml") {
                Ok(Some(out)) => Ok(out),
                Ok(None) => Ok(bytes.to_vec()),
                // written otherwise (a block, escapes): its lines are rewritten
                Err(_) => set_base(bytes, root, Some(name)),
            }
        }
        None => set_base(bytes, root, Some(name)),
    }
}

/// The manifest without its `base` line, when that line holds only `base: ` and `name` (7.1, a
/// draft not changed): the line is removed with its line end. `None` when `base` is written in any
/// other way (quotes, a comment at the end of the line, a block), or names another object.
pub fn without_base_line(bytes: &[u8], root: &Node, name: &str) -> Option<Vec<u8>> {
    let (key, value) = root.as_map()?.iter().find(|(k, _)| k.text == "base")?;
    let start = key.span.start;
    let line_start = bytes[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    if line_start != start {
        return None;
    }
    let line_end = bytes[start..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| start + i + 1);
    let line = &bytes[start..line_end];
    let body = line.strip_suffix(b"\n").map(|l| l.strip_suffix(b"\r").unwrap_or(l)).unwrap_or(line);
    if body != format!("base: {name}").as_bytes() || value.span.end > line_end {
        return None;
    }
    let mut out = bytes[..line_start].to_vec();
    out.extend_from_slice(&bytes[line_end..]);
    Some(out)
}

/// Write the top-level `base` of a manifest as `base: <name>`, or remove it with `None`: the
/// lines of a `base` written are replaced; without one, the line is added right after the line
/// of `toa` (at the end when there is none). Every other byte stays as it is. The result is read again, and must be the same manifest but for `base`.
pub(crate) fn set_base(bytes: &[u8], root: &Node, name: Option<&str>) -> Result<Vec<u8>, String> {
    let entries = root.as_map().ok_or("toa.yaml: the manifest is not a mapping")?;
    let line = name.map(|n| format!("base: {n}\n")).unwrap_or_default();
    let out = match entries.iter().find(|(k, _)| k.text == "base") {
        Some((key, value)) => {
            let start = key.span.start;
            let line_start = bytes[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
            if line_start != start {
                return Err("toa.yaml: base does not start a line".into());
            }
            let last = end_of(value).max(key.span.end).min(bytes.len());
            let line_end = bytes[last..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| last + i + 1);
            let mut out = bytes[..line_start].to_vec();
            out.extend_from_slice(line.as_bytes());
            out.extend_from_slice(&bytes[line_end..]);
            out
        }
        None => match line_after_toa(bytes, root) {
            // a fixed place, right after the line of `toa`, so that removing the line gives the
            // bytes back (7.1, a draft not changed)
            Some(at) => {
                let mut out = bytes[..at].to_vec();
                out.extend_from_slice(line.as_bytes());
                out.extend_from_slice(&bytes[at..]);
                out
            }
            None => {
                let mut out = bytes.to_vec();
                if !out.is_empty() && !out.ends_with(b"\n") {
                    out.push(b'\n');
                }
                out.extend_from_slice(line.as_bytes());
                out
            }
        },
    };
    // the same manifest but for base
    let new = crate::manifest::parse(&out).map_err(|_| "toa.yaml: base could not be rewritten in place".to_string())?;
    let without = |n: &Node| {
        let mut v = crate::manifest::to_json(n);
        let base = v.as_object_mut().and_then(|m| m.remove("base"));
        (v, base)
    };
    let (old_rest, _) = without(root);
    let (new_rest, new_base) = without(&new);
    if old_rest != new_rest || new_base != name.map(|n| serde_json::json!(n)) {
        return Err("toa.yaml: base could not be rewritten without changing anything else".into());
    }
    Ok(out)
}

/// What a template leaves for the user to fill in (docs/toa-commands.md 3.1). Sealing stops on it,
/// and `-f` does not let it pass.
pub const FILL: &str = "TOA-FILL-IN";

/// The places of a manifest or type file whose string value still holds [`FILL`], each as a path
/// of keys and indexes from the top. Only values count, not other files of the object.
pub fn to_fill(root: &Node) -> Vec<String> {
    let mut out = Vec::new();
    root.walk(&mut Vec::new(), &mut |path, n| {
        if let Value::Str(s) = &n.value {
            if s.contains(FILL) {
                out.push(path.join("/"));
            }
        }
    });
    out
}

/// The places named by marks (`toa_core::schema`) as [`Named`], for replacing.
pub fn named_places(places: &[crate::schema::Place]) -> Vec<Named> {
    places
        .iter()
        .map(|p| Named { path: p.pointer.trim_start_matches('/').to_string(), text: p.text.clone(), span: p.span })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::parse;

    const O: &str = "ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1";

    fn named_values(root: &Node) -> Vec<Named> {
        let mut out = Vec::new();
        root.walk(&mut Vec::new(), &mut |p, n| {
            if let Value::Str(s) = &n.value {
                if p.first().map(String::as_str) != Some("title") {
                    out.push(Named { path: p.join("/"), text: s.clone(), span: n.span });
                }
            }
        });
        out
    }

    #[test]
    fn only_the_characters_of_the_name() {
        let text = "toa: 1\nbase: ckt_draft-a   # the last one\ndependencies:\n  toa:\n  - 'ifc_draft-b'\n  - {object: \"ckt_draft-a\", note: same}\n";
        let root = parse(text.as_bytes()).unwrap();
        let map: BTreeMap<String, String> = [("ckt_draft-a".to_string(), O.to_string())].into();
        let out = replace_at(text.as_bytes(), &named_values(&root), &map, "toa.yaml").unwrap().unwrap();
        let want = text.replace("ckt_draft-a", O);
        assert_eq!(String::from_utf8(out).unwrap(), want);
        // escaped: an error
        let text = "base: \"ckt_draft\\x2Da\"\n";
        let root = parse(text.as_bytes()).unwrap();
        assert!(replace_at(text.as_bytes(), &named_values(&root), &map, "toa.yaml").is_err());
    }

    #[test]
    fn draft_names_elsewhere() {
        let text = "title: ckt_draft-a\nbase: ckt_draft-b\n";
        let root = parse(text.as_bytes()).unwrap();
        let named = named_values(&root);
        assert_eq!(drafts_in(&named), ["ckt_draft-b"]);
        let p = drafts_outside(&root, &named, "toa.yaml");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].path, "toa.yaml:title");
    }

    #[test]
    fn base_set_and_removed() {
        let text = "toa: 1\ntype: ckt\nbase: ckt_cd15342bb4ed1cc1137937195f7cf3c3b8b03af5\ntitle: x\n";
        let root = parse(text.as_bytes()).unwrap();
        let out = set_base(text.as_bytes(), &root, Some(O)).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), format!("toa: 1\ntype: ckt\nbase: {O}\ntitle: x\n"));
        let out = set_base(text.as_bytes(), &root, None).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "toa: 1\ntype: ckt\ntitle: x\n");
        let text = "toa: 1\ntitle: x\n";
        let out = set_base(text.as_bytes(), &parse(text.as_bytes()).unwrap(), Some(O)).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), format!("toa: 1\nbase: {O}\ntitle: x\n"));
    }

    /// `base` pointed at an object and back gives the bytes again (7.1, a draft not changed).
    #[test]
    fn base_there_and_back() {
        let b = "ckt_cd15342bb4ed1cc1137937195f7cf3c3b8b03af5";
        for text in ["toa: 1\ntitle: x\n", "# c\ntoa: 1  # v\ntitle: x\n", "title: x\ntoa: 1\n"] {
            let out = base_as(text.as_bytes(), &parse(text.as_bytes()).unwrap(), O).unwrap();
            let back = without_base_line(&out, &parse(&out).unwrap(), O).unwrap();
            assert_eq!(String::from_utf8(back).unwrap(), text);
        }
        // a base written: only its characters
        let text = format!("toa: 1\nbase: '{b}'  # older\ntitle: x\n");
        let out = base_as(text.as_bytes(), &parse(text.as_bytes()).unwrap(), O).unwrap();
        assert_eq!(String::from_utf8(out.clone()).unwrap(), format!("toa: 1\nbase: '{O}'  # older\ntitle: x\n"));
        // only `base: <name>` and its line end is removed
        for text in
            [format!("toa: 1\nbase: '{O}'\n"), format!("toa: 1\nbase: {O} # c\n"), format!("toa: 1\nbase: {b}\n")]
        {
            assert!(without_base_line(text.as_bytes(), &parse(text.as_bytes()).unwrap(), O).is_none(), "{text}");
        }
    }
}
