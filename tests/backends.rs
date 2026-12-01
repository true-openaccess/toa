//! The system git and the built-in git side by side (docs/lines/tools.md 9.4, 9.5): what they
//! read from the same repositories must be the same; fetching, both must refuse the same bad
//! trees before anything enters the repository; the built-in git must refuse repositories it
//! cannot read completely, saying that git is needed.

#[path = "support.rs"]
mod support;

use std::path::Path;

use support::{commit_all, git, library, temp, write};
use toa_core::hash;
use toa_repo::git::{Git, GitError};
use toa_repo::{library, seal};

/// Both gits as the tests run them, with local addresses allowed for fetching.
fn both(home: &Path) -> Vec<(&'static str, Box<dyn Git>)> {
    let mut s = support::system_git(home);
    s.allow_protocol = "https:ssh:file".into();
    vec![("system", Box::new(s)), ("builtin", Box::new(support::builtin_git()))]
}

/// A library with some history: two commits, a merge, an annotated tag, a branch.
fn a_library(home: &Path) -> (support::Scratch, Vec<String>) {
    let lib = temp("backends-lib");
    library(home, &lib);
    let g = support::system_git(home);
    let opts = seal::SealOptions::default();
    write(&lib.join("ifc/x/ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
    write(&lib.join("ifc/x/ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
    write(&lib.join("ifc/x/ifc_draft-a/README.md"), "caf\u{e9}\n".as_bytes());
    seal::seal(&g, &lib.join("ifc/x"), &opts).unwrap();
    let c1 = commit_all(home, &lib, "first");
    git(home, &lib, &["checkout", "--quiet", "-b", "side"], None);
    write(&lib.join("doc/d/doc_draft-d/toa.yaml"), b"toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n");
    write(&lib.join("doc/d/doc_draft-d/README.md"), b"hello\n");

    seal::seal(&g, &lib.join("doc/d"), &opts).unwrap();
    let side = commit_all(home, &lib, "side");
    git(home, &lib, &["checkout", "--quiet", "main"], None);
    write(&lib.join("notes.txt"), b"n\n");
    let c2 = commit_all(home, &lib, "second");
    git(home, &lib, &["merge", "--quiet", "--no-ff", "-m", "merge", "side"], None);
    let merge = git(home, &lib, &["rev-parse", "HEAD"], None);
    git(home, &lib, &["tag", "-a", "-m", "v1", "v1", &c2], None);
    git(home, &lib, &["remote", "add", "origin", "https://example.org/lib.git"], None);
    (lib, vec![c1, side, c2, merge])
}

#[test]
fn both_gits_read_the_same() {
    let home = temp("backends-home");
    let (lib, commits) = a_library(&home);
    let [c1, side, c2, merge] = [&commits[0], &commits[1], &commits[2], &commits[3]];
    let mut seen: Vec<(String, String)> = Vec::new();
    for (label, g) in both(&home) {
        let g = g.as_ref();
        let mut r = Vec::new();
        r.push(format!("{:?}", g.toplevel(&lib).unwrap().map(|p| p.canonicalize().unwrap())));
        r.push(format!("{:?}", g.git_dir(&lib).unwrap().canonicalize().unwrap()));
        r.push(g.object_format(&lib).unwrap());
        for rev in ["HEAD", "main", "side", "v1", "refs/heads/main", "HEAD~1", "HEAD^2", c1.as_str(), "nothing"] {
            r.push(format!("{rev} {:?}", g.resolve_commit(&lib, rev).unwrap()));
        }
        r.push(format!("{:?}", g.object_at(&lib, merge, "ifc/x").unwrap()));
        r.push(format!("{:?}", g.object_at(&lib, merge, "ifc/none").unwrap()));
        for (a, d) in [(c1, merge), (side, merge), (merge, c1), (c2, side)] {
            r.push(format!("{}", g.is_ancestor(&lib, a, d).unwrap()));
        }
        let listing = g.list_tree(&lib, merge, 1000).unwrap();
        r.push(format!("{listing:?}"));
        assert!(matches!(g.list_tree(&lib, merge, 2), Err(GitError::TooLarge(_))), "{label}");
        let blob = listing.iter().find(|e| e.path.ends_with("README.md")).unwrap();
        r.push(format!("{:?} {:?}", g.object_size(&lib, &blob.id).unwrap(), g.read_blob(&lib, &blob.id, 100).unwrap()));
        assert!(matches!(g.read_blob(&lib, &blob.id, 2), Err(GitError::TooLarge(_))), "{label}");
        r.push(format!("{:?}", g.object_size(&lib, &"0".repeat(40)).unwrap()));
        let check = library::check(g, &lib, merge, Some(c1), &Default::default()).unwrap();
        r.push(format!("{:?} {:?}", check.problems, check.objects));
        seen.push((label.to_string(), r.join("\n")));
    }
    assert_eq!(seen[0].1, seen[1].1, "system and built-in read differently");
}

fn object(home: &Path, repo: &Path, kind: &str, bytes: &[u8]) -> String {
    let mut args = vec!["hash-object", "-w", "--stdin"];
    if kind != "blob" {
        args.extend(["-t", kind, "--literally"]);
    }
    git(home, repo, &args, Some(bytes))
}

/// One entry of a tree body: mode, name, id.
type Row<'a> = (&'a str, &'a [u8], &'a str);
/// A case: label, the entries of the tree, whether git's fsck accepts it.
type Case<'a> = (&'a str, Vec<Row<'a>>, bool);

fn body(entries: &[Row]) -> Vec<u8> {
    let mut b = Vec::new();
    for (mode, name, id) in entries {
        b.extend_from_slice(mode.as_bytes());
        b.push(b' ');
        b.extend_from_slice(name);
        b.push(0);
        b.extend_from_slice(&hash::from_hex(id).unwrap());
    }
    b
}

/// Fetching the 11 bad trees of 9.4 and a good one: git's `fetch.fsckObjects` and the built-in
/// check (7.3 step 4) refuse the same ones, and leave nothing in the repository.
#[test]
fn both_gits_refuse_the_same_objects_when_fetching() {
    let home = temp("backends-fetch-home");
    let src = temp("backends-fetch-src");
    git(&home, &src, &["init", "--quiet", "--bare", "--object-format=sha1"], None);
    let x = object(&home, &src, "blob", b"x\n");
    let m = object(&home, &src, "blob", b"toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n");
    let sub = object(&home, &src, "tree", &body(&[("100644", b"a", &x)]));
    let cases: Vec<Case> = vec![
        ("good", vec![("100644", b"a", &x), ("100644", b"toa.yaml", &m)], true),
        ("zero-padded-mode", vec![("0100644", b"a", &x), ("100644", b"toa.yaml", &m)], false),
        ("slash-in-name", vec![("100644", b"a/b", &x), ("100644", b"toa.yaml", &m)], false),
        ("dotdot", vec![("40000", b"..", &sub), ("100644", b"toa.yaml", &m)], false),
        ("dotgit", vec![("40000", b".git", &sub), ("100644", b"toa.yaml", &m)], false),
        ("dotgit-upper", vec![("40000", b".GIT", &sub), ("100644", b"toa.yaml", &m)], false),
        ("dotgit-ntfs-short", vec![("40000", b"GIT~1", &sub), ("100644", b"toa.yaml", &m)], false),
        ("unsorted", vec![("100644", b"toa.yaml", &m), ("100644", b"a", &x)], false),
        ("duplicate", vec![("100644", b"a", &x), ("100644", b"a", &x), ("100644", b"toa.yaml", &m)], false),
        ("empty-name", vec![("100644", b"", &x), ("100644", b"toa.yaml", &m)], false),
        // git's fsck accepts these two; the listing check of step 5 refuses them later
        ("executable", vec![("100755", b"run.sh", &x), ("100644", b"toa.yaml", &m)], true),
        ("symlink", vec![("120000", b"link", &x), ("100644", b"toa.yaml", &m)], true),
    ];
    let address = src.to_string_lossy().replace('\\', "/");
    let mut failures = Vec::new();
    for (label, entries, accepted) in &cases {
        let t = object(&home, &src, "tree", &body(entries));
        let root = object(&home, &src, "tree", &body(&[("40000", b"doc", &t)]));
        let commit = git(&home, &src, &["commit-tree", &root, "-m", label], None);
        git(&home, &src, &["update-ref", &format!("refs/heads/{label}"), &commit], None);
        let mut results = Vec::new();
        for (backend, g) in both(&home) {
            let dst = temp(&format!("backends-fetch-{label}-{backend}"));
            g.init_bare(&dst).unwrap();
            let want = format!("refs/heads/{label}:refs/toa/case");
            let r = g.fetch(&dst, &address, &[want.as_str()], toa_repo::git::Depth::AsIs);
            let has = support::system_git(&home).object_size(&dst, &t).unwrap().is_some();
            let ref_set = support::system_git(&home).resolve_commit(&dst, "refs/toa/case").ok().flatten();
            if r.is_ok() != *accepted {
                failures.push(format!("{label} {backend}: {r:?}"));
            }
            if r.is_err() && (has || ref_set.is_some()) {
                failures.push(format!("{label} {backend}: refused, but left the objects or the ref behind"));
            }
            if r.is_ok() && (!has || ref_set.as_deref() != Some(commit.as_str())) {
                failures.push(format!("{label} {backend}: accepted, but the objects or the ref are missing"));
            }
            results.push(r.is_ok());
            eprintln!(
                "{label} {backend}: {}",
                match &r {
                    Ok(()) => "accepted".to_string(),
                    Err(e) => e.to_string(),
                }
            );
        }
        if results[0] != results[1] {
            failures.push(format!("{label}: the two gits disagree"));
        }
    }
    // a tree by its id, shallow: the history is not needed
    for (backend, g) in both(&home) {
        let dst = temp(&format!("backends-fetch-shallow-{backend}"));
        g.init_bare(&dst).unwrap();
        let want = "refs/heads/good:refs/toa/good";
        if let Err(e) = g.fetch(&dst, &address, &[want], toa_repo::git::Depth::Latest) {
            failures.push(format!("shallow {backend}: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Repositories the built-in git cannot read completely: refs in the reftable format, and
/// partial clones. It says that git is needed, and never answers "not found".
#[test]
fn the_builtin_git_asks_for_git_where_it_cannot_read() {
    let home = temp("backends-needs-home");
    let b = support::builtin_git();
    let sys = support::system_git(&home);
    let (major, minor) = sys.version().unwrap();

    if (major, minor) >= (2, 45) {
        let r = temp("backends-reftable");
        git(&home, &r, &["init", "--quiet", "--ref-format=reftable", "--object-format=sha1"], None);
        write(&r.join("a.txt"), b"a\n");
        let c = commit_all(&home, &r, "one");
        assert_eq!(sys.resolve_commit(&r, "HEAD").unwrap().as_deref(), Some(c.as_str()));
        for res in [b.resolve_commit(&r, "HEAD").map(|_| ()), b.list_tree(&r, &c, 10).map(|_| ())] {
            assert!(matches!(res, Err(GitError::NeedsGit(_))), "reftable: {res:?}");
        }
    } else {
        eprintln!("git {major}.{minor} cannot make reftable repositories; not tested here");
    }

    // a partial clone: only trees, the files fetched when needed
    let src = temp("backends-partial-src");
    library(&home, &src);
    write(&src.join("a.txt"), b"a\n");
    commit_all(&home, &src, "one");
    git(&home, &src, &["config", "uploadpack.allowFilter", "true"], None);
    let dst = temp("backends-partial");
    let url = format!("file://{}", src.to_string_lossy().replace('\\', "/"));
    let url = if url.starts_with("file:///") { url } else { url.replacen("file://", "file:///", 1) };
    git(&home, &dst, &["clone", "--quiet", "--filter=blob:none", "--no-checkout", &url, "."], None);
    let res = b.list_tree(&dst, "HEAD", 10);
    assert!(matches!(res, Err(GitError::NeedsGit(ref m)) if m.contains("partial")), "partial clone: {res:?}");
    assert!(sys.list_tree(&dst, "HEAD", 10).is_ok());
}

/// Sealing without the system git: in a repository it stops, as the second computation needs
/// the git installed (7.1 step 3.4; docs/toa-commands.md 3.3); outside one it seals, the second
/// computation said not made, with the same names as the system git gives.
#[test]
fn sealing_without_the_system_git() {
    let home = temp("backends-seal-home");
    let mut names = Vec::new();
    for (label, g) in both(&home) {
        let lib = temp(&format!("backends-seal-{label}"));
        library(&home, &lib);
        write(&lib.join("ifc/x/ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
        write(&lib.join("ifc/x/ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
        let opts = seal::SealOptions::default();
        let r = seal::seal(g.as_ref(), &lib.join("ifc/x"), &opts);
        if label == "builtin" {
            match r {
                Err(seal::Stop::Problems(ps)) => assert_eq!(ps[0].code, "E_SEAL_NO_GIT", "{ps:?}"),
                other => panic!("{other:?}"),
            }
            assert!(lib.join("ifc/x/ifc_draft-a").is_dir(), "nothing changed");
            let out = temp("backends-seal-outside");
            write(&out.join("ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
            write(&out.join("ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
            let r = seal::seal(g.as_ref(), &out, &opts).unwrap();
            assert!(r.unchecked.iter().any(|(w, _)| w.contains("second computation")), "{:?}", r.unchecked);
            names.push(r.objects[0].1.clone());
        } else {
            let r = r.unwrap();
            assert!(r.unchecked.iter().all(|(w, _)| !w.contains("second computation")), "{:?}", r.unchecked);
            names.push(r.objects[0].1.clone());
        }
    }
    assert_eq!(names[0], names[1]);
}

/// The user's `insteadOf` rewrites an address: the system git says to what, without connecting,
/// so that the host of that one is asked about too (2.5). The built-in git rewrites nothing.
#[test]
fn rewritten_addresses() {
    let home = temp("backends-rewrite");
    let g = support::system_git(&home);
    std::fs::write(
        home.join("gitconfig"),
        "[url \"https://elsewhere.example/\"]\n\tinsteadOf = https://example.org/\n",
    )
    .unwrap();
    assert_eq!(g.effective_address("https://example.org/lib.git").unwrap(), "https://elsewhere.example/lib.git");
    assert_eq!(g.effective_address("https://other.example/lib.git").unwrap(), "https://other.example/lib.git");
    assert!(g.effective_address("-x").is_err());
    let b = support::builtin_git();
    assert_eq!(b.effective_address("https://example.org/lib.git").unwrap(), "https://example.org/lib.git");
}

/// The latest commit of a library read shallow, then an object by its id (review 8, M32; Fable
/// R8-4: 76 bytes wanted, 42 MB fetched): the history stays out. Only the fallback to the whole
/// library makes the repository whole. Both gits.
#[test]
fn an_object_by_its_id_brings_no_history() {
    let home = temp("backends-history");
    let (lib, commits) = a_library(&home);
    let address = lib.to_string_lossy().replace('\\', "/");
    let sys = support::system_git(&home);
    let ifc = std::fs::read_dir(lib.join("ifc/x"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("ifc_") && !n.contains('.'))
        .unwrap();
    let tree = ifc[4..].to_string();
    let count = |dst: &Path| git(&home, dst, &["rev-list", "--all", "--count"], None).trim().parse::<usize>().unwrap();
    for (backend, g) in both(&home) {
        let dst = temp(&format!("backends-history-{backend}"));
        g.init_bare(&dst).unwrap();
        g.fetch(&dst, &address, &["refs/heads/main:refs/toa/l"], toa_repo::git::Depth::Latest).unwrap();
        assert_eq!(count(&dst), 1, "{backend}: the latest commit only");
        g.fetch(&dst, &address, &[tree.as_str()], toa_repo::git::Depth::AsIs).unwrap();
        assert!(sys.object_size(&dst, &tree).unwrap().is_some(), "{backend}: the object is here");
        assert_eq!(count(&dst), 1, "{backend}: no history came with it");
        g.fetch(&dst, &address, &["refs/heads/main:refs/toa/l"], toa_repo::git::Depth::Whole).unwrap();
        assert!(count(&dst) >= commits.len() - 1, "{backend}: the whole library, made whole");
    }
}
