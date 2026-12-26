//! Static inputs of the selected assembly, separate from the declaration ledger.
use super::*;

pub(super) enum Origin {
    Object,
    Draft,
    Locked,
    Unlocked(&'static str),
}

impl Origin {
    pub fn object(id: &str) -> Self {
        if name::is_draft_name(id) {
            Self::Draft
        } else {
            Self::Object
        }
    }

    pub fn external(lock: Option<bool>) -> Self {
        match lock {
            Some(true) => Self::Locked,
            Some(false) => Self::Unlocked("no_sha256"),
            None => Self::Unlocked("undeclared_secondary"),
        }
    }
}

#[derive(Default)]
pub(super) struct Coverage {
    // Keep distinct logical bindings, but collapse repeated loads of the same input.
    rows: BTreeMap<(&'static str, PathBuf, String), Value>,
}

impl Coverage {
    pub fn add(
        &mut self,
        kind: &'static str,
        path: &Path,
        bytes: &[u8],
        origin: Origin,
        mut source: Value,
    ) -> Result<(), String> {
        let key = (kind, path.to_owned(), source.to_string());
        source["kind"] = json!(kind);
        source["path"] = json!(json_path(path)?);
        source["sha256"] = json!(rundir::sha256(bytes));
        source["status"] = json!(match origin {
            Origin::Object => "sealed",
            Origin::Draft => "draft",
            Origin::Locked => "locked",
            Origin::Unlocked(reason) => {
                source["reason"] = json!(reason);
                "unlocked"
            }
        });
        self.rows.insert(key, source);
        Ok(())
    }

    pub fn finish(self) -> Vec<Value> {
        self.rows.into_values().collect()
    }
}
