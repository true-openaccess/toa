//! The field definitions of the eight types this standard defines (chapter 9), as published with
//! it in `spec/0.2/types/`, built in. The core uses them as data only: it replaces names and checks
//! by their marks, never by knowing a type (docs/toa-commands.md 5.1). For other prefixes, the
//! field definition comes from the type tool `toa-<prefix> schema`.

use std::sync::OnceLock;

use crate::schema::Schema;

/// The standard types, in the order of the table of chapter 9.
pub const STANDARD: [&str; 8] = ["ifc", "ckt", "tbn", "tpl", "evd", "adp", "doc", "lib"];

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
    static READ: [OnceLock<Option<Schema>>; 8] = [const { OnceLock::new() }; 8];
    let i = STANDARD.iter().position(|p| *p == prefix)?;
    READ[i]
        .get_or_init(|| {
            definition_text(prefix).map(|t| Schema::parse_text(t).expect("the built-in field definitions are read"))
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_built_in_definition_is_read() {
        for p in super::STANDARD {
            assert_eq!(super::definition(p).is_some(), p != "doc", "{p}");
        }
        assert!(super::definition("evd").unwrap().sealed_manifest);
        assert!(!super::definition("tpl").unwrap().sealed_manifest);
    }
}
