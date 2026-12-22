//! The empty drafts of the standard types (docs/toa-commands.md 3.1): the files `toa new TYPE`
//! writes, and `toa-<prefix> template` prints. Every field the field definition requires is
//! written, its value [`toa_core::draft::FILL`] where the user has to fill it in.

/// The files of an empty draft of a standard type: path and content. `None` for other prefixes.
pub fn files(prefix: &str) -> Option<Vec<(&'static str, String)>> {
    let manifest = format!("toa: 1\ntype: {prefix}\ntitle: TOA-FILL-IN\n");
    let type_file: Option<&str> = match prefix {
        "ifc" => Some("module: TOA-FILL-IN\npins:\n- {name: TOA-FILL-IN}\n"),
        "ckt" => Some("ifc: TOA-FILL-IN\nsubckt: TOA-FILL-IN\nform: TOA-FILL-IN\nfiles:\n  netlist: [TOA-FILL-IN]\n"),
        "tbn" => Some(
            "ifc: TOA-FILL-IN\nsocket: TOA-FILL-IN\nfiles:\n  netlist: [TOA-FILL-IN]\n\
             analyze: {entry: TOA-FILL-IN, python: TOA-FILL-IN, results: TOA-FILL-IN}\n\
             metrics:\n- {id: TOA-FILL-IN, unit: TOA-FILL-IN, better: TOA-FILL-IN, tolerance: {abs: TOA-FILL-IN}}\n",
        ),
        "tpl" => Some("configs:\n  main:\n    tbn: TOA-FILL-IN\n    dut: TOA-FILL-IN\ntests:\n- [main]\n"),
        "evd" => Some("kind: TOA-FILL-IN\n"),
        "adp" => Some("kind: ifc\nifc: [TOA-FILL-IN, TOA-FILL-IN]\npins: TOA-FILL-IN\n"),
        "lay" => Some("kind: TOA-FILL-IN\n"),
        "doc" | "lib" => None,
        _ => return None,
    };
    let mut out = vec![("toa.yaml", manifest)];
    match (prefix, type_file) {
        ("ifc", Some(t)) => out.push(("ifc.yaml", t.to_string())),
        ("ckt", Some(t)) => out.push(("ckt.yaml", t.to_string())),
        ("tbn", Some(t)) => out.push(("tbn.yaml", t.to_string())),
        ("tpl", Some(t)) => out.push(("tpl.yaml", t.to_string())),
        ("evd", Some(t)) => out.push(("evd.yaml", t.to_string())),
        ("adp", Some(t)) => out.push(("adp.yaml", t.to_string())),
        ("lay", Some(t)) => out.push(("lay.yaml", t.to_string())),
        _ => {}
    }
    if prefix == "doc" {
        out.push(("README.md", "# TOA-FILL-IN\n".to_string()));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_template_is_read() {
        for p in crate::KNOWN {
            for (path, text) in super::files(p).unwrap() {
                if path.ends_with(".yaml") {
                    let n = toa_core::manifest::parse(text.as_bytes()).unwrap_or_else(|e| panic!("{p} {path}: {e:?}"));
                    assert!(!toa_core::draft::to_fill(&n).is_empty(), "{p} {path}");
                }
            }
        }
    }
}
