//! `adp`, the adapter (chapter 17): two module definitions that stand for each other, and how
//! their pins correspond. 0.2 defines only the kind `ifc`.

use toa_core::manifest::{Node, Value};
use toa_core::Problem;

use crate::v::{self, V};
use crate::{files_beyond, in_dependencies, pins, Lookup, Object, ADP, IFC};

fn is_kind(s: &str) -> bool {
    v::word(s, v::lower, v::lower_digit_us_dash, 0, usize::MAX)
}

pub(crate) fn check(o: &Object, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    // the files of 17.5 for the kind this tool knows; another kind may have files of its own (17.2)
    if o.type_file.is_none_or(|t| t.get("kind").and_then(Node::as_str) == Some(IFC)) {
        files_beyond(ADP, o, &|_| false, &|_| false, "17.5", out);
    }
    let Some(t) = o.type_file else { return };
    let mut used: Vec<(String, String)> = Vec::new();
    let mut v = V { out: &mut *out, section: "17.2", file: "adp.yaml".into() };
    let kind = t.get("kind").and_then(Node::as_str).unwrap_or("");
    if kind != IFC {
        // a kind this tool does not know is kept and shown, not checked (17.2)
        match t.get("kind") {
            Some(k) => {
                v.shaped(k, "kind", is_kind, "a kind: [a-z][a-z0-9_-]*");
            }
            None => v.err("E_FIELD_MISSING", "kind", "kind is required"),
        }
        return;
    }
    if !v.fields(t, "", &["kind", "ifc", "pins"], &["kind", "ifc", "pins"]) {
        return;
    }
    let mut pair: Vec<String> = Vec::new();
    if let Some(items) = t.get("ifc").and_then(|n| v.list(n, "ifc", 2)) {
        if items.len() != 2 {
            v.err("E_FIELD", "ifc", "ifc lists two module definitions");
        }
        for (i, n) in items.iter().enumerate() {
            if let Some(x) = v.name(n, &format!("ifc/{i}"), IFC) {
                used.push((format!("ifc/{i}"), x.clone()));
                pair.push(x);
            }
        }
        if pair.len() == 2 && pair[0] == pair[1] {
            v.err("E_FIELD", "ifc", "the two module definitions differ");
        }
    }
    let map: Option<Vec<(String, String)>> = match t.get("pins").map(|p| &p.value) {
        Some(Value::Str(s)) if s == "same" => None,
        Some(Value::Map(m)) if m.is_empty() => {
            v.err("E_FIELD", "pins", "pins maps at least one pin (17.2)");
            Some(Vec::new())
        }
        Some(Value::Map(m)) => Some(
            m.iter()
                .filter_map(|(k, x)| match x.as_str() {
                    Some(s) => Some((k.text.clone(), s.to_string())),
                    None => {
                        v.err("E_FIELD", &format!("pins/{}", k.text), "a pin name of the second module definition");
                        None
                    }
                })
                .collect(),
        ),
        Some(_) => {
            v.err("E_FIELD", "pins", "pins is same, or maps pins of the first to pins of the second");
            return;
        }
        None => return,
    };
    drop(v);
    in_dependencies(ADP, &o.dependencies(), &used, "17.5", out);
    // item 2: what can be checked when both module definitions can be found
    if pair.len() != 2 {
        return;
    }
    let (Some(a), Some(b)) = (lookup.type_file(&pair[0]), lookup.type_file(&pair[1])) else { return };
    let (pa, pb) = (pins(&a), pins(&b));
    let err = |m: String| Problem::error("E_ADP_PINS", "17.5", "adp.yaml:pins", m);
    match map {
        None => {
            if pa != pb {
                out.push(err("pins: same, yet the pins differ in number, name, order, direction or width".into()));
            }
        }
        Some(m) => {
            for p in &pa {
                if m.iter().filter(|(k, _)| k == &p.name).count() != 1 {
                    out.push(err(format!("the pin {} of the first is a key exactly once", p.name)));
                }
            }
            for p in &pb {
                if m.iter().filter(|(_, x)| x == &p.name).count() != 1 {
                    out.push(err(format!("the pin {} of the second is a value exactly once", p.name)));
                }
            }
            for (k, x) in &m {
                let (Some(l), Some(r)) = (pa.iter().find(|p| &p.name == k), pb.iter().find(|p| &p.name == x)) else {
                    out.push(err(format!("{k}: {x}: not a pin of the module definitions")));
                    continue;
                };
                if l.width != r.width {
                    out.push(err(format!("{k} and {x} differ in width")));
                }
                let fits = |d: &Option<String>| d.is_none() || d.as_deref() == Some("inout");
                if l.direction != r.direction && !fits(&l.direction) && !fits(&r.direction) {
                    out.push(err(format!("{k} and {x} differ in direction")));
                }
            }
        }
    }
}
