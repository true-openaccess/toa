//! The table of codes released with the tools (docs/toa-commands.md 2.6) holds every code the
//! sources give, and no other: so a new code cannot be released without its line.

use std::collections::BTreeSet;
use std::path::Path;

fn walk(dir: &Path, re: &regex::Regex, out: &mut BTreeSet<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "tests" || n == "target") {
                continue;
            }
            walk(&p, re, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let s = std::fs::read_to_string(&p).unwrap();
            // the code before the unit tests
            let body = s.split("#[cfg(test)]").next().unwrap_or("");
            for c in re.captures_iter(body) {
                out.insert(c[1].to_string());
            }
        }
    }
}

#[test]
fn every_code_is_in_the_table() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates");
    let mut used = BTreeSet::new();
    let re = regex::Regex::new(r#""([EWI]_[A-Z0-9_]+)""#).unwrap();
    walk(&crates, &re, &mut used);
    let table: BTreeSet<String> = toa_core::codes::all().iter().map(|c| c.code.clone()).collect();
    let missing: Vec<&String> = used.difference(&table).collect();
    let unused: Vec<&String> = table.difference(&used).collect();
    assert!(missing.is_empty(), "codes the sources give that toa-core/codes.jsonl lacks: {missing:?}");
    assert!(unused.is_empty(), "codes of toa-core/codes.jsonl no source gives: {unused:?}");
}
