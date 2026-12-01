//! `toa draft`: a draft copied out of an object (7.1), its `base` the object's own or, with
//! `next`, the object; then changed and sealed. The object is never changed.

#[path = "support.rs"]
mod support;

use std::path::Path;

use support::{commit_all, library, temp, write};
use toa_repo::derive::{self, DeriveError, Options};
use toa_repo::seal::{self, SealOptions};

fn tools() -> toa_repo::tools::Tools {
    toa_repo::tools::Tools::in_dirs(Vec::new())
}

fn opts() -> SealOptions {
    SealOptions::default()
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

fn entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| r.map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn history(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(dir.join("history.json")).unwrap()).unwrap()
}

fn into(dir: &Path) -> Options {
    Options { into: dir.to_path_buf(), ..Default::default() }
}

#[test]
fn copy_out_change_and_seal() {
    let home = temp("derive-home");
    let lib = temp("derive-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("ckt/ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
    write(&lib.join("ckt/ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
    let ckt = "toa: 1\ntype: ckt\ntitle: S\nlicense: MIT\ndependencies:\n  toa: [ifc_draft-a]   # the module\n";
    write(&lib.join("ckt/ckt_draft-b/toa.yaml"), ckt.as_bytes());
    write(
        &lib.join("ckt/ckt_draft-b/ckt.yaml"),
        b"ifc: ifc_draft-a\nsubckt: x\nform: ideal\nfiles:\n  netlist: [n.scs]\n",
    );
    write(&lib.join("ckt/ckt_draft-b/n.scs"), b"subckt x a\nends x\n");
    write(&lib.join("ckt/ckt_draft-b.notes/20261124-hello.md"), b"a note beside it\n");
    seal::seal(&g, &lib.join("ckt"), &opts()).unwrap();
    commit_all(&home, &lib, "first");
    let g1 = only_dir(&lib.join("ckt"), "ckt_");
    let g1_dir = lib.join("ckt").join(&g1);
    let before = toa_repo::fs::read_dir(&g1_dir).unwrap().files;
    let sealed_text = std::fs::read_to_string(g1_dir.join("toa.yaml")).unwrap();

    // a dry run tells what it would do and writes nothing
    let dry = derive::derive(&g1_dir, &Options { dry_run: true, ..into(&lib.join("ckt")) }, &tools()).unwrap();
    assert!(dry.draft.starts_with("ckt_draft-") && dry.draft.ends_with(&g1[4..12]), "{}", dry.draft);
    assert_eq!(dry.base.clone(), Some(g1.clone()));
    assert!(!lib.join("ckt").join(&dry.draft).exists());

    // the next generation: the files but history.json, nothing beside it, base added and no
    // other byte changed
    let d = derive::derive(&g1_dir, &Options { tag: Some("two".into()), ..into(&lib.join("ckt")) }, &tools()).unwrap();
    assert_eq!(entries(&d.path), ["ckt.yaml", "n.scs", "toa.yaml"]);
    assert!(!lib.join("ckt/ckt_draft-two.notes").exists(), "no notes");
    assert_eq!(
        std::fs::read_to_string(d.path.join("toa.yaml")).unwrap(),
        sealed_text.replacen("toa: 1\n", &format!("toa: 1\nbase: {g1}\n"), 1)
    );
    // changed and sealed: base points back, generation 2
    write(&d.path.join("n.scs"), b"subckt x a\n* changed\nends x\n");
    let r = seal::seal(&g, &lib.join("ckt"), &opts()).unwrap();
    let g2 = r.objects[0].1.clone();
    let g2_dir = lib.join("ckt").join(&g2);
    assert_eq!(history(&g2_dir), serde_json::json!({"history": [g1]}));
    commit_all(&home, &lib, "second");

    // a replacement of the second: its base is the second's own, g1; sealed, history [g1]
    let d = derive::derive(
        &g2_dir,
        &Options { tag: Some("fix".into()), replace: true, ..into(&lib.join("ckt")) },
        &tools(),
    )
    .unwrap();
    assert_eq!(d.base.as_deref(), Some(g1.as_str()));
    assert_eq!(std::fs::read(d.path.join("toa.yaml")).unwrap(), std::fs::read(g2_dir.join("toa.yaml")).unwrap());
    assert_eq!(entries(&d.path), ["ckt.yaml", "n.scs", "toa.yaml"], "history.json is written again by sealing");
    write(&d.path.join("n.scs"), b"subckt x a\n* fixed\nends x\n");
    let r = seal::seal(&g, &lib.join("ckt"), &opts()).unwrap();
    assert_eq!(history(&lib.join("ckt").join(&r.objects[0].1)), serde_json::json!({"history": [g1]}));

    // the object copied from is not changed by a byte
    assert_eq!(toa_repo::fs::read_dir(&g1_dir).unwrap().files, before);
}

#[test]
fn what_stops_it_leaves_nothing() {
    let home = temp("derive-stop-home");
    let lib = temp("derive-stop-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    // a type this tool does not know can be copied out too
    write(&lib.join("widget/w/widget_draft-a/toa.yaml"), b"toa: 1\ntype: widget\ntitle: W\n");
    write(&lib.join("widget/w/widget_draft-a/data.bin"), b"bytes\n");
    seal::seal(&g, &lib.join("widget/w"), &opts()).unwrap();
    let w = only_dir(&lib.join("widget/w"), "widget_");
    let w_dir = lib.join("widget/w").join(&w);
    let out = lib.join("widget/w2");
    let d = derive::derive(&w_dir, &into(&out), &tools()).unwrap();
    assert_eq!(d.draft, format!("widget_draft-w-{}", &w["widget_".len().."widget_".len() + 8]));
    assert_eq!(
        std::fs::read_to_string(d.path.join("toa.yaml")).unwrap(),
        format!("toa: 1\nbase: {w}\ntype: widget\ntitle: W\n")
    );

    // the draft name taken in the directory
    let again = derive::derive(
        &w_dir,
        &Options { tag: Some(d.draft["widget_draft-".len()..].to_string()), ..into(&out) },
        &tools(),
    );
    assert!(matches!(&again, Err(DeriveError::Problems(p)) if p[0].code == "E_DERIVE_EXISTS"), "{again:?}");
    write(
        &lib.join("elsewhere/widget_draft-dup/toa.yaml"),
        b"toa: 1
type: widget
title: W
",
    );
    let fresh = lib.join("widget/w3");
    // a tag that is not one
    assert!(matches!(
        derive::derive(&w_dir, &Options { tag: Some("Bad_Tag".into()), ..into(&fresh) }, &tools()),
        Err(DeriveError::BadTag(_))
    ));

    // a copy that does not verify from its files (7.4), and a draft: not copied out
    let bad_dir = temp("derive-bad");
    let bad = bad_dir.join(&w);
    write(&bad.join("toa.yaml"), b"toa: 1\ntype: widget\ntitle: W\n");
    write(&bad.join("data.bin"), b"other bytes\n");
    let r = derive::derive(&bad, &into(&fresh), &tools());
    assert!(matches!(&r, Err(DeriveError::Problems(p)) if toa_core::problem::has_errors(p)), "{r:?}");
    let r = derive::derive(&lib.join("elsewhere/widget_draft-dup"), &into(&fresh), &tools());
    assert!(matches!(&r, Err(DeriveError::Problems(p)) if p[0].code == "E_DERIVE_NAME"), "{r:?}");
    assert!(!fresh.exists());
    assert_eq!(entries(&out), std::slice::from_ref(&d.draft), "no temporary directory left");
}
