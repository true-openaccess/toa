//! Sealing, freezing and copying out drafts (7.1) in a library made for the test, with the system
//! git; then the library check (6.4) on what was sealed.

#[path = "support.rs"]
mod support;

use std::path::{Path, PathBuf};

use support::{commit_all, library, temp, write};
use toa_core::{history, name, source};
use toa_repo::seal::{self, SealOptions, Stop};
use toa_repo::tools::Tools;

fn opts() -> SealOptions {
    SealOptions { tools: Some(support::tools()), ..SealOptions::default() }
}

fn only_dir(parent: &Path, prefix: &str) -> String {
    let mut names: Vec<String> = std::fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(prefix) && !n.contains('.') && !n.contains("_draft-"))
        .collect();
    assert_eq!(names.len(), 1, "{names:?} in {}", parent.display());
    names.remove(0)
}

const IFC: &str = "toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n";
const IFC_YAML: &str = "module: x\npins:\n- {name: a}\n";
const CKT: &str =
    "toa: 1\ntype: ckt\ntitle: S\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-a   # the module it implements\n";
const CKT_YAML: &str = "ifc: 'ifc_draft-a'\nsubckt: x\nform: ideal\nfiles:\n  netlist: [n.scs]\n";
const NET: &str = "subckt x a\nends x\n";

/// A module definition and a circuit netlist that names it, as drafts in one directory.
fn two_drafts(lib: &Path) {
    write(&lib.join("ifc_draft-a/toa.yaml"), IFC.as_bytes());
    write(&lib.join("ifc_draft-a/ifc.yaml"), IFC_YAML.as_bytes());
    write(&lib.join("ckt_draft-b/toa.yaml"), CKT.as_bytes());
    write(&lib.join("ckt_draft-b/ckt.yaml"), CKT_YAML.as_bytes());
    write(&lib.join("ckt_draft-b/n.scs"), NET.as_bytes());
}

fn codes(r: Result<impl std::fmt::Debug, Stop>) -> Vec<String> {
    match r {
        Err(Stop::Problems(ps)) => ps.iter().filter(|p| p.is_error()).map(|p| p.code.to_string()).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn drafts_become_objects() {
    let home = temp("seal-home");
    let lib = temp("seal-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    write(&lib.join("ckt_draft-b.notes/20261123-hello.md"), b"hello\n");

    // a dry run changes nothing
    let dry = seal::seal(&g, &lib, &SealOptions { dry_run: true, ..opts() }).unwrap();
    assert_eq!(dry.objects.len(), 2);
    assert!(lib.join("ifc_draft-a").is_dir());

    let r = seal::seal(&g, &lib, &opts()).unwrap();
    assert_eq!(r.objects.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(), ["ifc_draft-a", "ckt_draft-b"]);
    assert!(r.notices.is_empty(), "{:?}", r.notices);
    assert_eq!(r.objects, dry.objects, "a dry run tells what sealing does");
    let ifc = only_dir(&lib, "ifc_");
    let ckt = only_dir(&lib, "ckt_");
    assert!(name::is_object_name(&ifc) && name::is_object_name(&ckt));

    // only the characters of the names changed, at the places that name objects: the comment and
    // the quotes stay
    let text = |p: &str| std::fs::read_to_string(lib.join(&ckt).join(p)).unwrap();
    assert_eq!(text("toa.yaml"), CKT.replace("ifc_draft-a", &ifc));
    assert_eq!(text("ckt.yaml"), CKT_YAML.replace("ifc_draft-a", &ifc));
    assert!(!lib.join(&ckt).join("history.json").exists(), "no base, no history.json");
    // the notes moved with it; its source list names the module definition with a local path,
    // and has the readable name toa-ckt label suggests from the draft's tag (6.2)
    assert!(lib.join(format!("{ckt}.notes/20261123-hello.md")).is_file());
    let list = std::fs::read(lib.join(format!("{ckt}.source.jsonl"))).unwrap();
    let read = source::read(&list, true, source::Kind::Other, source::MAX_SIDECAR_LIST, "x");
    let objects = source::merged_objects(&read.lines);
    assert_eq!(objects[0].object, ckt);
    assert_eq!(objects[0].label.as_deref(), Some("x/b.g1"));
    assert_eq!(objects[0].dependencies.as_deref(), Some(&[ifc.clone()][..]));
    assert_eq!(objects[1].sources, [source::Source::Local(ifc.clone())]);

    // the library check passes on what was sealed (local paths aside, which publishing tidies)
    let head = commit_all(&home, &lib, "sealed");
    let report =
        toa_repo::library::check(support::reader(&home).as_ref(), &lib, &head, None, &Default::default()).unwrap();
    let left: Vec<_> = report.problems.iter().filter(|p| p.is_error() && p.code != "E_SOURCE_LIST").collect();
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(report.objects, 2);
}

#[test]
fn a_part_is_sealed_and_the_others_take_the_names() {
    let home = temp("part-home");
    let lib = temp("part-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    // a second circuit netlist, not finished: its testbench-like file is not one it may have
    write(&lib.join("ckt_draft-c/toa.yaml"), CKT.as_bytes());
    write(&lib.join("ckt_draft-c/ckt.yaml"), CKT_YAML.as_bytes());
    write(&lib.join("ckt_draft-c/n.scs"), NET.as_bytes());
    write(&lib.join("ckt_draft-c/notes.txt"), b"to do\n");
    // and one that cannot be read yet
    write(&lib.join("ckt_draft-d/toa.yaml"), b"toa: 1\ntitle: on\nbroken: [\n");

    // everything: the one that cannot be read stops it
    assert!(codes(seal::seal(&g, &lib, &opts())).iter().any(|x| x == "E_MANIFEST_SYNTAX"));
    // c, without -f: its extra file is an error
    assert_eq!(
        codes(seal::seal(&g, &lib, &SealOptions { select: vec!["ckt_draft-c".into()], ..opts() })),
        ["E_FILES_EXTRA"]
    );
    // only b, and the module definition it names: c takes the module definition's object name
    let r = seal::seal(&g, &lib, &SealOptions { select: vec!["ckt_draft-b".into()], ..opts() }).unwrap();
    assert_eq!(r.objects.len(), 2, "{:?}", r.objects);
    let ifc = only_dir(&lib, "ifc_");
    // the same directory, however it is spelled: sealing spells the directory as git does, and
    // a temporary directory may be given by its 8.3 name on Windows (CI)
    let same = |a: &Path, b: &Path| std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok();
    assert!(r.renamed_in.len() == 1 && same(&r.renamed_in[0], &lib.join("ckt_draft-c")), "{:?}", r.renamed_in);
    let c = std::fs::read_to_string(lib.join("ckt_draft-c/toa.yaml")).unwrap();
    assert_eq!(c, CKT.replace("ifc_draft-a", &ifc));
    assert!(r.notices.iter().any(|n| n.contains("ckt_draft-d") && n.contains("not read")), "{:?}", r.notices);
    // c with -f: the extra file is let pass, and said
    let r = seal::seal(&g, &lib, &SealOptions { select: vec!["ckt_draft-c".into()], force: true, ..opts() }).unwrap();
    assert_eq!(r.objects.len(), 1);
    assert!(r.warnings.iter().any(|p| p.code == "E_FILES_EXTRA" && p.message.contains("-f")), "{:?}", r.warnings);
}

#[test]
fn freezing_leaves_the_drafts_and_sealing_then_finds_the_object() {
    let home = temp("freeze-home");
    let lib = temp("freeze-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    write(&lib.join("ckt_draft-b.notes/20261123-hello.md"), b"hello\n");

    // the names sealing would give now, without writing anything (7.6)
    let names =
        seal::freeze(&g, &lib, &SealOptions { dry_run: true, select: vec!["ckt_draft-b".into()], ..opts() }).unwrap();
    assert_eq!(names.objects.len(), 2);
    let frozen = seal::freeze(&g, &lib, &SealOptions { select: vec!["ckt_draft-b".into()], ..opts() }).unwrap();
    assert_eq!(frozen.map(), names.map(), "freezing gives the names a dry run tells");
    let ckt = frozen.map()["ckt_draft-b"].clone();
    let ifc = frozen.map()["ifc_draft-a"].clone();
    assert!(lib.join(&ckt).is_dir() && lib.join(&ifc).is_dir());
    assert_eq!(std::fs::read_to_string(lib.join("ckt_draft-b/toa.yaml")).unwrap(), CKT, "the draft stays");
    assert!(lib.join("ckt_draft-b.notes").is_dir(), "its notes too");
    assert!(lib.join(format!("{ckt}.source.jsonl")).is_file());
    // again, the design unchanged: the same objects, used where they are
    let again = seal::freeze(&g, &lib, &SealOptions { select: vec!["ckt_draft-b".into()], ..opts() }).unwrap();
    assert!(again.objects.iter().all(|o| o.3), "{:?}", again.objects);

    // sealing the drafts now finds their objects in the directory: the drafts are deleted, the
    // notes go to the object
    let r = seal::seal(&g, &lib, &opts()).unwrap();
    assert!(r.objects.is_empty() && r.merged.len() == 2, "{r:?}");
    assert!(!lib.join("ckt_draft-b").exists() && !lib.join("ifc_draft-a").exists());
    assert!(lib.join(format!("{ckt}.notes/20261123-hello.md")).is_file());
}

#[test]
fn a_draft_copied_out_of_an_object() {
    let home = temp("copy-home");
    let lib = temp("copy-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("ifc_draft-a/toa.yaml"), IFC.as_bytes());
    write(&lib.join("ifc_draft-a/ifc.yaml"), IFC_YAML.as_bytes());
    seal::seal(&g, &lib, &opts()).unwrap();
    let first = only_dir(&lib, "ifc_");

    // its next generation: base is the object, and sealing writes history.json
    let o = toa_repo::derive::Options { into: lib.to_path_buf(), tag: Some("two".into()), ..Default::default() };
    let d = toa_repo::derive::derive(&lib.join(&first), &o, &Tools::in_dirs(Vec::new())).unwrap();
    assert_eq!(d.base.as_deref(), Some(first.as_str()));
    assert!(!d.path.join("history.json").exists());
    write(&d.path.join("ifc.yaml"), b"module: x\npins:\n- {name: a}\n- {name: b}\n");
    let r = seal::seal(&g, &lib, &opts()).unwrap();
    let second = r.objects[0].1.clone();
    let h = history::read(&std::fs::read(lib.join(&second).join("history.json")).unwrap()).unwrap();
    assert_eq!(h.history, std::slice::from_ref(&first));
    assert_eq!(h.generation(), 2);

    // a replacement: base is the object's own, so the copy of the second has the first as base
    let o = toa_repo::derive::Options {
        into: lib.to_path_buf(),
        tag: Some("fix".into()),
        replace: true,
        ..Default::default()
    };
    let d = toa_repo::derive::derive(&lib.join(&second), &o, &Tools::in_dirs(Vec::new())).unwrap();
    assert_eq!(d.base.as_deref(), Some(first.as_str()));
    let text = std::fs::read_to_string(d.path.join("toa.yaml")).unwrap();
    assert!(text.contains(&format!("base: {first}")), "{text}");
    // the same tag again: refused
    assert!(toa_repo::derive::derive(&lib.join(&second), &o, &Tools::in_dirs(Vec::new())).is_err());
}

#[test]
fn an_evidence_record_that_names_drafts_is_not_sealed() {
    let home = temp("evd-home");
    let lib = temp("evd-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    write(&lib.join("evd_draft-r/toa.yaml"), b"toa: 1\ntype: evd\ntitle: a run\ndependencies:\n  toa: [ckt_draft-b]\n");
    write(&lib.join("evd_draft-r/evd.yaml"), b"kind: sim\ndut: ckt_draft-b\n");
    // what an evidence record names must be objects already (toaName sealed, toaSealedManifest):
    // the drafts are no places, so they are draft names where none may be, and nothing is sealed
    let c = codes(seal::seal(&g, &lib, &opts()));
    assert!(c.iter().any(|x| x == "E_SEAL_SEALED_NAME") && c.iter().any(|x| x == "E_DRAFT_NAME"), "{c:?}");
    assert!(lib.join("ckt_draft-b").is_dir(), "nothing changed");
}

#[test]
fn a_failure_restores_everything() {
    let home = temp("restore-home");
    let lib = temp("restore-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join(".gitignore"), b"*.log\n");
    write(&lib.join("d/doc_draft-a/toa.yaml"), b"toa: 1\ntype: doc\ntitle: A\nreferences:\n  toa: [ifc_draft-z]\n");
    write(&lib.join("d/doc_draft-a/README.md"), b"hello\n");
    write(&lib.join("d/ifc_draft-z/toa.yaml"), IFC.as_bytes());
    write(&lib.join("d/ifc_draft-z/ifc.yaml"), IFC_YAML.as_bytes());
    // git ignores this file, so git's tree differs from the files (7.1 step 3.4); the module
    // definition is sealed first, then the document fails, and both are restored
    write(&lib.join("d/doc_draft-a/run.log"), b"x\n");
    let before = std::fs::read(lib.join("d/doc_draft-a/toa.yaml")).unwrap();
    // -f lets the extra file pass as content; the hash that differs is structure, never let pass
    match seal::seal(&g, &lib.join("d"), &SealOptions { force: true, ..opts() }) {
        Err(Stop::Problems(ps)) => {
            assert_eq!(ps[0].code, "E_SEAL_GIT_HASH", "{ps:?}");
            assert!(ps[0].message.contains("run.log"), "{}", ps[0].message);
        }
        other => panic!("{other:?}"),
    }
    assert!(lib.join("d/doc_draft-a/run.log").is_file());
    assert!(lib.join("d/ifc_draft-z/toa.yaml").is_file());
    assert_eq!(std::fs::read(lib.join("d/doc_draft-a/toa.yaml")).unwrap(), before);

    // with the stray file gone, the module definition seals first, then the document
    std::fs::remove_file(lib.join("d/doc_draft-a/run.log")).unwrap();
    let r = seal::seal(&g, &lib.join("d"), &opts()).unwrap();
    assert_eq!(r.objects[0].0, "ifc_draft-z");
    assert_eq!(r.objects[1].0, "doc_draft-a");
}

#[test]
fn errors_stop_before_anything_changes() {
    let home = temp("stop-home");
    let lib = temp("stop-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    // a cycle
    write(&lib.join("doc_draft-a/toa.yaml"), b"toa: 1\ntype: doc\ntitle: A\nreferences:\n  toa: [doc_draft-b]\n");
    write(&lib.join("doc_draft-a/README.md"), b"hello\n");
    write(&lib.join("doc_draft-b/toa.yaml"), b"toa: 1\ntype: doc\ntitle: B\nreferences:\n  toa: [doc_draft-a]\n");
    write(&lib.join("doc_draft-b/README.md"), b"hello\n");
    assert_eq!(codes(seal::seal(&g, &lib, &opts())), ["E_SEAL_CYCLE"]);
    std::fs::remove_dir_all(lib.join("doc_draft-b")).unwrap();
    // a changed object, and a draft naming a draft that is not there
    write(&lib.join("doc_423d2049b4789ceddf09078513c8b3edbedfc267/toa.yaml"), b"toa: 1\ntype: doc\ntitle: changed\n");
    let c = codes(seal::seal(&g, &lib, &opts()));
    assert!(c.iter().any(|x| x == "E_SEAL_CHANGED") && c.iter().any(|x| x == "E_SEAL_UNKNOWN_DRAFT"), "{c:?}");
    assert!(lib.join("doc_draft-a").is_dir());
}

#[test]
fn outside_a_repository_the_user_is_told() {
    let home = temp("outside-home");
    let dir = temp("outside-dir");
    let g = support::system_git(&home);
    // the first vector of 2.3
    write(&dir.join("doc_draft-x/toa.yaml"), b"toa: 1\ntype: doc\ntitle: Hello\n");
    write(&dir.join("doc_draft-x/README.md"), b"hello\n");
    let r = seal::seal(&g, &dir, &opts()).unwrap();
    assert_eq!(r.objects[0].1, "doc_423d2049b4789ceddf09078513c8b3edbedfc267");
    assert!(r.unchecked.iter().any(|(_, why)| why.contains("not in a git repository")), "{:?}", r.unchecked);
}

/// The directory as a user may spell it otherwise than git does: on Windows its 8.3 short name
/// (the temporary directory of GitHub's Windows machines is under `C:\Users\RUNNER~1`), elsewhere
/// a symbolic link to it (macOS's `/var` is `/private/var`). `None` when there is no other
/// spelling (8.3 names turned off for the volume).
fn other_spelling(dir: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg("(New-Object -ComObject Scripting.FileSystemObject).GetFolder($env:TOA_TEST_DIR).ShortPath")
            .env("TOA_TEST_DIR", dir)
            .output()
            .ok()?;
        let short = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!short.is_empty() && !short.eq_ignore_ascii_case(&dir.to_string_lossy())).then(|| PathBuf::from(short))
    }
    #[cfg(unix)]
    {
        let link = dir.with_file_name(format!("{}-link", dir.file_name()?.to_string_lossy()));
        std::os::unix::fs::symlink(dir, &link).ok()?;
        Some(link)
    }
}

#[test]
fn a_path_spelled_otherwise_than_git_does() {
    let home = temp("spelling-home");
    let scratch = temp("spelling-library");
    let lib = scratch.join("lib");
    std::fs::create_dir(&lib).unwrap();
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib.join("d"));
    let Some(other) = other_spelling(&lib) else {
        eprintln!("skipped: no other spelling of {}", lib.display());
        return;
    };
    assert_ne!(other, lib);
    // sealing through it: git's second computation is made, and local paths are relative
    let r = seal::seal(&g, &other.join("d"), &opts()).unwrap();
    assert_eq!(r.objects.len(), 2);
    assert!(r.notices.is_empty() && r.unchecked.iter().all(|(w, _)| !w.contains("second")), "{r:?}");
    let ifc = only_dir(&lib.join("d"), "ifc_");
    let ckt = only_dir(&lib.join("d"), "ckt_");
    let list = std::fs::read(lib.join(format!("d/{ckt}.source.jsonl"))).unwrap();
    let read = source::read(&list, false, source::Kind::Other, source::MAX_SIDECAR_LIST, "");
    assert_eq!(source::merged_objects(&read.lines)[1].sources, [source::Source::Local(format!("d/{ifc}"))]);
}

#[test]
fn a_dry_run_checks_the_netlist_of_a_circuit_draft() {
    // what the type specification of ckt asks of the netlist (13.4) is found before anything is
    // sealed, so a draft can be checked with --dry-run while it is written
    let home = temp("seal-netlist-home");
    let lib = temp("seal-netlist-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    write(
        &lib.join("ckt_draft-b/n.scs"),
        b"include \"/pdk/models.scs\" section=tt\nmodel nch bsim4 type=n\nsubckt x a\nends x\n",
    );
    match seal::seal(&g, &lib, &SealOptions { dry_run: true, ..opts() }) {
        Err(Stop::Problems(ps)) => {
            let netlist: Vec<_> = ps.iter().filter(|p| p.code == "E_NETLIST").collect();
            assert!(netlist.len() >= 2, "{ps:?}");
            assert!(netlist.iter().all(|p| p.forceable), "what a file says is content: -f lets it pass");
            assert!(
                netlist.iter().any(|p| p.path.ends_with("ckt_draft-b/n.scs") && p.more.line == Some(1)),
                "{netlist:?}"
            );
            assert!(
                netlist.iter().any(|p| p.path.ends_with("ckt_draft-b/n.scs") && p.more.line == Some(2)),
                "{netlist:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(lib.join("ckt_draft-b").is_dir() && lib.join("ifc_draft-a").is_dir());
    // with -f, sealed all the same
    let r = seal::seal(&g, &lib, &SealOptions { force: true, ..opts() }).unwrap();
    assert_eq!(r.objects.len(), 2);
}

#[test]
fn the_same_files_without_a_declared_lineage_are_hinted_at() {
    // 8.3: a hint for people, not an error; within the objects found on this machine
    let home = temp("same-home");
    let lib = temp("same-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    let net: String = "subckt x a\n".to_string()
        + &(0..40).map(|i| format!("R{i} (a a) resistor r=1k\n")).collect::<String>()
        + "ends x\n";
    write(&lib.join("ifc/ifc_draft-a/toa.yaml"), IFC.as_bytes());
    write(&lib.join("ifc/ifc_draft-a/ifc.yaml"), IFC_YAML.as_bytes());
    seal::seal(&g, &lib.join("ifc"), &opts()).unwrap();
    let ifc = only_dir(&lib.join("ifc"), "ifc_");
    let by = |who: &str| format!("{CKT}author: {who}\n").replace("ifc_draft-a", &ifc);
    write(&lib.join("alice/ckt_draft-b/toa.yaml"), by("Alice").as_bytes());
    write(&lib.join("alice/ckt_draft-b/ckt.yaml"), CKT_YAML.replace("ifc_draft-a", &ifc).as_bytes());
    write(&lib.join("alice/ckt_draft-b/n.scs"), net.as_bytes());
    let w = SealOptions { lookup: vec![lib.to_path_buf()], ..opts() };
    seal::seal(&g, &lib.join("alice"), &w).unwrap();
    commit_all(&home, &lib, "alice");
    let alice = only_dir(&lib.join("alice"), "ckt_");

    // Bob's circuit netlist has Alice's netlist, and does not name hers in base
    write(&lib.join("bob/ckt_draft-c/toa.yaml"), by("Bob").as_bytes());
    write(&lib.join("bob/ckt_draft-c/ckt.yaml"), CKT_YAML.replace("ifc_draft-a", &ifc).as_bytes());
    write(&lib.join("bob/ckt_draft-c/n.scs"), net.as_bytes());
    seal::seal(&g, &lib.join("bob"), &w).unwrap();
    commit_all(&home, &lib, "bob");
    let bob = only_dir(&lib.join("bob"), "ckt_");

    // read as toa check reads a checkout: Alice's came first
    let mut found = toa_repo::same::Found::default();
    let listing = toa_repo::library::dir_listing(&lib, &Default::default()).unwrap();
    let read = |e: &toa_core::library::Listed, max: u64| toa_repo::library::read_in(&lib, e, max);
    let order = |n: &str| Some(if n == alice { 0 } else { 1 });
    toa_repo::same::read_listing(&listing, &read, "this library", &order, &mut found);
    let hints = toa_repo::same::hints(&found);
    assert_eq!(hints.len(), 1, "{hints:?}");
    assert_eq!(hints[0].code, "I_SAME_FILES");
    assert_eq!(hints[0].path, format!("bob/{bob}"));
    assert!(hints[0].message.contains(&alice) && hints[0].message.contains("n.scs"), "{}", hints[0].message);
    assert_eq!(hints[0].level, toa_core::problem::Level::Info, "never an error");
}

/// RNL packages a netlist refers to by `path=` in its header record are files of the object
/// (13.2, 13.3), as are the packages they use; nothing beyond them is.
#[test]
fn packages_of_rnl_are_files_of_the_object() {
    let home = temp("seal-pkg-home");
    let lib = temp("seal-pkg-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    let net = "// @RNL(type=\"header\") { @VERSION(\"0.4\");\n//   @USE-PACKAGE(name=\"eda-style\", version=\"0.2\", path=\"eda-style.rnl\");\n//   @USE-PACKAGE(name=\"eda-symbol\", version=\"0.2\", path=\"eda-symbol.rnl\") }\nsubckt x a\nends x\n";
    write(&lib.join("ckt_draft-b/n.scs"), net.as_bytes());
    write(
        &lib.join("ckt_draft-b/eda-style.rnl"),
        b"@VERSION(\"0.4\"); @PACKAGE(name=\"eda-style\", version=\"0.2\");\n",
    );
    write(
        &lib.join("ckt_draft-b/eda-symbol.rnl"),
        b"@VERSION(\"0.4\"); @PACKAGE(name=\"eda-symbol\", version=\"0.2\");\n@USE-PACKAGE(name=\"eda-base\", version=\"0.2\", path=\"rnl/eda-base.rnl\");\n",
    );
    write(
        &lib.join("ckt_draft-b/rnl/eda-base.rnl"),
        b"@VERSION(\"0.4\"); @PACKAGE(name=\"eda-base\", version=\"0.2\");\n",
    );
    // a package nothing refers to is still a file beyond those of the type
    write(&lib.join("ckt_draft-b/stray.rnl"), b"/* stray */\n");
    let r = seal::seal(&g, &lib, &opts());
    match r {
        Err(Stop::Problems(ps)) => {
            let extra: Vec<&str> =
                ps.iter().filter(|p| p.code == "E_FILES_EXTRA").map(|p| p.message.as_str()).collect();
            assert_eq!(extra.len(), 1, "{ps:?}");
            assert!(extra[0].contains("stray.rnl") && !extra[0].contains("eda-"), "{extra:?}");
        }
        other => panic!("{other:?}"),
    }
    std::fs::remove_file(lib.join("ckt_draft-b/stray.rnl")).unwrap();
    let r = seal::seal(&g, &lib, &opts()).unwrap();
    assert_eq!(r.objects.len(), 2, "{:?}", r.notices);
}

/// 13.4 item 9: the terminals named in the module definition's symbol are ports of the
/// subcircuit; when not, a warning, and the circuit netlist is sealed. The module definition is
/// a draft sealed in the same run: its symbol is found where it was put.
#[test]
fn symbol_terminals_that_are_no_ports() {
    let home = temp("seal-sym-home");
    let lib = temp("seal-sym-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    write(&lib.join("ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n- {name: d, width: 2}\n");
    // a package RNL reads (toa-ifc check calls rnl on it, 4.2)
    write(
        &lib.join("ifc_draft-a/symbol.rnl"),
        b"// @RNL(type=\"header\") { @VERSION(\"0.4\"); @PACKAGE(name=\"x-sym\", version=\"1.0\"); }\n// @RNL {\n//   $X = @DEFINE-SYMBOL {\n//     %a = (-4, 0) @PIN(terminal=\"a\", direction=\"left\");\n//     %d = (4, 0) @PIN(terminal=[\"d_1\", \"d_0\"], direction=\"right\");\n//   };\n// }\n",
    );
    write(&lib.join("ckt_draft-b/n.scs"), b"subckt x a d1 d0\nends x\n");
    let r = seal::seal(&g, &lib, &opts()).unwrap();
    assert_eq!(r.objects.len(), 2);
    let w: Vec<_> = r.warnings.iter().filter(|p| p.code == "W_SYMBOL_PORTS").collect();
    assert_eq!(w.len(), 1, "{:?}", r.warnings);
    assert!(w[0].message.contains("d_1, d_0"), "{w:?}");
}

/// A type tool that does not keep its protocol (review 8, M23; summary section 6): no last line,
/// a usage error, a crash, a last line without its counts, a hang past `--tool-timeout`. The
/// check was not done: sealing stops as `incomplete`, `-f` does not let it pass, nothing is
/// changed.
#[test]
fn a_type_tool_that_breaks_its_protocol() {
    let home = temp("seal-fake-home");
    let lib = temp("seal-fake-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    let fake = temp("seal-fake-tools");
    let exe = fake.join(format!("toa-ckt{}", std::env::consts::EXE_SUFFIX));
    support::copy_exe(Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")), &exe);
    let real = support::bin_dir();
    let listing = |d: &Path| {
        let mut v: Vec<String> =
            std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    };
    let before = listing(&lib);
    for mode in ["nolast", "exit2", "crash", "badlast", "hang", "noversion", "oldversion", "hangversion"] {
        write(&fake.join("mode"), mode.as_bytes());
        let mut tools = Tools::in_dirs(vec![fake.to_path_buf(), real.clone()]);
        if matches!(mode, "hang" | "hangversion") {
            tools.timeout = Some(std::time::Duration::from_secs(2));
        }
        let o = SealOptions { tools: Some(std::rc::Rc::new(tools)), force: true, ..SealOptions::default() };
        let started = std::time::Instant::now();
        match seal::seal(&g, &lib, &o) {
            Err(Stop::Incomplete(why)) => assert!(why.contains("toa-ckt") || why.contains("tool"), "{mode}: {why}"),
            other => panic!("{mode}: {other:?}"),
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "{mode}: ended by the timeout");
        assert_eq!(listing(&lib), before, "{mode}: nothing changed");
    }
}

/// A user saves a draft while its type check runs (review 8, M26; Gemini R8-24): the edit is kept,
/// and nothing of it is sealed (`E_SEAL_CHANGED`).
#[test]
fn an_edit_while_sealing_is_kept() {
    let home = temp("seal-edit-home");
    let lib = temp("seal-edit-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    let fake = temp("seal-edit-tools");
    support::copy_exe(
        Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")),
        &fake.join(format!("toa-ckt{}", std::env::consts::EXE_SUFFIX)),
    );
    write(&fake.join("mode"), b"edit");
    let target = lib.join("ckt_draft-b/toa.yaml");
    write(&fake.join("edit"), target.to_string_lossy().as_bytes());
    let real = support::bin_dir();
    let tools = Tools::in_dirs(vec![fake.to_path_buf(), real]);
    let o = SealOptions { tools: Some(std::rc::Rc::new(tools)), ..SealOptions::default() };
    match seal::seal(&g, &lib, &o) {
        Err(Stop::Problems(ps)) => assert!(ps.iter().any(|p| p.code == "E_SEAL_CHANGED"), "{ps:?}"),
        other => panic!("{other:?}"),
    }
    let now = std::fs::read_to_string(&target).unwrap();
    assert!(now.ends_with("# saved while sealing\n"), "the edit is kept: {now}");
    assert!(lib.join("ckt_draft-b").is_dir(), "the draft is still there");
}

/// An edit to an unselected draft must survive the replacement of a sealed dependency name.
#[test]
fn an_edit_to_another_draft_rolls_back_the_seal() {
    let home = temp("seal-edit-other-home");
    let scratch = temp("seal-edit-other-lib");
    let lib = std::fs::canonicalize(&scratch).unwrap();
    library(&home, &lib);
    let g = support::system_git(&home);
    two_drafts(&lib);
    let target = lib.join("doc_draft-dependent/toa.yaml");
    write(&target, b"toa: 1\ntype: doc\ntitle: Circuit notes\nlicense: MIT\nreferences:\n  toa: [ckt_draft-b]\n");
    write(&lib.join("doc_draft-dependent/README.md"), b"notes\n");
    let fake = temp("seal-edit-other-tools");
    support::copy_exe(
        Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")),
        &fake.join(format!("toa-ckt{}", std::env::consts::EXE_SUFFIX)),
    );
    write(&fake.join("mode"), b"edit");
    write(&fake.join("edit"), target.to_string_lossy().as_bytes());
    let real = support::bin_dir();
    let tools = Tools::in_dirs(vec![fake.to_path_buf(), real]);
    let options = SealOptions {
        tools: Some(std::rc::Rc::new(tools)),
        select: vec!["ckt_draft-b".into()],
        ..SealOptions::default()
    };
    let result = seal::seal(&g, &lib, &options);
    assert!(
        matches!(result, Err(Stop::Problems(ref ps)) if ps.iter().any(|p| p.code == "E_SEAL_CHANGED")),
        "{result:?}"
    );
    let now = std::fs::read_to_string(&target).unwrap();
    assert!(now.contains("ckt_draft-b") && now.ends_with("# saved while sealing\n"), "{now}");
    assert!(lib.join("ckt_draft-b").is_dir());
    assert!(seal::scan(&lib).unwrap().objects.is_empty());
}

/// A draft copied from an object and not changed in its files, but with a link put in it (review
/// 8, M26; Gemini R8-25): it is not "the object again", so it is not deleted with what it holds.
#[cfg(unix)]
#[test]
fn a_draft_with_a_link_is_not_taken_back() {
    let home = temp("seal-link-home");
    let lib = temp("seal-link-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("doc_draft-a/toa.yaml"), b"toa: 1\ntype: doc\ntitle: A\nlicense: MIT\n");
    write(&lib.join("doc_draft-a/README.md"), b"a\n");
    let r = seal::seal(&g, &lib, &opts()).unwrap();
    let (_, object, _) = r.objects[0].clone();
    let o = toa_repo::derive::Options {
        tag: Some("again".into()),
        into: lib.to_path_buf(),
        dry_run: false,
        replace: false,
        names: Default::default(),
    };
    let d = toa_repo::derive::derive(&lib.join(&object), &o, &support::tools()).unwrap().path;
    std::os::unix::fs::symlink("/etc/hostname", d.join("link")).unwrap();
    let r = seal::seal(&g, &lib, &opts());
    assert!(r.is_err(), "{r:?}");
    assert!(std::fs::symlink_metadata(d.join("link")).is_ok(), "the link is still in the draft");
}

/// A type tool whose type has no field definition says `"schema": null` (review 8, S11; Gemini
/// R8-31): that is no failure of the tool. The type file is read as 3.2.3 says, the draft is
/// sealed, and the missing definition is said as not checked; a draft name in the type file, at
/// no place known, stops sealing (chapter 9).
#[test]
fn a_type_without_a_field_definition() {
    let home = temp("seal-null-home");
    let lib = temp("seal-null-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    let fake = temp("seal-null-tools");
    support::copy_exe(
        Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")),
        &fake.join(format!("toa-xyz{}", std::env::consts::EXE_SUFFIX)),
    );
    let tools = std::rc::Rc::new(Tools::in_dirs(vec![fake.to_path_buf()]));
    match tools.schema("xyz") {
        Err(why) => assert!(why.contains("gives no field definition"), "{why}"),
        Ok(_) => panic!("a field definition out of null"),
    }
    write(&lib.join("xyz_draft-a/toa.yaml"), b"toa: 1\ntype: xyz\ntitle: A thing\nlicense: MIT\n");
    write(&lib.join("xyz_draft-a/xyz.yaml"), b"note: plain\n");
    write(&lib.join("xyz_draft-a/thing.txt"), b"a\n");
    let o = SealOptions { tools: Some(tools.clone()), ..SealOptions::default() };
    let r = seal::seal(&g, &lib, &o).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(r.objects.len(), 1, "{r:?}");
    assert!(r.unchecked.iter().any(|(_, why)| why.contains("gives no field definition")), "{:?}", r.unchecked);
    // a draft name in its type file stops sealing: no place of it is known
    write(&lib.join("xyz_draft-b/toa.yaml"), b"toa: 1\ntype: xyz\ntitle: B thing\nlicense: MIT\n");
    write(&lib.join("xyz_draft-b/xyz.yaml"), b"other: xyz_draft-c\n");
    write(&lib.join("xyz_draft-c/toa.yaml"), b"toa: 1\ntype: xyz\ntitle: C thing\nlicense: MIT\n");
    write(&lib.join("xyz_draft-c/xyz.yaml"), b"note: plain\n");
    let o = SealOptions { tools: Some(tools), select: vec!["xyz_draft-b".into()], ..SealOptions::default() };
    assert!(seal::seal(&g, &lib, &o).is_err());
    assert!(lib.join("xyz_draft-b").is_dir());
}

/// Sealing the rest (review 8, S16; Gemini R8-38): a draft that is an object already in its
/// directory brings its notes, a subdirectory of them too.
#[test]
fn notes_at_depth() {
    let home = temp("seal-s16-home");
    let lib = temp("seal-s16-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    let doc = |dir: &str| {
        write(&lib.join(dir).join("toa.yaml"), b"toa: 1\ntype: doc\ntitle: Same\nlicense: MIT\n");
        write(&lib.join(dir).join("README.md"), b"same\n");
    };
    doc("doc_draft-x");
    seal::seal(&g, &lib, &opts()).unwrap();
    let o = only_dir(&lib, "doc_");
    doc("doc_draft-y");
    write(&lib.join("doc_draft-y.notes/sub/20261130-a.md"), b"a note below\n");
    write(&lib.join("doc_draft-y.notes/20261130-b.md"), b"a note\n");
    let r = seal::seal(&g, &lib, &opts()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(r.merged.len(), 1, "{r:?}");
    let notes = lib.join(format!("{o}.notes"));
    assert_eq!(std::fs::read(notes.join("sub/20261130-a.md")).unwrap(), b"a note below\n");
    assert_eq!(std::fs::read(notes.join("20261130-b.md")).unwrap(), b"a note\n");
    assert!(!lib.join("doc_draft-y").exists() && !lib.join("doc_draft-y.notes").exists());
}

/// A real verify command obtains the custom field definition through the type-tool protocol.
#[test]
fn reading_a_custom_field_definition() {
    use serde_json::{json, Value};

    let root = temp("custom-schema");
    let fake = root.join(format!("toa-xcf{}", std::env::consts::EXE_SUFFIX));
    support::copy_exe(Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")), &fake);
    let cli = support::bin_dir().join(format!("toa{}", std::env::consts::EXE_SUFFIX));
    let path = std::env::join_paths(
        std::iter::once(root.to_path_buf()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();
    let manifest = b"toa: 1\ntype: xcf\ntitle: Extension\nlicense: MIT\n";
    let verify = |schema: Value, fields: &str, draft: bool| {
        write(&root.join("schema.json"), &serde_json::to_vec(&schema).unwrap());
        let files = &[("toa.yaml", manifest.as_slice()), ("xcf.yaml", fields.as_bytes())];
        let name = if draft {
            "xcf_draft-test".into()
        } else {
            let hash = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, files).unwrap();
            format!("xcf_{hash}")
        };
        for (file, bytes) in files {
            write(&root.join(&name).join(file), bytes);
        }
        let out = std::process::Command::new(&cli)
            .current_dir(&root)
            .env("PATH", &path)
            .args(["--json", "verify", "--types", &name])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains("field definition could not be read"), "{text}");
        (out.status.code(), text)
    };
    let left = json!({"properties":{"left":{"type":"integer"}},"additionalProperties":false});
    let right = json!({"properties":{"right":{"type":"integer"}},"additionalProperties":false});
    let predicate = json!({"properties":{"mode":{"const":"strict"}},"required":["mode"],"additionalProperties":false});
    let mut failures = Vec::new();
    for (id, schema, fields) in [
        ("oneOf strict winner", json!({"oneOf":[left.clone(), right.clone()]}), "left: 1\n"),
        (
            "oneOf fallback for a future field",
            json!({"oneOf":[{"allOf":[left,{"required":["left"]}]},{"allOf":[right,{"required":["right"]}]}]}),
            "left: 1\nfuture: 2\n",
        ),
        ("not predicate", json!({"not":predicate.clone()}), "mode: strict\nfuture: 2\n"),
        (
            "if predicate",
            json!({"if":predicate,"then":{"properties":{"value":{"type":"integer"}}},
                   "else":{"properties":{"value":{"type":"string"}}}}),
            "mode: strict\nvalue: text\n",
        ),
    ] {
        let (status, report) = verify(schema, fields, false);
        if status != Some(0) {
            failures.push(format!("{id}: {report}"));
        }
    }
    let (status, report) = verify(json!({"properties":{"word":{"pattern":"^[A-Z]+$"}}}), "word: lower\n", false);
    if status != Some(1) || !report.contains("does not have the form ^[A-Z]+$") || report.contains("^(?:") {
        failures.push(format!("original pattern in diagnostics: {report}"));
    }
    let schema = json!({"properties":{"link":{"type":"string","toaName":"object","toaDependency":false}}});
    for draft in [false, true] {
        let (status, report) = verify(schema.clone(), "link: ifc_draft-foo\n", draft);
        if status != Some(i32::from(!draft)) || report.contains("E_SEAL_UNKNOWN_DRAFT") == draft {
            failures.push(format!("draft={draft}: {report}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn test_scratch_is_cleaned_only_on_success() {
    let parent = temp("scratch-test");
    let done = {
        let scratch = temp("scratch-success");
        let fixture = scratch.join("fixture");
        write(&fixture, b"data");
        #[cfg(windows)]
        {
            let mut permissions = std::fs::metadata(&fixture).unwrap().permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(&fixture, permissions).unwrap();
        }
        scratch.to_path_buf()
    };
    assert!(!done.exists(), "a successful test left {}", done.display());
    let saved = std::cell::OnceCell::new();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let scratch = temp("scratch-failed");
        write(&scratch.join("fixture"), b"data");
        saved.set(scratch.to_path_buf()).unwrap();
        panic!("keep this fixture as if the test failed");
    }));
    assert!(failed.is_err());
    let saved = saved.into_inner().unwrap();
    assert_eq!(std::fs::read(saved.join("fixture")).unwrap(), b"data");
    // The failure was intentional. Put its fixture in this successful test's scratch directory.
    std::fs::rename(saved, parent.join("intentional-failure")).unwrap();
}

/// RNL versions older than 0.6.5 must never fall back to `rnl preview`: record the skipped RNL
/// check in `unchecked` with the minimum version, exit 0, and do not hang.
#[test]
fn older_rnl_is_unchecked_and_never_calls_preview() {
    let bin_dir = support::bin_dir();
    let toa = bin_dir.join(format!("toa{}", std::env::consts::EXE_SUFFIX));
    let ckt = bin_dir.join(format!("toa-ckt{}", std::env::consts::EXE_SUFFIX));
    let ifc = bin_dir.join(format!("toa-ifc{}", std::env::consts::EXE_SUFFIX));

    for mode in ["rnl-0.6.4", "rnl-no-dump-request"] {
        let root = temp(&format!("old-rnl-{mode}"));
        let fake_bin = root.join("fake-bin");
        let fake_rnl = fake_bin.join(format!("rnl{}", std::env::consts::EXE_SUFFIX));
        support::copy_exe(Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")), &fake_rnl);
        write(&fake_bin.join("mode"), mode.as_bytes());

        let lib = root.join("lib");
        write(&lib.join(".gitattributes"), b"* -text\n");
        write(&lib.join("library.source.jsonl"), b"{\"toa\": \"source/2\"}\n");
        write(&lib.join("ifc_draft-a/toa.yaml"), IFC.as_bytes());
        write(&lib.join("ifc_draft-a/ifc.yaml"), IFC_YAML.as_bytes());
        write(
            &lib.join("ifc_draft-a/symbol.rnl"),
            b"// @RNL(type=\"header\") { @VERSION(\"0.4\"); @PACKAGE(name=\"x-sym\", version=\"1.0\"); }\n// @RNL { $X = @DEFINE-SYMBOL { %a = (-4, 0) @PIN(terminal=\"a\", direction=\"left\"); }; }\n",
        );
        write(&lib.join("ckt_draft-b/toa.yaml"), CKT.as_bytes());
        write(&lib.join("ckt_draft-b/ckt.yaml"), CKT_YAML.as_bytes());
        write(
            &lib.join("ckt_draft-b/n.scs"),
            b"simulator lang=spectre\n// @RNL(type=\"header\") { @VERSION(\"0.4\"); }\nsubckt x a\nends x\n",
        );

        let parse_last = |out: &std::process::Output| -> serde_json::Value {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .next_back()
                .unwrap_or(serde_json::Value::Null)
        };

        for (tool_exe, target) in [(&ifc, "lib/ifc_draft-a"), (&ckt, "lib/ckt_draft-b")] {
            let out = std::process::Command::new(tool_exe)
                .args(["check", target, "--json"])
                .current_dir(&root)
                .env("PATH", &fake_bin)
                .output()
                .unwrap();
            let last = parse_last(&out);
            assert!(out.status.success(), "{mode} {target}: {last}\n{}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(last["status"], "done", "{mode} {target}: {last}");
            assert!(last["unchecked"].to_string().contains("0.6.5"), "{mode} {target}: {last}");
            assert!(!fake_bin.join("called").exists(), "{mode} {target}: preview/dump should not have been called");
        }

        // Also test `toa check --types` on a sealed object with the older rnl.
        if mode == "rnl-0.6.4" {
            let home = temp("old-rnl-home");
            let repo = root.join("repo");
            std::fs::create_dir_all(&repo).unwrap();
            support::library(&home, &repo);
            write(&repo.join("ifc_draft-a/toa.yaml"), IFC.as_bytes());
            write(&repo.join("ifc_draft-a/ifc.yaml"), IFC_YAML.as_bytes());
            write(
                &repo.join("ifc_draft-a/symbol.rnl"),
                b"// @RNL(type=\"header\") { @VERSION(\"0.4\"); @PACKAGE(name=\"x-sym\", version=\"1.0\"); }\n// @RNL { $X = @DEFINE-SYMBOL { %a = (-4, 0) @PIN(terminal=\"a\", direction=\"left\"); }; }\n",
            );
            let g = support::system_git(&home);
            seal::seal(
                &g,
                &repo,
                &SealOptions {
                    tools: Some(std::rc::Rc::new(Tools::in_dirs(vec![fake_bin.clone(), bin_dir.clone()]))),
                    ..SealOptions::default()
                },
            )
            .unwrap();
            let path = std::env::join_paths([fake_bin.clone(), bin_dir.clone()]).unwrap();
            let out = std::process::Command::new(&toa)
                .args(["--json", "check", ".", "--types"])
                .current_dir(&repo)
                .env("PATH", &path)
                .output()
                .unwrap();
            let last = parse_last(&out);
            assert!(out.status.success(), "{mode} check: {last}");
            assert_eq!(last["status"], "done", "{mode} check: {last}");
            assert!(last["unchecked"].to_string().contains("0.6.5"), "{mode} check: {last}");
            assert!(last["missing_tools"].to_string().contains("\"rnl\""), "{mode} check: {last}");
            assert!(!fake_bin.join("called").exists(), "{mode} check: preview/dump should not have been called");
        }
    }
}

/// R13-1 & R13-2 through `toa verify --types` with a custom field definition:
/// - non-portable regex inside nested `properties.x.$defs.bad.pattern` rejects the definition;
/// - portable regex inside nested `properties.x.$defs.ok.pattern` is accepted;
/// - large bounded repetition `^(a{500000}|b)$` validates directly without falling into `unchecked`.
#[test]
fn custom_field_definition_nested_defs_and_large_count() {
    use serde_json::{json, Value};

    let root = temp("r13-custom-schema");
    let fake = root.join(format!("toa-xr13{}", std::env::consts::EXE_SUFFIX));
    support::copy_exe(Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")), &fake);
    let cli = support::bin_dir().join(format!("toa{}", std::env::consts::EXE_SUFFIX));
    let path = std::env::join_paths(
        std::iter::once(root.to_path_buf()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();
    let manifest = b"toa: 1\ntype: xr13\ntitle: Extension\nlicense: MIT\n";
    let verify = |schema: Value, fields: &str| -> (Option<i32>, Value, String) {
        write(&root.join("schema.json"), &serde_json::to_vec(&schema).unwrap());
        let files = &[("toa.yaml", manifest.as_slice()), ("xr13.yaml", fields.as_bytes())];
        let hash = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, files).unwrap();
        let name = format!("xr13_{hash}");
        for (file, bytes) in files {
            write(&root.join(&name).join(file), bytes);
        }
        let out = std::process::Command::new(&cli)
            .current_dir(&root)
            .env("PATH", &path)
            .args(["--json", "verify", "--types", &name])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let last =
            text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).next_back().unwrap_or(Value::Null);
        (out.status.code(), last, text)
    };

    // R13-1 negative: non-portable pattern in nested $defs refuses the field definition.
    let (_, last, text) = verify(json!({"properties": {"x": {"$defs": {"bad": {"pattern": "^.$"}}}}}), "x: ok\n");
    assert!(
        last["unchecked"].to_string().contains("cannot be used"),
        "nested $defs non-portable pattern must be rejected: {text}"
    );

    // R13-1 positive: portable pattern in nested $defs is accepted with empty unchecked.
    let (code, last, text) =
        verify(json!({"properties": {"x": {"$defs": {"ok": {"pattern": "^[a-z]+$"}}}}}), "x: ok\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(last["unchecked"].as_array().is_some_and(Vec::is_empty), "{text}");

    // R13-2: ^(a{500000}|b)$ compiles and validates without going into unchecked.
    let large = json!({"properties": {"x": {"pattern": "^(a{500000}|b)$"}}});
    let (code, last, text) = verify(large.clone(), "x: b\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(last["unchecked"].as_array().is_some_and(Vec::is_empty), "{text}");
    let (code, last, text) = verify(large, "x: c\n");
    assert_eq!(code, Some(1), "{text}");
    assert!(last["unchecked"].as_array().is_some_and(Vec::is_empty), "{text}");
    assert!(text.contains("does not have the form ^(a{500000}|b)$"), "{text}");
}

/// A type tool that fails after it wrote part of its answer (code review E7, codex-9): its field
/// definition and its template are not taken; the same tool ending as it should is.
#[test]
fn a_type_tool_that_fails_on_the_way() {
    let fake = temp("half-tools");
    support::copy_exe(
        Path::new(env!("CARGO_BIN_EXE_toa-fake-tool")),
        &fake.join(format!("toa-xyz{}", std::env::consts::EXE_SUFFIX)),
    );
    write(&fake.join("schema.json"), b"{\"type\": \"object\"}");
    let tools = Tools::in_dirs(vec![fake.to_path_buf()]);
    assert!(tools.schema("xyz").is_ok());
    assert_eq!(tools.template("xyz").map(|f| f.len()), Ok(1));
    write(&fake.join("mode"), b"half");
    let tools = Tools::in_dirs(vec![fake.to_path_buf()]);
    match tools.schema("xyz") {
        Err(why) => assert!(why.contains("did not finish"), "{why}"),
        Ok(_) => panic!("a field definition from a tool that failed"),
    }
    match tools.template("xyz") {
        Err(why) => assert!(why.contains("did not finish"), "{why}"),
        Ok(f) => panic!("a template from a tool that failed: {f:?}"),
    }
}

/// Git's trees of several directories at once are what each gives alone (gemini-11): with
/// attributes that change the bytes stored, ignored files, an executable, a directory below, a
/// directory whose files are all ignored, and paths not handed to git or not there.
#[test]
fn trees_at_once_are_trees_one_by_one() {
    use toa_repo::git::{DirTree, Git, GitError};
    let home = temp("trees-home");
    let lib = temp("trees-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join(".gitattributes"), b"* -text\n*.lf text\n*.crlf text eol=crlf\n");
    write(&lib.join(".gitignore"), b"*.log\n");
    write(&lib.join("d/a/toa.yaml"), b"toa: 1\n");
    write(&lib.join("d/a/x.lf"), b"one\r\ntwo\r\n");
    write(&lib.join("d/a/run.log"), b"x\n");
    write(&lib.join("d/a/sub/y.crlf"), b"three\r\n");
    write(&lib.join("d/b/toa.yaml"), b"toa: 2\n");
    write(&lib.join("d/b/run.sh"), b"#!/bin/sh\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(lib.join("d/b/run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    write(&lib.join("d/c/only.log"), b"x\n");
    let show = |t: &Result<DirTree, GitError>| match t {
        Ok(t) => format!("{} {:?}", t.id, t.files),
        Err(e) => format!("error: {e}"),
    };
    let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();

    // in place: in one batch, then with a path git does not take, which makes every one go alone
    for rels in [strings(&["d/a", "d/b", "d/c", "d/../d/a"]), strings(&["d/a", "d/none", "d/b"])] {
        let one: Vec<String> = rels.iter().map(|r| show(&g.tree_of_dir(&lib, r))).collect();
        let all: Vec<String> = g.trees_of_dirs(&lib, &rels).iter().map(show).collect();
        assert_eq!(all, one);
    }
    let a = g.tree_of_dir(&lib, "d/a").unwrap();
    assert_eq!(a.files.len(), 3, "run.log is ignored: {:?}", a.files);

    // as they would be, at paths with nothing there yet
    let files = |v: &[(&'static str, &'static [u8], bool)]| -> Vec<(&'static str, &'static [u8], bool)> { v.to_vec() };
    let dirs = vec![
        (
            "e/a".to_string(),
            files(&[
                ("toa.yaml", b"toa: 1\n", false),
                ("x.lf", b"one\r\ntwo\r\n", false),
                ("run.log", b"x\n", false),
                ("sub/y.crlf", b"three\r\n", false),
            ]),
        ),
        ("e/b".to_string(), files(&[("toa.yaml", b"toa: 2\n", false), ("run.sh", b"#!/bin/sh\n", true)])),
        ("e/c".to_string(), files(&[("only.log", b"x\n", false)])),
        ("e/d".to_string(), Vec::new()),
        ("e/../x".to_string(), files(&[("toa.yaml", b"toa: 3\n", false)])),
        ("e/f".to_string(), files(&[("a.lf", b"four\r\n", false), ("b.lf", b"five\n", false)])),
    ];
    let one: Vec<String> = dirs.iter().map(|(r, f)| show(&g.tree_of_files(&lib, r, f))).collect();
    let all: Vec<String> = g.trees_of_files(&lib, &dirs).iter().map(show).collect();
    assert_eq!(all, one);
    // the same files give the same tree in place and as they would be
    assert_eq!(show(&g.tree_of_dir(&lib, "d/a")).split(' ').next(), one[0].split(' ').next());
}

/// A filter of the repository that works by the path (`%f`) is asked at each file's own path
/// (codex-r1, gemini-r1): a dry run of several drafts says what sealing them says. Here the clean
/// filter changes only the file of the second draft, by its name, so git's tree of that draft
/// differs (7.1 step 3.4); the files of both have the same attributes.
#[test]
fn a_filter_by_the_path_is_asked_at_each_path() {
    let home = temp("filter-path-home");
    let lib = temp("filter-path-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join(".gitattributes"), b"* -text\n*.md filter=bypath\n");
    support::git(
        &home,
        &lib,
        &["config", "filter.bypath.clean", "case %f in */b.md) cat >/dev/null; echo changed;; *) cat;; esac"],
        None,
    );
    for (d, f) in [("doc_draft-a", "a.md"), ("doc_draft-b", "b.md")] {
        write(&lib.join(format!("d/{d}/toa.yaml")), b"toa: 1\ntype: doc\ntitle: A\n");
        write(&lib.join(format!("d/{d}/{f}")), b"hello\n");
    }
    commit_all(&home, &lib, "drafts");
    // -f: the files a document may hold are content; git's tree is structure, never let pass
    let dry = codes(seal::seal(&g, &lib.join("d"), &SealOptions { dry_run: true, force: true, ..opts() }));
    let real = codes(seal::seal(&g, &lib.join("d"), &SealOptions { force: true, ..opts() }));
    assert_eq!(dry, real);
    assert_eq!(real, ["E_SEAL_GIT_HASH"], "the second draft's file is changed by the filter");
    assert!(lib.join("d/doc_draft-a").is_dir() && lib.join("d/doc_draft-b").is_dir());
}

/// A case of [`attributes_written_alike_are_asked_at_each_path`]: its name, `.gitattributes`, the
/// filter driver set, the body of both files.
type AttrCase<'a> = (&'a str, &'a str, Option<(&'a str, &'a str)>, &'a [u8]);

/// Attributes that `git check-attr` writes the same and git applies differently (codex-s3,
/// codex-t2): a driver named `unset` or `unspecified`, which the output writes as the states;
/// `ident` and `text` set, which it writes as the string `set`; `text` unset, where the string
/// `unset` has git read the older `crlf`. A dry run of the two drafts says what
/// sealing them says: the second draft's file is changed by git, the first's is not.
#[test]
fn attributes_written_alike_are_asked_at_each_path() {
    let cases: [AttrCase; 6] = [
        (
            "unset",
            "* -text\na.md -filter\nb.md filter=unset\n",
            Some(("filter.unset.clean", "cat >/dev/null; echo changed")),
            b"hello\n",
        ),
        (
            "unspecified",
            "* -text\n*.md filter=unspecified\n",
            Some(("filter.unspecified.clean", "case %f in */b.md) cat >/dev/null; echo changed;; *) cat;; esac")),
            b"hello\n",
        ),
        ("ident", "* -text\na.md ident=set\nb.md ident\n", None, b"$Id: 0123 $\n"),
        ("text", "a.md text=set\nb.md text\n*.yaml -text\n", None, b"hello\r\n"),
        // `text=unset` is a string git does not know: it reads the older `crlf` then (codex-t2)
        ("crlf-input", "a.md -text crlf=input\nb.md text=unset crlf=input\n*.yaml -text\n", None, b"hello\r\n"),
        ("crlf-auto", "a.md -text crlf=auto\nb.md text=unset crlf=auto\n*.yaml -text\n", None, b"hello\r\n"),
    ];
    for (case, attributes, filter, body) in cases {
        let home = temp(&format!("attrs-{case}-home"));
        let lib = temp(&format!("attrs-{case}-lib"));
        library(&home, &lib);
        let g = support::system_git(&home);
        write(&lib.join(".gitattributes"), attributes.as_bytes());
        if let Some((k, v)) = filter {
            support::git(&home, &lib, &["config", k, v], None);
        }
        for (d, f) in [("doc_draft-a", "a.md"), ("doc_draft-b", "b.md")] {
            write(&lib.join(format!("d/{d}/toa.yaml")), b"toa: 1\ntype: doc\ntitle: A\n");
            write(&lib.join(format!("d/{d}/{f}")), body);
        }
        commit_all(&home, &lib, "drafts");
        let dry = codes(seal::seal(&g, &lib.join("d"), &SealOptions { dry_run: true, force: true, ..opts() }));
        let real = codes(seal::seal(&g, &lib.join("d"), &SealOptions { force: true, ..opts() }));
        assert_eq!(dry, real, "{case}");
        assert_eq!(real, ["E_SEAL_GIT_HASH"], "{case}: the second draft's file is changed by git");
    }
}

/// `core.autocrlf` as git reads it (codex-t3): a key without `=` is true and an empty value
/// false, `input` converts as `true` does. Where it converts a file without a known `text`,
/// `-text` and `text=unset`, which `check-attr` writes alike, are hashed apart; a dry run of the
/// two drafts says what sealing them says.
#[test]
fn autocrlf_as_git_reads_it() {
    for (case, line, converts) in [
        ("bare", "\tautocrlf\n", true),
        ("empty", "\tautocrlf =\n", false),
        ("true", "\tautocrlf = true\n", true),
        ("input", "\tautocrlf = input\n", true),
    ] {
        let home = temp(&format!("autocrlf-{case}-home"));
        let lib = temp(&format!("autocrlf-{case}-lib"));
        library(&home, &lib);
        let g = support::system_git(&home);
        let config = lib.join(".git/config");
        let mut c = std::fs::read(&config).unwrap();
        c.extend_from_slice(format!("[core]\n{line}").as_bytes());
        std::fs::write(&config, c).unwrap();
        write(&lib.join(".gitattributes"), b"a.md -text\nb.md text=unset\n*.yaml -text\n");
        for (d, f) in [("doc_draft-a", "a.md"), ("doc_draft-b", "b.md")] {
            write(&lib.join(format!("d/{d}/toa.yaml")), b"toa: 1\ntype: doc\ntitle: A\n");
            write(&lib.join(format!("d/{d}/{f}")), b"hello\r\n");
        }
        commit_all(&home, &lib, "drafts");
        let outcome = |r: Result<seal::Sealed, Stop>| match r {
            Ok(_) => Vec::new(),
            Err(e) => codes(Err::<(), Stop>(e)),
        };
        let dry = outcome(seal::seal(&g, &lib.join("d"), &SealOptions { dry_run: true, force: true, ..opts() }));
        let real = outcome(seal::seal(&g, &lib.join("d"), &SealOptions { force: true, ..opts() }));
        assert_eq!(dry, real, "{case}");
        let want: &[&str] = if converts { &["E_SEAL_GIT_HASH"] } else { &[] };
        assert_eq!(real, want, "{case}: the second draft's file is converted by git");
    }
}
