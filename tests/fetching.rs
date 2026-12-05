//! Fetching by the fixed steps and fallbacks of 7.3, through a transport that sends the address
//! of the library to a repository on this machine and records what it was asked for: nothing
//! connects to a network.

#[path = "support.rs"]
mod support;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use support::{library, temp, write};
use toa_repo::git::{Depth, DirTree, Git, ListEntry, Result};
use toa_repo::seal::{self, SealOptions};

const ADDRESS: &str = "https://example.org/lib.git";

/// The reading git of the tests, with fetching from [`ADDRESS`] sent to `to`; every fetch is
/// recorded.
struct Mapped {
    inner: Box<dyn Git>,
    to: String,
    asked: RefCell<Vec<String>>,
    /// Wants refused, as a server that does not give objects by their ids refuses them.
    refused: Vec<String>,
    /// Whole branches refused (only their latest commit is given).
    full_refused: bool,
}

impl Git for Mapped {
    fn toplevel(&self, dir: &Path) -> Result<Option<PathBuf>> {
        self.inner.toplevel(dir)
    }
    fn git_dir(&self, dir: &Path) -> Result<PathBuf> {
        self.inner.git_dir(dir)
    }
    fn object_format(&self, repo: &Path) -> Result<String> {
        self.inner.object_format(repo)
    }
    fn resolve_commit(&self, repo: &Path, rev: &str) -> Result<Option<String>> {
        self.inner.resolve_commit(repo, rev)
    }
    fn object_at(&self, repo: &Path, commit: &str, path: &str) -> Result<Option<String>> {
        self.inner.object_at(repo, commit, path)
    }
    fn is_ancestor(&self, repo: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
        self.inner.is_ancestor(repo, ancestor, descendant)
    }
    fn list_tree(&self, repo: &Path, tree_ish: &str, max_entries: usize) -> Result<Vec<ListEntry>> {
        self.inner.list_tree(repo, tree_ish, max_entries)
    }
    fn object_size(&self, repo: &Path, id: &str) -> Result<Option<u64>> {
        self.inner.object_size(repo, id)
    }
    fn read_blob(&self, repo: &Path, id: &str, max: u64) -> Result<Vec<u8>> {
        self.inner.read_blob(repo, id, max)
    }
    fn close_repository(&self, repo: &Path) {
        self.inner.close_repository(repo);
    }
    fn tree_of_dir(&self, root: &Path, rel: &str) -> Result<DirTree> {
        self.inner.tree_of_dir(root, rel)
    }
    fn init_bare(&self, dir: &Path) -> Result<()> {
        self.inner.init_bare(dir)
    }
    fn fetch(&self, repo: &Path, address: &str, wants: &[&str], depth: Depth) -> Result<()> {
        assert_eq!(address, ADDRESS, "only the library's address is fetched from");
        let shown = match depth {
            Depth::Latest => " (shallow)",
            Depth::Whole => " (whole)",
            Depth::AsIs => "",
        };
        self.asked.borrow_mut().push(format!("{}{shown}", wants.join(" ")));
        let branch = wants.iter().any(|w| w.starts_with("refs/heads/"));
        if wants.iter().any(|w| self.refused.iter().any(|r| r == w))
            || (branch && depth == Depth::Whole && self.full_refused)
        {
            return Err(toa_repo::git::GitError::Failed {
                command: "fetch".into(),
                code: Some(128),
                stderr: "not our ref".into(),
            });
        }
        self.inner.fetch(repo, &self.to, wants, depth)
    }
}

fn fetcher<'a>(g: &'a Mapped, ws: &Path, store: &Path) -> toa_repo::fetch::Fetcher<'a> {
    let mut f = toa_repo::fetch::Fetcher::new(g, toa_repo::find::Finder::new(Vec::new(), Vec::new()), store.into());
    f.set_lists(vec![toa_repo::fetch::read_workspace(&ws.join("workspace.source.jsonl")).unwrap()]);
    f.allowed.insert("example.org".into());
    f
}

fn assert_temporary_repository_removed(into: &Path) {
    let leftovers: Vec<_> = std::fs::read_dir(into)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().starts_with(".toa-tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temporary Git repository not removed: {leftovers:?}");
}

/// A source without a commit: the path is read in the latest commit of the publication branch
/// (7.3); a removed object, by the commit and path of its removal record.
#[test]
fn the_fallbacks_of_7_3() {
    let home = temp("fetching-home");
    let lib = temp("fetching-lib");
    library(&home, &lib);
    let sg = support::system_git(&home);
    write(&lib.join("doc/a/doc_draft-a/toa.yaml"), b"toa: 1\ntype: doc\ntitle: A\nlicense: MIT\n");
    write(&lib.join("doc/a/doc_draft-a/README.md"), b"a\n");
    seal::seal(&sg, &lib.join("doc/a"), &SealOptions::default()).unwrap();
    let a = std::fs::read_dir(lib.join("doc/a"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("doc_") && !n.contains('.'))
        .unwrap();
    let first = support::commit_all(&home, &lib, "a");
    // the object is removed, a removal record left with its commit and path (4.2)
    std::fs::remove_dir_all(lib.join("doc/a").join(&a)).unwrap();
    let _ = std::fs::remove_file(lib.join(format!("doc/a/{a}.source.jsonl")));
    let rec = format!(
        "{{\n  \"toa\": \"removed/2\",\n  \"object\": \"{a}\",\n  \"commit\": \"{first}\",\n  \"path\": \"doc/a/{a}\"\n}}\n"
    );
    write(&lib.join(format!("doc/a/{a}.removed.json")), rec.as_bytes());
    support::commit_all(&home, &lib, "removed");

    let ws = temp("fetching-ws");
    let line = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{a}\", \"sources\": [{{\"git\": \"{ADDRESS}\", \"path\": \"doc/a/{a}\"}}]}}\n"
    );
    write(&ws.join("workspace.source.jsonl"), line.as_bytes());
    let to = lib.to_string_lossy().replace('\\', "/");
    let tree = a[4..].to_string();
    let run = |refused: Vec<String>, full_refused: bool| -> String {
        let into = temp("fetching-into");
        let g =
            Mapped { inner: support::reader(&home), to: to.clone(), asked: RefCell::default(), refused, full_refused };
        let mut f = fetcher(&g, &ws, &into);
        let got = f.fetch(&a, &into, false).unwrap_or_else(|e| panic!("{e:?}; asked {:?}", g.asked.borrow()));
        assert!(into.join(&a).join("toa.yaml").is_file());
        drop(f);
        assert_temporary_repository_removed(&into);
        let asked = g.asked.borrow().clone();
        assert!(asked[0].starts_with(&tree), "by name first: {asked:?}");
        // the whole history only for the fallback to the whole library (review 8, M32; Fable
        // R8-4): never by name, nor for the latest commit
        let whole: Vec<&String> = asked.iter().filter(|w| w.ends_with("(whole)")).collect();
        assert!(whole.iter().all(|w| w.starts_with("refs/heads/")), "{asked:?}");
        if got.from.contains("by name") {
            assert!(whole.is_empty(), "{asked:?}");
        }
        got.from
    };
    assert!(run(Vec::new(), false).contains("by name"));
    // not given by its id: the path in the latest commit of main no longer holds it; the
    // whole library does
    let w = run(vec![tree.clone()], false);
    assert!(w.contains("whole library"), "{w}");
    // nor the whole library: the removal record's commit and path
    assert!(run(vec![tree.clone()], true).contains("removal record"));
}

/// A source without a commit, the object still at its path: found there in the latest commit
/// of the publication branch, when the server does not give it by its id (7.3).
#[test]
fn by_path_in_the_latest_commit() {
    let home = temp("fetching2-home");
    let lib = temp("fetching2-lib");
    library(&home, &lib);
    let sg = support::system_git(&home);
    write(&lib.join("doc/a/doc_draft-a/toa.yaml"), b"toa: 1\ntype: doc\ntitle: A\nlicense: MIT\n");
    write(&lib.join("doc/a/doc_draft-a/README.md"), b"a\n");
    seal::seal(&sg, &lib.join("doc/a"), &SealOptions::default()).unwrap();
    let a = std::fs::read_dir(lib.join("doc/a"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("doc_") && !n.contains('.'))
        .unwrap();
    support::commit_all(&home, &lib, "a");
    let ws = temp("fetching2-ws");
    let line = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{a}\", \"sources\": [{{\"git\": \"{ADDRESS}\", \"path\": \"doc/a/{a}\"}}]}}\n"
    );
    write(&ws.join("workspace.source.jsonl"), line.as_bytes());
    let into = temp("fetching2-into");
    let g = Mapped {
        inner: support::reader(&home),
        to: lib.to_string_lossy().replace('\\', "/"),
        asked: RefCell::default(),
        refused: vec![a[4..].to_string()],
        full_refused: true,
    };
    let mut f = fetcher(&g, &ws, &into);
    let got = f.fetch(&a, &into, false).unwrap_or_else(|e| panic!("{e:?}; asked {:?}", g.asked.borrow()));
    assert!(got.from.contains("by commit and path"), "{}", got.from);
    drop(f);
    assert_temporary_repository_removed(&into);
    // the source list beside it, by the same path in the latest commit, though the source has no
    // commit (7.3)
    assert!(into.join(format!("{a}.source.jsonl")).is_file());
    assert!(g
        .asked
        .borrow()
        .iter()
        .any(|w| w.starts_with("refs/heads/main:refs/toa/lists/") && w.ends_with("(shallow)")));
}

/// The `dependencies` cached for a name from every source, kept apart by where they came from
/// (codex-t4): the workspace lists, the list of a library given by address, the source list
/// beside an object fetched. When the workspace lists are set anew, what the other two gave is
/// still there: a `Fetcher` used again says what a new one says, and the workspace lists, read
/// first, are taken first, as a new one reads them.
#[test]
fn dependencies_of_every_source_after_new_lists() {
    let home = temp("fetching3-home");
    let lib = temp("fetching3-lib");
    library(&home, &lib);
    let sg = support::system_git(&home);
    write(&lib.join("doc/y/doc_draft-y/toa.yaml"), b"toa: 1\ntype: doc\ntitle: Why\nlicense: MIT\n");
    write(&lib.join("doc/y/doc_draft-y/README.md"), b"y\n");
    seal::seal(&sg, &lib.join("doc/y"), &SealOptions::default()).unwrap();
    let y = std::fs::read_dir(lib.join("doc/y"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("doc_") && !n.contains('.'))
        .unwrap();
    let name = |c: char| format!("doc_{}", c.to_string().repeat(40));
    let (x, z, d, e, f2) = (name('a'), name('c'), name('d'), name('e'), name('f'));
    let commit = "2".repeat(40);
    // the library's list gives x with d; the list beside y gives z with f
    write(
        &lib.join("library.source.jsonl"),
        format!("{{\"toa\": \"source/2\"}}\n{{\"object\": \"{x}\", \"sources\": [{{\"local\": \"doc/x/{x}\"}}], \"dependencies\": [\"{d}\"]}}\n")
            .as_bytes(),
    );
    let beside = lib.join(format!("doc/y/{y}.source.jsonl"));
    let b = std::fs::read_to_string(&beside).unwrap_or_else(|_| "{\"toa\": \"source/2\"}\n".into());
    let b = format!(
        "{b}{{\"object\": \"{z}\", \"sources\": [{{\"git\": \"{ADDRESS}\", \"commit\": \"{commit}\", \"path\": \"doc/z/{z}\"}}], \"dependencies\": [\"{f2}\"]}}\n"
    );
    write(&beside, b.as_bytes());
    support::commit_all(&home, &lib, "lib");
    // the first workspace list gives x with e, y, and z with f; the second only y
    let at = |n: &str, deps: Option<&str>| {
        let deps = deps.map(|d| format!(", \"dependencies\": [\"{d}\"]")).unwrap_or_default();
        format!("{{\"object\": \"{n}\", \"sources\": [{{\"git\": \"{ADDRESS}\", \"path\": \"doc/y/{n}\"}}]{deps}}}\n")
    };
    let (ws1, ws2) = (temp("fetching3-ws1"), temp("fetching3-ws2"));
    let head = "{\"toa\": \"source/2\"}\n";
    write(
        &ws1.join("workspace.source.jsonl"),
        format!("{head}{}{}{}", at(&x, Some(&e)), at(&y, None), at(&z, Some(&f2))).as_bytes(),
    );
    write(&ws2.join("workspace.source.jsonl"), format!("{head}{}", at(&y, None)).as_bytes());
    let g = Mapped {
        inner: support::reader(&home),
        to: lib.to_string_lossy().replace('\\', "/"),
        asked: RefCell::default(),
        refused: Vec::new(),
        full_refused: false,
    };
    let deps = |f: &mut toa_repo::fetch::Fetcher, n: &str| match f.locate(n) {
        Ok(toa_repo::fetch::Located::There { dependencies, .. }) => dependencies,
        other => panic!("{n}: {other:?}"),
    };
    let into = temp("fetching3-into");
    let mut f = fetcher(&g, &ws1, &into);
    f.addresses = vec![ADDRESS.into()];
    assert_eq!(deps(&mut f, &x), Some(vec![e.clone()]), "the workspace list first");
    assert_eq!(deps(&mut f, &z), Some(vec![f2.clone()]));
    f.fetch(&y, &into, false).unwrap_or_else(|e| panic!("{e:?}; asked {:?}", g.asked.borrow()));
    f.set_lists(vec![toa_repo::fetch::read_workspace(&ws2.join("workspace.source.jsonl")).unwrap()]);
    assert_eq!(deps(&mut f, &x), Some(vec![d.clone()]), "the library's list");
    assert_eq!(deps(&mut f, &z), Some(vec![f2.clone()]), "the list beside y");
    drop(f);
    let into2 = temp("fetching3-into2");
    let mut fresh = fetcher(&g, &ws2, &into2);
    fresh.addresses = vec![ADDRESS.into()];
    assert_eq!(deps(&mut fresh, &x), Some(vec![d.clone()]), "as a new Fetcher says");
}
