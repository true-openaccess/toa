//! Read-only TOA projections shared by the filesystem and browser adapters.
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use toa_core::{
    history,
    manifest::{self, Node},
    name,
    object::{self, FileItem},
    problem::has_errors,
    source, tree, Problem,
};
use toa_types::{Checked, Lookup};

#[derive(Default)]
pub struct Tree {
    pub files: Vec<(String, Vec<u8>)>,
    pub dirs: Vec<String>,
    pub executable: Vec<String>,
    pub problems: Vec<Problem>,
    pub mtime: Option<u64>,
    pub git: Option<u64>,
}
impl Tree {
    pub fn bytes(&self, path: &str) -> Option<&[u8]> {
        self.files.iter().find(|(p, _)| p == path).map(|(_, b)| b.as_slice())
    }
}

#[derive(Default)]
pub struct Library {
    pub trees: BTreeMap<String, Tree>,
    pub lines: Vec<source::Line>,
    pub warnings: Vec<String>,
}
#[derive(Serialize)]
pub struct Snapshot {
    pub objects: Vec<Object>,
    pub catalog: BTreeMap<String, Metadata>,
    pub warnings: Vec<String>,
}
#[derive(Serialize)]
pub struct Metadata {
    pub label: Option<String>,
    pub group: Option<String>,
    pub latest: bool,
    pub removed: bool,
    pub sources: Vec<String>,
}
#[derive(Serialize)]
pub struct Object {
    pub id: String,
    pub kind: String,
    pub draft: bool,
    pub hash: Option<String>,
    pub checks: Checks,
    pub diagnostics: Vec<Problem>,
    pub unchecked: Vec<(String, String)>,
    pub manifest: Value,
    pub definition: Value,
    pub roles: Vec<Role>,
    pub dependencies: Vec<String>,
    pub references: Vec<String>,
    pub reference_files: Vec<String>,
    pub external: Vec<External>,
    pub base: Option<String>,
    pub history: Vec<String>,
    pub files: BTreeMap<String, usize>,
    pub mtime: Option<u64>,
    pub git: Option<u64>,
}
#[derive(Serialize)]
pub struct Role {
    pub pointer: String,
    pub target: String,
}
#[derive(Serialize)]
pub struct Checks {
    pub tree_hash: Status,
    pub structure: Status,
    pub manifest: Status,
    pub type_check: Status,
}
#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Unchecked,
    Draft,
}
fn verdict(failed: bool) -> Status {
    if failed {
        Status::Fail
    } else {
        Status::Pass
    }
}

#[derive(Serialize)]
pub struct External {
    pub file: String,
    pub sha256: Option<String>,
    pub matches: Vec<String>,
    pub unpinned: bool,
    pub status: Match,
    pub tier: Option<u8>,
    pub message: Option<String>,
}
#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Match {
    Unchecked,
    Unpinned,
    Matched,
    Failed,
}
impl External {
    pub fn unchecked(item: &FileItem) -> Self {
        let unpinned = item.sha256.is_none();
        Self {
            file: item.file.clone(),
            sha256: item.sha256.clone(),
            matches: item.matches.clone(),
            unpinned,
            status: if unpinned { Match::Unpinned } else { Match::Unchecked },
            tier: None,
            message: None,
        }
    }
}

struct Parsed<'a> {
    tree: &'a Tree,
    verified: object::Verified,
    definition: Option<Node>,
}
struct Index<'a>(BTreeMap<String, Parsed<'a>>);
impl Lookup for Index<'_> {
    fn manifest(&self, id: &str) -> Option<Node> {
        self.0.get(id)?.verified.manifest.clone()
    }
    fn type_file(&self, id: &str) -> Option<Node> {
        self.0.get(id)?.definition.clone()
    }
    fn file(&self, id: &str, path: &str) -> Option<Vec<u8>> {
        Some(self.0.get(id)?.tree.bytes(path)?.to_vec())
    }
    fn lay_source_file(&self, id: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        if self.0.contains_key(id) && self.0[id].tree.bytes(path).is_none() {
            return Err(format!("missing {id}/{path}"));
        }
        Ok(self.file(id, path))
    }
}
impl Library {
    pub fn snapshot(&self, mut reconcile: impl FnMut(&str, &FileItem) -> External) -> Snapshot {
        let mut index = Index(BTreeMap::new());
        for (id, tree) in &self.trees {
            let files: Vec<_> = tree.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
            fn paths(v: &[String]) -> Vec<&str> {
                v.iter().map(String::as_str).collect()
            }
            let verified = object::verify_files(id, &files, &paths(&tree.dirs), &paths(&tree.executable));
            let tf = tree::type_file(name::prefix_of(id).unwrap_or_default());
            let definition = tree.bytes(&tf).and_then(|b| manifest::parse_as(b, &tf).ok());
            index.0.insert(id.clone(), Parsed { tree, verified, definition });
        }
        let objects = index.0.iter().map(|(id, p)| p.project(id, &index, &mut reconcile)).collect();
        let catalog = source::merged_objects(&self.lines)
            .into_iter()
            .map(|l| {
                let sources = l
                    .sources
                    .into_iter()
                    .map(|s| match s {
                        source::Source::Git { git, .. } => git,
                        source::Source::Local(path) => path,
                    })
                    .collect();
                (l.object, Metadata { label: l.label, group: l.group, latest: l.latest, removed: l.removed, sources })
            })
            .collect();
        Snapshot { objects, catalog, warnings: self.warnings.clone() }
    }
}

impl Parsed<'_> {
    fn project(&self, id: &str, index: &Index, reconcile: &mut impl FnMut(&str, &FileItem) -> External) -> Object {
        let kind = name::prefix_of(id).unwrap_or_default();
        let draft = name::is_draft_name(id);
        let tree = self.tree;
        let v = &self.verified;
        let m = v.manifest.as_ref();
        let tf = self.definition.as_ref();
        let mut diagnostics = tree.problems.clone();
        diagnostics.extend(v.problems.clone());
        let errors = || diagnostics.iter().filter(|p| p.level == toa_core::Level::Error);
        let structure =
            verdict(has_errors(&tree.problems) || errors().any(|p| matches!(p.section.as_ref(), "3.1" | "2.1")));
        let tree_hash = if draft {
            Status::Draft
        } else if v.hash.is_none() || has_errors(&tree.problems) {
            Status::Unchecked
        } else {
            verdict(errors().any(|p| p.code == "E_NAME_MISMATCH"))
        };
        let file = tree::type_file(kind);
        let manifest = verdict(
            m.is_none()
                || errors().any(|p| {
                    p.code != "E_NAME_MISMATCH"
                        && !matches!(p.section.as_ref(), "3.1" | "2.1" | "2.2")
                        && !p.path.starts_with(&file)
                }),
        );
        let mut unchecked = vec![];
        let type_check = if let Some(manifest) = m.filter(|_| toa_types::is_known(kind)) {
            let o = toa_types::Object { manifest, type_file: tf, files: &tree.files };
            let ps = toa_types::check(kind, &o, index, if draft { Checked::Draft } else { Checked::Object });
            let status = verdict(has_errors(&ps) || (tf.is_none() && tree.bytes(&file).is_some()));
            diagnostics.extend(ps);
            if kind == "lay" {
                unchecked = toa_types::lay_unchecked(&o, index);
            }
            status
        } else {
            Status::Unchecked
        };
        let checks = Checks { structure, tree_hash, manifest, type_check };
        let deps = m.map(object::dependencies).unwrap_or_default();
        let refs = m.map(object::references).unwrap_or_default();
        let roles = toa_types::definition(kind)
            .zip(tf)
            .map(|(schema, node)| {
                schema.marks(node).places.into_iter().map(|p| Role { pointer: p.pointer, target: p.text }).collect()
            })
            .unwrap_or_default();
        let history = tree
            .bytes("history.json")
            .and_then(|b| match history::read(b) {
                Ok(h) => Some(h.history),
                Err(e) => {
                    diagnostics.push(Problem::error("E_HISTORY", "3.4", "history.json", e));
                    None
                }
            })
            .unwrap_or_default();
        Object {
            id: id.into(),
            kind: kind.into(),
            draft,
            hash: v.hash.clone(),
            checks,
            diagnostics,
            unchecked,
            manifest: m.map(manifest::to_json).unwrap_or_default(),
            definition: tf.map(manifest::to_json).unwrap_or_default(),
            roles,
            dependencies: deps.objects(),
            references: refs.objects(),
            reference_files: refs.file.into_iter().map(|item| item.file).collect(),
            external: deps.file.iter().map(|item| reconcile(id, item)).collect(),
            base: m.and_then(object::base),
            history,
            files: tree.files.iter().map(|(p, b)| (p.clone(), b.len())).collect(),
            mtime: tree.mtime,
            git: tree.git,
        }
    }
}

pub const PREVIEW_LIMIT: usize = 128 * 1024;
#[derive(Serialize)]
pub struct Preview {
    pub text: Option<String>,
    pub truncated: bool,
}
pub fn preview(bytes: &[u8]) -> Preview {
    let truncated = bytes.len() > PREVIEW_LIMIT;
    let b = &bytes[..bytes.len().min(PREVIEW_LIMIT)];
    let text = if b.contains(&0) {
        None
    } else {
        match std::str::from_utf8(b) {
            Ok(s) => Some(s.to_owned()),
            Err(e) if truncated && e.error_len().is_none() => {
                std::str::from_utf8(&b[..e.valid_up_to()]).ok().map(str::to_owned)
            }
            _ => None,
        }
    };
    Preview { text, truncated }
}
