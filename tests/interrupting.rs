//! A stop asked for (Ctrl-C) while freezing (7.1, docs/toa-commands.md 2.7), at a set point: a
//! git that asks to stop as it hands back its trees. Its own test program, as the stop is the
//! process's: no other test runs beside it.

#[path = "support.rs"]
mod support;

use std::path::{Path, PathBuf};

use support::{library, temp, write};
use toa_repo::git::{DirTree, FileAt, FilesAt, Git, ListEntry, Result, SystemGit};
use toa_repo::seal::{self, SealOptions, Stop};

/// The system git, but the user asks to stop just as git hands back the trees of the objects
/// written (step 3.4).
struct StopAtTrees(SystemGit);

impl Git for StopAtTrees {
    fn toplevel(&self, dir: &Path) -> Result<Option<PathBuf>> {
        self.0.toplevel(dir)
    }
    fn git_dir(&self, dir: &Path) -> Result<PathBuf> {
        self.0.git_dir(dir)
    }
    fn object_format(&self, repo: &Path) -> Result<String> {
        self.0.object_format(repo)
    }
    fn resolve_commit(&self, repo: &Path, rev: &str) -> Result<Option<String>> {
        self.0.resolve_commit(repo, rev)
    }
    fn object_at(&self, repo: &Path, commit: &str, path: &str) -> Result<Option<String>> {
        self.0.object_at(repo, commit, path)
    }
    fn is_ancestor(&self, repo: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
        self.0.is_ancestor(repo, ancestor, descendant)
    }
    fn list_tree(&self, repo: &Path, tree_ish: &str, max_entries: usize) -> Result<Vec<ListEntry>> {
        self.0.list_tree(repo, tree_ish, max_entries)
    }
    fn object_size(&self, repo: &Path, id: &str) -> Result<Option<u64>> {
        self.0.object_size(repo, id)
    }
    fn read_blob(&self, repo: &Path, id: &str, max: u64) -> Result<Vec<u8>> {
        self.0.read_blob(repo, id, max)
    }
    fn tree_of_dir(&self, root: &Path, rel: &str) -> Result<DirTree> {
        self.0.tree_of_dir(root, rel)
    }
    fn tree_of_files(&self, root: &Path, rel: &str, files: &[FileAt<'_>]) -> Result<DirTree> {
        self.0.tree_of_files(root, rel, files)
    }
    fn trees_of_dirs(&self, root: &Path, rels: &[String]) -> Vec<Result<DirTree>> {
        let trees = self.0.trees_of_dirs(root, rels);
        toa_repo::interrupt();
        trees
    }
    fn trees_of_files(&self, root: &Path, dirs: &[FilesAt]) -> Vec<Result<DirTree>> {
        self.0.trees_of_files(root, dirs)
    }
    fn init_bare(&self, dir: &Path) -> Result<()> {
        self.0.init_bare(dir)
    }
    fn fetch(&self, repo: &Path, address: &str, wants: &[&str], depth: toa_repo::git::Depth) -> Result<()> {
        self.0.fetch(repo, address, wants, depth)
    }
}

/// Stopped after git checked the objects written, freezing undoes them (codex-r3): no object,
/// no list of sources, nothing temporary is left; the drafts are as they were.
#[test]
fn a_stop_while_git_checks_undoes_the_freeze() {
    let home = temp("stop-home");
    let lib = temp("stop-lib");
    library(&home, &lib);
    let g = StopAtTrees(support::system_git(&home));
    write(&lib.join("ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
    write(&lib.join("ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
    write(&lib.join("doc_draft-b/toa.yaml"), b"toa: 1\ntype: doc\ntitle: B\n");
    write(&lib.join("doc_draft-b/README.md"), b"hello\n");
    let before = |d: &Path| {
        let mut v: Vec<String> =
            std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    };
    let was = before(&lib);
    let opts = SealOptions { tools: Some(support::tools()), ..SealOptions::default() };
    match seal::freeze(&g, &lib, &opts) {
        Err(Stop::Io { message, restored }) => {
            assert_eq!(message, "interrupted");
            assert!(restored);
        }
        other => panic!("{other:?}"),
    }
    assert!(toa_repo::interrupted(), "the git of the test asked to stop");
    assert_eq!(before(&lib), was, "nothing frozen or temporary is left");
}
