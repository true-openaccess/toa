//! The table of problem codes (docs/toa-commands.md 2.6), released with the tools as
//! `codes.jsonl`: each code, its level, the section of the standard it stands for, what it means,
//! and whether a rules table may raise it (6.2.2). Once released, a code keeps its meaning; new
//! codes are only added.

use std::sync::OnceLock;

/// The table as released.
pub(crate) const TABLE: &str = include_str!("../codes.jsonl");

/// One code of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub code: String,
    /// `error`, `warning` or `info`.
    pub level: String,
    pub spec: String,
    /// Whether a raising rule of a rules table may name it: the hints and warnings `toa check`
    /// gives, and the checks of content, which `toa check --types` gives as warnings (3.7).
    pub raise: bool,
    pub meaning: String,
}

/// Every code of the table, in its order.
pub fn all() -> &'static [Code] {
    static ALL: OnceLock<Vec<Code>> = OnceLock::new();
    ALL.get_or_init(|| {
        TABLE
            .lines()
            .skip(1)
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .map(|v| {
                let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
                Code {
                    code: s("code"),
                    level: s("level"),
                    spec: s("spec"),
                    raise: v["raise"] == true,
                    meaning: s("meaning"),
                }
            })
            .collect()
    })
}

/// The code of that name.
pub fn get(code: &str) -> Option<&'static Code> {
    all().iter().find(|c| c.code == code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads() {
        assert_eq!(TABLE.lines().next(), Some("{\"toa\": \"codes/1\"}"));
        assert_eq!(all().len(), TABLE.lines().count() - 1);
        for c in all() {
            let want = match &c.code[..2] {
                "E_" => "error",
                "W_" => "warning",
                _ => "info",
            };
            assert_eq!(c.level, want, "{}", c.code);
            // an error code is raised only as a check of content, which toa check gives as a warning
            assert!(!(c.raise && c.level == "error") || c.meaning.contains("content"), "{}", c.code);
            assert!(!c.meaning.is_empty(), "{}", c.code);
        }
        // each code once (code review A7)
        let mut seen = std::collections::BTreeSet::new();
        for c in all() {
            assert!(seen.insert(c.code.as_str()), "{} is in the table twice", c.code);
            // a section of the standard, but for the codes of the rules tables, which are a platform's
            let section = c
                .spec
                .split_once('.')
                .filter(|(annex, _)| matches!(*annex, "A" | "B" | "C" | "D"))
                .map_or(c.spec.as_str(), |(_, section)| section)
                .split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
            assert!(section || (c.spec.is_empty() && c.code.ends_with("_RULE")), "{}: {}", c.code, c.spec);
        }
        assert!(get("I_EXTERNAL_DEP").is_some_and(|c| c.raise));
        assert!(get("W_LEFTOVER").is_some_and(|c| !c.raise));
    }
}
