//! Readable names (6.2): the names a tool suggests for people when an object is new, written into
//! `label` of a source list. Free text that no tool infers anything from; the type
//! specifications say how each is made (12.5 to 19.6).

use toa_core::history::History;
use toa_core::manifest::Node;
use toa_core::object;

use crate::{module, Lookup, ADP, CKT, DOC, EVD, IFC, LAY, LIB, TBN, TPL};

/// The generation of an object (3.4): the length of its history plus one.
pub fn generation(history: Option<&History>) -> u64 {
    history.map_or(toa_core::history::FIRST, History::generation)
}

/// The `module` of the module definition behind a name: a module definition's own, a circuit
/// netlist's or a testbench's through its `ifc`; the name itself when it cannot be found.
fn module_of(name: &str, lookup: &dyn Lookup) -> String {
    let found = lookup.type_file(name).and_then(|t| match toa_core::name::prefix_of(name) {
        Some(IFC) => module(&t),
        Some(CKT | TBN) => {
            t.get("ifc").and_then(Node::as_str).and_then(|i| lookup.type_file(i)).and_then(|y| module(&y))
        }
        _ => None,
    });
    found.unwrap_or_else(|| name.to_string())
}

/// The readable name a tool suggests for an object of the type `prefix` (6.2), from its manifest
/// and type file, the short name the user gives, its generation and, for an evidence record, the
/// UTC time it was made (`YYYYMMDDTHHMMZ`). `None` when it needs a short name and none is given.
pub fn label(
    prefix: &str,
    manifest: &Node,
    type_file: Option<&Node>,
    short: Option<&str>,
    generation: u64,
    stamp: Option<&str>,
    lookup: &dyn Lookup,
) -> Option<String> {
    let tf = |k: &str| type_file.and_then(|t| t.get(k)).and_then(Node::as_str).map(str::to_string);
    let text = match prefix {
        IFC => type_file.and_then(module)?,
        CKT | TBN => format!("{}/{}.g{generation}", module_of(&tf("ifc")?, lookup), short?),
        TPL => {
            let (tests, _) = crate::expand(type_file?);
            let dut = tests.first().and_then(|t| t.str("dut").map(str::to_string))?;
            format!("{}/{}.g{generation}", module_of(&dut, lookup), short?)
        }
        EVD => format!("{}/{}-{}", module_of(&tf("dut")?, lookup), stamp?, short?),
        ADP => {
            let first = type_file?.get("ifc").and_then(Node::as_seq)?.first()?.as_str()?.to_string();
            format!("{}/{}", module_of(&first, lookup), short?)
        }
        DOC => {
            let first =
                object::references(manifest).objects().into_iter().find(|n| toa_core::name::prefix_of(n) == Some(IFC));
            match first.and_then(|i| lookup.type_file(&i)).and_then(|t| module(&t)) {
                Some(m) => format!("{m}/{}", short?),
                None => short?.to_string(),
            }
        }
        LAY => {
            let leaf = format!("{}.g{generation}", short?);
            match type_file.and_then(|t| crate::lay::unique_ifc(t, lookup)) {
                Some(m) => format!("{m}/{leaf}"),
                None => leaf,
            }
        }
        LIB => format!("{}.g{generation}", short?),
        _ => return None,
    };
    Some(text)
}

/// The title to show for an object: its `title` (3.2.1).
pub fn title(manifest: Option<&Node>) -> Option<String> {
    manifest.and_then(|m| m.get("title")).and_then(Node::as_str).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Nothing;
    use toa_core::manifest::parse;

    struct Ifc;
    impl Lookup for Ifc {
        fn manifest(&self, _: &str) -> Option<Node> {
            None
        }
        fn type_file(&self, n: &str) -> Option<Node> {
            n.starts_with("ifc_").then(|| parse(b"module: strongarm-comp\npins:\n- {name: a}\n").unwrap())
        }
    }

    #[test]
    fn labels() {
        let m = parse(b"toa: 1\ntype: ckt\ntitle: x\n").unwrap();
        let t = parse(b"ifc: ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5\n").unwrap();
        assert_eq!(label(CKT, &m, Some(&t), Some("wrap-lee"), 2, None, &Ifc).unwrap(), "strongarm-comp/wrap-lee.g2");
        assert_eq!(
            label(CKT, &m, Some(&t), Some("wrap-lee"), 1, None, &Nothing).unwrap(),
            "ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5/wrap-lee.g1"
        );
        assert_eq!(label(CKT, &m, Some(&t), None, 1, None, &Ifc), None, "a short name is asked for");
        let i = parse(b"module: strongarm-comp\npins:\n- {name: a}\n").unwrap();
        assert_eq!(label(IFC, &m, Some(&i), None, 1, None, &Nothing).unwrap(), "strongarm-comp");
        assert_eq!(label(LIB, &m, None, Some("toa-official"), 3, None, &Nothing).unwrap(), "toa-official.g3");
        assert_eq!(generation(Some(&History { history: vec!["ckt_x".into(), "ckt_y".into()] })), 3);
    }
}
