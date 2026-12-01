//! `lib`, the frozen library (chapter 19): its members are its `dependencies.toa`; `lib.yaml`, if
//! any, gives them readable names and groups.

use toa_core::manifest::Node;
use toa_core::{source, Problem};

use crate::v::V;
use crate::{files_beyond, in_dependencies, Object, LIB};

pub(crate) fn check(o: &Object, out: &mut Vec<Problem>) {
    files_beyond(LIB, o, &|_| false, &|_| false, "19.5", out);
    // item 1: at least one member
    let deps = o.dependencies();
    if deps.toa.is_empty() {
        out.push(Problem::error(
            "E_LIB_MEMBERS",
            "19.5",
            "toa.yaml:dependencies",
            "a frozen library has at least one member in dependencies.toa",
        ));
    }
    let Some(t) = o.type_file else { return };
    let mut used: Vec<(String, String)> = Vec::new();
    {
        let mut v = V { out: &mut *out, section: "19.2", file: "lib.yaml".into() };
        if !v.fields(t, "", &["members"], &[]) {
            return;
        }
        if let Some(m) = t.get("members") {
            match m.as_map() {
                Some(entries) => {
                    for (k, x) in entries {
                        let at = format!("members/{}", k.text);
                        if !matches!(
                            toa_core::name::form(&k.text),
                            toa_core::name::Form::Object | toa_core::name::Form::Draft
                        ) {
                            v.err("E_FIELD", &at, "a key of members is an object name");
                        }
                        used.push((at.clone(), k.text.clone()));
                        if v.fields(x, &at, &["label", "group"], &[]) {
                            if let Some(l) = x.get("label") {
                                v.string(l, &format!("{at}/label"));
                            }
                            if let Some(g) = x.get("group").and_then(Node::as_str) {
                                if let Some(w) = source::group_problem(g) {
                                    v.err("E_FIELD", &format!("{at}/group"), w);
                                }
                            }
                        }
                    }
                }
                None => v.err("E_FIELD", "members", "members maps object names to {label, group}"),
            }
        }
    }
    // item 2
    in_dependencies(LIB, &deps, &used, "19.5", out);
}
