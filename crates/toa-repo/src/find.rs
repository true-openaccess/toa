//! Finding an object by its name on this machine (docs/toa-commands.md 2.4), in this order:
//!
//! 1. the directories of the objects and drafts a command is given as directories;
//! 2. the current directory, an object directory placed right in it;
//! 3. the workspace: the directories given with `-w`, and those the workspace lists name by
//!    `local` sources, at any depth.
//!
//! Every copy found is verified from its files (7.4) before it is used. The subdirectories of the
//! current directory are not walked, nor the git repository it is in.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where to look, and what was found.
#[derive(Debug, Default)]
pub struct Finder {
    direct: Vec<PathBuf>,
    deep: Vec<PathBuf>,
    index: Option<BTreeMap<String, Vec<PathBuf>>>,
    found: BTreeMap<String, Option<PathBuf>>,
    /// Whether each copy looked at verified, by its path: kept when the order of looking changes
    /// and `found` is made again (gemini-15).
    verified: BTreeMap<PathBuf, bool>,
}

impl Finder {
    /// Look right in `direct` (in order), then at any depth under `deep`.
    pub fn new(direct: Vec<PathBuf>, deep: Vec<PathBuf>) -> Finder {
        Finder { direct, deep, ..Finder::default() }
    }

    /// The directories looked in right in them.
    pub fn direct(&self) -> &[PathBuf] {
        &self.direct
    }

    /// Look right in `dir` first: the directory of an object given as a directory (2.4 step 1).
    pub fn look_first(&mut self, dir: PathBuf) {
        if self.direct.first() != Some(&dir) {
            self.direct.retain(|p| p != &dir);
            self.direct.insert(0, dir);
            self.found.clear();
        }
    }

    /// The directories looked in at any depth.
    pub fn deep(&self) -> &[PathBuf] {
        &self.deep
    }

    fn index(&mut self) -> &BTreeMap<String, Vec<PathBuf>> {
        if self.index.is_none() {
            let mut m: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for r in &self.deep {
                if let Ok(s) = crate::seal::scan(r) {
                    for o in s.objects {
                        if let Some(n) = o.file_name().and_then(|n| n.to_str()) {
                            m.entry(n.to_string()).or_default().push(o.clone());
                        }
                    }
                }
            }
            self.index = Some(m);
        }
        self.index.as_ref().expect("made above")
    }

    /// Every place a copy of `name` is, unverified, in the order of looking.
    pub fn candidates(&mut self, name: &str) -> Vec<PathBuf> {
        // Drafts are only considered next to the supplied directory (2.4).
        let draft = toa_core::name::is_draft_name(name);
        if !draft && !toa_core::name::is_object_name(name) {
            return Vec::new();
        }
        let mut out: Vec<PathBuf> =
            self.direct.iter().map(|d| d.join(name)).filter(|p| crate::fs::is_real_dir(p)).collect();
        if draft {
            return out;
        }
        for p in self.index().get(name).cloned().unwrap_or_default() {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// The first verified object, or the draft beside the given directory.
    pub fn find(&mut self, name: &str) -> Option<PathBuf> {
        if let Some(f) = self.found.get(name) {
            return f.clone();
        }
        let mut hit = None;
        for p in self.candidates(name) {
            if toa_core::name::is_draft_name(name)
                || *self.verified.entry(p.clone()).or_insert_with(|| {
                    crate::fs::verify_dir(&p).is_ok_and(|v| !toa_core::problem::has_errors(&v.problems))
                })
            {
                hit = Some(p);
                break;
            }
        }
        self.found.insert(name.to_string(), hit.clone());
        hit
    }
}

impl Finder {
    /// The copies of `name` that are here but do not verify from their files, each with why: the
    /// first error `toa verify` would give, and where to ask it for all (7.4).
    pub fn rejected(&mut self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        for p in self.candidates(name) {
            let shown = p.display().to_string().replace('\\', "/");
            let why = match crate::fs::verify_dir(&p) {
                // the file it is about too, which the message alone may not say
                Ok(v) => match v.problems.iter().find(|x| x.is_error()) {
                    Some(x) if x.path.is_empty() => format!("{}: {}", x.code, x.message),
                    Some(x) => format!("{} {}: {}", x.code, x.path.replace('\\', "/"), x.message),
                    None => continue,
                },
                Err(e) => e.to_string(),
            };
            out.push(format!(
                "{shown} is here but does not verify from its files ({why}; toa verify {shown} gives all)"
            ));
        }
        out
    }
}

/// The directory a directory given on the command line is in: `.` for a bare name.
pub fn parent_of(p: &Path) -> PathBuf {
    p.parent().map(Path::to_path_buf).filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| PathBuf::from("."))
}
