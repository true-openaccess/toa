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
            // the code without the items only tests build: what comes after them is read too
            let body = without_tests(&s);
            for c in re.captures_iter(&body) {
                out.insert(c[1].to_string());
            }
        }
    }
}

/// A source without the items marked `#[cfg(test)]` or `#[cfg(all(test, …))]`: each up to its
/// `;` or the `}` that closes it, strings, characters and comments not counted (code review A7,
/// codex-17: the code after a module of tests was not read).
fn without_tests(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    loop {
        let at = ["#[cfg(test)]", "#[cfg(all(test"].iter().filter_map(|m| rest.find(m)).min();
        let Some(i) = at else { break };
        out.push_str(&rest[..i]);
        rest = item_end(&rest[i..]).map_or("", |j| &rest[i + j..]);
    }
    out.push_str(rest);
    out
}

/// Where the item an attribute at the start of `s` marks ends.
fn item_end(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let close = s.find(']')?;
    let mut depth = 0usize;
    let mut i = close + 1;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'\'' if b.get(i + 2) == Some(&b'\'') => i += 2,
            b'\'' if b.get(i + 1) == Some(&b'\\') => {
                i += 2;
                while i < b.len() && b[i] != b'\'' {
                    i += 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b';' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

#[test]
fn test_items_are_left_out_and_what_follows_is_read() {
    let src = "fn a() { x(\"E_ONE\"); }\n#[cfg(test)]\nmod tests {\n    fn t() { let s = \"}\"; let c = '{'; y(\"E_TEST\"); }\n}\n#[cfg(test)]\nuse z;\nfn b() { x(\"E_TWO\"); }\n";
    let kept = without_tests(src);
    assert!(kept.contains("E_ONE") && kept.contains("E_TWO") && !kept.contains("E_TEST"), "{kept}");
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
